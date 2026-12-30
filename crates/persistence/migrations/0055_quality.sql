-- Qualidade, advertências e ações corretivas (issue 29; OP15 adaptada; decisão 0027,
-- pendente de confirmação). Nenhuma migração anterior é editada. A aplicação autoriza,
-- valida e mostra; o banco repete, contra instrução direta do papel de execução:
-- 1. não conformidade (NC) da obra: abre quem tem Conferir medição na obra; responsável
--    com vínculo vigente e Registrar execução na obra; prazo de hoje a 730 dias;
--    requisito, constatação, referências e responsável são permanentes;
-- 2. só o responsável informa a correção, com evidência da correção do ciclo; quem confere
--    devolve (motivo e novo prazo, novo ciclo) ou encerra; encerrar exige evidência da
--    correção do ciclo atual e aceite de quem não é o responsável, não informou a correção
--    nem anexou evidência dela; encerrada é definitiva; cada passo fica no histórico da NC,
--    gravado pelo próprio banco;
-- 3. advertência: só em contrato formalizado de despesa da obra, por gestor ativo do
--    contrato; revisões numeradas; emitida é definitiva; quem emite não escreveu a
--    revisão; o destinatário é pessoa com vínculo vigente de Fornecedor no contrato; o
--    resumo SHA-256 do conteúdo é calculado pelo banco na emissão;
-- 4. envio: cada tentativa é linha própria ligada a uma mensagem da fila canteiro.outbox
--    (deduplicada pela chave da tentativa); nova tentativa só depois de falha da anterior
--    e só da revisão emitida mais recente;
-- 5. resposta: só o destinatário de revisão emitida, com vínculo vigente; não muda a
--    advertência;
-- 6. leitura: NC com Consultar na obra; advertência com Consultar no contrato, mas o
--    rascunho só para gestor do contrato; anexos só de revisão visível; envios só para
--    gestor ou para o próprio destinatário. Nenhuma multa ou sanção é calculada.

-- ---------------------------------------------------------------------------------------
-- Funções internas (não executáveis pelo papel de execução).

-- Pessoa com vínculo vigente na referência, com o ato e, se informado, o papel; vínculo da
-- empresa vigente.
CREATE FUNCTION canteiro.quality_person_has(p_tenant UUID, p_scope UUID, p_user UUID, p_action TEXT, p_role TEXT)
    RETURNS boolean LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT EXISTS (
        SELECT 1 FROM canteiro.access_grants g
        JOIN canteiro.organization_members m ON m.tenant_id = g.tenant_id AND m.user_id = g.user_id
        WHERE g.tenant_id = p_tenant AND g.user_id = p_user AND g.scope_id = p_scope AND g.revoked_at IS NULL
          AND p_action = ANY(g.actions) AND (p_role IS NULL OR g.role = p_role)
          AND g.valid_from <= clock_timestamp() AND (g.valid_until IS NULL OR g.valid_until > clock_timestamp())
          AND m.active AND (m.valid_until IS NULL OR m.valid_until > clock_timestamp()))
$$;
REVOKE ALL ON FUNCTION canteiro.quality_person_has(UUID, UUID, UUID, TEXT, TEXT) FROM PUBLIC;

-- Gestor ativo do contrato, sendo a pessoa da transação na empresa da sessão.
CREATE FUNCTION canteiro.quality_manager(p_tenant UUID, p_contract UUID) RETURNS boolean
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT canteiro.contract_actor() IS NOT NULL
       AND p_tenant = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID
       AND canteiro.contract_manager(p_contract)
$$;
REVOKE ALL ON FUNCTION canteiro.quality_manager(UUID, UUID) FROM PUBLIC;

-- Destinatário autorizado: vínculo vigente de Fornecedor, com Consultar, no contrato.
CREATE FUNCTION canteiro.quality_recipient_ok(p_tenant UUID, p_contract UUID, p_user UUID) RETURNS boolean
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT canteiro.quality_person_has(p_tenant, p_contract, p_user, 'view', 'supplier')
$$;
REVOKE ALL ON FUNCTION canteiro.quality_recipient_ok(UUID, UUID, UUID) FROM PUBLIC;

-- Documento aceito como evidência ou anexo: da referência, ativo, versão vigente com o
-- resumo informado, em PNG, JPEG ou PDF.
CREATE FUNCTION canteiro.quality_document_ok(p_tenant UUID, p_scopes UUID[], p_document UUID, p_version UUID, p_sha BYTEA)
    RETURNS boolean LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT EXISTS (SELECT 1 FROM canteiro.documents d
        JOIN canteiro.document_versions v ON v.tenant_id = d.tenant_id AND v.id = d.current_version_id
        WHERE d.tenant_id = p_tenant AND d.id = p_document AND d.scope_id = ANY(p_scopes) AND d.status = 'active'
          AND d.category <> 'proposta' AND v.id = p_version AND v.sha256 = p_sha
          AND v.media_type IN ('image/png','image/jpeg','application/pdf'))
$$;
REVOKE ALL ON FUNCTION canteiro.quality_document_ok(UUID, UUID[], UUID, UUID, BYTEA) FROM PUBLIC;

-- ---------------------------------------------------------------------------------------
-- Não conformidades.
CREATE TABLE canteiro.quality_nonconformities (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    work_id UUID NOT NULL,
    number INTEGER NOT NULL CHECK (number BETWEEN 1 AND 9999),
    requirement TEXT NOT NULL CHECK (char_length(requirement) BETWEEN 10 AND 1000 AND requirement = btrim(requirement) AND requirement !~ '[[:cntrl:]]'),
    finding TEXT NOT NULL CHECK (char_length(finding) BETWEEN 10 AND 2000 AND finding = btrim(finding) AND finding !~ '[\x01-\x09\x0b-\x1f\x7f]'),
    contract_id UUID,
    service_id UUID,
    project_id UUID,
    diary_id UUID,
    responsible_id UUID NOT NULL REFERENCES canteiro_auth.users(id),
    due_date DATE NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('open','correction_informed','closed')),
    cycle INTEGER NOT NULL DEFAULT 1 CHECK (cycle BETWEEN 1 AND 50),
    correction TEXT CHECK (correction IS NULL OR (char_length(correction) BETWEEN 10 AND 2000 AND correction = btrim(correction) AND correction !~ '[\x01-\x09\x0b-\x1f\x7f]')),
    corrected_by UUID REFERENCES canteiro_auth.users(id),
    corrected_at TIMESTAMPTZ,
    return_reason TEXT CHECK (return_reason IS NULL OR (char_length(return_reason) BETWEEN 10 AND 1000 AND return_reason = btrim(return_reason) AND return_reason !~ '[[:cntrl:]]')),
    closing_note TEXT CHECK (closing_note IS NULL OR (char_length(closing_note) BETWEEN 10 AND 1000 AND closing_note = btrim(closing_note) AND closing_note !~ '[[:cntrl:]]')),
    closed_by UUID REFERENCES canteiro_auth.users(id),
    closed_at TIMESTAMPTZ,
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    updated_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    version BIGINT NOT NULL DEFAULT 1 CHECK (version > 0),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, work_id) REFERENCES canteiro.access_scopes(tenant_id, id),
    FOREIGN KEY (tenant_id, contract_id) REFERENCES canteiro.access_scopes(tenant_id, id),
    FOREIGN KEY (tenant_id, service_id) REFERENCES canteiro.contract_services(tenant_id, id),
    FOREIGN KEY (tenant_id, project_id) REFERENCES canteiro.access_scopes(tenant_id, id),
    FOREIGN KEY (tenant_id, diary_id) REFERENCES canteiro.field_diaries(tenant_id, id),
    CONSTRAINT quality_nonconformities_number UNIQUE (tenant_id, work_id, number),
    CHECK ((state = 'correction_informed') = (correction IS NOT NULL) OR state = 'closed'),
    CHECK ((correction IS NULL) = (corrected_by IS NULL) AND (corrected_by IS NULL) = (corrected_at IS NULL)),
    CHECK ((state = 'closed') = (closed_by IS NOT NULL) AND (closed_by IS NULL) = (closed_at IS NULL) AND (closed_by IS NULL) = (closing_note IS NULL)),
    CHECK (state <> 'closed' OR correction IS NOT NULL),
    CHECK (closed_by IS NULL OR (closed_by <> responsible_id AND closed_by <> corrected_by))
);
CREATE INDEX quality_nonconformities_open ON canteiro.quality_nonconformities(tenant_id, work_id, due_date) WHERE state <> 'closed';

