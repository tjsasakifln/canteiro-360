-- Issue 13: projetos, entregas e responsáveis (OP23, decisão do produto).
-- O projeto é uma referência de acesso própria (`project`, sem obra mãe e sem herança),
-- com a mesma identidade do cadastro em `canteiro.projects`. O escopo é aprovado por
-- revisões: o rascunho pode mudar; a revisão aprovada não muda mais e, quando outra é
-- aprovada, só passa a substituída. Aceitar uma entrega grava a decisão com a revisão
-- e o responsável daquele momento e não cria medição, fatura nem transferência.

ALTER TABLE canteiro.access_scopes DROP CONSTRAINT access_scopes_kind_check;
ALTER TABLE canteiro.access_scopes ADD CONSTRAINT access_scopes_kind_check
    CHECK (kind IN ('work','contract','budget','project'));
ALTER TABLE canteiro.access_scopes DROP CONSTRAINT access_scopes_check;
ALTER TABLE canteiro.access_scopes ADD CONSTRAINT access_scopes_check CHECK (
    (kind IN ('work','project') AND parent_id IS NULL)
    OR (kind IN ('contract','budget') AND parent_id IS NOT NULL AND parent_id <> id));

ALTER TABLE canteiro.access_grants DROP CONSTRAINT access_grants_actions_check;
ALTER TABLE canteiro.access_grants ADD CONSTRAINT access_grants_actions_check CHECK (
    cardinality(actions) BETWEEN 1 AND 14
    AND actions <@ ARRAY['view','edit_budget','review_budget','record_execution','review_measurement',
        'propose_change','approve_budget','approve_change','authorize_payment','record_payment',
        'technical_accept','attach_document','edit_work','manage_project']::TEXT[]);

-- Gerir projeto: só gestor ou responsável técnico, e só numa referência de projeto.
CREATE FUNCTION canteiro.check_manage_project_grant() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    IF 'manage_project' = ANY(NEW.actions) AND (NEW.role NOT IN ('manager','technical_responsible') OR NOT EXISTS (
        SELECT 1 FROM canteiro.access_scopes WHERE tenant_id = NEW.tenant_id AND id = NEW.scope_id AND kind = 'project')) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Gerir projeto só pode ser concedido ao gestor ou ao responsável técnico, em um projeto.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.check_manage_project_grant() FROM PUBLIC;
CREATE TRIGGER check_manage_project_grant BEFORE INSERT OR UPDATE ON canteiro.access_grants
    FOR EACH ROW EXECUTE FUNCTION canteiro.check_manage_project_grant();

CREATE FUNCTION canteiro.project_code(value TEXT) RETURNS boolean LANGUAGE sql IMMUTABLE
    SET search_path = pg_catalog AS $$
    SELECT coalesce(value ~ '^[A-Z0-9][A-Z0-9._-]{0,29}$', false)
$$;
CREATE FUNCTION canteiro.project_text(value TEXT, low INTEGER, high INTEGER) RETURNS boolean LANGUAGE sql IMMUTABLE
    SET search_path = pg_catalog AS $$
    SELECT coalesce(char_length(btrim(value)) BETWEEN low AND high AND value !~ '[[:cntrl:]]', false)
$$;

