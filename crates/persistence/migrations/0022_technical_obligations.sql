-- Issue 14: ART, RRT, licenças e obrigações técnicas (RT-04, ORC24, ORC25, BR11 a BR13).
-- Registros técnicos, atuações por atividade, exigências por atividade e evento e
-- exceções com fundamento, por referência de acesso (obra, contrato, orçamento ou
-- projeto). A aplicação autoriza e avalia; o banco acrescenta isolamento por empresa,
-- autoria, dados do registro imutáveis depois de gravados, número único na empresa,
-- arquivo que não comprova dois números, substituição que conserva o registro anterior,
-- consulta ao conselho somente de inclusão e exceção aprovada por outra pessoa, também
-- fora de delegação, com o vínculo conferido. Nada aqui afirma autenticação pelo conselho.

-- Novos atos: Gerir obrigações técnicas e Aprovar exceção técnica.
ALTER TABLE canteiro.access_grants DROP CONSTRAINT access_grants_actions_check;
ALTER TABLE canteiro.access_grants ADD CONSTRAINT access_grants_actions_check CHECK (
    cardinality(actions) BETWEEN 1 AND 16
    AND actions <@ ARRAY['view','edit_budget','review_budget','record_execution','review_measurement',
        'propose_change','approve_budget','approve_change','authorize_payment','record_payment',
        'technical_accept','attach_document','edit_work','manage_project',
        'manage_technical','approve_technical_exception']::TEXT[]);

CREATE FUNCTION canteiro.check_technical_grant() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    IF 'manage_technical' = ANY(NEW.actions) AND NEW.role NOT IN ('manager','technical_responsible') THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Gerir obrigações técnicas só pode ser concedido ao gestor ou ao responsável técnico.';
    END IF;
    IF 'approve_technical_exception' = ANY(NEW.actions) AND NEW.role NOT IN ('approver','technical_responsible') THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Aprovar exceção técnica só pode ser concedido ao aprovador ou ao responsável técnico.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.check_technical_grant() FROM PUBLIC;
CREATE TRIGGER check_technical_grant BEFORE INSERT OR UPDATE ON canteiro.access_grants
    FOR EACH ROW EXECUTE FUNCTION canteiro.check_technical_grant();

CREATE FUNCTION canteiro.technical_text(value TEXT, low INTEGER, high INTEGER) RETURNS boolean LANGUAGE sql IMMUTABLE
    SET search_path = pg_catalog AS $$
    SELECT coalesce(char_length(btrim(value)) BETWEEN low AND high AND value !~ '[[:cntrl:]]', false)
$$;