CREATE TABLE canteiro.quality_nc_evidence (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    nc_id UUID NOT NULL,
    cycle INTEGER NOT NULL CHECK (cycle BETWEEN 1 AND 50),
    kind TEXT NOT NULL CHECK (kind IN ('finding','correction')),
    document_id UUID NOT NULL,
    document_version_id UUID NOT NULL,
    sha256 BYTEA NOT NULL CHECK (octet_length(sha256) = 32),
    caption TEXT NOT NULL CHECK (char_length(caption) BETWEEN 3 AND 200 AND caption = btrim(caption) AND caption !~ '[[:cntrl:]]'),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, nc_id) REFERENCES canteiro.quality_nonconformities(tenant_id, id),
    FOREIGN KEY (tenant_id, document_id) REFERENCES canteiro.documents(tenant_id, id),
    FOREIGN KEY (tenant_id, document_version_id) REFERENCES canteiro.document_versions(tenant_id, id),
    -- O mesmo arquivo entra uma vez por ciclo e tipo: repetir não duplica.
    CONSTRAINT quality_nc_evidence_once UNIQUE (tenant_id, nc_id, cycle, kind, document_version_id)
);

-- Histórico de cada passo da NC, gravado só pelo banco a partir das mudanças da NC.
CREATE TABLE canteiro.quality_nc_steps (
    tenant_id UUID NOT NULL,
    nc_id UUID NOT NULL,
    sequence INTEGER NOT NULL CHECK (sequence BETWEEN 1 AND 1000),
    cycle INTEGER NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('opened','correction_informed','returned','closed')),
    text TEXT NOT NULL,
    due_date DATE,
    actor_id UUID NOT NULL REFERENCES canteiro_auth.users(id),
    occurred_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, nc_id, sequence),
    FOREIGN KEY (tenant_id, nc_id) REFERENCES canteiro.quality_nonconformities(tenant_id, id)
);

-- Correção do ciclo: evidências e autores.
CREATE FUNCTION canteiro.quality_correction_authors(p_tenant UUID, p_nc UUID, p_cycle INTEGER) RETURNS UUID[]
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT coalesce(array_agg(DISTINCT e.created_by), '{}'::UUID[]) FROM canteiro.quality_nc_evidence e
    WHERE e.tenant_id = p_tenant AND e.nc_id = p_nc AND e.cycle = p_cycle AND e.kind = 'correction'
$$;
REVOKE ALL ON FUNCTION canteiro.quality_correction_authors(UUID, UUID, INTEGER) FROM PUBLIC;

-- Referências da NC: contrato e serviço da obra, projeto visível, folha do diário da obra.
CREATE FUNCTION canteiro.quality_nc_refs_ok(p_tenant UUID, p_work UUID, p_contract UUID, p_service UUID, p_project UUID, p_diary UUID)
    RETURNS boolean LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT (p_contract IS NULL OR p_contract = ANY(canteiro.field_diary_contracts(p_tenant, p_work)))
       AND (p_service IS NULL OR EXISTS (SELECT 1 FROM canteiro.contract_services s
            WHERE s.tenant_id = p_tenant AND s.id = p_service AND s.kind = 'priced' AND s.work_id = p_work
              AND s.contract_id = ANY(canteiro.field_diary_contracts(p_tenant, p_work))
              AND (p_contract IS NULL OR s.contract_id = p_contract)))
       AND (p_project IS NULL OR (EXISTS (SELECT 1 FROM canteiro.access_scopes x WHERE x.tenant_id = p_tenant
            AND x.id = p_project AND x.kind = 'project') AND canteiro.field_diary_can(p_tenant, p_project, 'view')))
       AND (p_diary IS NULL OR EXISTS (SELECT 1 FROM canteiro.field_diaries d WHERE d.tenant_id = p_tenant
            AND d.id = p_diary AND d.work_id = p_work))
$$;
REVOKE ALL ON FUNCTION canteiro.quality_nc_refs_ok(UUID, UUID, UUID, UUID, UUID, UUID) FROM PUBLIC;