CREATE TABLE canteiro.projects (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    code TEXT NOT NULL CHECK (canteiro.project_code(code)),
    discipline TEXT NOT NULL CHECK (discipline IN ('architecture','structure','foundations','geotechnics',
        'survey','plumbing','electrical','hvac','fire_protection','landscaping','coordination','budget',
        'multidisciplinary','other')),
    discipline_label TEXT CHECK (discipline_label IS NULL OR canteiro.project_text(discipline_label, 2, 60)),
    objective TEXT NOT NULL CHECK (char_length(btrim(objective)) BETWEEN 2 AND 2000),
    work_id UUID,
    enterprise_id UUID,
    -- Reservado: contratos chegam em etapa posterior (issue 70).
    contract_id UUID CHECK (contract_id IS NULL),
    external_reference TEXT CHECK (external_reference IS NULL OR canteiro.project_text(external_reference, 1, 80)),
    responsible_member_id UUID,
    responsible_professional_id UUID,
    status TEXT NOT NULL DEFAULT 'drafting' CHECK (status IN ('drafting','executing','closed')),
    closure_kind TEXT CHECK (closure_kind IS NULL OR closure_kind IN ('completed','cancelled')),
    closure_reason TEXT CHECK (closure_reason IS NULL OR canteiro.project_text(closure_reason, 5, 500)),
    closed_at TIMESTAMPTZ,
    closed_by UUID REFERENCES canteiro_auth.users(id),
    current_revision INTEGER CHECK (current_revision IS NULL OR current_revision > 0),
    version BIGINT NOT NULL DEFAULT 1 CHECK (version > 0),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    updated_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    CONSTRAINT projects_code UNIQUE (tenant_id, code),
    FOREIGN KEY (tenant_id, id) REFERENCES canteiro.access_scopes(tenant_id, id),
    FOREIGN KEY (tenant_id, work_id) REFERENCES canteiro.access_scopes(tenant_id, id),
    FOREIGN KEY (tenant_id, enterprise_id) REFERENCES canteiro.enterprises(tenant_id, id),
    FOREIGN KEY (tenant_id, responsible_member_id) REFERENCES canteiro.organization_members(tenant_id, user_id),
    FOREIGN KEY (tenant_id, responsible_professional_id) REFERENCES canteiro.professionals(tenant_id, id),
    CHECK (num_nonnulls(responsible_member_id, responsible_professional_id) <= 1),
    CHECK ((discipline = 'other') = (discipline_label IS NOT NULL)),
    CHECK ((status = 'closed') = (closure_kind IS NOT NULL AND closure_reason IS NOT NULL AND closed_at IS NOT NULL AND closed_by IS NOT NULL)),
    CHECK (status IN ('drafting','closed') OR current_revision IS NOT NULL)
);
CREATE INDEX projects_work ON canteiro.projects(tenant_id, work_id) WHERE work_id IS NOT NULL;

-- A referência de projeto existe só com o cadastro do projeto, e vice-versa; a obra
-- vinculada é uma referência de obra da mesma empresa.
CREATE FUNCTION canteiro.check_project_scope() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    IF TG_TABLE_NAME = 'access_scopes' THEN
        IF NEW.kind = 'project' AND NOT EXISTS (SELECT 1 FROM canteiro.projects p WHERE p.tenant_id = NEW.tenant_id AND p.id = NEW.id) THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A referência de projeto é criada junto com o cadastro do projeto.';
        END IF;
        RETURN NULL;
    END IF;
    IF NOT EXISTS (SELECT 1 FROM canteiro.access_scopes s WHERE s.tenant_id = NEW.tenant_id AND s.id = NEW.id AND s.kind = 'project') THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'O cadastro de projeto exige uma referência de projeto da mesma empresa.';
    END IF;
    IF NEW.work_id IS NOT NULL AND NOT EXISTS (SELECT 1 FROM canteiro.access_scopes s
        WHERE s.tenant_id = NEW.tenant_id AND s.id = NEW.work_id AND s.kind = 'work') THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'O projeto só se vincula a uma obra da mesma empresa.';
    END IF;
    IF NEW.work_id IS NOT NULL AND NEW.enterprise_id IS NOT NULL AND EXISTS (SELECT 1 FROM canteiro.works w
        WHERE w.tenant_id = NEW.tenant_id AND w.id = NEW.work_id AND w.enterprise_id IS DISTINCT FROM NEW.enterprise_id) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'O empreendimento do projeto precisa ser o mesmo da obra vinculada.';
    END IF;
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION canteiro.check_project_scope() FROM PUBLIC;
CREATE CONSTRAINT TRIGGER check_project_scope AFTER INSERT ON canteiro.access_scopes
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION canteiro.check_project_scope();
CREATE CONSTRAINT TRIGGER check_project_scope AFTER INSERT OR UPDATE ON canteiro.projects
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION canteiro.check_project_scope();