-- Documento técnico: ART, RRT, licença, seguro, garantia ou CNO (dado de apoio).
CREATE TABLE canteiro.technical_records (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    scope_id UUID NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('art','rrt','license','insurance','guarantee','cno')),
    number TEXT NOT NULL CHECK (number ~ '^[0-9A-Z./-]{4,40}$'),
    number_normalized TEXT NOT NULL CHECK (number_normalized ~ '^[0-9A-Z]{4,40}$'),
    council TEXT CHECK (council IS NULL OR council IN ('crea','cau')),
    council_uf TEXT CHECK (council_uf IS NULL OR council_uf IN ('AC','AL','AM','AP','BA','CE','DF','ES','GO','MA','MG','MS','MT','PA','PB','PE','PI','PR','RJ','RN','RO','RR','RS','SC','SE','SP','TO')),
    professional_id UUID,
    issuer TEXT CHECK (issuer IS NULL OR canteiro.technical_text(issuer, 2, 160)),
    description TEXT CHECK (description IS NULL OR canteiro.technical_text(description, 2, 500)),
    activities TEXT[] NOT NULL CHECK (cardinality(activities) BETWEEN 1 AND 4
        AND activities <@ ARRAY['budget','design','execution','supervision']::TEXT[]),
    amount NUMERIC(18,2) CHECK (amount IS NULL OR amount >= 0),
    registered_on DATE CHECK (registered_on IS NULL OR registered_on BETWEEN DATE '1900-01-01' AND DATE '2999-12-31'),
    valid_from DATE NOT NULL CHECK (valid_from BETWEEN DATE '1900-01-01' AND DATE '2999-12-31'),
    valid_until DATE CHECK (valid_until IS NULL OR valid_until BETWEEN DATE '1900-01-01' AND DATE '2999-12-31'),
    document_version_id UUID,
    status TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active','ended','invalidated')),
    ended_on DATE,
    end_reason TEXT CHECK (end_reason IS NULL OR canteiro.technical_text(end_reason, 5, 500)),
    invalidated_reason TEXT CHECK (invalidated_reason IS NULL OR canteiro.technical_text(invalidated_reason, 20, 500)),
    ruleset_version TEXT NOT NULL CHECK (canteiro.technical_text(ruleset_version, 1, 40)),
    version BIGINT NOT NULL DEFAULT 1 CHECK (version > 0),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    updated_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, scope_id) REFERENCES canteiro.access_scopes(tenant_id, id),
    FOREIGN KEY (tenant_id, professional_id) REFERENCES canteiro.professionals(tenant_id, id),
    FOREIGN KEY (tenant_id, document_version_id) REFERENCES canteiro.document_versions(tenant_id, id),
    CHECK ((kind IN ('art','rrt')) = (council IS NOT NULL AND council_uf IS NOT NULL AND professional_id IS NOT NULL)),
    CHECK (kind <> 'art' OR council = 'crea'),
    CHECK (kind <> 'rrt' OR council = 'cau'),
    CHECK (kind NOT IN ('license','insurance','guarantee') OR issuer IS NOT NULL),
    CHECK (amount IS NULL OR kind IN ('insurance','guarantee')),
    CHECK (valid_until IS NULL OR valid_until >= valid_from),
    CHECK ((ended_on IS NULL) = (end_reason IS NULL)),
    CHECK (status <> 'ended' OR ended_on IS NOT NULL),
    CHECK (ended_on IS NULL OR ended_on >= valid_from),
    CHECK ((status = 'invalidated') = (invalidated_reason IS NOT NULL))
);
-- Número único na empresa por tipo, conselho e UF; um registro invalidado libera o número
-- para o registro correto.
CREATE UNIQUE INDEX technical_records_number ON canteiro.technical_records
    (tenant_id, kind, coalesce(council, ''), coalesce(council_uf, ''), number_normalized) WHERE status <> 'invalidated';
CREATE INDEX technical_records_scope ON canteiro.technical_records(tenant_id, scope_id, status);
CREATE INDEX technical_records_document ON canteiro.technical_records(tenant_id, document_version_id) WHERE document_version_id IS NOT NULL;