CREATE FUNCTION canteiro.guard_quality_nc() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE actor UUID := canteiro.contract_actor(); kind TEXT; top INTEGER; today DATE := canteiro.contract_today();
BEGIN
    IF TG_OP = 'DELETE' THEN
        PERFORM canteiro.contract_refuse('Não conformidade não é apagada: o histórico fica preservado.');
    END IF;
    IF actor IS NULL OR NEW.tenant_id IS DISTINCT FROM NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID THEN
        PERFORM canteiro.contract_refuse('A não conformidade muda só pela pessoa da transação, na empresa da sessão.');
    END IF;
    IF TG_OP = 'INSERT' THEN
        SELECT s.kind INTO kind FROM canteiro.access_scopes s WHERE s.tenant_id = NEW.tenant_id AND s.id = NEW.work_id;
        IF kind IS DISTINCT FROM 'work' THEN
            PERFORM canteiro.contract_refuse('A não conformidade pertence a uma obra.');
        END IF;
        IF NOT canteiro.field_diary_can(NEW.tenant_id, NEW.work_id, 'review_measurement')
           OR NEW.created_by IS DISTINCT FROM actor OR NEW.updated_by IS DISTINCT FROM actor THEN
            PERFORM canteiro.contract_refuse('Abrir não conformidade exige Conferir medição vigente nesta obra, em nome próprio.');
        END IF;
        IF NEW.state <> 'open' OR NEW.correction IS NOT NULL OR NEW.closed_by IS NOT NULL OR NEW.return_reason IS NOT NULL THEN
            PERFORM canteiro.contract_refuse('A não conformidade nasce aberta.');
        END IF;
        IF NOT canteiro.quality_person_has(NEW.tenant_id, NEW.work_id, NEW.responsible_id, 'record_execution', NULL) THEN
            PERFORM canteiro.contract_refuse('O responsável pela correção tem vínculo vigente com Registrar execução nesta obra.');
        END IF;
        IF NEW.due_date < today OR NEW.due_date > today + 730 THEN
            PERFORM canteiro.contract_refuse('O prazo da correção fica entre hoje e 730 dias à frente.');
        END IF;
        IF NOT canteiro.quality_nc_refs_ok(NEW.tenant_id, NEW.work_id, NEW.contract_id, NEW.service_id, NEW.project_id, NEW.diary_id) THEN
            PERFORM canteiro.contract_refuse('Contrato, serviço e folha do diário citados são desta obra; o projeto é visível a quem abre.');
        END IF;
        -- Trava a obra para numerar sem repetir.
        PERFORM 1 FROM canteiro.access_scopes WHERE tenant_id = NEW.tenant_id AND id = NEW.work_id FOR UPDATE;
        SELECT max(number) INTO top FROM canteiro.quality_nonconformities WHERE tenant_id = NEW.tenant_id AND work_id = NEW.work_id;
        NEW.number := coalesce(top, 0) + 1;
        NEW.cycle := 1;
        NEW.version := 1;
        NEW.created_at := clock_timestamp();
        NEW.updated_at := NEW.created_at;
        RETURN NEW;
    END IF;
    IF OLD.state = 'closed' THEN
        PERFORM canteiro.contract_refuse('Não conformidade encerrada é definitiva: nada muda.');
    END IF;
    IF NEW.id <> OLD.id OR NEW.work_id <> OLD.work_id OR NEW.number <> OLD.number OR NEW.requirement <> OLD.requirement
       OR NEW.finding <> OLD.finding OR NEW.contract_id IS DISTINCT FROM OLD.contract_id OR NEW.service_id IS DISTINCT FROM OLD.service_id
       OR NEW.project_id IS DISTINCT FROM OLD.project_id OR NEW.diary_id IS DISTINCT FROM OLD.diary_id
       OR NEW.responsible_id <> OLD.responsible_id OR NEW.created_by <> OLD.created_by OR NEW.created_at <> OLD.created_at THEN
        PERFORM canteiro.contract_refuse('Requisito, constatação, referências, responsável e autoria da não conformidade são permanentes.');
    END IF;
    IF NEW.updated_by IS DISTINCT FROM actor OR NEW.version <> OLD.version + 1 THEN
        PERFORM canteiro.contract_refuse('Cada mudança da não conformidade é da pessoa da transação e avança a versão.');
    END IF;
    NEW.updated_at := clock_timestamp();
    IF NEW.state = OLD.state THEN
        -- Só avança a versão (antes de anexar evidência), por quem age na obra.
        IF NEW.due_date <> OLD.due_date OR NEW.cycle <> OLD.cycle OR NEW.correction IS DISTINCT FROM OLD.correction
           OR NEW.corrected_by IS DISTINCT FROM OLD.corrected_by OR NEW.return_reason IS DISTINCT FROM OLD.return_reason
           OR NOT (canteiro.field_diary_can(NEW.tenant_id, NEW.work_id, 'review_measurement')
                   OR (actor = OLD.responsible_id AND canteiro.field_diary_can(NEW.tenant_id, NEW.work_id, 'record_execution'))) THEN
            PERFORM canteiro.contract_refuse('Sem mudar de situação, a não conformidade só avança a versão por quem age nela.');
        END IF;
        RETURN NEW;
    END IF;
    IF NEW.cycle <> OLD.cycle AND NOT (OLD.state = 'correction_informed' AND NEW.state = 'open' AND NEW.cycle = OLD.cycle + 1) THEN
        PERFORM canteiro.contract_refuse('O ciclo da correção só avança pela devolução.');
    END IF;
    IF OLD.state = 'open' AND NEW.state = 'correction_informed' THEN
        IF actor <> OLD.responsible_id OR NOT canteiro.field_diary_can(NEW.tenant_id, NEW.work_id, 'record_execution')
           OR NEW.corrected_by IS DISTINCT FROM actor THEN
            PERFORM canteiro.contract_refuse('Só o responsável pela correção, com Registrar execução vigente na obra, informa a correção.');
        END IF;
        IF cardinality(canteiro.quality_correction_authors(NEW.tenant_id, NEW.id, NEW.cycle)) = 0 THEN
            PERFORM canteiro.contract_refuse('A correção é informada com ao menos uma evidência da correção deste ciclo.');
        END IF;
        IF NEW.due_date <> OLD.due_date OR NEW.return_reason IS DISTINCT FROM OLD.return_reason THEN
            PERFORM canteiro.contract_refuse('Informar a correção não muda prazo nem devolução.');
        END IF;
        NEW.corrected_at := clock_timestamp();
        RETURN NEW;
    END IF;
    IF OLD.state = 'correction_informed' AND NEW.state = 'open' THEN
        IF NOT canteiro.field_diary_can(NEW.tenant_id, NEW.work_id, 'review_measurement') OR NEW.return_reason IS NULL
           OR NEW.correction IS NOT NULL OR NEW.corrected_by IS NOT NULL THEN
            PERFORM canteiro.contract_refuse('Devolver a correção exige Conferir medição vigente na obra, com motivo.');
        END IF;
        IF NEW.due_date < today OR NEW.due_date > today + 730 THEN
            PERFORM canteiro.contract_refuse('O novo prazo da correção fica entre hoje e 730 dias à frente.');
        END IF;
        NEW.corrected_at := NULL;
        RETURN NEW;
    END IF;
    IF OLD.state = 'correction_informed' AND NEW.state = 'closed' THEN
        IF NOT canteiro.field_diary_can(NEW.tenant_id, NEW.work_id, 'review_measurement') OR NEW.closed_by IS DISTINCT FROM actor THEN
            PERFORM canteiro.contract_refuse('Encerrar exige Conferir medição vigente na obra, em nome próprio.');
        END IF;
        IF cardinality(canteiro.quality_correction_authors(NEW.tenant_id, NEW.id, OLD.cycle)) = 0 THEN
            PERFORM canteiro.contract_refuse('A não conformidade só encerra com evidência da correção do ciclo atual.');
        END IF;
        IF actor = OLD.responsible_id OR actor = OLD.corrected_by
           OR actor = ANY(canteiro.quality_correction_authors(NEW.tenant_id, NEW.id, OLD.cycle)) THEN
            PERFORM canteiro.contract_refuse('Quem é responsável, informou a correção ou anexou evidência dela não dá o aceite.');
        END IF;
        IF NEW.correction IS DISTINCT FROM OLD.correction OR NEW.corrected_by IS DISTINCT FROM OLD.corrected_by
           OR NEW.corrected_at IS DISTINCT FROM OLD.corrected_at OR NEW.due_date <> OLD.due_date THEN
            PERFORM canteiro.contract_refuse('O aceite não muda a correção nem o prazo.');
        END IF;
        NEW.closed_at := clock_timestamp();
        RETURN NEW;
    END IF;
    PERFORM canteiro.contract_refuse('Esta mudança de situação da não conformidade não é permitida.');
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_quality_nc() FROM PUBLIC;
CREATE TRIGGER guard_quality_nc BEFORE INSERT OR UPDATE OR DELETE ON canteiro.quality_nonconformities
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_quality_nc();

-- Passo registrado pelo banco depois de cada abertura e mudança de situação.
CREATE FUNCTION canteiro.record_quality_nc_step() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE kind TEXT; body TEXT; next INTEGER;
BEGIN
    IF TG_OP = 'UPDATE' AND NEW.state = OLD.state THEN
        RETURN NULL;
    END IF;
    IF TG_OP = 'INSERT' THEN
        kind := 'opened'; body := NEW.finding;
    ELSIF NEW.state = 'correction_informed' THEN
        kind := 'correction_informed'; body := NEW.correction;
    ELSIF NEW.state = 'open' THEN
        kind := 'returned'; body := NEW.return_reason;
    ELSE
        kind := 'closed'; body := NEW.closing_note;
    END IF;
    SELECT coalesce(max(sequence), 0) + 1 INTO next FROM canteiro.quality_nc_steps WHERE tenant_id = NEW.tenant_id AND nc_id = NEW.id;
    INSERT INTO canteiro.quality_nc_steps(tenant_id, nc_id, sequence, cycle, kind, text, due_date, actor_id)
        VALUES (NEW.tenant_id, NEW.id, next, CASE WHEN kind = 'returned' THEN OLD.cycle ELSE NEW.cycle END, kind, body,
                CASE WHEN kind IN ('opened','returned') THEN NEW.due_date END, NEW.updated_by);
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION canteiro.record_quality_nc_step() FROM PUBLIC;
CREATE TRIGGER record_quality_nc_step AFTER INSERT OR UPDATE ON canteiro.quality_nonconformities
    FOR EACH ROW EXECUTE FUNCTION canteiro.record_quality_nc_step();

CREATE FUNCTION canteiro.guard_quality_nc_evidence() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE actor UUID := canteiro.contract_actor(); nc canteiro.quality_nonconformities; total INTEGER;
BEGIN
    IF TG_OP <> 'INSERT' THEN
        PERFORM canteiro.contract_refuse('Evidência anexada à não conformidade é definitiva: não muda nem é retirada.');
    END IF;
    IF actor IS NULL OR NEW.tenant_id IS DISTINCT FROM NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID
       OR NEW.created_by IS DISTINCT FROM actor THEN
        PERFORM canteiro.contract_refuse('A evidência é anexada pela pessoa da transação, na empresa da sessão, em nome próprio.');
    END IF;
    SELECT * INTO nc FROM canteiro.quality_nonconformities WHERE tenant_id = NEW.tenant_id AND id = NEW.nc_id FOR SHARE;
    IF NOT FOUND OR nc.state <> 'open' THEN
        PERFORM canteiro.contract_refuse('Evidência entra só em não conformidade aberta.');
    END IF;
    IF NEW.kind = 'finding' AND NOT canteiro.field_diary_can(NEW.tenant_id, nc.work_id, 'review_measurement') THEN
        PERFORM canteiro.contract_refuse('Evidência da constatação é de quem confere na obra.');
    END IF;
    IF NEW.kind = 'correction' AND (actor <> nc.responsible_id OR NOT canteiro.field_diary_can(NEW.tenant_id, nc.work_id, 'record_execution')) THEN
        PERFORM canteiro.contract_refuse('Evidência da correção é do responsável pela correção, com Registrar execução na obra.');
    END IF;
    IF NOT canteiro.quality_document_ok(NEW.tenant_id, ARRAY[nc.work_id], NEW.document_id, NEW.document_version_id, NEW.sha256) THEN
        PERFORM canteiro.contract_refuse('A evidência é documento ativo desta obra, em PNG, JPEG ou PDF, na versão vigente e com o resumo informado.');
    END IF;
    SELECT count(*) INTO total FROM canteiro.quality_nc_evidence WHERE tenant_id = NEW.tenant_id AND nc_id = NEW.nc_id;
    IF total >= 20 THEN
        PERFORM canteiro.contract_refuse('A não conformidade aceita até 20 evidências.');
    END IF;
    NEW.cycle := nc.cycle;
    NEW.created_at := clock_timestamp();
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_quality_nc_evidence() FROM PUBLIC;
CREATE TRIGGER guard_quality_nc_evidence BEFORE INSERT OR UPDATE OR DELETE ON canteiro.quality_nc_evidence
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_quality_nc_evidence();
CREATE TRIGGER quality_nc_steps_immutable BEFORE UPDATE OR DELETE ON canteiro.quality_nc_steps
    FOR EACH ROW EXECUTE FUNCTION canteiro.reject_history_change();

