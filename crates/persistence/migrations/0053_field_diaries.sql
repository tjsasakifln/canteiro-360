-- Diário de obra, fotos e registros de campo (issue 28; OP16 adaptada; decisão 0026).
-- Nenhuma migração anterior é editada. A aplicação autoriza, valida e mostra; o banco
-- repete, contra instrução direta do papel de execução:
-- 1. uma folha por obra e dia, só em obra com contrato Em andamento, com data entre o
--    início autorizado mais antigo desses contratos e hoje (Brasília);
-- 2. revisões numeradas da folha, uma aberta por vez; rascunho, em revisão e confirmada;
--    confirmada é definitiva: nada muda nem é apagado, e a mudança seguinte abre nova
--    revisão com motivo, com o conteúdo anterior copiado e preservado;
-- 3. escrever, enviar e anexar fotos: Registrar execução na obra; conferir e confirmar:
--    Conferir medição na obra, por quem não escreveu, não criou nem enviou a revisão;
-- 4. conteúdo (equipes, serviços, impedimentos, responsáveis e fotos) só muda em rascunho,
--    pela pessoa da transação registrada entre quem escreveu a revisão;
-- 5. foto: documento da categoria Fotografia da própria obra, imagem PNG ou JPEG, versão
--    vigente com o mesmo resumo; coordenada só com origem "arquivo", igual para todas as
--    linhas da mesma versão do arquivo, e nunca o ponto 0,0;
-- 6. serviço executado: item com preço de contrato Em andamento da obra, na própria obra;
--    responsável: pessoa com vínculo vigente na obra. Cópias para nova revisão mantêm o que
--    já estava na folha.

-- ---------------------------------------------------------------------------------------
-- Funções internas (não executáveis pelo papel de execução).

-- Contratos da obra: com a obra como referência mãe, com a obra no contrato ou com vínculo
-- aberto da carteira.
CREATE FUNCTION canteiro.field_diary_contracts(p_tenant UUID, p_work UUID) RETURNS UUID[]
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT coalesce(array_agg(DISTINCT x), '{}'::UUID[]) FROM (
        SELECT s.id AS x FROM canteiro.access_scopes s
            WHERE s.tenant_id = p_tenant AND s.kind = 'contract' AND s.parent_id = p_work
        UNION ALL SELECT w.contract_id FROM canteiro.contract_works w WHERE w.tenant_id = p_tenant AND w.work_id = p_work
        UNION ALL SELECT l.target_id FROM canteiro.work_links l WHERE l.tenant_id = p_tenant AND l.kind = 'contract'
            AND l.work_id = p_work AND l.ended_at IS NULL) s
$$;
REVOKE ALL ON FUNCTION canteiro.field_diary_contracts(UUID, UUID) FROM PUBLIC;

-- Início autorizado mais antigo entre os contratos Em andamento da obra (nulo sem contrato
-- Em andamento).
CREATE FUNCTION canteiro.field_diary_first_start(p_tenant UUID, p_work UUID) RETURNS DATE
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT min(o.start_date) FROM canteiro.contract_start_orders o
    JOIN canteiro.contracts c ON c.tenant_id = o.tenant_id AND c.id = o.contract_id
    WHERE o.tenant_id = p_tenant AND o.state = 'authorized' AND c.state = 'formalized'
      AND c.execution_status = 'in_progress'
      AND o.contract_id = ANY(canteiro.field_diary_contracts(p_tenant, p_work))
$$;
REVOKE ALL ON FUNCTION canteiro.field_diary_first_start(UUID, UUID) FROM PUBLIC;

-- Pessoa da transação na empresa da sessão com o ato na obra.
CREATE FUNCTION canteiro.field_diary_can(p_tenant UUID, p_work UUID, p_action TEXT) RETURNS boolean
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT canteiro.contract_actor() IS NOT NULL
       AND p_tenant = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID
       AND canteiro.budget_grant(p_work, p_action)
$$;
REVOKE ALL ON FUNCTION canteiro.field_diary_can(UUID, UUID, TEXT) FROM PUBLIC;

-- Pessoa com vínculo vigente na obra (qualquer ato) e vínculo da empresa vigente.
CREATE FUNCTION canteiro.field_diary_linked(p_tenant UUID, p_work UUID, p_user UUID) RETURNS boolean
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT EXISTS (
        SELECT 1 FROM canteiro.access_grants g
        JOIN canteiro.organization_members m ON m.tenant_id = g.tenant_id AND m.user_id = g.user_id
        WHERE g.tenant_id = p_tenant AND g.user_id = p_user AND g.scope_id = p_work AND g.revoked_at IS NULL
          AND g.valid_from <= clock_timestamp() AND (g.valid_until IS NULL OR g.valid_until > clock_timestamp())
          AND m.active AND (m.valid_until IS NULL OR m.valid_until > clock_timestamp()))
$$;
REVOKE ALL ON FUNCTION canteiro.field_diary_linked(UUID, UUID, UUID) FROM PUBLIC;