-- Revisões do escopo. Rascunho editável; aprovada e substituída imutáveis.
CREATE TABLE canteiro.project_scope_revisions (
    tenant_id UUID NOT NULL,
    project_id UUID NOT NULL,
    number INTEGER NOT NULL CHECK (number BETWEEN 1 AND 10000),
    id UUID NOT NULL,
    status TEXT NOT NULL DEFAULT 'draft' CHECK (status IN ('draft','approved','superseded','discarded')),
    based_on INTEGER CHECK (based_on IS NULL OR based_on > 0),
    scope_text TEXT NOT NULL DEFAULT '' CHECK (char_length(scope_text) <= 8000),
    exclusions TEXT NOT NULL DEFAULT '' CHECK (char_length(exclusions) <= 4000),
    change_reason TEXT NOT NULL DEFAULT '' CHECK (char_length(change_reason) <= 1000),
    editors UUID[] NOT NULL DEFAULT '{}' CHECK (cardinality(editors) <= 100),
    version BIGINT NOT NULL DEFAULT 1 CHECK (version > 0),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    updated_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    approved_by UUID REFERENCES canteiro_auth.users(id),
    approved_at TIMESTAMPTZ,
    approval_grant_id UUID,
    approval_grant_version BIGINT,
    discarded_by UUID REFERENCES canteiro_auth.users(id),
    discarded_at TIMESTAMPTZ,
    discard_reason TEXT CHECK (discard_reason IS NULL OR canteiro.project_text(discard_reason, 3, 500)),
    PRIMARY KEY (tenant_id, project_id, number),
    UNIQUE (tenant_id, id),
    FOREIGN KEY (tenant_id, project_id) REFERENCES canteiro.projects(tenant_id, id),
    FOREIGN KEY (tenant_id, approval_grant_id) REFERENCES canteiro.access_grants(tenant_id, id),
    CHECK (based_on IS NULL OR based_on < number),
    CHECK ((status IN ('approved','superseded')) = (approved_by IS NOT NULL AND approved_at IS NOT NULL
        AND approval_grant_id IS NOT NULL AND approval_grant_version IS NOT NULL)),
    CHECK ((status = 'discarded') = (discarded_by IS NOT NULL AND discarded_at IS NOT NULL AND discard_reason IS NOT NULL)),
    -- Segregação: quem editou o rascunho não o aprova.
    CHECK (approved_by IS NULL OR NOT (approved_by = ANY(editors)))
);
CREATE UNIQUE INDEX project_one_draft ON canteiro.project_scope_revisions(tenant_id, project_id) WHERE status = 'draft';
CREATE UNIQUE INDEX project_one_current ON canteiro.project_scope_revisions(tenant_id, project_id) WHERE status = 'approved';

CREATE TABLE canteiro.project_milestones (
    tenant_id UUID NOT NULL,
    project_id UUID NOT NULL,
    revision INTEGER NOT NULL,
    code TEXT NOT NULL CHECK (canteiro.project_code(code)),
    position SMALLINT NOT NULL CHECK (position BETWEEN 1 AND 50),
    name TEXT NOT NULL CHECK (canteiro.project_text(name, 2, 160)),
    target_date DATE NOT NULL CHECK (target_date BETWEEN DATE '1900-01-01' AND DATE '2999-12-31'),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    PRIMARY KEY (tenant_id, project_id, revision, code),
    FOREIGN KEY (tenant_id, project_id, revision) REFERENCES canteiro.project_scope_revisions(tenant_id, project_id, number)
);

CREATE TABLE canteiro.project_revision_deliverables (
    tenant_id UUID NOT NULL,
    project_id UUID NOT NULL,
    revision INTEGER NOT NULL,
    code TEXT NOT NULL CHECK (canteiro.project_code(code)),
    position SMALLINT NOT NULL CHECK (position BETWEEN 1 AND 200),
    title TEXT NOT NULL CHECK (canteiro.project_text(title, 2, 200)),
    description TEXT NOT NULL DEFAULT '' CHECK (char_length(description) <= 2000),
    discipline TEXT CHECK (discipline IS NULL OR discipline IN ('architecture','structure','foundations','geotechnics',
        'survey','plumbing','electrical','hvac','fire_protection','landscaping','coordination','budget')),
    responsible_member_id UUID,
    responsible_professional_id UUID,
    due_date DATE CHECK (due_date IS NULL OR due_date BETWEEN DATE '1900-01-01' AND DATE '2999-12-31'),
    milestone_code TEXT,
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    PRIMARY KEY (tenant_id, project_id, revision, code),
    FOREIGN KEY (tenant_id, project_id, revision) REFERENCES canteiro.project_scope_revisions(tenant_id, project_id, number),
    FOREIGN KEY (tenant_id, project_id, revision, milestone_code) REFERENCES canteiro.project_milestones(tenant_id, project_id, revision, code),
    FOREIGN KEY (tenant_id, responsible_member_id) REFERENCES canteiro.organization_members(tenant_id, user_id),
    FOREIGN KEY (tenant_id, responsible_professional_id) REFERENCES canteiro.professionals(tenant_id, id),
    CHECK (num_nonnulls(responsible_member_id, responsible_professional_id) <= 1)
);