-- ---------------------------------------------------------------------------------------
-- Advertências.
CREATE TABLE canteiro.quality_warnings (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    work_id UUID NOT NULL,
    contract_id UUID NOT NULL,
    -- Código do contrato copiado pelo banco, para quem só consulta o contrato.
    contract_code TEXT NOT NULL CHECK (char_length(contract_code) BETWEEN 1 AND 80),
    number INTEGER NOT NULL CHECK (number BETWEEN 1 AND 999),
    last_number INTEGER NOT NULL DEFAULT 1 CHECK (last_number BETWEEN 1 AND 99),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    updated_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    version BIGINT NOT NULL DEFAULT 1 CHECK (version > 0),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, work_id) REFERENCES canteiro.access_scopes(tenant_id, id),
    FOREIGN KEY (tenant_id, contract_id) REFERENCES canteiro.contracts(tenant_id, id),
    CONSTRAINT quality_warnings_number UNIQUE (tenant_id, contract_id, number)
);

CREATE TABLE canteiro.quality_warning_revisions (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    warning_id UUID NOT NULL,
    number INTEGER NOT NULL CHECK (number BETWEEN 1 AND 99),
    state TEXT NOT NULL CHECK (state IN ('draft','issued')),
    subject TEXT NOT NULL CHECK (char_length(subject) BETWEEN 5 AND 160 AND subject = btrim(subject) AND subject !~ '[[:cntrl:]]'),
    facts TEXT NOT NULL CHECK (char_length(facts) BETWEEN 20 AND 4000 AND facts = btrim(facts) AND facts !~ '[\x01-\x09\x0b-\x1f\x7f]'),
    reason TEXT CHECK (reason IS NULL OR (char_length(reason) BETWEEN 10 AND 1000 AND reason = btrim(reason) AND reason !~ '[[:cntrl:]]')),
    service_id UUID,
    project_id UUID,
    diary_id UUID,
    nc_id UUID,
    recipient_id UUID REFERENCES canteiro_auth.users(id),
    recipient_email TEXT CHECK (recipient_email IS NULL OR char_length(recipient_email) BETWEEN 3 AND 320),
    content_sha256 BYTEA CHECK (content_sha256 IS NULL OR octet_length(content_sha256) = 32),
    editors UUID[] NOT NULL,
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    updated_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    issued_by UUID REFERENCES canteiro_auth.users(id),
    issued_at TIMESTAMPTZ,
    version BIGINT NOT NULL DEFAULT 1 CHECK (version > 0),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, warning_id) REFERENCES canteiro.quality_warnings(tenant_id, id),
    FOREIGN KEY (tenant_id, service_id) REFERENCES canteiro.contract_services(tenant_id, id),
    FOREIGN KEY (tenant_id, project_id) REFERENCES canteiro.access_scopes(tenant_id, id),
    FOREIGN KEY (tenant_id, diary_id) REFERENCES canteiro.field_diaries(tenant_id, id),
    FOREIGN KEY (tenant_id, nc_id) REFERENCES canteiro.quality_nonconformities(tenant_id, id),
    CONSTRAINT quality_warning_revisions_number UNIQUE (tenant_id, warning_id, number),
    CHECK ((number = 1) = (reason IS NULL)),
    CHECK ((state = 'issued') = (issued_by IS NOT NULL) AND (issued_by IS NULL) = (issued_at IS NULL)
       AND (issued_by IS NULL) = (content_sha256 IS NULL) AND (issued_by IS NULL) = (recipient_email IS NULL)),
    CHECK (state = 'draft' OR recipient_id IS NOT NULL),
    CHECK (issued_by IS NULL OR NOT issued_by = ANY(editors))
);
-- Um rascunho por advertência.
CREATE UNIQUE INDEX quality_warning_revisions_draft ON canteiro.quality_warning_revisions(tenant_id, warning_id) WHERE state = 'draft';

CREATE TABLE canteiro.quality_warning_attachments (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    revision_id UUID NOT NULL,
    position INTEGER NOT NULL CHECK (position BETWEEN 1 AND 20),
    document_id UUID NOT NULL,
    document_version_id UUID NOT NULL,
    sha256 BYTEA NOT NULL CHECK (octet_length(sha256) = 32),
    caption TEXT NOT NULL CHECK (char_length(caption) BETWEEN 3 AND 200 AND caption = btrim(caption) AND caption !~ '[[:cntrl:]]'),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, revision_id) REFERENCES canteiro.quality_warning_revisions(tenant_id, id),
    FOREIGN KEY (tenant_id, document_id) REFERENCES canteiro.documents(tenant_id, id),
    FOREIGN KEY (tenant_id, document_version_id) REFERENCES canteiro.document_versions(tenant_id, id),
    CONSTRAINT quality_warning_attachments_once UNIQUE (tenant_id, revision_id, document_id),
    CONSTRAINT quality_warning_attachments_position UNIQUE (tenant_id, revision_id, position)
);

CREATE TABLE canteiro.quality_warning_sends (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    warning_id UUID NOT NULL,
    revision_id UUID NOT NULL,
    attempt INTEGER NOT NULL CHECK (attempt BETWEEN 1 AND 20),
    recipient_id UUID NOT NULL REFERENCES canteiro_auth.users(id),
    recipient_email TEXT NOT NULL,
    content_sha256 BYTEA NOT NULL CHECK (octet_length(content_sha256) = 32),
    outbox_id UUID NOT NULL,
    requested_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    requested_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, warning_id) REFERENCES canteiro.quality_warnings(tenant_id, id),
    FOREIGN KEY (tenant_id, revision_id) REFERENCES canteiro.quality_warning_revisions(tenant_id, id),
    FOREIGN KEY (tenant_id, outbox_id) REFERENCES canteiro.outbox(tenant_id, id),
    CONSTRAINT quality_warning_sends_attempt UNIQUE (tenant_id, revision_id, attempt),
    CONSTRAINT quality_warning_sends_outbox UNIQUE (tenant_id, outbox_id)
);

CREATE TABLE canteiro.quality_warning_responses (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    warning_id UUID NOT NULL,
    revision_id UUID NOT NULL,
    number INTEGER NOT NULL CHECK (number BETWEEN 1 AND 50),
    body TEXT NOT NULL CHECK (char_length(body) BETWEEN 10 AND 2000 AND body = btrim(body) AND body !~ '[\x01-\x09\x0b-\x1f\x7f]'),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, warning_id) REFERENCES canteiro.quality_warnings(tenant_id, id),
    FOREIGN KEY (tenant_id, revision_id) REFERENCES canteiro.quality_warning_revisions(tenant_id, id),
    CONSTRAINT quality_warning_responses_number UNIQUE (tenant_id, warning_id, number)
);

-- Contrato e obra da advertência; contrato da revisão.
CREATE FUNCTION canteiro.quality_warning_contract(p_tenant UUID, p_warning UUID) RETURNS UUID
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT w.contract_id FROM canteiro.quality_warnings w WHERE w.tenant_id = p_tenant AND w.id = p_warning
$$;
REVOKE ALL ON FUNCTION canteiro.quality_warning_contract(UUID, UUID) FROM PUBLIC;