-- Dados do registro não mudam depois de gravados; o documento é vinculado uma vez; as
-- situações só avançam (em vigor, encerrado, invalidado). O arquivo precisa ser uma
-- versão aceita de documento ativo da mesma referência e não pode comprovar outro número.
CREATE FUNCTION canteiro.check_technical_record() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE p RECORD;
BEGIN
    IF TG_OP = 'INSERT' THEN
        IF NEW.status <> 'active' OR NEW.ended_on IS NOT NULL OR NEW.invalidated_reason IS NOT NULL OR NEW.version <> 1
            OR NEW.updated_by <> NEW.created_by THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'O registro técnico nasce em vigor, na primeira versão.';
        END IF;
        IF NEW.professional_id IS NOT NULL THEN
            SELECT council, status INTO p FROM canteiro.professionals
                WHERE tenant_id = NEW.tenant_id AND id = NEW.professional_id;
            IF p.status IS DISTINCT FROM 'active' OR p.council IS DISTINCT FROM NEW.council THEN
                RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'ART e RRT exigem profissional ativo, registrado no conselho correspondente.';
            END IF;
        END IF;
    ELSE
        IF ROW(NEW.tenant_id, NEW.id, NEW.scope_id, NEW.kind, NEW.number, NEW.number_normalized, NEW.council,
               NEW.council_uf, NEW.professional_id, NEW.issuer, NEW.description, NEW.activities, NEW.amount,
               NEW.registered_on, NEW.valid_from, NEW.valid_until, NEW.ruleset_version, NEW.created_by, NEW.created_at)
           IS DISTINCT FROM
           ROW(OLD.tenant_id, OLD.id, OLD.scope_id, OLD.kind, OLD.number, OLD.number_normalized, OLD.council,
               OLD.council_uf, OLD.professional_id, OLD.issuer, OLD.description, OLD.activities, OLD.amount,
               OLD.registered_on, OLD.valid_from, OLD.valid_until, OLD.ruleset_version, OLD.created_by, OLD.created_at) THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Os dados do registro técnico não mudam. Para corrigir, invalide o registro e cadastre outro.';
        END IF;
        IF OLD.document_version_id IS NOT NULL AND NEW.document_version_id IS DISTINCT FROM OLD.document_version_id THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'O documento do registro técnico é vinculado uma única vez.';
        END IF;
        IF OLD.ended_on IS NOT NULL AND (NEW.ended_on IS DISTINCT FROM OLD.ended_on OR NEW.end_reason IS DISTINCT FROM OLD.end_reason) THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'O encerramento do registro técnico não muda.';
        END IF;
        IF OLD.invalidated_reason IS NOT NULL AND NEW.invalidated_reason IS DISTINCT FROM OLD.invalidated_reason THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'A invalidação do registro técnico não muda.';
        END IF;
        IF NOT ((OLD.status = NEW.status AND OLD.status = 'active')
            OR (OLD.status = 'active' AND NEW.status IN ('ended','invalidated'))
            OR (OLD.status = 'ended' AND NEW.status = 'invalidated')) THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Situação do registro técnico não permitida.';
        END IF;
        IF NEW.version <> OLD.version + 1 THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Cada alteração do registro técnico avança uma versão.';
        END IF;
    END IF;
    IF NEW.document_version_id IS NOT NULL AND (TG_OP = 'INSERT' OR OLD.document_version_id IS NULL) THEN
        IF NOT EXISTS (SELECT 1 FROM canteiro.document_versions v JOIN canteiro.documents d
                ON d.tenant_id = v.tenant_id AND d.id = v.document_id
            WHERE v.tenant_id = NEW.tenant_id AND v.id = NEW.document_version_id
              AND d.scope_id = NEW.scope_id AND d.status = 'active') THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'O registro técnico usa um documento ativo da mesma referência.';
        END IF;
        IF EXISTS (SELECT 1 FROM canteiro.technical_records r
                JOIN canteiro.document_versions o ON o.tenant_id = r.tenant_id AND o.id = r.document_version_id
                JOIN canteiro.document_versions v ON v.tenant_id = NEW.tenant_id AND v.id = NEW.document_version_id
            WHERE r.tenant_id = NEW.tenant_id AND r.id <> NEW.id AND o.sha256 = v.sha256
              AND r.number_normalized <> NEW.number_normalized) THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Este arquivo já comprova outro registro com número diferente.';
        END IF;
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.check_technical_record() FROM PUBLIC;
CREATE TRIGGER check_technical_record BEFORE INSERT OR UPDATE ON canteiro.technical_records
    FOR EACH ROW EXECUTE FUNCTION canteiro.check_technical_record();