CREATE TABLE canteiro.project_revision_criteria (
    tenant_id UUID NOT NULL,
    project_id UUID NOT NULL,
    revision INTEGER NOT NULL,
    code TEXT NOT NULL,
    position SMALLINT NOT NULL CHECK (position BETWEEN 1 AND 20),
    text TEXT NOT NULL CHECK (canteiro.project_text(text, 3, 500)),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    PRIMARY KEY (tenant_id, project_id, revision, code, position),
    FOREIGN KEY (tenant_id, project_id, revision, code)
        REFERENCES canteiro.project_revision_deliverables(tenant_id, project_id, revision, code) ON DELETE CASCADE
);

-- Conteúdo de revisão só muda enquanto ela é rascunho.
CREATE FUNCTION canteiro.protect_revision_content() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE row_value RECORD;
BEGIN
    IF TG_OP = 'DELETE' THEN row_value := OLD; ELSE row_value := NEW; END IF;
    IF TG_OP = 'UPDATE' OR NOT EXISTS (SELECT 1 FROM canteiro.project_scope_revisions r
        WHERE r.tenant_id = row_value.tenant_id AND r.project_id = row_value.project_id
          AND r.number = row_value.revision AND r.status = 'draft') THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Revisão de escopo aprovada não muda; crie uma nova revisão.';
    END IF;
    IF TG_OP = 'DELETE' THEN RETURN OLD; END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.protect_revision_content() FROM PUBLIC;
DO $$
DECLARE t TEXT;
BEGIN
    FOREACH t IN ARRAY ARRAY['project_milestones','project_revision_deliverables','project_revision_criteria'] LOOP
        EXECUTE format('CREATE TRIGGER %I BEFORE INSERT OR UPDATE OR DELETE ON canteiro.%I FOR EACH ROW EXECUTE FUNCTION canteiro.protect_revision_content()', t || '_draft_only', t);
        EXECUTE format('CREATE TRIGGER %I BEFORE TRUNCATE ON canteiro.%I FOR EACH STATEMENT EXECUTE FUNCTION canteiro.reject_party_delete()', t || '_no_truncate', t);
    END LOOP;
END $$;

-- Estado de cada entrega, entre revisões. Criada quando a revisão que a inclui é aprovada.
CREATE TABLE canteiro.project_deliverables (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    project_id UUID NOT NULL,
    code TEXT NOT NULL CHECK (canteiro.project_code(code)),
    introduced_in INTEGER NOT NULL CHECK (introduced_in > 0),
    status TEXT NOT NULL DEFAULT 'planned' CHECK (status IN ('planned','in_progress','delivered','accepted','cancelled')),
    delivered_by UUID REFERENCES canteiro_auth.users(id),
    delivered_at TIMESTAMPTZ,
    version BIGINT NOT NULL DEFAULT 1 CHECK (version > 0),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    updated_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    UNIQUE (tenant_id, project_id, code),
    FOREIGN KEY (tenant_id, project_id) REFERENCES canteiro.projects(tenant_id, id),
    FOREIGN KEY (tenant_id, project_id, introduced_in) REFERENCES canteiro.project_scope_revisions(tenant_id, project_id, number),
    CHECK ((status IN ('delivered','accepted')) = (delivered_by IS NOT NULL AND delivered_at IS NOT NULL))
);

