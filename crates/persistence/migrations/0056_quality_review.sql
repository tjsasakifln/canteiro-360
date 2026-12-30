-- Correção das revisões 028-fix e 029 (issue 29; decisão 0027, pendente de confirmação).
-- Nenhuma migração anterior é editada; funções da 0055 são substituídas aqui.
-- 1. B1: o resultado de cada tentativa de envio de advertência fica gravado em linha
--    própria, só de inclusão, escrita pelo banco quando a fila muda a situação da
--    mensagem. A mensagem de advertência com resultado não volta à fila (o reenvio é uma
--    nova tentativa, pela ficha). Revisão anterior não é entregue depois de outra emitida.
-- 2. I1: cópia por e-mail de cada tentativa, pela fila de e-mail existente, guardada cifrada
--    e liberada só depois da entrega do aviso; uma por tentativa.
-- 3. I2: anexo da advertência é documento da obra (ou já anexado antes).
-- 4. I3: quem consulta a obra só como Fornecedor vê as NCs de que é responsável ou que
--    citam contrato que ele consulta.
-- 5. I4: quem confere troca o responsável da NC aberta, com motivo; o passo fica no histórico.
-- 6. I5 e I6: evidência entra uma vez por NC; quem enviou o arquivo da correção também não
--    dá o aceite; limite de 20 evidências por ciclo e tipo.
-- 7. M4: resumo SHA-256 com cada campo precedido do tamanho (C360-QUALIDADE-2).

-- ---------------------------------------------------------------------------------------
-- 1. Resultado das tentativas de envio.
ALTER TABLE canteiro.outbox DROP CONSTRAINT outbox_last_error_check;
ALTER TABLE canteiro.outbox ADD CONSTRAINT outbox_last_error_check
    CHECK (last_error IS NULL OR last_error IN ('unavailable', 'rejected', 'recipient_missing', 'not_pending', 'superseded'));

CREATE TABLE canteiro.quality_warning_send_events (
    tenant_id UUID NOT NULL,
    send_id UUID NOT NULL,
    sequence INTEGER NOT NULL CHECK (sequence BETWEEN 1 AND 1000),
    outcome TEXT NOT NULL CHECK (outcome IN ('delivered','failed','retrying')),
    code TEXT CHECK (code IS NULL OR code IN ('unavailable','rejected','recipient_missing','superseded')),
    attempts INTEGER NOT NULL CHECK (attempts BETWEEN 0 AND 1000),
    occurred_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, send_id, sequence),
    FOREIGN KEY (tenant_id, send_id) REFERENCES canteiro.quality_warning_sends(tenant_id, id),
    CHECK ((outcome = 'delivered') = (code IS NULL))
);
-- Um resultado final por tentativa.
CREATE UNIQUE INDEX quality_warning_send_events_final ON canteiro.quality_warning_send_events(tenant_id, send_id)
    WHERE outcome IN ('delivered','failed');

-- Tentativas já registradas antes desta migração: o resultado que a fila tinha agora. A
-- segurança por linha fica desligada para o dono só durante a carga, como na 0046.
ALTER TABLE canteiro.quality_warning_sends NO FORCE ROW LEVEL SECURITY;
INSERT INTO canteiro.quality_warning_send_events(tenant_id, send_id, sequence, outcome, code, attempts, occurred_at)
SELECT s.tenant_id, s.id, 1, o.status, CASE WHEN o.status = 'failed' THEN coalesce(o.last_error, 'unavailable') END,
       o.attempts, coalesce(o.delivered_at, clock_timestamp())
FROM canteiro.quality_warning_sends s
JOIN canteiro.outbox o ON o.tenant_id = s.tenant_id AND o.id = s.outbox_id
WHERE o.status IN ('delivered','failed');
ALTER TABLE canteiro.quality_warning_sends FORCE ROW LEVEL SECURITY;