-- Consulta ao conselho ou ao órgão emissor: ato humano registrado com fonte, data e
-- evidência. Somente inclusão; não altera a situação do registro.
CREATE TABLE canteiro.technical_record_checks (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    record_id UUID NOT NULL,
    checked_on DATE NOT NULL CHECK (checked_on BETWEEN DATE '1900-01-01' AND DATE '2999-12-31'),
    source TEXT NOT NULL CHECK (canteiro.technical_text(source, 3, 200)),
    evidence_version_id UUID NOT NULL,
    note TEXT CHECK (note IS NULL OR canteiro.technical_text(note, 2, 500)),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, record_id) REFERENCES canteiro.technical_records(tenant_id, id),
    FOREIGN KEY (tenant_id, evidence_version_id) REFERENCES canteiro.document_versions(tenant_id, id)
);
CREATE INDEX technical_record_checks_record ON canteiro.technical_record_checks(tenant_id, record_id);

-- Ligações entre registros (BR11). `from_record` substitui (ou se liga a) `to_record` a
-- partir de `effective_on`. Somente inclusão; o registro anterior conserva seus dados.
CREATE TABLE canteiro.technical_record_relations (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    scope_id UUID NOT NULL,
    from_record UUID NOT NULL,
    to_record UUID NOT NULL,
    relation TEXT NOT NULL CHECK (relation IN ('substitutes','co_responsibility','participation','subcontract')),
    effective_on DATE NOT NULL CHECK (effective_on BETWEEN DATE '1900-01-01' AND DATE '2999-12-31'),
    reason TEXT NOT NULL CHECK (canteiro.technical_text(reason, 10, 500)),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, from_record) REFERENCES canteiro.technical_records(tenant_id, id),
    FOREIGN KEY (tenant_id, to_record) REFERENCES canteiro.technical_records(tenant_id, id),
    CHECK (from_record <> to_record)
);
CREATE UNIQUE INDEX technical_single_substitute ON canteiro.technical_record_relations(tenant_id, to_record)
    WHERE relation = 'substitutes';
CREATE UNIQUE INDEX technical_relation_once ON canteiro.technical_record_relations(tenant_id, from_record, to_record, relation);

CREATE FUNCTION canteiro.check_technical_relation() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE f RECORD; t RECORD;
BEGIN
    SELECT scope_id, kind, status, valid_from FROM canteiro.technical_records
        WHERE tenant_id = NEW.tenant_id AND id = NEW.from_record INTO f;
    SELECT scope_id, kind, status, valid_from, valid_until, ended_on FROM canteiro.technical_records
        WHERE tenant_id = NEW.tenant_id AND id = NEW.to_record INTO t;
    IF f.scope_id IS DISTINCT FROM NEW.scope_id OR t.scope_id IS DISTINCT FROM NEW.scope_id
        OR f.status <> 'active' OR t.status = 'invalidated' THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A ligação usa registros da mesma referência, sem registro invalidado.';
    END IF;
    IF NEW.relation = 'substitutes' AND (f.kind <> t.kind OR NEW.effective_on < t.valid_from
        OR NEW.effective_on < f.valid_from OR (t.valid_until IS NOT NULL AND NEW.effective_on > t.valid_until + 1)
        OR EXISTS (SELECT 1 FROM canteiro.technical_record_relations r WHERE r.tenant_id = NEW.tenant_id
            AND r.relation = 'substitutes' AND r.from_record = NEW.to_record AND r.to_record = NEW.from_record)) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A substituição liga registros do mesmo tipo, a partir de uma data dentro dos dois períodos.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.check_technical_relation() FROM PUBLIC;
CREATE TRIGGER check_technical_relation BEFORE INSERT ON canteiro.technical_record_relations
    FOR EACH ROW EXECUTE FUNCTION canteiro.check_technical_relation();