-- ---------------------------------------------------------------------------------------
-- Folhas.
CREATE TABLE canteiro.field_diaries (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    work_id UUID NOT NULL,
    diary_date DATE NOT NULL,
    last_number INTEGER NOT NULL DEFAULT 1 CHECK (last_number BETWEEN 1 AND 99),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    updated_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    version BIGINT NOT NULL DEFAULT 1 CHECK (version > 0),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, work_id) REFERENCES canteiro.access_scopes(tenant_id, id),
    -- Uma folha por obra e dia: repetir não duplica.
    CONSTRAINT field_diaries_day UNIQUE (tenant_id, work_id, diary_date)
);

CREATE TABLE canteiro.field_diary_revisions (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    diary_id UUID NOT NULL,
    number INTEGER NOT NULL CHECK (number BETWEEN 1 AND 99),
    state TEXT NOT NULL CHECK (state IN ('draft','in_review','confirmed')),
    weather_morning TEXT CHECK (weather_morning IS NULL OR weather_morning IN ('clear','cloudy','light_rain','heavy_rain')),
    weather_afternoon TEXT CHECK (weather_afternoon IS NULL OR weather_afternoon IN ('clear','cloudy','light_rain','heavy_rain')),
    site_condition TEXT CHECK (site_condition IS NULL OR site_condition IN ('dry','wet','impractical')),
    notes TEXT NOT NULL DEFAULT '' CHECK (char_length(notes) <= 4000 AND notes = btrim(notes) AND notes !~ '[\x01-\x09\x0b-\x1f\x7f]'),
    reason TEXT CHECK (reason IS NULL OR (char_length(btrim(reason)) BETWEEN 10 AND 1000 AND reason !~ '[[:cntrl:]]')),
    return_reason TEXT CHECK (return_reason IS NULL OR (char_length(btrim(return_reason)) BETWEEN 10 AND 1000 AND return_reason !~ '[[:cntrl:]]')),
    -- Quem escreveu a revisão (mantido pelo banco): base da segregação da confirmação.
    editors UUID[] NOT NULL,
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    updated_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    submitted_by UUID REFERENCES canteiro_auth.users(id),
    submitted_at TIMESTAMPTZ,
    confirmed_by UUID REFERENCES canteiro_auth.users(id),
    confirmed_at TIMESTAMPTZ,
    version BIGINT NOT NULL DEFAULT 1 CHECK (version > 0),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, diary_id) REFERENCES canteiro.field_diaries(tenant_id, id),
    CONSTRAINT field_diary_revisions_number UNIQUE (tenant_id, diary_id, number),
    -- A primeira revisão não tem motivo; as seguintes, sempre.
    CHECK ((number = 1) = (reason IS NULL)),
    CHECK ((state = 'draft') = (submitted_by IS NULL) AND (submitted_by IS NULL) = (submitted_at IS NULL)),
    CHECK ((state = 'confirmed') = (confirmed_by IS NOT NULL) AND (confirmed_by IS NULL) = (confirmed_at IS NULL)),
    CHECK (state = 'draft' OR (weather_morning IS NOT NULL AND weather_afternoon IS NOT NULL AND site_condition IS NOT NULL)),
    CHECK (confirmed_by IS NULL OR (confirmed_by <> submitted_by AND confirmed_by <> created_by AND NOT confirmed_by = ANY(editors)))
);
-- Uma revisão aberta (rascunho ou em revisão) por folha.
CREATE UNIQUE INDEX field_diary_revisions_open ON canteiro.field_diary_revisions(tenant_id, diary_id) WHERE state <> 'confirmed';
CREATE INDEX field_diary_revisions_confirmed ON canteiro.field_diary_revisions(tenant_id, diary_id, confirmed_at) WHERE state = 'confirmed';

CREATE TABLE canteiro.field_diary_teams (
    tenant_id UUID NOT NULL,
    revision_id UUID NOT NULL,
    position INTEGER NOT NULL CHECK (position BETWEEN 1 AND 30),
    role TEXT NOT NULL CHECK (char_length(btrim(role)) BETWEEN 2 AND 80 AND role = btrim(role) AND role !~ '[[:cntrl:]]'),
    quantity INTEGER NOT NULL CHECK (quantity BETWEEN 1 AND 999),
    PRIMARY KEY (tenant_id, revision_id, position),
    FOREIGN KEY (tenant_id, revision_id) REFERENCES canteiro.field_diary_revisions(tenant_id, id)
);

CREATE TABLE canteiro.field_diary_services (
    tenant_id UUID NOT NULL,
    revision_id UUID NOT NULL,
    position INTEGER NOT NULL CHECK (position BETWEEN 1 AND 50),
    service_id UUID NOT NULL,
    note TEXT NOT NULL DEFAULT '' CHECK (char_length(note) <= 300 AND note = btrim(note) AND note !~ '[[:cntrl:]]'),
    PRIMARY KEY (tenant_id, revision_id, position),
    FOREIGN KEY (tenant_id, revision_id) REFERENCES canteiro.field_diary_revisions(tenant_id, id),
    FOREIGN KEY (tenant_id, service_id) REFERENCES canteiro.contract_services(tenant_id, id),
    CONSTRAINT field_diary_services_once UNIQUE (tenant_id, revision_id, service_id)
);