-- Gravado pelo banco a cada mudança de situação da mensagem de advertência.
CREATE FUNCTION canteiro.record_quality_send_event() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE send UUID; next INTEGER; result TEXT;
BEGIN
    IF OLD.status = 'pending' AND NEW.status IN ('delivered','failed') THEN
        result := NEW.status;
    ELSIF OLD.status = 'pending' AND NEW.status = 'pending' AND NEW.version = OLD.version + 1 AND NEW.last_error IS NOT NULL THEN
        result := 'retrying';
    ELSE
        RETURN NULL;
    END IF;
    SELECT s.id INTO send FROM canteiro.quality_warning_sends s WHERE s.tenant_id = NEW.tenant_id AND s.outbox_id = NEW.id;
    IF NOT FOUND THEN
        RETURN NULL;
    END IF;
    SELECT coalesce(max(e.sequence), 0) + 1 INTO next FROM canteiro.quality_warning_send_events e
        WHERE e.tenant_id = NEW.tenant_id AND e.send_id = send;
    INSERT INTO canteiro.quality_warning_send_events(tenant_id, send_id, sequence, outcome, code, attempts)
        VALUES (NEW.tenant_id, send, next, result, CASE WHEN result <> 'delivered' THEN NEW.last_error END, NEW.attempts);
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION canteiro.record_quality_send_event() FROM PUBLIC;
CREATE TRIGGER record_quality_send_event AFTER UPDATE ON canteiro.outbox
    FOR EACH ROW WHEN (NEW.kind = 'quality_warning') EXECUTE FUNCTION canteiro.record_quality_send_event();

-- A mensagem de advertência com resultado gravado não volta à fila: o comprovante da
-- tentativa fica como aconteceu e o reenvio é nova tentativa, pela ficha da advertência.
CREATE FUNCTION canteiro.guard_quality_outbox() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    IF OLD.status IN ('delivered','failed') AND NEW.status IS DISTINCT FROM OLD.status THEN
        RAISE EXCEPTION USING ERRCODE = '42501',
            MESSAGE = 'A comunicação de advertência com resultado registrado não volta à fila: reenvie pela ficha da advertência, que registra nova tentativa.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_quality_outbox() FROM PUBLIC;
CREATE TRIGGER guard_quality_outbox BEFORE UPDATE ON canteiro.outbox
    FOR EACH ROW WHEN (OLD.kind = 'quality_warning') EXECUTE FUNCTION canteiro.guard_quality_outbox();

CREATE TRIGGER quality_warning_send_events_immutable BEFORE UPDATE OR DELETE ON canteiro.quality_warning_send_events
    FOR EACH ROW EXECUTE FUNCTION canteiro.reject_history_change();
CREATE TRIGGER quality_warning_send_events_no_truncate BEFORE TRUNCATE ON canteiro.quality_warning_send_events
    FOR EACH STATEMENT EXECUTE FUNCTION canteiro.reject_history_change();

-- Resultado visível a quem vê o envio.
CREATE FUNCTION canteiro.quality_send_event_reader(p_tenant UUID, p_send UUID) RETURNS boolean
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT coalesce((SELECT canteiro.quality_send_reader(s.tenant_id, s.warning_id, s.recipient_id)
        FROM canteiro.quality_warning_sends s WHERE s.tenant_id = p_tenant AND s.id = p_send), false)
$$;
REVOKE ALL ON FUNCTION canteiro.quality_send_event_reader(UUID, UUID) FROM PUBLIC;
ALTER TABLE canteiro.quality_warning_send_events ENABLE ROW LEVEL SECURITY;
ALTER TABLE canteiro.quality_warning_send_events FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON canteiro.quality_warning_send_events
    USING (tenant_id = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID)
    WITH CHECK (tenant_id = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID);
CREATE POLICY quality_reader ON canteiro.quality_warning_send_events AS RESTRICTIVE FOR SELECT
    USING (canteiro.owner_context() OR canteiro.quality_send_event_reader(tenant_id, send_id));
REVOKE ALL ON canteiro.quality_warning_send_events FROM PUBLIC;

-- Nova tentativa só depois de falha gravada da anterior (lê o resultado gravado, não a fila).
CREATE OR REPLACE FUNCTION canteiro.guard_quality_warning_send() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE actor UUID := canteiro.contract_actor(); r canteiro.quality_warning_revisions; w canteiro.quality_warnings;
    o canteiro.outbox; top INTEGER; last_outcome TEXT;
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
        SELECT e.outcome INTO last_outcome FROM canteiro.quality_warning_sends s
            JOIN canteiro.quality_warning_send_events e ON e.tenant_id = s.tenant_id AND e.send_id = s.id
            WHERE s.tenant_id = NEW.tenant_id AND s.revision_id = NEW.revision_id AND s.attempt = top
              AND e.outcome IN ('delivered','failed');
        IF last_outcome IS DISTINCT FROM 'failed' THEN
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