-- Decisões sobre a entrega (aceite ou devolução): somente inclusão.
CREATE TABLE canteiro.project_deliverable_decisions (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    project_id UUID NOT NULL,
    deliverable_id UUID NOT NULL,
    revision INTEGER NOT NULL,
    decision TEXT NOT NULL CHECK (decision IN ('accepted','returned')),
    responsible_member_id UUID,
    responsible_professional_id UUID,
    criteria JSONB NOT NULL CHECK (jsonb_typeof(criteria) = 'array' AND jsonb_array_length(criteria) BETWEEN 1 AND 20),
    note TEXT NOT NULL DEFAULT '' CHECK (char_length(note) <= 2000),
    grant_id UUID NOT NULL,
    grant_version BIGINT NOT NULL CHECK (grant_version > 0),
    deliverable_version BIGINT NOT NULL CHECK (deliverable_version > 0),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, deliverable_id) REFERENCES canteiro.project_deliverables(tenant_id, id),
    FOREIGN KEY (tenant_id, project_id, revision) REFERENCES canteiro.project_scope_revisions(tenant_id, project_id, number),
    FOREIGN KEY (tenant_id, grant_id) REFERENCES canteiro.access_grants(tenant_id, id),
    CHECK (decision = 'accepted' OR char_length(btrim(note)) >= 5),
    CHECK (num_nonnulls(responsible_member_id, responsible_professional_id) = 1)
);
CREATE UNIQUE INDEX project_one_acceptance ON canteiro.project_deliverable_decisions(tenant_id, deliverable_id) WHERE decision = 'accepted';

-- O aceite referencia a revisão vigente e a entrega entregue, por outra pessoa.
CREATE FUNCTION canteiro.check_deliverable_decision() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE d canteiro.project_deliverables; p canteiro.projects; content canteiro.project_revision_deliverables;
BEGIN
    SELECT * INTO d FROM canteiro.project_deliverables WHERE tenant_id = NEW.tenant_id AND id = NEW.deliverable_id;
    SELECT * INTO p FROM canteiro.projects WHERE tenant_id = NEW.tenant_id AND id = NEW.project_id;
    SELECT * INTO content FROM canteiro.project_revision_deliverables
        WHERE tenant_id = NEW.tenant_id AND project_id = NEW.project_id AND revision = NEW.revision AND code = d.code;
    IF d.project_id IS DISTINCT FROM NEW.project_id OR p.current_revision IS DISTINCT FROM NEW.revision
       OR d.status <> 'delivered' OR content.code IS NULL OR p.status = 'closed' THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A decisão exige a entrega entregue e a revisão vigente do escopo.';
    END IF;
    IF NEW.created_by = d.delivered_by OR NEW.created_by = content.responsible_member_id THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Quem registrou a entrega ou é o responsável por ela não decide o aceite.';
    END IF;
    IF NEW.responsible_member_id IS DISTINCT FROM content.responsible_member_id
       OR NEW.responsible_professional_id IS DISTINCT FROM content.responsible_professional_id THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A decisão guarda o responsável da revisão vigente.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.check_deliverable_decision() FROM PUBLIC;
CREATE TRIGGER check_deliverable_decision BEFORE INSERT ON canteiro.project_deliverable_decisions
    FOR EACH ROW EXECUTE FUNCTION canteiro.check_deliverable_decision();

CREATE TABLE canteiro.project_stakeholders (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    project_id UUID NOT NULL,
    name TEXT NOT NULL CHECK (canteiro.project_text(name, 2, 160)),
    role TEXT NOT NULL CHECK (role IN ('client','owner','designer','consultant','contractor','authority','end_user','other')),
    role_label TEXT CHECK (role_label IS NULL OR canteiro.project_text(role_label, 2, 60)),
    party_id UUID,
    contact TEXT CHECK (contact IS NULL OR canteiro.project_text(contact, 1, 160)),
    active BOOLEAN NOT NULL DEFAULT true,
    version BIGINT NOT NULL DEFAULT 1 CHECK (version > 0),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    updated_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, project_id) REFERENCES canteiro.projects(tenant_id, id),
    FOREIGN KEY (tenant_id, party_id) REFERENCES canteiro.parties(tenant_id, id),
    CHECK ((role = 'other') = (role_label IS NOT NULL))
);