-- Atuação do profissional numa atividade (ORC24: elaborador do orçamento separado de
-- quem digita). Encerrar define o fim uma vez; não reabre. Nova atuação é outro registro.
CREATE TABLE canteiro.technical_designations (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    scope_id UUID NOT NULL,
    professional_id UUID NOT NULL,
    activity TEXT NOT NULL CHECK (activity IN ('budget','design','execution','supervision')),
    position TEXT CHECK (position IS NULL OR canteiro.technical_text(position, 2, 120)),
    party_id UUID,
    starts_on DATE NOT NULL CHECK (starts_on BETWEEN DATE '1900-01-01' AND DATE '2999-12-31'),
    ends_on DATE,
    end_reason TEXT CHECK (end_reason IS NULL OR canteiro.technical_text(end_reason, 5, 500)),
    version BIGINT NOT NULL DEFAULT 1 CHECK (version > 0),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    updated_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, scope_id) REFERENCES canteiro.access_scopes(tenant_id, id),
    FOREIGN KEY (tenant_id, professional_id) REFERENCES canteiro.professionals(tenant_id, id),
    FOREIGN KEY (tenant_id, party_id) REFERENCES canteiro.parties(tenant_id, id),
    CHECK ((ends_on IS NULL) = (end_reason IS NULL)),
    CHECK (ends_on IS NULL OR ends_on >= starts_on)
);
CREATE UNIQUE INDEX technical_designation_open ON canteiro.technical_designations(tenant_id, scope_id, professional_id, activity)
    WHERE ends_on IS NULL;
CREATE INDEX technical_designations_scope ON canteiro.technical_designations(tenant_id, scope_id);

CREATE FUNCTION canteiro.check_technical_designation() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    IF TG_OP = 'INSERT' THEN
        IF NEW.ends_on IS NOT NULL OR NEW.version <> 1 OR NEW.updated_by <> NEW.created_by OR NOT EXISTS (
            SELECT 1 FROM canteiro.professionals WHERE tenant_id = NEW.tenant_id AND id = NEW.professional_id AND status = 'active') THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A atuação nasce aberta, para profissional ativo.';
        END IF;
        RETURN NEW;
    END IF;
    IF ROW(NEW.tenant_id, NEW.id, NEW.scope_id, NEW.professional_id, NEW.activity, NEW.position, NEW.party_id,
           NEW.starts_on, NEW.created_by, NEW.created_at)
       IS DISTINCT FROM ROW(OLD.tenant_id, OLD.id, OLD.scope_id, OLD.professional_id, OLD.activity, OLD.position,
           OLD.party_id, OLD.starts_on, OLD.created_by, OLD.created_at)
       OR OLD.ends_on IS NOT NULL OR NEW.ends_on IS NULL OR NEW.version <> OLD.version + 1 THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'A atuação só recebe o fim uma vez; para voltar a atuar, crie outra.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.check_technical_designation() FROM PUBLIC;
CREATE TRIGGER check_technical_designation BEFORE INSERT OR UPDATE ON canteiro.technical_designations
    FOR EACH ROW EXECUTE FUNCTION canteiro.check_technical_designation();

-- Exigência por atividade e evento. Fonte do SICOP não é origem de obrigação.
CREATE TABLE canteiro.technical_obligations (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    scope_id UUID NOT NULL,
    requirement TEXT NOT NULL CHECK (requirement IN ('art_or_rrt','art','rrt','license','insurance','guarantee','cno','designation')),
    activity TEXT NOT NULL CHECK (activity IN ('budget','design','execution','supervision')),
    gate TEXT NOT NULL CHECK (gate IN ('budget_finalize','budget_approve','execution_start','measurement','technical_accept')),
    origin TEXT NOT NULL CHECK (origin IN ('legal_reference','contract','internal_policy')),
    source_code TEXT CHECK (source_code IS NULL OR (source_code ~ '^[A-Z0-9-]{3,40}$' AND source_code NOT LIKE 'SIC-%')),
    source_location TEXT NOT NULL CHECK (canteiro.technical_text(source_location, 3, 200)),
    note TEXT CHECK (note IS NULL OR canteiro.technical_text(note, 2, 500)),
    active BOOLEAN NOT NULL DEFAULT true,
    retire_reason TEXT CHECK (retire_reason IS NULL OR canteiro.technical_text(retire_reason, 5, 500)),
    ruleset_version TEXT NOT NULL CHECK (canteiro.technical_text(ruleset_version, 1, 40)),
    version BIGINT NOT NULL DEFAULT 1 CHECK (version > 0),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    updated_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, scope_id) REFERENCES canteiro.access_scopes(tenant_id, id),
    CHECK (origin <> 'legal_reference' OR source_code IS NOT NULL),
    CHECK (active = (retire_reason IS NULL))
);
CREATE UNIQUE INDEX technical_obligation_unique ON canteiro.technical_obligations(tenant_id, scope_id, requirement, activity, gate)
    WHERE active;