CREATE TABLE canteiro.field_diary_impediments (
    tenant_id UUID NOT NULL,
    revision_id UUID NOT NULL,
    position INTEGER NOT NULL CHECK (position BETWEEN 1 AND 20),
    description TEXT NOT NULL CHECK (char_length(btrim(description)) BETWEEN 5 AND 500 AND description = btrim(description) AND description !~ '[[:cntrl:]]'),
    PRIMARY KEY (tenant_id, revision_id, position),
    FOREIGN KEY (tenant_id, revision_id) REFERENCES canteiro.field_diary_revisions(tenant_id, id)
);

CREATE TABLE canteiro.field_diary_responsibles (
    tenant_id UUID NOT NULL,
    revision_id UUID NOT NULL,
    position INTEGER NOT NULL CHECK (position BETWEEN 1 AND 10),
    user_id UUID NOT NULL REFERENCES canteiro_auth.users(id),
    PRIMARY KEY (tenant_id, revision_id, user_id),
    FOREIGN KEY (tenant_id, revision_id) REFERENCES canteiro.field_diary_revisions(tenant_id, id),
    CONSTRAINT field_diary_responsibles_position UNIQUE (tenant_id, revision_id, position)
);

CREATE TABLE canteiro.field_diary_photos (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    revision_id UUID NOT NULL,
    position INTEGER NOT NULL CHECK (position BETWEEN 1 AND 30),
    document_id UUID NOT NULL,
    document_version_id UUID NOT NULL,
    sha256 BYTEA NOT NULL CHECK (octet_length(sha256) = 32),
    caption TEXT NOT NULL CHECK (char_length(btrim(caption)) BETWEEN 3 AND 200 AND caption = btrim(caption) AND caption !~ '[[:cntrl:]]'),
    place TEXT NOT NULL CHECK (char_length(btrim(place)) BETWEEN 2 AND 120 AND place = btrim(place) AND place !~ '[[:cntrl:]]'),
    taken_time TIME CHECK (taken_time IS NULL OR extract(second FROM taken_time) = 0),
    service_id UUID,
    latitude NUMERIC CHECK (latitude IS NULL OR (latitude BETWEEN -90 AND 90 AND scale(latitude) <= 7)),
    longitude NUMERIC CHECK (longitude IS NULL OR (longitude BETWEEN -180 AND 180 AND scale(longitude) <= 7)),
    coordinate_source TEXT NOT NULL CHECK (coordinate_source IN ('file','absent')),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, revision_id) REFERENCES canteiro.field_diary_revisions(tenant_id, id),
    FOREIGN KEY (tenant_id, document_id) REFERENCES canteiro.documents(tenant_id, id),
    FOREIGN KEY (tenant_id, document_version_id) REFERENCES canteiro.document_versions(tenant_id, id),
    FOREIGN KEY (tenant_id, service_id) REFERENCES canteiro.contract_services(tenant_id, id),
    -- Um arquivo uma vez por revisão: repetir o anexo não duplica.
    CONSTRAINT field_diary_photos_once UNIQUE (tenant_id, revision_id, document_id),
    CONSTRAINT field_diary_photos_position UNIQUE (tenant_id, revision_id, position),
    -- Coordenada só lida do arquivo; sem coordenada, nada é preenchido.
    CHECK ((coordinate_source = 'file') = (latitude IS NOT NULL) AND (latitude IS NULL) = (longitude IS NULL)),
    CHECK (latitude IS NULL OR NOT (latitude = 0 AND longitude = 0))
);
CREATE INDEX field_diary_photos_version ON canteiro.field_diary_photos(tenant_id, document_version_id);

-- Obra de uma revisão.
CREATE FUNCTION canteiro.field_diary_revision_work(p_tenant UUID, p_revision UUID) RETURNS UUID
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT d.work_id FROM canteiro.field_diary_revisions r
    JOIN canteiro.field_diaries d ON d.tenant_id = r.tenant_id AND d.id = r.diary_id
    WHERE r.tenant_id = p_tenant AND r.id = p_revision
$$;
REVOKE ALL ON FUNCTION canteiro.field_diary_revision_work(UUID, UUID) FROM PUBLIC;