-- Histórico de decisões do projeto: somente inclusão, numerado por projeto.
CREATE TABLE canteiro.project_decisions (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    project_id UUID NOT NULL,
    sequence INTEGER NOT NULL CHECK (sequence > 0),
    kind TEXT NOT NULL CHECK (kind IN ('scope_approved','execution_started','project_closed',
        'deliverable_accepted','deliverable_returned','recorded')),
    summary TEXT NOT NULL CHECK (char_length(btrim(summary)) BETWEEN 5 AND 2000),
    revision INTEGER,
    deliverable_id UUID,
    decided_on DATE NOT NULL CHECK (decided_on BETWEEN DATE '1900-01-01' AND DATE '2999-12-31'),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    UNIQUE (tenant_id, project_id, sequence),
    FOREIGN KEY (tenant_id, project_id) REFERENCES canteiro.projects(tenant_id, id),
    FOREIGN KEY (tenant_id, project_id, revision) REFERENCES canteiro.project_scope_revisions(tenant_id, project_id, number),
    FOREIGN KEY (tenant_id, deliverable_id) REFERENCES canteiro.project_deliverables(tenant_id, id)
);

-- Projeto: identidade e código permanentes, versão de um em um, situação só avança e
-- encerrado é final.
CREATE FUNCTION canteiro.protect_project_change() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE before JSONB := to_jsonb(OLD); after JSONB := to_jsonb(NEW);
BEGIN
    IF before->>'tenant_id' IS DISTINCT FROM after->>'tenant_id' OR before->>'id' IS DISTINCT FROM after->>'id'
       OR before->>'created_by' IS DISTINCT FROM after->>'created_by' OR before->>'created_at' IS DISTINCT FROM after->>'created_at'
       OR (after->>'version')::BIGINT IS DISTINCT FROM (before->>'version')::BIGINT + 1
       OR (TG_TABLE_NAME IN ('projects','project_deliverables') AND before->>'code' IS DISTINCT FROM after->>'code')
       OR (TG_TABLE_NAME IN ('project_deliverables','project_stakeholders') AND before->>'project_id' IS DISTINCT FROM after->>'project_id') THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Alteração do projeto fora das regras de identidade e versão.';
    END IF;
    IF TG_TABLE_NAME = 'projects' AND (OLD.status = 'closed'
       OR (OLD.status = 'executing' AND NEW.status = 'drafting')) THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Projeto encerrado não muda e a execução não volta à elaboração.';
    END IF;
    IF TG_TABLE_NAME = 'project_deliverables' AND OLD.status IS DISTINCT FROM NEW.status AND NOT (
        (OLD.status = 'planned' AND NEW.status IN ('in_progress','delivered','cancelled'))
        OR (OLD.status = 'in_progress' AND NEW.status IN ('delivered','cancelled'))
        OR (OLD.status = 'delivered' AND NEW.status IN ('accepted','in_progress'))) THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Mudança de situação da entrega fora da sequência permitida.';
    END IF;
    IF TG_TABLE_NAME = 'project_deliverables' AND OLD.status IN ('accepted','cancelled') THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Entrega aceita ou cancelada não muda.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.protect_project_change() FROM PUBLIC;
DO $$
DECLARE t TEXT;
BEGIN
    FOREACH t IN ARRAY ARRAY['projects','project_deliverables','project_stakeholders'] LOOP
        EXECUTE format('CREATE TRIGGER %I BEFORE UPDATE ON canteiro.%I FOR EACH ROW EXECUTE FUNCTION canteiro.protect_project_change()', t || '_identity', t);
    END LOOP;
END $$;

-- Revisão: identidade permanente; rascunho só vira aprovado (com o mesmo conteúdo) ou
-- descartado; aprovada só vira substituída; substituída e descartada são finais.
CREATE FUNCTION canteiro.protect_scope_revision() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE fixed TEXT[] := ARRAY['tenant_id','project_id','number','id','based_on','created_by','created_at'];
        content TEXT[] := ARRAY['scope_text','exclusions','change_reason','editors'];
        k TEXT;
BEGIN
    FOREACH k IN ARRAY fixed LOOP
        IF to_jsonb(OLD)->k IS DISTINCT FROM to_jsonb(NEW)->k THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'A identidade da revisão de escopo é permanente.';
        END IF;
    END LOOP;
    IF NEW.version <> OLD.version + 1 THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'A versão da revisão avança de uma em uma.';
    END IF;
    IF OLD.status <> 'draft' OR NEW.status <> 'draft' THEN
        FOREACH k IN ARRAY content LOOP
            IF to_jsonb(OLD)->k IS DISTINCT FROM to_jsonb(NEW)->k THEN
                RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Revisão de escopo aprovada não muda; crie uma nova revisão.';
            END IF;
        END LOOP;
    END IF;
    IF NOT ((OLD.status = 'draft' AND NEW.status IN ('draft','approved','discarded'))
            OR (OLD.status = 'approved' AND NEW.status = 'superseded')) THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Revisão de escopo aprovada não muda; crie uma nova revisão.';
    END IF;
    IF OLD.status = 'approved' AND (to_jsonb(NEW) - 'status' - 'version' - 'updated_by' - 'updated_at')
        IS DISTINCT FROM (to_jsonb(OLD) - 'status' - 'version' - 'updated_by' - 'updated_at') THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Revisão de escopo aprovada não muda; crie uma nova revisão.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.protect_scope_revision() FROM PUBLIC;