CREATE FUNCTION canteiro.check_technical_obligation() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    IF TG_OP = 'INSERT' THEN
        IF NOT NEW.active OR NEW.version <> 1 OR NEW.updated_by <> NEW.created_by THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'A exigência nasce ativa, na primeira versão.';
        END IF;
        RETURN NEW;
    END IF;
    IF ROW(NEW.tenant_id, NEW.id, NEW.scope_id, NEW.requirement, NEW.activity, NEW.gate, NEW.origin, NEW.source_code,
           NEW.source_location, NEW.note, NEW.ruleset_version, NEW.created_by, NEW.created_at)
       IS DISTINCT FROM ROW(OLD.tenant_id, OLD.id, OLD.scope_id, OLD.requirement, OLD.activity, OLD.gate, OLD.origin,
           OLD.source_code, OLD.source_location, OLD.note, OLD.ruleset_version, OLD.created_by, OLD.created_at)
       OR NOT OLD.active OR NEW.active OR NEW.version <> OLD.version + 1 THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'A exigência não muda; só pode ser retirada, uma vez, com o motivo.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.check_technical_obligation() FROM PUBLIC;
CREATE TRIGGER check_technical_obligation BEFORE INSERT OR UPDATE ON canteiro.technical_obligations
    FOR EACH ROW EXECUTE FUNCTION canteiro.check_technical_obligation();

-- Exceção (não aplicabilidade) com fundamento e aprovação de outra pessoa.
CREATE TABLE canteiro.technical_exceptions (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    scope_id UUID NOT NULL,
    obligation_id UUID NOT NULL,
    obligation_version BIGINT NOT NULL,
    basis_kind TEXT NOT NULL CHECK (basis_kind IN ('legal_not_applicable','contract_not_applicable','private_exception')),
    basis_source_code TEXT CHECK (basis_source_code IS NULL OR (basis_source_code ~ '^[A-Z0-9-]{3,40}$' AND basis_source_code NOT LIKE 'SIC-%')),
    basis_location TEXT CHECK (basis_location IS NULL OR canteiro.technical_text(basis_location, 3, 200)),
    basis_document_version_id UUID,
    justification TEXT NOT NULL CHECK (char_length(btrim(justification)) BETWEEN 40 AND 2000),
    valid_until DATE CHECK (valid_until IS NULL OR valid_until BETWEEN DATE '1900-01-01' AND DATE '2999-12-31'),
    status TEXT NOT NULL DEFAULT 'requested' CHECK (status IN ('requested','approved','rejected','revoked')),
    decided_by UUID REFERENCES canteiro_auth.users(id),
    decided_at TIMESTAMPTZ,
    decision_grant_id UUID,
    decision_grant_version BIGINT,
    decision_note TEXT CHECK (decision_note IS NULL OR canteiro.technical_text(decision_note, 3, 500)),
    revoked_by UUID REFERENCES canteiro_auth.users(id),
    revoked_at TIMESTAMPTZ,
    revoke_reason TEXT CHECK (revoke_reason IS NULL OR canteiro.technical_text(revoke_reason, 5, 500)),
    ruleset_version TEXT NOT NULL CHECK (canteiro.technical_text(ruleset_version, 1, 40)),
    version BIGINT NOT NULL DEFAULT 1 CHECK (version > 0),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    updated_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, scope_id) REFERENCES canteiro.access_scopes(tenant_id, id),
    -- A versão da exigência é conferida pelo gatilho no pedido e na decisão; retirar a
    -- exigência avança a versão e deixa o pedido sem efeito.
    FOREIGN KEY (tenant_id, obligation_id) REFERENCES canteiro.technical_obligations(tenant_id, id),
    FOREIGN KEY (tenant_id, basis_document_version_id) REFERENCES canteiro.document_versions(tenant_id, id),
    FOREIGN KEY (tenant_id, decision_grant_id) REFERENCES canteiro.access_grants(tenant_id, id),
    CHECK (basis_kind <> 'legal_not_applicable' OR (basis_source_code IS NOT NULL AND basis_location IS NOT NULL)),
    CHECK (basis_kind <> 'contract_not_applicable' OR (basis_document_version_id IS NOT NULL AND basis_location IS NOT NULL)),
    CHECK ((status IN ('approved','rejected','revoked')) = (decided_by IS NOT NULL AND decided_at IS NOT NULL
        AND decision_grant_id IS NOT NULL AND decision_grant_version IS NOT NULL)),
    CHECK ((status = 'revoked') = (revoked_by IS NOT NULL AND revoked_at IS NOT NULL AND revoke_reason IS NOT NULL)),
    -- Segregação: quem pediu não decide.
    CHECK (decided_by IS NULL OR decided_by <> created_by)
);
CREATE UNIQUE INDEX technical_exception_open ON canteiro.technical_exceptions(tenant_id, obligation_id)
    WHERE status IN ('requested','approved');