-- Entrega pela fila: devolve também se já há revisão emitida mais nova (não se entrega).
DROP FUNCTION canteiro.quality_warning_delivery(UUID, UUID);
CREATE FUNCTION canteiro.quality_warning_delivery(p_tenant UUID, p_send UUID,
    OUT recipient_id UUID, OUT contract_code TEXT, OUT warning_number INTEGER, OUT revision_number INTEGER,
    OUT deliverable BOOLEAN, OUT superseded BOOLEAN) RETURNS SETOF record
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT s.recipient_id, c.code, w.number, r.number, canteiro.quality_recipient_ok(p_tenant, w.contract_id, s.recipient_id),
           EXISTS (SELECT 1 FROM canteiro.quality_warning_revisions x WHERE x.tenant_id = s.tenant_id
                   AND x.warning_id = s.warning_id AND x.state = 'issued' AND x.number > r.number)
    FROM canteiro.quality_warning_sends s
    JOIN canteiro.quality_warning_revisions r ON r.tenant_id = s.tenant_id AND r.id = s.revision_id
    JOIN canteiro.quality_warnings w ON w.tenant_id = s.tenant_id AND w.id = s.warning_id
    JOIN canteiro.contracts c ON c.tenant_id = w.tenant_id AND c.id = w.contract_id
    WHERE s.tenant_id = p_tenant AND s.id = p_send AND canteiro.contract_actor() IS NULL
      AND p_tenant = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID
$$;
REVOKE ALL ON FUNCTION canteiro.quality_warning_delivery(UUID, UUID) FROM PUBLIC;

-- ---------------------------------------------------------------------------------------
-- 2. Cópia por e-mail: a fila de e-mail passa a levar mensagens ligadas a uma origem da
-- empresa (a mensagem da fila de comunicações), além das de acesso ligadas a um código.
ALTER TABLE canteiro_auth.mail_outbox ALTER COLUMN token_id DROP NOT NULL;
ALTER TABLE canteiro_auth.mail_outbox ADD COLUMN source_tenant UUID;
ALTER TABLE canteiro_auth.mail_outbox ADD COLUMN source_id UUID;
-- A cópia é guardada na emissão e liberada só depois da entrega do aviso.
ALTER TABLE canteiro_auth.mail_outbox ADD COLUMN released_at TIMESTAMPTZ;
ALTER TABLE canteiro_auth.mail_outbox ADD CONSTRAINT mail_outbox_origin
    CHECK ((token_id IS NULL) = (source_id IS NOT NULL) AND (source_id IS NULL) = (source_tenant IS NULL)
       AND (released_at IS NULL OR source_id IS NOT NULL));
ALTER TABLE canteiro_auth.mail_outbox ADD CONSTRAINT mail_outbox_source UNIQUE (source_tenant, source_id);

-- ---------------------------------------------------------------------------------------
-- 3. Anexo da advertência: documento ativo da obra (ou já anexado em revisão anterior).
CREATE OR REPLACE FUNCTION canteiro.guard_quality_warning_attachment() RETURNS trigger LANGUAGE plpgsql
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
    IF NOT earlier AND NOT canteiro.quality_document_ok(row_tenant, ARRAY[w.work_id], NEW.document_id, NEW.document_version_id, NEW.sha256) THEN
        PERFORM canteiro.contract_refuse('O anexo é documento ativo desta obra, em PNG, JPEG ou PDF, na versão vigente e com o resumo informado.');
    END IF;
    SELECT count(*) INTO total FROM canteiro.quality_warning_attachments WHERE tenant_id = row_tenant AND revision_id = rev_id;
    IF total >= 20 THEN
        PERFORM canteiro.contract_refuse('A revisão da advertência aceita até 20 anexos.');
    END IF;
    NEW.created_at := clock_timestamp();
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_quality_warning_attachment() FROM PUBLIC;