-- ---------------------------------------------------------------------------------------
-- Guarda da folha.
CREATE FUNCTION canteiro.guard_field_diary() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE actor UUID := canteiro.contract_actor(); kind TEXT; first DATE; open_state TEXT;
BEGIN
    IF TG_OP = 'DELETE' THEN
        PERFORM canteiro.contract_refuse('Diário de obra não é apagado: a folha e as revisões ficam no histórico.');
    END IF;
    IF actor IS NULL OR NEW.tenant_id IS DISTINCT FROM NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID THEN
        PERFORM canteiro.contract_refuse('O diário muda só pela pessoa da transação, na empresa da sessão.');
    END IF;
    IF TG_OP = 'INSERT' THEN
        SELECT s.kind INTO kind FROM canteiro.access_scopes s WHERE s.tenant_id = NEW.tenant_id AND s.id = NEW.work_id;
        IF kind IS DISTINCT FROM 'work' THEN
            PERFORM canteiro.contract_refuse('O diário pertence a uma obra.');
        END IF;
        IF NOT canteiro.field_diary_can(NEW.tenant_id, NEW.work_id, 'record_execution')
           OR NEW.created_by IS DISTINCT FROM actor OR NEW.updated_by IS DISTINCT FROM actor THEN
            PERFORM canteiro.contract_refuse('Abrir o diário exige Registrar execução vigente nesta obra, em nome próprio.');
        END IF;
        first := canteiro.field_diary_first_start(NEW.tenant_id, NEW.work_id);
        IF first IS NULL THEN
            PERFORM canteiro.contract_refuse('O diário existe em obra com contrato Em andamento, a partir da ordem de início autorizada.');
        END IF;
        IF NEW.diary_date > canteiro.contract_today() OR NEW.diary_date < first THEN
            PERFORM canteiro.contract_refuse('A data do diário fica entre o início autorizado da execução na obra e hoje.');
        END IF;
        NEW.last_number := 1;
        NEW.version := 1;
        NEW.created_at := clock_timestamp();
        NEW.updated_at := NEW.created_at;
        RETURN NEW;
    END IF;
    IF NEW.id <> OLD.id OR NEW.work_id <> OLD.work_id OR NEW.diary_date <> OLD.diary_date
       OR NEW.created_by <> OLD.created_by OR NEW.created_at <> OLD.created_at THEN
        PERFORM canteiro.contract_refuse('Obra, data e autoria da folha do diário são permanentes.');
    END IF;
    IF NEW.updated_by IS DISTINCT FROM actor OR NEW.version <> OLD.version + 1
       OR NOT (canteiro.field_diary_can(NEW.tenant_id, NEW.work_id, 'record_execution')
               OR canteiro.field_diary_can(NEW.tenant_id, NEW.work_id, 'review_measurement')) THEN
        PERFORM canteiro.contract_refuse('Cada mudança do diário é de quem registra ou confere na obra, em nome próprio, e avança a versão.');
    END IF;
    IF NEW.last_number <> OLD.last_number THEN
        SELECT r.state INTO open_state FROM canteiro.field_diary_revisions r
            WHERE r.tenant_id = NEW.tenant_id AND r.diary_id = NEW.id AND r.number = OLD.last_number;
        IF NEW.last_number <> OLD.last_number + 1 OR open_state IS DISTINCT FROM 'confirmed'
           OR NOT canteiro.field_diary_can(NEW.tenant_id, NEW.work_id, 'record_execution') THEN
            PERFORM canteiro.contract_refuse('Nova revisão só depois da revisão anterior confirmada, por quem registra a execução na obra.');
        END IF;
    END IF;
    NEW.updated_at := clock_timestamp();
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_field_diary() FROM PUBLIC;
CREATE TRIGGER guard_field_diary BEFORE INSERT OR UPDATE OR DELETE ON canteiro.field_diaries
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_field_diary();

-- Ao fim da transação, a folha tem a revisão do seu último número.
CREATE FUNCTION canteiro.check_field_diary_revision() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM canteiro.field_diary_revisions r
        WHERE r.tenant_id = NEW.tenant_id AND r.diary_id = NEW.id AND r.number = NEW.last_number) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', CONSTRAINT = 'field_diary_revision_missing',
            MESSAGE = 'A folha do diário precisa da revisão do seu último número na mesma transação.';
    END IF;
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION canteiro.check_field_diary_revision() FROM PUBLIC;
CREATE CONSTRAINT TRIGGER check_field_diary_revision AFTER INSERT OR UPDATE ON canteiro.field_diaries
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION canteiro.check_field_diary_revision();

-- Conteúdo da revisão para enviar e confirmar: equipe ou impedimento, e responsável.
CREATE FUNCTION canteiro.field_diary_ready(p_tenant UUID, p_revision UUID) RETURNS boolean
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT (EXISTS (SELECT 1 FROM canteiro.field_diary_teams t WHERE t.tenant_id = p_tenant AND t.revision_id = p_revision)
         OR EXISTS (SELECT 1 FROM canteiro.field_diary_impediments i WHERE i.tenant_id = p_tenant AND i.revision_id = p_revision))
       AND EXISTS (SELECT 1 FROM canteiro.field_diary_responsibles r WHERE r.tenant_id = p_tenant AND r.revision_id = p_revision)
$$;
REVOKE ALL ON FUNCTION canteiro.field_diary_ready(UUID, UUID) FROM PUBLIC;