CREATE FUNCTION canteiro.check_technical_exception() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE holder UUID; involved UUID[];
BEGIN
    IF TG_OP = 'INSERT' THEN
        IF NEW.status <> 'requested' OR NEW.decided_by IS NOT NULL OR NEW.version <> 1 OR NEW.updated_by <> NEW.created_by
            OR NOT EXISTS (SELECT 1 FROM canteiro.technical_obligations o WHERE o.tenant_id = NEW.tenant_id
                AND o.id = NEW.obligation_id AND o.version = NEW.obligation_version AND o.active AND o.scope_id = NEW.scope_id) THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A exceção nasce pedida, para a versão vigente de uma exigência ativa da mesma referência.';
        END IF;
        IF NEW.basis_document_version_id IS NOT NULL AND NOT EXISTS (SELECT 1 FROM canteiro.document_versions v
                JOIN canteiro.documents d ON d.tenant_id = v.tenant_id AND d.id = v.document_id
            WHERE v.tenant_id = NEW.tenant_id AND v.id = NEW.basis_document_version_id AND d.scope_id = NEW.scope_id) THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'O documento do fundamento é da mesma referência.';
        END IF;
        RETURN NEW;
    END IF;
    IF ROW(NEW.tenant_id, NEW.id, NEW.scope_id, NEW.obligation_id, NEW.obligation_version, NEW.basis_kind,
           NEW.basis_source_code, NEW.basis_location, NEW.basis_document_version_id, NEW.justification, NEW.valid_until,
           NEW.ruleset_version, NEW.created_by, NEW.created_at)
       IS DISTINCT FROM ROW(OLD.tenant_id, OLD.id, OLD.scope_id, OLD.obligation_id, OLD.obligation_version,
           OLD.basis_kind, OLD.basis_source_code, OLD.basis_location, OLD.basis_document_version_id, OLD.justification,
           OLD.valid_until, OLD.ruleset_version, OLD.created_by, OLD.created_at)
       OR NEW.version <> OLD.version + 1 THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'O pedido de exceção não muda depois de gravado.';
    END IF;
    IF OLD.status = 'requested' AND NEW.status IN ('approved','rejected') THEN
        IF NEW.decided_by IS DISTINCT FROM NEW.updated_by THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'A decisão da exceção é de quem a grava.';
        END IF;
        IF NOT EXISTS (SELECT 1 FROM canteiro.technical_obligations o WHERE o.tenant_id = NEW.tenant_id
                AND o.id = NEW.obligation_id AND o.version = NEW.obligation_version AND o.active) THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A exigência mudou depois do pedido; o pedido não pode ser decidido.';
        END IF;
        holder := canteiro.decision_grant_holder(NEW.tenant_id, NEW.decision_grant_id, NEW.decision_grant_version,
            NEW.decided_by, NEW.scope_id, 'approve_technical_exception');
        IF holder IS NULL THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A decisão usa um vínculo vigente de quem decide, na referência, com Aprovar exceção técnica.';
        END IF;
        involved := ARRAY[NEW.created_by];
        involved := involved || canteiro.delegation_peers(NEW.tenant_id, NEW.scope_id, involved,
            ARRAY['manage_technical','approve_technical_exception']);
        IF NEW.decided_by = ANY(involved) OR holder = ANY(involved) THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Quem pediu a exceção, e quem está ligado a essa pessoa por delegação, não decide.';
        END IF;
        RETURN NEW;
    END IF;
    IF OLD.status = 'approved' AND NEW.status = 'revoked'
        AND ROW(NEW.decided_by, NEW.decided_at, NEW.decision_grant_id, NEW.decision_grant_version, NEW.decision_note)
            IS NOT DISTINCT FROM ROW(OLD.decided_by, OLD.decided_at, OLD.decision_grant_id, OLD.decision_grant_version, OLD.decision_note)
        AND NEW.revoked_by = NEW.updated_by THEN
        RETURN NEW;
    END IF;
    RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Situação da exceção não permitida.';