-- ---------------------------------------------------------------------------------------
-- 4. NC para quem consulta a obra só como Fornecedor: as de que é responsável e as que
-- citam contrato que ele consulta.
CREATE FUNCTION canteiro.quality_supplier_only(p_tenant UUID, p_work UUID) RETURNS boolean
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    -- Verdadeiro quando nenhum vínculo vigente da pessoa com Consultar na obra é de outro
    -- papel que não Fornecedor (as mesmas condições de vigência de budget_grant).
    SELECT NOT EXISTS (
        SELECT 1 FROM canteiro.access_grants g
        JOIN canteiro.organization_members m ON m.tenant_id = g.tenant_id AND m.user_id = g.user_id
        LEFT JOIN canteiro.access_grants s ON s.tenant_id = g.tenant_id AND s.id = g.source_grant_id
        WHERE g.tenant_id = p_tenant AND g.user_id = canteiro.contract_actor() AND g.scope_id = p_work
          AND g.role <> 'supplier' AND 'view' = ANY(g.actions) AND g.revoked_at IS NULL
          AND g.valid_from <= clock_timestamp() AND (g.valid_until IS NULL OR g.valid_until > clock_timestamp())
          AND m.active AND (m.valid_until IS NULL OR m.valid_until > clock_timestamp())
          AND (g.source_grant_id IS NULL OR (s.revoked_at IS NULL AND s.valid_from <= clock_timestamp()
               AND (s.valid_until IS NULL OR s.valid_until > clock_timestamp()) AND 'view' = ANY(s.actions))))
$$;
REVOKE ALL ON FUNCTION canteiro.quality_supplier_only(UUID, UUID) FROM PUBLIC;

CREATE FUNCTION canteiro.quality_nc_open_to(p_tenant UUID, p_work UUID, p_contract UUID, p_responsible UUID) RETURNS boolean
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT canteiro.field_diary_can(p_tenant, p_work, 'view')
       AND (NOT canteiro.quality_supplier_only(p_tenant, p_work)
            OR p_responsible = canteiro.contract_actor()
            OR (p_contract IS NOT NULL AND canteiro.field_diary_can(p_tenant, p_contract, 'view')))
$$;
REVOKE ALL ON FUNCTION canteiro.quality_nc_open_to(UUID, UUID, UUID, UUID) FROM PUBLIC;

CREATE POLICY quality_supplier_reader ON canteiro.quality_nonconformities AS RESTRICTIVE FOR SELECT
    USING (canteiro.owner_context() OR canteiro.quality_nc_open_to(tenant_id, work_id, contract_id, responsible_id));

CREATE OR REPLACE FUNCTION canteiro.quality_nc_reader(p_tenant UUID, p_nc UUID) RETURNS boolean
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT coalesce((SELECT canteiro.quality_nc_open_to(n.tenant_id, n.work_id, n.contract_id, n.responsible_id)
        FROM canteiro.quality_nonconformities n WHERE n.tenant_id = p_tenant AND n.id = p_nc), false)
$$;
REVOKE ALL ON FUNCTION canteiro.quality_nc_reader(UUID, UUID) FROM PUBLIC;

-- ---------------------------------------------------------------------------------------
-- 5. Troca do responsável, com motivo, na NC aberta.
ALTER TABLE canteiro.quality_nonconformities ADD COLUMN reassign_reason TEXT
    CHECK (reassign_reason IS NULL OR (char_length(reassign_reason) BETWEEN 10 AND 1000 AND reassign_reason = btrim(reassign_reason) AND reassign_reason !~ '[[:cntrl:]]'));
ALTER TABLE canteiro.quality_nc_steps DROP CONSTRAINT quality_nc_steps_kind_check;
ALTER TABLE canteiro.quality_nc_steps ADD CONSTRAINT quality_nc_steps_kind_check
    CHECK (kind IN ('opened','correction_informed','returned','closed','reassigned'));

-- Quem participou da correção do ciclo: quem anexou a evidência e quem enviou o arquivo.
CREATE OR REPLACE FUNCTION canteiro.quality_correction_authors(p_tenant UUID, p_nc UUID, p_cycle INTEGER) RETURNS UUID[]
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT coalesce(array_agg(DISTINCT x.person), '{}'::UUID[]) FROM (
        SELECT e.created_by AS person FROM canteiro.quality_nc_evidence e
        WHERE e.tenant_id = p_tenant AND e.nc_id = p_nc AND e.cycle = p_cycle AND e.kind = 'correction'
        UNION
        SELECT v.created_by FROM canteiro.quality_nc_evidence e
        JOIN canteiro.document_versions v ON v.tenant_id = e.tenant_id AND v.id = e.document_version_id
        WHERE e.tenant_id = p_tenant AND e.nc_id = p_nc AND e.cycle = p_cycle AND e.kind = 'correction') x