CREATE TRIGGER protect_scope_revision BEFORE UPDATE ON canteiro.project_scope_revisions
    FOR EACH ROW EXECUTE FUNCTION canteiro.protect_scope_revision();

-- Aprovação (defesa em profundidade da tela e do servidor): escopo descrito, ao menos uma
-- entrega, toda entrega com responsável e critério de aceite, motivo quando substitui
-- outra revisão, e entrega aceita ou aguardando aceite igual à da revisão vigente.
CREATE FUNCTION canteiro.check_scope_approval() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE previous INTEGER;
BEGIN
    IF NOT (OLD.status = 'draft' AND NEW.status = 'approved') THEN
        RETURN NULL;
    END IF;
    -- Revisão aprovada anterior (já substituída nesta transação).
    SELECT max(r.number) INTO previous FROM canteiro.project_scope_revisions r
        WHERE r.tenant_id = NEW.tenant_id AND r.project_id = NEW.project_id
          AND r.status IN ('approved','superseded') AND r.number <> NEW.number;
    IF char_length(btrim(NEW.scope_text)) < 2
       OR NOT EXISTS (SELECT 1 FROM canteiro.project_revision_deliverables d
            WHERE d.tenant_id = NEW.tenant_id AND d.project_id = NEW.project_id AND d.revision = NEW.number)
       OR EXISTS (SELECT 1 FROM canteiro.project_revision_deliverables d
            WHERE d.tenant_id = NEW.tenant_id AND d.project_id = NEW.project_id AND d.revision = NEW.number
              AND (num_nonnulls(d.responsible_member_id, d.responsible_professional_id) = 0
                   OR NOT EXISTS (SELECT 1 FROM canteiro.project_revision_criteria c
                        WHERE c.tenant_id = d.tenant_id AND c.project_id = d.project_id AND c.revision = d.revision AND c.code = d.code)))
       OR (NEW.based_on IS NOT NULL AND char_length(btrim(NEW.change_reason)) < 5)
       OR NEW.based_on IS DISTINCT FROM previous THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A revisão não pode ser aprovada: toda entrega precisa de responsável e de ao menos um critério de aceite.';
    END IF;
    -- Entrega aceita, entregue ou cancelada fica igual à revisão vigente (ou fora, se cancelada).
    IF EXISTS (SELECT 1 FROM canteiro.project_deliverables s
        WHERE s.tenant_id = NEW.tenant_id AND s.project_id = NEW.project_id AND s.status IN ('accepted','delivered')
          AND (
            (SELECT to_jsonb(x) - 'revision' - 'position' - 'created_by' FROM canteiro.project_revision_deliverables x
              WHERE x.tenant_id = s.tenant_id AND x.project_id = s.project_id AND x.revision = NEW.number AND x.code = s.code)
            IS DISTINCT FROM
            (SELECT to_jsonb(x) - 'revision' - 'position' - 'created_by' FROM canteiro.project_revision_deliverables x
              WHERE x.tenant_id = s.tenant_id AND x.project_id = s.project_id AND x.revision = previous AND x.code = s.code)
            OR (SELECT array_agg(c.text ORDER BY c.position) FROM canteiro.project_revision_criteria c
              WHERE c.tenant_id = s.tenant_id AND c.project_id = s.project_id AND c.revision = NEW.number AND c.code = s.code)
            IS DISTINCT FROM
            (SELECT array_agg(c.text ORDER BY c.position) FROM canteiro.project_revision_criteria c
              WHERE c.tenant_id = s.tenant_id AND c.project_id = s.project_id AND c.revision = previous AND c.code = s.code)))
       OR EXISTS (SELECT 1 FROM canteiro.project_deliverables s
        JOIN canteiro.project_revision_deliverables x ON x.tenant_id = s.tenant_id AND x.project_id = s.project_id
             AND x.revision = NEW.number AND x.code = s.code
        WHERE s.tenant_id = NEW.tenant_id AND s.project_id = NEW.project_id AND s.status = 'cancelled') THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Entrega aceita ou aguardando aceite não muda nem sai do escopo; entrega cancelada não volta com o mesmo código.';
    END IF;
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION canteiro.check_scope_approval() FROM PUBLIC;
CREATE CONSTRAINT TRIGGER check_scope_approval AFTER UPDATE ON canteiro.project_scope_revisions
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION canteiro.check_scope_approval();