-- Resumo SHA-256 do conteúdo emitido, calculado pelo banco.
CREATE FUNCTION canteiro.quality_warning_digest(p_tenant UUID, p_revision UUID) RETURNS BYTEA
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT sha256(convert_to(concat_ws(E'\n', 'C360-QUALIDADE-1', w.id::text, w.number::text, r.number::text, r.subject, r.facts,
        coalesce(r.reason, ''), coalesce(r.service_id::text, ''), coalesce(r.project_id::text, ''), coalesce(r.diary_id::text, ''),
        coalesce(r.nc_id::text, ''), coalesce(r.recipient_id::text, ''), coalesce(u.email, ''),
        coalesce((SELECT string_agg(a.position::text || ':' || encode(a.sha256, 'hex') || ':' || a.caption, E'\n' ORDER BY a.position)
            FROM canteiro.quality_warning_attachments a WHERE a.tenant_id = r.tenant_id AND a.revision_id = r.id), '')), 'UTF8'))
    FROM canteiro.quality_warning_revisions r
    JOIN canteiro.quality_warnings w ON w.tenant_id = r.tenant_id AND w.id = r.warning_id
    LEFT JOIN canteiro_auth.users u ON u.id = r.recipient_id
    WHERE r.tenant_id = p_tenant AND r.id = p_revision
$$;
REVOKE ALL ON FUNCTION canteiro.quality_warning_digest(UUID, UUID) FROM PUBLIC;

CREATE FUNCTION canteiro.guard_quality_warning() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE actor UUID := canteiro.contract_actor(); c canteiro.contracts; top INTEGER; last_state TEXT;
BEGIN
    IF TG_OP = 'DELETE' THEN
        PERFORM canteiro.contract_refuse('Advertência não é apagada: revisões e envios ficam no histórico.');
    END IF;
    IF actor IS NULL OR NEW.tenant_id IS DISTINCT FROM NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID THEN
        PERFORM canteiro.contract_refuse('A advertência muda só pela pessoa da transação, na empresa da sessão.');
    END IF;
    IF NOT canteiro.quality_manager(NEW.tenant_id, NEW.contract_id) OR NEW.updated_by IS DISTINCT FROM actor THEN
        PERFORM canteiro.contract_refuse('A advertência é preparada por gestor ativo do contrato, em nome próprio.');
    END IF;
    IF TG_OP = 'INSERT' THEN
        SELECT * INTO c FROM canteiro.contracts WHERE tenant_id = NEW.tenant_id AND id = NEW.contract_id FOR UPDATE;
        IF NOT FOUND OR c.state <> 'formalized' OR c.perspective <> 'expense'
           OR NOT NEW.contract_id = ANY(canteiro.field_diary_contracts(NEW.tenant_id, NEW.work_id)) THEN
            PERFORM canteiro.contract_refuse('Advertência só em contrato formalizado desta obra em que a empresa é contratante.');
        END IF;
        IF NEW.created_by IS DISTINCT FROM actor THEN
            PERFORM canteiro.contract_refuse('A advertência é criada em nome próprio.');
        END IF;
        SELECT max(number) INTO top FROM canteiro.quality_warnings WHERE tenant_id = NEW.tenant_id AND contract_id = NEW.contract_id;
        NEW.number := coalesce(top, 0) + 1;
        NEW.contract_code := c.code;
        NEW.last_number := 1;
        NEW.version := 1;
        NEW.created_at := clock_timestamp();
        NEW.updated_at := NEW.created_at;
        RETURN NEW;
    END IF;
    IF NEW.id <> OLD.id OR NEW.work_id <> OLD.work_id OR NEW.contract_id <> OLD.contract_id OR NEW.number <> OLD.number
       OR NEW.contract_code <> OLD.contract_code
       OR NEW.created_by <> OLD.created_by OR NEW.created_at <> OLD.created_at OR NEW.version <> OLD.version + 1 THEN
        PERFORM canteiro.contract_refuse('Obra, contrato, número e autoria da advertência são permanentes; cada mudança avança a versão.');
    END IF;
    IF NEW.last_number <> OLD.last_number THEN
        SELECT r.state INTO last_state FROM canteiro.quality_warning_revisions r
            WHERE r.tenant_id = NEW.tenant_id AND r.warning_id = NEW.id AND r.number = OLD.last_number;
        IF NEW.last_number <> OLD.last_number + 1 OR last_state IS DISTINCT FROM 'issued' THEN
            PERFORM canteiro.contract_refuse('Nova revisão da advertência só depois da emissão da anterior.');
        END IF;
    END IF;
    NEW.updated_at := clock_timestamp();
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_quality_warning() FROM PUBLIC;
CREATE TRIGGER guard_quality_warning BEFORE INSERT OR UPDATE OR DELETE ON canteiro.quality_warnings
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_quality_warning();

-- Ao fim da transação, a advertência tem a revisão do seu último número.
CREATE FUNCTION canteiro.check_quality_warning_revision() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM canteiro.quality_warning_revisions r
        WHERE r.tenant_id = NEW.tenant_id AND r.warning_id = NEW.id AND r.number = NEW.last_number) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', CONSTRAINT = 'quality_warning_revision_missing',
            MESSAGE = 'A advertência precisa da revisão do seu último número na mesma transação.';
    END IF;
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION canteiro.check_quality_warning_revision() FROM PUBLIC;
CREATE CONSTRAINT TRIGGER check_quality_warning_revision AFTER INSERT OR UPDATE ON canteiro.quality_warnings
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION canteiro.check_quality_warning_revision();

-- Referências da revisão: serviço do contrato na obra, projeto visível (ou já citado),
-- folha do diário e NC da obra; destinatário autorizado (ou já indicado antes).
CREATE FUNCTION canteiro.quality_warning_refs_ok(p_tenant UUID, w canteiro.quality_warnings, r canteiro.quality_warning_revisions)
    RETURNS boolean LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT (r.service_id IS NULL OR EXISTS (SELECT 1 FROM canteiro.contract_services s WHERE s.tenant_id = p_tenant
            AND s.id = r.service_id AND s.contract_id = w.contract_id AND s.kind = 'priced' AND s.work_id = w.work_id))
       AND (r.project_id IS NULL OR EXISTS (SELECT 1 FROM canteiro.quality_warning_revisions x WHERE x.tenant_id = p_tenant
            AND x.warning_id = w.id AND x.id <> r.id AND x.project_id = r.project_id)
            OR (EXISTS (SELECT 1 FROM canteiro.access_scopes x WHERE x.tenant_id = p_tenant AND x.id = r.project_id AND x.kind = 'project')
                AND canteiro.field_diary_can(p_tenant, r.project_id, 'view')))
       AND (r.diary_id IS NULL OR EXISTS (SELECT 1 FROM canteiro.field_diaries d WHERE d.tenant_id = p_tenant
            AND d.id = r.diary_id AND d.work_id = w.work_id))
       AND (r.nc_id IS NULL OR EXISTS (SELECT 1 FROM canteiro.quality_nonconformities n WHERE n.tenant_id = p_tenant
            AND n.id = r.nc_id AND n.work_id = w.work_id))
       AND (r.recipient_id IS NULL OR canteiro.quality_recipient_ok(p_tenant, w.contract_id, r.recipient_id)
            OR EXISTS (SELECT 1 FROM canteiro.quality_warning_revisions x WHERE x.tenant_id = p_tenant
                AND x.warning_id = w.id AND x.id <> r.id AND x.recipient_id = r.recipient_id))
$$;
REVOKE ALL ON FUNCTION canteiro.quality_warning_refs_ok(UUID, canteiro.quality_warnings, canteiro.quality_warning_revisions) FROM PUBLIC;