$$;
REVOKE ALL ON FUNCTION canteiro.quality_correction_authors(UUID, UUID, INTEGER) FROM PUBLIC;

-- Quem anexou evidência da correção do ciclo (sem o autor do arquivo): basta para informar.
CREATE FUNCTION canteiro.quality_correction_count(p_tenant UUID, p_nc UUID, p_cycle INTEGER) RETURNS integer
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT count(*)::integer FROM canteiro.quality_nc_evidence e
    WHERE e.tenant_id = p_tenant AND e.nc_id = p_nc AND e.cycle = p_cycle AND e.kind = 'correction'
$$;
REVOKE ALL ON FUNCTION canteiro.quality_correction_count(UUID, UUID, INTEGER) FROM PUBLIC;

CREATE OR REPLACE FUNCTION canteiro.guard_quality_nc() RETURNS trigger LANGUAGE plpgsql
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
        IF NEW.state <> 'open' OR NEW.correction IS NOT NULL OR NEW.closed_by IS NOT NULL OR NEW.return_reason IS NOT NULL
           OR NEW.reassign_reason IS NOT NULL THEN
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
       OR NEW.created_by <> OLD.created_by OR NEW.created_at <> OLD.created_at THEN
        PERFORM canteiro.contract_refuse('Requisito, constatação, referências e autoria da não conformidade são permanentes.');
    END IF;
    IF NEW.updated_by IS DISTINCT FROM actor OR NEW.version <> OLD.version + 1 THEN
        PERFORM canteiro.contract_refuse('Cada mudança da não conformidade é da pessoa da transação e avança a versão.');
    END IF;
    NEW.updated_at := clock_timestamp();
    -- Troca do responsável: só na NC aberta, por quem confere, com motivo; nada mais muda.
    IF NEW.responsible_id <> OLD.responsible_id OR NEW.reassign_reason IS DISTINCT FROM OLD.reassign_reason THEN
        IF OLD.state <> 'open' OR NEW.state <> 'open' OR NEW.responsible_id = OLD.responsible_id OR NEW.reassign_reason IS NULL
           OR NOT canteiro.field_diary_can(NEW.tenant_id, NEW.work_id, 'review_measurement') THEN
            PERFORM canteiro.contract_refuse('Trocar o responsável é de quem tem Conferir medição na obra, só com a não conformidade aberta e com motivo.');
        END IF;
        IF NOT canteiro.quality_person_has(NEW.tenant_id, NEW.work_id, NEW.responsible_id, 'record_execution', NULL) THEN
            PERFORM canteiro.contract_refuse('O novo responsável pela correção tem vínculo vigente com Registrar execução nesta obra.');
        END IF;
        IF NEW.due_date <> OLD.due_date OR NEW.cycle <> OLD.cycle OR NEW.correction IS DISTINCT FROM OLD.correction
           OR NEW.corrected_by IS DISTINCT FROM OLD.corrected_by OR NEW.return_reason IS DISTINCT FROM OLD.return_reason THEN
            PERFORM canteiro.contract_refuse('Trocar o responsável não muda prazo, ciclo, correção nem devolução.');
        END IF;
        RETURN NEW;
    END IF;
    IF NEW.state = OLD.state THEN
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
        IF canteiro.quality_correction_count(NEW.tenant_id, NEW.id, NEW.cycle) = 0 THEN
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
        IF canteiro.quality_correction_count(NEW.tenant_id, NEW.id, OLD.cycle) = 0 THEN
            PERFORM canteiro.contract_refuse('A não conformidade só encerra com evidência da correção do ciclo atual.');
        END IF;
        IF actor = OLD.responsible_id OR actor = OLD.corrected_by
           OR actor = ANY(canteiro.quality_correction_authors(NEW.tenant_id, NEW.id, OLD.cycle)) THEN
            PERFORM canteiro.contract_refuse('Quem é responsável, informou a correção, anexou evidência dela ou enviou o arquivo dela não dá o aceite.');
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