-- ---------------------------------------------------------------------------------------
-- Guarda da revisão.
CREATE FUNCTION canteiro.guard_field_diary_revision() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE actor UUID := canteiro.contract_actor(); d canteiro.field_diaries; prev TEXT; content_changed BOOLEAN;
BEGIN
    IF TG_OP = 'DELETE' THEN
        PERFORM canteiro.contract_refuse('Revisão do diário não é apagada: confirmada é definitiva e o rascunho fica até ser confirmado.');
    END IF;
    IF actor IS NULL OR NEW.tenant_id IS DISTINCT FROM NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID THEN
        PERFORM canteiro.contract_refuse('A revisão do diário muda só pela pessoa da transação, na empresa da sessão.');
    END IF;
    IF TG_OP = 'UPDATE' AND OLD.state = 'confirmed' THEN
        PERFORM canteiro.contract_refuse('Revisão confirmada do diário é definitiva: nada muda. Para corrigir, abra nova revisão com motivo; a anterior fica preservada.');
    END IF;
    SELECT * INTO d FROM canteiro.field_diaries WHERE tenant_id = NEW.tenant_id AND id = NEW.diary_id FOR UPDATE;
    IF TG_OP = 'INSERT' THEN
        IF NOT canteiro.field_diary_can(NEW.tenant_id, d.work_id, 'record_execution')
           OR NEW.created_by IS DISTINCT FROM actor OR NEW.updated_by IS DISTINCT FROM actor THEN
            PERFORM canteiro.contract_refuse('Abrir revisão do diário exige Registrar execução vigente na obra, em nome próprio.');
        END IF;
        IF NEW.state <> 'draft' OR NEW.submitted_by IS NOT NULL OR NEW.confirmed_by IS NOT NULL OR NEW.return_reason IS NOT NULL THEN
            PERFORM canteiro.contract_refuse('A revisão do diário nasce em rascunho.');
        END IF;
        IF NEW.number <> d.last_number THEN
            PERFORM canteiro.contract_refuse('A revisão segue a numeração da folha do diário.');
        END IF;
        IF NEW.number > 1 THEN
            SELECT r.state INTO prev FROM canteiro.field_diary_revisions r
                WHERE r.tenant_id = NEW.tenant_id AND r.diary_id = NEW.diary_id AND r.number = NEW.number - 1;
            IF prev IS DISTINCT FROM 'confirmed' THEN
                PERFORM canteiro.contract_refuse('Nova revisão do diário só depois da anterior confirmada.');
            END IF;
        END IF;
        NEW.editors := ARRAY[actor];
        NEW.version := 1;
        NEW.created_at := clock_timestamp();
        NEW.updated_at := NEW.created_at;
        RETURN NEW;
    END IF;
    IF NEW.id <> OLD.id OR NEW.diary_id <> OLD.diary_id OR NEW.number <> OLD.number
       OR NEW.reason IS DISTINCT FROM OLD.reason OR NEW.created_by <> OLD.created_by OR NEW.created_at <> OLD.created_at THEN
        PERFORM canteiro.contract_refuse('Número, motivo e autoria da revisão do diário são permanentes.');
    END IF;
    IF NEW.updated_by IS DISTINCT FROM actor OR NEW.version <> OLD.version + 1 THEN
        PERFORM canteiro.contract_refuse('Cada mudança da revisão do diário é da pessoa da transação e avança a versão.');
    END IF;
    IF NEW.editors IS DISTINCT FROM OLD.editors THEN
        PERFORM canteiro.contract_refuse('Quem escreveu a revisão é registrado pelo banco.');
    END IF;
    content_changed := NEW.weather_morning IS DISTINCT FROM OLD.weather_morning
        OR NEW.weather_afternoon IS DISTINCT FROM OLD.weather_afternoon
        OR NEW.site_condition IS DISTINCT FROM OLD.site_condition OR NEW.notes IS DISTINCT FROM OLD.notes;
    NEW.updated_at := clock_timestamp();
    IF OLD.state = 'draft' AND NEW.state = 'draft' THEN
        IF NOT canteiro.field_diary_can(NEW.tenant_id, d.work_id, 'record_execution') THEN
            PERFORM canteiro.contract_refuse('Escrever no diário exige Registrar execução vigente na obra.');
        END IF;
        IF NEW.return_reason IS DISTINCT FROM OLD.return_reason THEN
            PERFORM canteiro.contract_refuse('O motivo da devolução muda só pela devolução.');
        END IF;
        IF NOT actor = ANY(OLD.editors) THEN
            NEW.editors := OLD.editors || actor;
        END IF;
        RETURN NEW;
    END IF;
    IF content_changed THEN
        PERFORM canteiro.contract_refuse('O conteúdo da revisão muda só em rascunho.');
    END IF;
    IF OLD.state = 'draft' AND NEW.state = 'in_review' THEN
        IF NOT canteiro.field_diary_can(NEW.tenant_id, d.work_id, 'record_execution') OR NEW.submitted_by IS DISTINCT FROM actor THEN
            PERFORM canteiro.contract_refuse('Enviar o diário para conferência exige Registrar execução vigente na obra, em nome próprio.');
        END IF;
        IF NOT canteiro.field_diary_ready(NEW.tenant_id, NEW.id) THEN
            PERFORM canteiro.contract_refuse('A revisão precisa de tempo da manhã e da tarde, condição do terreno, equipe ou impedimento e responsável para ir à conferência.');
        END IF;
        NEW.submitted_at := clock_timestamp();
        NEW.return_reason := NULL;
        -- Quem envia também fica impedido de confirmar esta revisão.
        IF NOT actor = ANY(OLD.editors) THEN
            NEW.editors := OLD.editors || actor;
        END IF;
        RETURN NEW;
    END IF;
    IF OLD.state = 'in_review' AND NEW.state = 'draft' THEN
        IF NOT (canteiro.field_diary_can(NEW.tenant_id, d.work_id, 'record_execution')
                OR canteiro.field_diary_can(NEW.tenant_id, d.work_id, 'review_measurement'))
           OR NEW.return_reason IS NULL OR NEW.submitted_by IS NOT NULL THEN
            PERFORM canteiro.contract_refuse('Devolver ao rascunho exige quem registra ou confere na obra, com motivo.');
        END IF;
        NEW.submitted_at := NULL;
        RETURN NEW;
    END IF;
    IF OLD.state = 'in_review' AND NEW.state = 'confirmed' THEN
        IF NOT canteiro.field_diary_can(NEW.tenant_id, d.work_id, 'review_measurement') OR NEW.confirmed_by IS DISTINCT FROM actor THEN
            PERFORM canteiro.contract_refuse('Confirmar o diário exige Conferir medição vigente na obra, em nome próprio.');
        END IF;
        IF actor = OLD.submitted_by OR actor = OLD.created_by OR actor = ANY(OLD.editors) THEN
            PERFORM canteiro.contract_refuse('Quem escreveu, abriu ou enviou a revisão do diário não a confirma.');
        END IF;
        IF NEW.submitted_by IS DISTINCT FROM OLD.submitted_by OR NEW.submitted_at IS DISTINCT FROM OLD.submitted_at
           OR NEW.return_reason IS DISTINCT FROM OLD.return_reason OR NOT canteiro.field_diary_ready(NEW.tenant_id, NEW.id) THEN
            PERFORM canteiro.contract_refuse('A confirmação não muda o envio nem a revisão.');
        END IF;
        NEW.confirmed_at := clock_timestamp();
        RETURN NEW;
    END IF;
    PERFORM canteiro.contract_refuse('Esta mudança de situação da revisão do diário não é permitida.');
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_field_diary_revision() FROM PUBLIC;
CREATE TRIGGER guard_field_diary_revision BEFORE INSERT OR UPDATE OR DELETE ON canteiro.field_diary_revisions
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_field_diary_revision();