CREATE FUNCTION canteiro.guard_quality_warning_revision() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE actor UUID := canteiro.contract_actor(); w canteiro.quality_warnings; prev TEXT;
BEGIN
    IF TG_OP = 'DELETE' THEN
        PERFORM canteiro.contract_refuse('Revisão da advertência não é apagada.');
    END IF;
    IF actor IS NULL OR NEW.tenant_id IS DISTINCT FROM NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID THEN
        PERFORM canteiro.contract_refuse('A revisão da advertência muda só pela pessoa da transação, na empresa da sessão.');
    END IF;
    IF TG_OP = 'UPDATE' AND OLD.state = 'issued' THEN
        PERFORM canteiro.contract_refuse('Revisão emitida da advertência é definitiva: nada muda. Para alterar, abra nova revisão com motivo; a anterior e seus comprovantes ficam preservados.');
    END IF;
    SELECT * INTO w FROM canteiro.quality_warnings WHERE tenant_id = NEW.tenant_id AND id = NEW.warning_id FOR UPDATE;
    IF NOT canteiro.quality_manager(NEW.tenant_id, w.contract_id) OR NEW.updated_by IS DISTINCT FROM actor THEN
        PERFORM canteiro.contract_refuse('A revisão da advertência é de gestor ativo do contrato, em nome próprio.');
    END IF;
    IF TG_OP = 'INSERT' THEN
        IF NEW.state <> 'draft' OR NEW.issued_by IS NOT NULL OR NEW.created_by IS DISTINCT FROM actor THEN
            PERFORM canteiro.contract_refuse('A revisão da advertência nasce em rascunho, em nome próprio.');
        END IF;
        IF NEW.number <> w.last_number THEN
            PERFORM canteiro.contract_refuse('A revisão segue a numeração da advertência.');
        END IF;
        IF NEW.number > 1 THEN
            SELECT r.state INTO prev FROM canteiro.quality_warning_revisions r
                WHERE r.tenant_id = NEW.tenant_id AND r.warning_id = NEW.warning_id AND r.number = NEW.number - 1;
            IF prev IS DISTINCT FROM 'issued' THEN
                PERFORM canteiro.contract_refuse('Nova revisão da advertência só depois da emissão da anterior.');
            END IF;
        END IF;
        IF NOT canteiro.quality_warning_refs_ok(NEW.tenant_id, w, NEW) THEN
            PERFORM canteiro.contract_refuse('Serviço, folha do diário e não conformidade citados são desta obra e contrato; o destinatário tem vínculo de Fornecedor no contrato.');
        END IF;
        NEW.editors := ARRAY[actor];
        NEW.content_sha256 := NULL;
        NEW.recipient_email := NULL;
        NEW.version := 1;
        NEW.created_at := clock_timestamp();
        NEW.updated_at := NEW.created_at;
        RETURN NEW;
    END IF;
    IF NEW.id <> OLD.id OR NEW.warning_id <> OLD.warning_id OR NEW.number <> OLD.number OR NEW.reason IS DISTINCT FROM OLD.reason
       OR NEW.created_by <> OLD.created_by OR NEW.created_at <> OLD.created_at OR NEW.version <> OLD.version + 1 THEN
        PERFORM canteiro.contract_refuse('Número, motivo e autoria da revisão são permanentes; cada mudança avança a versão.');
    END IF;
    IF NEW.editors IS DISTINCT FROM OLD.editors THEN
        PERFORM canteiro.contract_refuse('Quem escreveu a revisão é registrado pelo banco.');
    END IF;
    NEW.updated_at := clock_timestamp();
    IF NEW.state = 'draft' THEN
        IF NOT canteiro.quality_warning_refs_ok(NEW.tenant_id, w, NEW) THEN
            PERFORM canteiro.contract_refuse('Serviço, folha do diário e não conformidade citados são desta obra e contrato; o destinatário tem vínculo de Fornecedor no contrato.');
        END IF;
        IF NEW.issued_by IS NOT NULL OR NEW.content_sha256 IS NOT NULL OR NEW.recipient_email IS NOT NULL THEN
            PERFORM canteiro.contract_refuse('O rascunho não tem emissão.');
        END IF;
        IF NOT actor = ANY(OLD.editors) THEN
            NEW.editors := OLD.editors || actor;
        END IF;
        RETURN NEW;
    END IF;
    -- Emissão: o conteúdo é o do rascunho, sem mudança na mesma instrução.
    IF NEW.subject <> OLD.subject OR NEW.facts <> OLD.facts OR NEW.service_id IS DISTINCT FROM OLD.service_id
       OR NEW.project_id IS DISTINCT FROM OLD.project_id OR NEW.diary_id IS DISTINCT FROM OLD.diary_id
       OR NEW.nc_id IS DISTINCT FROM OLD.nc_id OR NEW.recipient_id IS DISTINCT FROM OLD.recipient_id THEN
        PERFORM canteiro.contract_refuse('A emissão usa o conteúdo gravado no rascunho.');
    END IF;
    IF NEW.issued_by IS DISTINCT FROM actor OR actor = ANY(OLD.editors) OR actor = OLD.created_by THEN
        PERFORM canteiro.contract_refuse('Emite outro gestor ativo do contrato, que não escreveu a revisão.');
    END IF;
    IF NEW.recipient_id IS NULL OR NOT canteiro.quality_recipient_ok(NEW.tenant_id, w.contract_id, NEW.recipient_id) THEN
        PERFORM canteiro.contract_refuse('O destinatário precisa ter vínculo vigente de Fornecedor no contrato na emissão.');
    END IF;
    NEW.issued_at := clock_timestamp();
    NEW.recipient_email := (SELECT u.email FROM canteiro_auth.users u WHERE u.id = NEW.recipient_id);
    NEW.content_sha256 := canteiro.quality_warning_digest(NEW.tenant_id, NEW.id);
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_quality_warning_revision() FROM PUBLIC;
CREATE TRIGGER guard_quality_warning_revision BEFORE INSERT OR UPDATE OR DELETE ON canteiro.quality_warning_revisions
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_quality_warning_revision();

-- Revisão emitida tem a primeira tentativa de envio na mesma transação.
CREATE FUNCTION canteiro.check_quality_warning_sent() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
BEGIN
    IF NEW.state = 'issued' AND NOT EXISTS (SELECT 1 FROM canteiro.quality_warning_sends s
        WHERE s.tenant_id = NEW.tenant_id AND s.revision_id = NEW.id AND s.attempt = 1) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', CONSTRAINT = 'quality_warning_send_missing',
            MESSAGE = 'A revisão emitida precisa do envio ao destinatário na mesma transação.';
    END IF;
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION canteiro.check_quality_warning_sent() FROM PUBLIC;
CREATE CONSTRAINT TRIGGER check_quality_warning_sent AFTER UPDATE ON canteiro.quality_warning_revisions
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION canteiro.check_quality_warning_sent();

CREATE FUNCTION canteiro.guard_quality_warning_attachment() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE actor UUID := canteiro.contract_actor(); row_tenant UUID; rev_id UUID; r canteiro.quality_warning_revisions;
    w canteiro.quality_warnings; earlier BOOLEAN; total INTEGER;
BEGIN
    IF TG_OP = 'UPDATE' THEN
        PERFORM canteiro.contract_refuse('Anexo da advertência não muda no lugar: no rascunho é retirado e anexado de novo; emitido é definitivo.');
    END IF;
    IF TG_OP = 'DELETE' THEN
        row_tenant := OLD.tenant_id; rev_id := OLD.revision_id;
    ELSE
        row_tenant := NEW.tenant_id; rev_id := NEW.revision_id;
    END IF;
    IF actor IS NULL OR row_tenant IS DISTINCT FROM NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID THEN
        PERFORM canteiro.contract_refuse('O anexo da advertência muda só pela pessoa da transação, na empresa da sessão.');
    END IF;
    SELECT * INTO r FROM canteiro.quality_warning_revisions WHERE tenant_id = row_tenant AND id = rev_id FOR SHARE;
    SELECT * INTO w FROM canteiro.quality_warnings WHERE tenant_id = row_tenant AND id = r.warning_id;
    IF r.state IS DISTINCT FROM 'draft' THEN
        PERFORM canteiro.contract_refuse('Anexo entra e sai só do rascunho; a revisão emitida é definitiva.');
    END IF;
    IF NOT canteiro.quality_manager(row_tenant, w.contract_id) OR NOT actor = ANY(r.editors) THEN
        PERFORM canteiro.contract_refuse('Anexar à advertência é de gestor ativo do contrato registrado entre quem escreveu a revisão.');
    END IF;
    IF TG_OP = 'DELETE' THEN
        RETURN OLD;
    END IF;
    IF NEW.created_by IS DISTINCT FROM actor THEN
        PERFORM canteiro.contract_refuse('O anexo é incluído em nome próprio.');
    END IF;
    SELECT EXISTS (SELECT 1 FROM canteiro.quality_warning_attachments a JOIN canteiro.quality_warning_revisions x
            ON x.tenant_id = a.tenant_id AND x.id = a.revision_id
        WHERE a.tenant_id = row_tenant AND x.warning_id = r.warning_id AND x.id <> rev_id
          AND a.document_version_id = NEW.document_version_id AND a.sha256 = NEW.sha256 AND a.document_id = NEW.document_id)
        INTO earlier;
    IF NOT earlier AND NOT canteiro.quality_document_ok(row_tenant, ARRAY[w.work_id, w.contract_id], NEW.document_id, NEW.document_version_id, NEW.sha256) THEN
        PERFORM canteiro.contract_refuse('O anexo é documento ativo desta obra ou deste contrato, em PNG, JPEG ou PDF, na versão vigente e com o resumo informado.');
    END IF;
    SELECT count(*) INTO total FROM canteiro.quality_warning_attachments WHERE tenant_id = row_tenant AND revision_id = rev_id;
    IF total >= 20 THEN
        PERFORM canteiro.contract_refuse('A revisão da advertência aceita até 20 anexos.');
    END IF;
    NEW.created_at := clock_timestamp();
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_quality_warning_attachment() FROM PUBLIC;
CREATE TRIGGER guard_quality_warning_attachment BEFORE INSERT OR UPDATE OR DELETE ON canteiro.quality_warning_attachments
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_quality_warning_attachment();