CREATE OR REPLACE FUNCTION canteiro.record_quality_nc_step() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE kind TEXT; body TEXT; next INTEGER;
BEGIN
    IF TG_OP = 'INSERT' THEN
        kind := 'opened'; body := NEW.finding;
    ELSIF NEW.responsible_id <> OLD.responsible_id THEN
        kind := 'reassigned'; body := NEW.reassign_reason;
    ELSIF NEW.state = OLD.state THEN
        RETURN NULL;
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

-- ---------------------------------------------------------------------------------------
-- 6. Evidência: o mesmo arquivo uma vez por NC; limite de 20 por ciclo e tipo.
CREATE OR REPLACE FUNCTION canteiro.guard_quality_nc_evidence() RETURNS trigger LANGUAGE plpgsql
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
    IF EXISTS (SELECT 1 FROM canteiro.quality_nc_evidence e WHERE e.tenant_id = NEW.tenant_id AND e.nc_id = NEW.nc_id
               AND (e.sha256 = NEW.sha256 OR e.document_version_id = NEW.document_version_id)) THEN
        PERFORM canteiro.contract_refuse('Este arquivo já é evidência desta não conformidade: cada arquivo entra uma vez.');
    END IF;
    SELECT count(*) INTO total FROM canteiro.quality_nc_evidence
        WHERE tenant_id = NEW.tenant_id AND nc_id = NEW.nc_id AND cycle = nc.cycle AND kind = NEW.kind;
    IF total >= 20 THEN
        PERFORM canteiro.contract_refuse('O ciclo aceita até 20 evidências de cada tipo.');
    END IF;
    NEW.cycle := nc.cycle;
    NEW.created_at := clock_timestamp();
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_quality_nc_evidence() FROM PUBLIC;

-- ---------------------------------------------------------------------------------------
-- 7. Resumo SHA-256 sem ambiguidade: cada campo com o tamanho em bytes antes do valor.
CREATE FUNCTION canteiro.quality_field(p_value TEXT) RETURNS TEXT
    LANGUAGE sql IMMUTABLE SET search_path = pg_catalog AS $$
    SELECT CASE WHEN p_value IS NULL THEN 'N;' ELSE 'S' || octet_length(convert_to(p_value, 'UTF8'))::text || ':' || p_value || ';' END
$$;
REVOKE ALL ON FUNCTION canteiro.quality_field(TEXT) FROM PUBLIC;

CREATE OR REPLACE FUNCTION canteiro.quality_warning_digest(p_tenant UUID, p_revision UUID) RETURNS BYTEA
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT sha256(convert_to(
        canteiro.quality_field('C360-QUALIDADE-2') || canteiro.quality_field(w.id::text) || canteiro.quality_field(w.number::text)
        || canteiro.quality_field(r.number::text) || canteiro.quality_field(r.subject) || canteiro.quality_field(r.facts)
        || canteiro.quality_field(r.reason) || canteiro.quality_field(r.service_id::text) || canteiro.quality_field(r.project_id::text)
        || canteiro.quality_field(r.diary_id::text) || canteiro.quality_field(r.nc_id::text) || canteiro.quality_field(r.recipient_id::text)
        || canteiro.quality_field(u.email)
        || canteiro.quality_field((SELECT count(*)::text FROM canteiro.quality_warning_attachments a
               WHERE a.tenant_id = r.tenant_id AND a.revision_id = r.id))
        || coalesce((SELECT string_agg(canteiro.quality_field(a.position::text) || canteiro.quality_field(encode(a.sha256, 'hex'))
               || canteiro.quality_field(a.caption), '' ORDER BY a.position)
            FROM canteiro.quality_warning_attachments a WHERE a.tenant_id = r.tenant_id AND a.revision_id = r.id), ''), 'UTF8'))
    FROM canteiro.quality_warning_revisions r
    JOIN canteiro.quality_warnings w ON w.tenant_id = r.tenant_id AND w.id = r.warning_id
    LEFT JOIN canteiro_auth.users u ON u.id = r.recipient_id
    WHERE r.tenant_id = p_tenant AND r.id = p_revision
$$;
REVOKE ALL ON FUNCTION canteiro.quality_warning_digest(UUID, UUID) FROM PUBLIC;

COMMENT ON TABLE canteiro.quality_warning_send_events IS 'Resultado de cada tentativa de envio de advertência, gravado pelo banco e só de inclusão (revisão 029, B1).';