-- ---------------------------------------------------------------------------------------
-- Guarda do conteúdo (equipes, serviços, impedimentos, responsáveis e fotos).
CREATE FUNCTION canteiro.guard_field_diary_content() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE actor UUID := canteiro.contract_actor(); row_tenant UUID; rev_id UUID; r canteiro.field_diary_revisions;
    work UUID; earlier BOOLEAN; doc canteiro.documents; ver canteiro.document_versions; svc canteiro.contract_services;
    other RECORD; service UUID;
BEGIN
    IF TG_OP = 'UPDATE' THEN
        PERFORM canteiro.contract_refuse('O conteúdo da revisão do diário não é alterado no lugar: em rascunho, é substituído; confirmado, é definitivo.');
    END IF;
    IF TG_OP = 'DELETE' THEN
        row_tenant := OLD.tenant_id; rev_id := OLD.revision_id;
    ELSE
        row_tenant := NEW.tenant_id; rev_id := NEW.revision_id;
    END IF;
    IF actor IS NULL OR row_tenant IS DISTINCT FROM NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID THEN
        PERFORM canteiro.contract_refuse('O conteúdo do diário muda só pela pessoa da transação, na empresa da sessão.');
    END IF;
    SELECT * INTO r FROM canteiro.field_diary_revisions WHERE tenant_id = row_tenant AND id = rev_id FOR SHARE;
    work := canteiro.field_diary_revision_work(row_tenant, rev_id);
    IF r.state IS DISTINCT FROM 'draft' THEN
        PERFORM canteiro.contract_refuse('O conteúdo do diário muda só em rascunho. Revisão em conferência volta ao rascunho pela devolução; confirmada é definitiva e muda só por nova revisão.');
    END IF;
    IF NOT canteiro.field_diary_can(row_tenant, work, 'record_execution') OR NOT actor = ANY(r.editors) THEN
        PERFORM canteiro.contract_refuse('Escrever no diário exige Registrar execução vigente na obra, por quem está registrado entre os autores da revisão.');
    END IF;
    IF TG_OP = 'DELETE' THEN
        RETURN OLD;
    END IF;
    -- Campo lido como JSON: equipes e impedimentos não têm serviço.
    service := NULLIF(to_jsonb(NEW)->>'service_id', '')::UUID;
    IF service IS NOT NULL THEN
        -- Já na folha (cópia de revisão) ou item com preço de contrato Em andamento da obra.
        SELECT EXISTS (SELECT 1 FROM canteiro.field_diary_services s JOIN canteiro.field_diary_revisions x
                ON x.tenant_id = s.tenant_id AND x.id = s.revision_id
            WHERE s.tenant_id = row_tenant AND x.diary_id = r.diary_id AND x.id <> rev_id AND s.service_id = service)
            OR EXISTS (SELECT 1 FROM canteiro.field_diary_photos p JOIN canteiro.field_diary_revisions x
                ON x.tenant_id = p.tenant_id AND x.id = p.revision_id
            WHERE p.tenant_id = row_tenant AND x.diary_id = r.diary_id AND x.id <> rev_id AND p.service_id = service)
            INTO earlier;
        SELECT * INTO svc FROM canteiro.contract_services s WHERE s.tenant_id = row_tenant AND s.id = service;
        IF NOT earlier AND (svc.kind IS DISTINCT FROM 'priced' OR svc.work_id IS DISTINCT FROM work
            OR NOT svc.contract_id = ANY(canteiro.field_diary_contracts(row_tenant, work))
            OR NOT EXISTS (SELECT 1 FROM canteiro.contracts c WHERE c.tenant_id = row_tenant AND c.id = svc.contract_id
                AND c.state = 'formalized' AND c.execution_status = 'in_progress')) THEN
            PERFORM canteiro.contract_refuse('O serviço executado é item com preço de contrato Em andamento desta obra.');
        END IF;
    END IF;
    IF TG_TABLE_NAME = 'field_diary_responsibles' THEN
        SELECT EXISTS (SELECT 1 FROM canteiro.field_diary_responsibles s JOIN canteiro.field_diary_revisions x
                ON x.tenant_id = s.tenant_id AND x.id = s.revision_id
            WHERE s.tenant_id = row_tenant AND x.diary_id = r.diary_id AND x.id <> rev_id AND s.user_id = NEW.user_id)
            INTO earlier;
        IF NOT earlier AND NOT canteiro.field_diary_linked(row_tenant, work, NEW.user_id) THEN
            PERFORM canteiro.contract_refuse('O responsável pelo registro tem vínculo vigente nesta obra.');
        END IF;
    END IF;
    IF TG_TABLE_NAME = 'field_diary_photos' THEN
        IF NEW.created_by IS DISTINCT FROM actor THEN
            PERFORM canteiro.contract_refuse('A foto é anexada em nome próprio.');
        END IF;
        SELECT * INTO doc FROM canteiro.documents WHERE tenant_id = row_tenant AND id = NEW.document_id;
        SELECT * INTO ver FROM canteiro.document_versions WHERE tenant_id = row_tenant AND id = NEW.document_version_id;
        -- Foto de outra obra não entra por troca de identificador.
        IF doc.scope_id IS DISTINCT FROM work OR doc.category IS DISTINCT FROM 'fotografia'
           OR ver.document_id IS DISTINCT FROM doc.id OR ver.sha256 IS DISTINCT FROM NEW.sha256
           OR ver.media_type NOT IN ('image/png','image/jpeg') THEN
            PERFORM canteiro.contract_refuse('A foto é documento da categoria Fotografia desta obra, em imagem PNG ou JPEG, na versão e com o resumo informados.');
        END IF;
        SELECT EXISTS (SELECT 1 FROM canteiro.field_diary_photos p JOIN canteiro.field_diary_revisions x
                ON x.tenant_id = p.tenant_id AND x.id = p.revision_id
            WHERE p.tenant_id = row_tenant AND x.diary_id = r.diary_id AND x.id <> rev_id AND p.document_version_id = NEW.document_version_id)
            INTO earlier;
        IF NOT earlier AND (doc.status <> 'active' OR doc.current_version_id <> NEW.document_version_id) THEN
            PERFORM canteiro.contract_refuse('A foto nova usa a versão vigente de documento ativo.');
        END IF;
        -- A coordenada de uma versão do arquivo é uma só, onde quer que apareça.
        SELECT p.latitude, p.longitude, p.coordinate_source INTO other FROM canteiro.field_diary_photos p
            WHERE p.tenant_id = row_tenant AND p.document_version_id = NEW.document_version_id LIMIT 1;
        IF FOUND AND (other.latitude IS DISTINCT FROM NEW.latitude OR other.longitude IS DISTINCT FROM NEW.longitude
            OR other.coordinate_source IS DISTINCT FROM NEW.coordinate_source) THEN
            PERFORM canteiro.contract_refuse('A coordenada de um arquivo é a lida dele e não muda entre revisões.');
        END IF;
        NEW.created_at := clock_timestamp();
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_field_diary_content() FROM PUBLIC;
CREATE TRIGGER guard_field_diary_teams BEFORE INSERT OR UPDATE OR DELETE ON canteiro.field_diary_teams
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_field_diary_content();
CREATE TRIGGER guard_field_diary_services BEFORE INSERT OR UPDATE OR DELETE ON canteiro.field_diary_services
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_field_diary_content();
CREATE TRIGGER guard_field_diary_impediments BEFORE INSERT OR UPDATE OR DELETE ON canteiro.field_diary_impediments
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_field_diary_content();
CREATE TRIGGER guard_field_diary_responsibles BEFORE INSERT OR UPDATE OR DELETE ON canteiro.field_diary_responsibles
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_field_diary_content();
CREATE TRIGGER guard_field_diary_photos BEFORE INSERT OR UPDATE OR DELETE ON canteiro.field_diary_photos
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_field_diary_content();