CREATE FUNCTION canteiro.guard_quality_warning_send() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE actor UUID := canteiro.contract_actor(); r canteiro.quality_warning_revisions; w canteiro.quality_warnings;
    o canteiro.outbox; top INTEGER; last_status TEXT;
BEGIN
    IF TG_OP <> 'INSERT' THEN
        PERFORM canteiro.contract_refuse('Envio registrado é comprovante: não muda nem é apagado.');
    END IF;
    IF actor IS NULL OR NEW.tenant_id IS DISTINCT FROM NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID
       OR NEW.requested_by IS DISTINCT FROM actor THEN
        PERFORM canteiro.contract_refuse('O envio é pedido pela pessoa da transação, na empresa da sessão, em nome próprio.');
    END IF;
    SELECT * INTO w FROM canteiro.quality_warnings WHERE tenant_id = NEW.tenant_id AND id = NEW.warning_id FOR UPDATE;
    SELECT * INTO r FROM canteiro.quality_warning_revisions WHERE tenant_id = NEW.tenant_id AND id = NEW.revision_id;
    IF NOT FOUND OR r.warning_id <> NEW.warning_id OR r.state <> 'issued' OR r.number <> w.last_number THEN
        PERFORM canteiro.contract_refuse('Envia-se só a revisão emitida mais recente da advertência.');
    END IF;
    IF NOT canteiro.quality_manager(NEW.tenant_id, w.contract_id) THEN
        PERFORM canteiro.contract_refuse('O envio é pedido por gestor ativo do contrato.');
    END IF;
    IF NEW.recipient_id <> r.recipient_id OR NEW.recipient_email <> r.recipient_email OR NEW.content_sha256 <> r.content_sha256 THEN
        PERFORM canteiro.contract_refuse('O envio leva o destinatário e o conteúdo da revisão emitida.');
    END IF;
    SELECT max(attempt) INTO top FROM canteiro.quality_warning_sends WHERE tenant_id = NEW.tenant_id AND revision_id = NEW.revision_id;
    NEW.attempt := coalesce(top, 0) + 1;
    IF NEW.attempt > 20 THEN
        PERFORM canteiro.contract_refuse('A revisão chegou ao limite de 20 tentativas de envio.');
    END IF;
    IF top IS NOT NULL THEN
        SELECT o2.status INTO last_status FROM canteiro.quality_warning_sends s
            JOIN canteiro.outbox o2 ON o2.tenant_id = s.tenant_id AND o2.id = s.outbox_id
            WHERE s.tenant_id = NEW.tenant_id AND s.revision_id = NEW.revision_id AND s.attempt = top;
        IF last_status IS DISTINCT FROM 'failed' THEN
            PERFORM canteiro.contract_refuse('Nova tentativa só depois de falha de comunicação da tentativa anterior.');
        END IF;
    ELSIF r.issued_by IS DISTINCT FROM actor THEN
        PERFORM canteiro.contract_refuse('O primeiro envio é de quem emite a revisão.');
    END IF;
    SELECT * INTO o FROM canteiro.outbox WHERE tenant_id = NEW.tenant_id AND id = NEW.outbox_id;
    IF NOT FOUND OR o.kind <> 'quality_warning' OR o.dedup_key <> 'quality_warning:' || NEW.id::text
       OR o.payload->>'send_id' IS DISTINCT FROM NEW.id::text OR o.status <> 'pending' THEN
        PERFORM canteiro.contract_refuse('O envio usa a mensagem própria da fila de comunicações.');
    END IF;
    NEW.requested_at := clock_timestamp();
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_quality_warning_send() FROM PUBLIC;
CREATE TRIGGER guard_quality_warning_send BEFORE INSERT OR UPDATE OR DELETE ON canteiro.quality_warning_sends
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_quality_warning_send();

CREATE FUNCTION canteiro.guard_quality_warning_response() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE actor UUID := canteiro.contract_actor(); r canteiro.quality_warning_revisions; w canteiro.quality_warnings; top INTEGER;
BEGIN
    IF TG_OP <> 'INSERT' THEN
        PERFORM canteiro.contract_refuse('Resposta registrada não muda nem é apagada.');
    END IF;
    IF actor IS NULL OR NEW.tenant_id IS DISTINCT FROM NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID
       OR NEW.created_by IS DISTINCT FROM actor THEN
        PERFORM canteiro.contract_refuse('A resposta é da pessoa da transação, na empresa da sessão, em nome próprio.');
    END IF;
    SELECT * INTO w FROM canteiro.quality_warnings WHERE tenant_id = NEW.tenant_id AND id = NEW.warning_id FOR UPDATE;
    SELECT * INTO r FROM canteiro.quality_warning_revisions WHERE tenant_id = NEW.tenant_id AND id = NEW.revision_id;
    IF NOT FOUND OR r.warning_id <> NEW.warning_id OR r.state <> 'issued' OR r.recipient_id <> actor
       OR NOT canteiro.quality_recipient_ok(NEW.tenant_id, w.contract_id, actor) THEN
        PERFORM canteiro.contract_refuse('Responde só o destinatário da revisão emitida, com vínculo vigente de Fornecedor no contrato.');
    END IF;
    SELECT max(number) INTO top FROM canteiro.quality_warning_responses WHERE tenant_id = NEW.tenant_id AND warning_id = NEW.warning_id;
    NEW.number := coalesce(top, 0) + 1;
    IF NEW.number > 50 THEN
        PERFORM canteiro.contract_refuse('A advertência chegou ao limite de 50 respostas.');
    END IF;
    NEW.created_at := clock_timestamp();
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_quality_warning_response() FROM PUBLIC;
CREATE TRIGGER guard_quality_warning_response BEFORE INSERT OR UPDATE OR DELETE ON canteiro.quality_warning_responses
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_quality_warning_response();

-- A fila passa a levar o envio de advertência.
ALTER TABLE canteiro.outbox DROP CONSTRAINT outbox_kind_check;
ALTER TABLE canteiro.outbox ADD CONSTRAINT outbox_kind_check CHECK (kind IN ('member_notice', 'inbox_notice', 'quality_warning'));

-- ---------------------------------------------------------------------------------------
-- Isolamento e leitura.
CREATE FUNCTION canteiro.quality_nc_reader(p_tenant UUID, p_nc UUID) RETURNS boolean
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT canteiro.field_diary_can(p_tenant, (SELECT n.work_id FROM canteiro.quality_nonconformities n
        WHERE n.tenant_id = p_tenant AND n.id = p_nc), 'view')
$$;
REVOKE ALL ON FUNCTION canteiro.quality_nc_reader(UUID, UUID) FROM PUBLIC;

-- Revisão visível: gestor do contrato vê o rascunho; quem consulta o contrato, a emitida.
CREATE FUNCTION canteiro.quality_revision_reader(p_tenant UUID, p_revision UUID) RETURNS boolean
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT EXISTS (SELECT 1 FROM canteiro.quality_warning_revisions r
        JOIN canteiro.quality_warnings w ON w.tenant_id = r.tenant_id AND w.id = r.warning_id
        WHERE r.tenant_id = p_tenant AND r.id = p_revision
          AND (canteiro.quality_manager(p_tenant, w.contract_id)
               OR (r.state = 'issued' AND canteiro.field_diary_can(p_tenant, w.contract_id, 'view'))))