-- Decisões são permanentes; cadastros do projeto não são excluídos.
DO $$
DECLARE t TEXT;
BEGIN
    FOREACH t IN ARRAY ARRAY['project_deliverable_decisions','project_decisions'] LOOP
        EXECUTE format('CREATE TRIGGER %I BEFORE UPDATE OR DELETE ON canteiro.%I FOR EACH ROW EXECUTE FUNCTION canteiro.reject_history_change()', t || '_immutable', t);
        EXECUTE format('CREATE TRIGGER %I BEFORE TRUNCATE ON canteiro.%I FOR EACH STATEMENT EXECUTE FUNCTION canteiro.reject_history_change()', t || '_no_truncate', t);
    END LOOP;
    FOREACH t IN ARRAY ARRAY['projects','project_scope_revisions','project_deliverables','project_stakeholders'] LOOP
        EXECUTE format('CREATE TRIGGER %I BEFORE DELETE ON canteiro.%I FOR EACH ROW EXECUTE FUNCTION canteiro.reject_party_delete()', t || '_no_delete', t);
        EXECUTE format('CREATE TRIGGER %I BEFORE TRUNCATE ON canteiro.%I FOR EACH STATEMENT EXECUTE FUNCTION canteiro.reject_party_delete()', t || '_no_truncate', t);
    END LOOP;
END $$;

-- Isolamento por empresa e autoria pela pessoa da transação.
DO $$
DECLARE t TEXT;
BEGIN
    FOREACH t IN ARRAY ARRAY['projects','project_scope_revisions','project_milestones','project_revision_deliverables',
        'project_revision_criteria','project_deliverables','project_deliverable_decisions','project_stakeholders',
        'project_decisions'] LOOP
        EXECUTE format('ALTER TABLE canteiro.%I ENABLE ROW LEVEL SECURITY', t);
        EXECUTE format('ALTER TABLE canteiro.%I FORCE ROW LEVEL SECURITY', t);
        EXECUTE format('CREATE POLICY tenant_isolation ON canteiro.%I USING (tenant_id = NULLIF(current_setting(''canteiro.tenant_id'', true), '''')::UUID) WITH CHECK (tenant_id = NULLIF(current_setting(''canteiro.tenant_id'', true), '''')::UUID)', t);
        EXECUTE format('CREATE POLICY author_insert ON canteiro.%I AS RESTRICTIVE FOR INSERT WITH CHECK (created_by = NULLIF(current_setting(''canteiro.actor_id'', true), '''')::UUID)', t);
        EXECUTE format('REVOKE ALL ON canteiro.%I FROM PUBLIC', t);
    END LOOP;
    FOREACH t IN ARRAY ARRAY['projects','project_scope_revisions','project_deliverables','project_stakeholders'] LOOP
        EXECUTE format('CREATE POLICY author_update ON canteiro.%I AS RESTRICTIVE FOR UPDATE USING (true) WITH CHECK (updated_by = NULLIF(current_setting(''canteiro.actor_id'', true), '''')::UUID)', t);
    END LOOP;
END $$;
-- Aprovação e descarte pela pessoa da transação.
CREATE POLICY approver_is_actor ON canteiro.project_scope_revisions AS RESTRICTIVE FOR UPDATE USING (true)
    WITH CHECK ((approved_by IS NULL OR status <> 'approved' OR approved_by = NULLIF(current_setting('canteiro.actor_id', true), '')::UUID)
        AND (discarded_by IS NULL OR status <> 'discarded' OR discarded_by = NULLIF(current_setting('canteiro.actor_id', true), '')::UUID));