-- ---------------------------------------------------------------------------------------
-- Isolamento e leitura: só na empresa da sessão e com Consultar na obra.
CREATE FUNCTION canteiro.field_diary_reader(p_tenant UUID, p_revision UUID) RETURNS boolean
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT canteiro.field_diary_can(p_tenant, canteiro.field_diary_revision_work(p_tenant, p_revision), 'view')
$$;
REVOKE ALL ON FUNCTION canteiro.field_diary_reader(UUID, UUID) FROM PUBLIC;

DO $$
DECLARE t TEXT;
BEGIN
    FOREACH t IN ARRAY ARRAY['field_diaries','field_diary_revisions','field_diary_teams','field_diary_services',
        'field_diary_impediments','field_diary_responsibles','field_diary_photos'] LOOP
        EXECUTE format('ALTER TABLE canteiro.%I ENABLE ROW LEVEL SECURITY', t);
        EXECUTE format('ALTER TABLE canteiro.%I FORCE ROW LEVEL SECURITY', t);
        EXECUTE format('CREATE POLICY tenant_isolation ON canteiro.%I USING (tenant_id = NULLIF(current_setting(''canteiro.tenant_id'', true), '''')::UUID) WITH CHECK (tenant_id = NULLIF(current_setting(''canteiro.tenant_id'', true), '''')::UUID)', t);
        EXECUTE format('REVOKE ALL ON canteiro.%I FROM PUBLIC', t);
        EXECUTE format('CREATE TRIGGER %I BEFORE TRUNCATE ON canteiro.%I FOR EACH STATEMENT EXECUTE FUNCTION canteiro.reject_history_change()', t || '_no_truncate', t);
    END LOOP;