$$;
REVOKE ALL ON FUNCTION canteiro.quality_revision_reader(UUID, UUID) FROM PUBLIC;

-- Advertência visível a quem consulta o contrato.
CREATE FUNCTION canteiro.quality_warning_reader(p_tenant UUID, p_warning UUID) RETURNS boolean
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT canteiro.field_diary_can(p_tenant, canteiro.quality_warning_contract(p_tenant, p_warning), 'view')
$$;
REVOKE ALL ON FUNCTION canteiro.quality_warning_reader(UUID, UUID) FROM PUBLIC;

-- Envio visível ao gestor do contrato e ao próprio destinatário.
CREATE FUNCTION canteiro.quality_send_reader(p_tenant UUID, p_warning UUID, p_recipient UUID) RETURNS boolean
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT canteiro.contract_actor() IS NOT NULL
       AND p_tenant = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID
       AND (p_recipient = canteiro.contract_actor()
            OR canteiro.quality_manager(p_tenant, canteiro.quality_warning_contract(p_tenant, p_warning)))
$$;
REVOKE ALL ON FUNCTION canteiro.quality_send_reader(UUID, UUID, UUID) FROM PUBLIC;

DO $$
DECLARE t TEXT;
BEGIN
    FOREACH t IN ARRAY ARRAY['quality_nonconformities','quality_nc_evidence','quality_nc_steps','quality_warnings',
        'quality_warning_revisions','quality_warning_attachments','quality_warning_sends','quality_warning_responses'] LOOP
        EXECUTE format('ALTER TABLE canteiro.%I ENABLE ROW LEVEL SECURITY', t);
        EXECUTE format('ALTER TABLE canteiro.%I FORCE ROW LEVEL SECURITY', t);
        EXECUTE format('CREATE POLICY tenant_isolation ON canteiro.%I USING (tenant_id = NULLIF(current_setting(''canteiro.tenant_id'', true), '''')::UUID) WITH CHECK (tenant_id = NULLIF(current_setting(''canteiro.tenant_id'', true), '''')::UUID)', t);
        EXECUTE format('REVOKE ALL ON canteiro.%I FROM PUBLIC', t);
        EXECUTE format('CREATE TRIGGER %I BEFORE TRUNCATE ON canteiro.%I FOR EACH STATEMENT EXECUTE FUNCTION canteiro.reject_history_change()', t || '_no_truncate', t);
    END LOOP;
END $$;
CREATE POLICY quality_reader ON canteiro.quality_nonconformities AS RESTRICTIVE FOR SELECT
    USING (canteiro.owner_context() OR canteiro.field_diary_can(tenant_id, work_id, 'view'));
CREATE POLICY quality_reader ON canteiro.quality_nc_evidence AS RESTRICTIVE FOR SELECT
    USING (canteiro.owner_context() OR canteiro.quality_nc_reader(tenant_id, nc_id));
CREATE POLICY quality_reader ON canteiro.quality_nc_steps AS RESTRICTIVE FOR SELECT
    USING (canteiro.owner_context() OR canteiro.quality_nc_reader(tenant_id, nc_id));
CREATE POLICY quality_reader ON canteiro.quality_warnings AS RESTRICTIVE FOR SELECT
    USING (canteiro.owner_context() OR canteiro.field_diary_can(tenant_id, contract_id, 'view'));
CREATE POLICY quality_reader ON canteiro.quality_warning_revisions AS RESTRICTIVE FOR SELECT
    USING (canteiro.owner_context() OR canteiro.quality_revision_reader(tenant_id, id));
CREATE POLICY quality_reader ON canteiro.quality_warning_attachments AS RESTRICTIVE FOR SELECT
    USING (canteiro.owner_context() OR canteiro.quality_revision_reader(tenant_id, revision_id));
CREATE POLICY quality_reader ON canteiro.quality_warning_sends AS RESTRICTIVE FOR SELECT
    USING (canteiro.owner_context() OR canteiro.quality_send_reader(tenant_id, warning_id, recipient_id));
CREATE POLICY quality_reader ON canteiro.quality_warning_responses AS RESTRICTIVE FOR SELECT
    USING (canteiro.owner_context() OR canteiro.quality_warning_reader(tenant_id, warning_id));

-- ---------------------------------------------------------------------------------------
-- Leituras liberadas ao papel de execução.

-- Contratos da obra para citar na NC e escolher na advertência, para quem consulta a obra.
CREATE FUNCTION canteiro.quality_contracts(p_tenant UUID, p_work UUID, OUT id UUID, OUT code TEXT, OUT warnable BOOLEAN)
    RETURNS SETOF record LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT c.id, c.code, c.state = 'formalized' AND c.perspective = 'expense' FROM canteiro.contracts c
    WHERE c.tenant_id = p_tenant AND c.id = ANY(canteiro.field_diary_contracts(p_tenant, p_work))
      AND canteiro.field_diary_can(p_tenant, p_work, 'view')
    ORDER BY c.code, c.id
$$;
REVOKE ALL ON FUNCTION canteiro.quality_contracts(UUID, UUID) FROM PUBLIC;

-- Pessoas que podem receber a advertência (vínculo vigente de Fornecedor no contrato), só
-- para gestor ativo do contrato.
CREATE FUNCTION canteiro.quality_recipients(p_tenant UUID, p_contract UUID, OUT user_id UUID, OUT email TEXT)
    RETURNS SETOF record LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT DISTINCT g.user_id, u.email FROM canteiro.access_grants g
    JOIN canteiro_auth.users u ON u.id = g.user_id
    WHERE g.tenant_id = p_tenant AND g.scope_id = p_contract AND g.role = 'supplier'
      AND canteiro.quality_manager(p_tenant, p_contract)
      AND canteiro.quality_recipient_ok(p_tenant, p_contract, g.user_id)
    ORDER BY u.email
$$;
REVOKE ALL ON FUNCTION canteiro.quality_recipients(UUID, UUID) FROM PUBLIC;

-- A própria pessoa da transação é destinatária autorizada do contrato.
CREATE FUNCTION canteiro.quality_recipient_self(p_tenant UUID, p_contract UUID) RETURNS boolean
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT canteiro.contract_actor() IS NOT NULL
       AND p_tenant = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID
       AND canteiro.quality_recipient_ok(p_tenant, p_contract, canteiro.contract_actor())
$$;
REVOKE ALL ON FUNCTION canteiro.quality_recipient_self(UUID, UUID) FROM PUBLIC;

-- Entrega pela fila: só no processo de trabalhos (sem pessoa na transação), na empresa da
-- mensagem. Devolve o destinatário, os números e se ele ainda tem o vínculo.
CREATE FUNCTION canteiro.quality_warning_delivery(p_tenant UUID, p_send UUID,
    OUT recipient_id UUID, OUT contract_code TEXT, OUT warning_number INTEGER, OUT revision_number INTEGER,
    OUT deliverable BOOLEAN) RETURNS SETOF record
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT s.recipient_id, c.code, w.number, r.number, canteiro.quality_recipient_ok(p_tenant, w.contract_id, s.recipient_id)
    FROM canteiro.quality_warning_sends s
    JOIN canteiro.quality_warning_revisions r ON r.tenant_id = s.tenant_id AND r.id = s.revision_id
    JOIN canteiro.quality_warnings w ON w.tenant_id = s.tenant_id AND w.id = s.warning_id
    JOIN canteiro.contracts c ON c.tenant_id = w.tenant_id AND c.id = w.contract_id
    WHERE s.tenant_id = p_tenant AND s.id = p_send AND canteiro.contract_actor() IS NULL
      AND p_tenant = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID
$$;
REVOKE ALL ON FUNCTION canteiro.quality_warning_delivery(UUID, UUID) FROM PUBLIC;

COMMENT ON TABLE canteiro.quality_nonconformities IS 'Não conformidade da obra: requisito, constatação, responsável, prazo, correção e aceite; encerrada é definitiva (issue 29).';
COMMENT ON TABLE canteiro.quality_warning_revisions IS 'Advertência com fatos, documentos e fotos em revisões; emitida é definitiva e o envio fica comprovado (OP15, issue 29).';