END $$;
REVOKE ALL ON FUNCTION canteiro.check_technical_exception() FROM PUBLIC;
CREATE TRIGGER check_technical_exception BEFORE INSERT OR UPDATE ON canteiro.technical_exceptions
    FOR EACH ROW EXECUTE FUNCTION canteiro.check_technical_exception();

-- Isolamento por empresa e autoria em todas as tabelas novas.
DO $$
DECLARE t TEXT;
BEGIN
    FOREACH t IN ARRAY ARRAY['technical_records','technical_record_checks','technical_record_relations',
        'technical_designations','technical_obligations','technical_exceptions'] LOOP
        EXECUTE format('ALTER TABLE canteiro.%I ENABLE ROW LEVEL SECURITY', t);
        EXECUTE format('ALTER TABLE canteiro.%I FORCE ROW LEVEL SECURITY', t);
        EXECUTE format('CREATE POLICY tenant_isolation ON canteiro.%I USING (tenant_id = NULLIF(current_setting(''canteiro.tenant_id'', true), '''')::UUID) WITH CHECK (tenant_id = NULLIF(current_setting(''canteiro.tenant_id'', true), '''')::UUID)', t);
        EXECUTE format('CREATE POLICY author_insert ON canteiro.%I AS RESTRICTIVE FOR INSERT WITH CHECK (created_by = NULLIF(current_setting(''canteiro.actor_id'', true), '''')::UUID)', t);
        EXECUTE format('REVOKE ALL ON canteiro.%I FROM PUBLIC', t);
    END LOOP;
    FOREACH t IN ARRAY ARRAY['technical_records','technical_designations','technical_obligations','technical_exceptions'] LOOP
        EXECUTE format('CREATE POLICY author_update ON canteiro.%I AS RESTRICTIVE FOR UPDATE USING (true) WITH CHECK (updated_by = NULLIF(current_setting(''canteiro.actor_id'', true), '''')::UUID)', t);
    END LOOP;
END $$;
-- Quem decide e quem revoga é quem grava (gatilho), e quem grava é a pessoa da transação
-- (política de autoria).