END $$;
CREATE POLICY field_diary_reader ON canteiro.field_diaries AS RESTRICTIVE FOR SELECT
    USING (canteiro.owner_context() OR canteiro.field_diary_can(tenant_id, work_id, 'view'));
CREATE POLICY field_diary_reader ON canteiro.field_diary_revisions AS RESTRICTIVE FOR SELECT
    USING (canteiro.owner_context() OR canteiro.field_diary_reader(tenant_id, id));
CREATE POLICY field_diary_reader ON canteiro.field_diary_teams AS RESTRICTIVE FOR SELECT
    USING (canteiro.owner_context() OR canteiro.field_diary_reader(tenant_id, revision_id));
CREATE POLICY field_diary_reader ON canteiro.field_diary_services AS RESTRICTIVE FOR SELECT
    USING (canteiro.owner_context() OR canteiro.field_diary_reader(tenant_id, revision_id));
CREATE POLICY field_diary_reader ON canteiro.field_diary_impediments AS RESTRICTIVE FOR SELECT
    USING (canteiro.owner_context() OR canteiro.field_diary_reader(tenant_id, revision_id));
CREATE POLICY field_diary_reader ON canteiro.field_diary_responsibles AS RESTRICTIVE FOR SELECT
    USING (canteiro.owner_context() OR canteiro.field_diary_reader(tenant_id, revision_id));
CREATE POLICY field_diary_reader ON canteiro.field_diary_photos AS RESTRICTIVE FOR SELECT
    USING (canteiro.owner_context() OR canteiro.field_diary_reader(tenant_id, revision_id));

-- ---------------------------------------------------------------------------------------
-- Leituras liberadas ao papel de execução: conferem empresa da sessão, pessoa e Consultar
-- na obra; fora disso, nada.

-- Início autorizado mais antigo dos contratos Em andamento da obra.
CREATE FUNCTION canteiro.field_diary_start(p_tenant UUID, p_work UUID) RETURNS DATE
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT CASE WHEN canteiro.field_diary_can(p_tenant, p_work, 'view')
        THEN canteiro.field_diary_first_start(p_tenant, p_work) END
$$;
REVOKE ALL ON FUNCTION canteiro.field_diary_start(UUID, UUID) FROM PUBLIC;

-- Itens com preço dos contratos da obra, na própria obra, com a situação do contrato.
CREATE FUNCTION canteiro.field_diary_services(p_tenant UUID, p_work UUID,
    OUT id UUID, OUT contract_code TEXT, OUT group_code TEXT, OUT group_title TEXT, OUT code TEXT,
    OUT description TEXT, OUT unit TEXT, OUT available BOOLEAN) RETURNS SETOF record
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT s.id, c.code, s.group_code, s.group_title, s.code, s.description, s.unit,
        (c.state = 'formalized' AND c.execution_status = 'in_progress')
    FROM canteiro.contract_services s
    JOIN canteiro.contracts c ON c.tenant_id = s.tenant_id AND c.id = s.contract_id
    WHERE s.tenant_id = p_tenant AND s.kind = 'priced' AND s.work_id = p_work
      AND s.contract_id = ANY(canteiro.field_diary_contracts(p_tenant, p_work))
      AND canteiro.field_diary_can(p_tenant, p_work, 'view')
    ORDER BY c.code, s.position
$$;
REVOKE ALL ON FUNCTION canteiro.field_diary_services(UUID, UUID) FROM PUBLIC;

COMMENT ON TABLE canteiro.field_diaries IS 'Diário de obra: uma folha por obra e dia, com revisões numeradas; confirmada é definitiva (issue 28).';
COMMENT ON TABLE canteiro.field_diary_photos IS 'Fotos do diário: documento Fotografia da obra, versão e resumo; coordenada só lida do arquivo (OP16, issue 28).';
