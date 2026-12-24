-- Orçamentos, variações e estrutura de serviços (issue 18; decisão 0016).
-- A aplicação autoriza, valida e calcula; o banco repete, contra instruções diretas do
-- papel de execução:
-- 1. o orçamento é a referência de acesso de orçamento (pai: contrato) e só o
--    administrador o cria, com gestores e grupos de serviço;
-- 2. variação por obra do contrato (a obra-mãe do contrato ou obra vinculada a ele), uma
--    por obra; etapas da mesma obra são grupos da planilha, não variações;
-- 3. planilha, cronograma e versão da revisão só mudam por gestor ativo com vínculo de
--    edição vigente no orçamento, com a reserva de edição vigente da revisão em nome
--    próprio, revisão em conferência e sem contrato; cada mudança avança a versão da
--    revisão na mesma transação;
-- 4. estrutura grupo > etapa > subetapa na mesma revisão; grupo com grupo de serviço;
-- 5. total da linha = trunc(quantidade × preço, 2); código, unidade e origem não mudam;
--    exclusão é lógica: linhas e nós nunca são apagados;
-- 6. percentuais do cronograma de 0 a 100 com até 2 casas; calendário civil só com
--    justificativa.

-- Pessoa da transação.
CREATE FUNCTION canteiro.budget_actor() RETURNS UUID LANGUAGE sql STABLE
    SET search_path = pg_catalog AS $$
    SELECT NULLIF(current_setting('canteiro.actor_id', true), '')::UUID
$$;
REVOKE ALL ON FUNCTION canteiro.budget_actor() FROM PUBLIC;

-- Vínculo vigente da pessoa da transação, na referência exata, com o ato. Delegação vale
-- só com a origem vigente e com o mesmo ato. Vínculo da empresa vigente.
CREATE FUNCTION canteiro.budget_grant(p_scope UUID, p_action TEXT) RETURNS boolean LANGUAGE sql STABLE
    SET search_path = pg_catalog AS $$
    SELECT EXISTS (
        SELECT 1 FROM canteiro.access_grants g
        JOIN canteiro.organization_members m ON m.tenant_id = g.tenant_id AND m.user_id = g.user_id
        LEFT JOIN canteiro.access_grants s ON s.tenant_id = g.tenant_id AND s.id = g.source_grant_id
        WHERE g.tenant_id = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID
          AND g.user_id = canteiro.budget_actor() AND g.scope_id = p_scope
          AND p_action = ANY(g.actions) AND g.revoked_at IS NULL
          AND g.valid_from <= clock_timestamp() AND (g.valid_until IS NULL OR g.valid_until > clock_timestamp())
          AND m.active AND (m.valid_until IS NULL OR m.valid_until > clock_timestamp())
          AND (g.source_grant_id IS NULL OR (s.revoked_at IS NULL AND s.valid_from <= clock_timestamp()
               AND (s.valid_until IS NULL OR s.valid_until > clock_timestamp()) AND p_action = ANY(s.actions))))
$$;
REVOKE ALL ON FUNCTION canteiro.budget_grant(UUID, TEXT) FROM PUBLIC;

CREATE TABLE canteiro.budget_service_groups (
    tenant_id UUID NOT NULL REFERENCES canteiro.organizations(tenant_id),
    id UUID NOT NULL,
    code TEXT NOT NULL CHECK (code ~ '^[0-9A-Z._-]{1,20}$'),
    name TEXT NOT NULL CHECK (char_length(btrim(name)) BETWEEN 2 AND 120 AND name !~ '[[:cntrl:]]'),
    active BOOLEAN NOT NULL DEFAULT true,
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    CONSTRAINT budget_service_groups_code UNIQUE (tenant_id, code)
);

CREATE TABLE canteiro.budgets (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    contract_scope_id UUID NOT NULL,
    nature TEXT NOT NULL CHECK (nature IN ('work','project','maintenance','services')),
    title TEXT NOT NULL CHECK (char_length(btrim(title)) BETWEEN 2 AND 160 AND title !~ '[[:cntrl:]]'),
    technical_professional_id UUID,
    version BIGINT NOT NULL DEFAULT 1 CHECK (version > 0),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    updated_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, id) REFERENCES canteiro.access_scopes(tenant_id, id),
    FOREIGN KEY (tenant_id, contract_scope_id) REFERENCES canteiro.access_scopes(tenant_id, id),
    FOREIGN KEY (tenant_id, technical_professional_id) REFERENCES canteiro.professionals(tenant_id, id)
);

CREATE TABLE canteiro.budget_managers (
    tenant_id UUID NOT NULL,
    budget_id UUID NOT NULL,
    user_id UUID NOT NULL,
    added_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    added_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    inactivated_by UUID REFERENCES canteiro_auth.users(id),
    inactivated_at TIMESTAMPTZ,
    reason TEXT CHECK (reason IS NULL OR (char_length(btrim(reason)) BETWEEN 3 AND 200 AND reason !~ '[[:cntrl:]]')),
    PRIMARY KEY (tenant_id, budget_id, user_id, added_at),
    FOREIGN KEY (tenant_id, budget_id) REFERENCES canteiro.budgets(tenant_id, id),
    FOREIGN KEY (tenant_id, user_id) REFERENCES canteiro.organization_members(tenant_id, user_id),
    CHECK ((inactivated_at IS NULL) = (inactivated_by IS NULL) AND (inactivated_at IS NULL) = (reason IS NULL))
);
CREATE UNIQUE INDEX budget_managers_active ON canteiro.budget_managers(tenant_id, budget_id, user_id)
    WHERE inactivated_at IS NULL;

-- Gestor ativo com vínculo de edição vigente no orçamento.
CREATE FUNCTION canteiro.budget_editor(p_budget UUID) RETURNS boolean LANGUAGE sql STABLE
    SET search_path = pg_catalog AS $$
    SELECT canteiro.budget_grant(p_budget, 'edit_budget') AND EXISTS (
        SELECT 1 FROM canteiro.budget_managers g
        WHERE g.tenant_id = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID
          AND g.budget_id = p_budget AND g.user_id = canteiro.budget_actor() AND g.inactivated_at IS NULL)
$$;
REVOKE ALL ON FUNCTION canteiro.budget_editor(UUID) FROM PUBLIC;

CREATE TABLE canteiro.budget_variations (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    budget_id UUID NOT NULL,
    work_id UUID NOT NULL,
    name TEXT NOT NULL CHECK (char_length(btrim(name)) BETWEEN 2 AND 120 AND name !~ '[[:cntrl:]]'),
    position INTEGER NOT NULL CHECK (position BETWEEN 1 AND 200),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, budget_id) REFERENCES canteiro.budgets(tenant_id, id),
    FOREIGN KEY (tenant_id, work_id) REFERENCES canteiro.access_scopes(tenant_id, id),
    CONSTRAINT budget_variations_work UNIQUE (tenant_id, budget_id, work_id),
    CONSTRAINT budget_variations_position UNIQUE (tenant_id, budget_id, position)
);

CREATE TABLE canteiro.budget_revisions (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    budget_id UUID NOT NULL,
    variation_id UUID NOT NULL,
    sequence INTEGER NOT NULL CHECK (sequence > 0),
    state TEXT NOT NULL DEFAULT 'in_review' CHECK (state IN ('in_review','finalized','approved')),
    contract_linked BOOLEAN NOT NULL DEFAULT false,
    version BIGINT NOT NULL DEFAULT 1 CHECK (version > 0),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    updated_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, budget_id) REFERENCES canteiro.budgets(tenant_id, id),
    FOREIGN KEY (tenant_id, variation_id) REFERENCES canteiro.budget_variations(tenant_id, id),
    CONSTRAINT budget_revisions_sequence UNIQUE (tenant_id, variation_id, sequence)
);

-- A revisão aceita mudança agora: em conferência, sem contrato, pessoa gestora com
-- vínculo de edição e reserva de edição vigente da revisão em nome próprio.
CREATE FUNCTION canteiro.budget_sheet_writable(p_revision UUID) RETURNS boolean LANGUAGE sql STABLE
    SET search_path = pg_catalog AS $$
    SELECT EXISTS (
        SELECT 1 FROM canteiro.budget_revisions r
        JOIN canteiro.edit_allocations a ON a.tenant_id = r.tenant_id AND a.entity_type = 'budget_revision' AND a.entity_id = r.id
        WHERE r.tenant_id = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID
          AND r.id = p_revision AND r.state = 'in_review' AND NOT r.contract_linked
          AND a.holder_id = canteiro.budget_actor() AND a.expires_at > clock_timestamp()
          AND canteiro.budget_editor(r.budget_id))
$$;
REVOKE ALL ON FUNCTION canteiro.budget_sheet_writable(UUID) FROM PUBLIC;

CREATE TABLE canteiro.budget_nodes (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    revision_id UUID NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('group','stage','substage')),
    parent_id UUID,
    position INTEGER NOT NULL CHECK (position BETWEEN 1 AND 1000000),
    service_group_id UUID,
    title TEXT NOT NULL CHECK (char_length(btrim(title)) BETWEEN 1 AND 200 AND title !~ '[[:cntrl:]]'),
    removed_at TIMESTAMPTZ,
    removed_by UUID REFERENCES canteiro_auth.users(id),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, revision_id) REFERENCES canteiro.budget_revisions(tenant_id, id),
    FOREIGN KEY (tenant_id, parent_id) REFERENCES canteiro.budget_nodes(tenant_id, id),
    FOREIGN KEY (tenant_id, service_group_id) REFERENCES canteiro.budget_service_groups(tenant_id, id),
    CHECK ((kind = 'group') = (parent_id IS NULL)),
    CHECK ((kind = 'group') = (service_group_id IS NOT NULL)),
    CHECK (parent_id IS NULL OR parent_id <> id),
    CHECK ((removed_at IS NULL) = (removed_by IS NULL))
);
CREATE INDEX budget_nodes_revision ON canteiro.budget_nodes(tenant_id, revision_id, parent_id);

CREATE TABLE canteiro.budget_items (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    revision_id UUID NOT NULL,
    node_id UUID NOT NULL,
    position INTEGER NOT NULL CHECK (position BETWEEN 1 AND 1000000),
    code TEXT NOT NULL CHECK (char_length(btrim(code)) BETWEEN 1 AND 40 AND code !~ '[[:cntrl:]]'),
    description TEXT NOT NULL CHECK (char_length(btrim(description)) BETWEEN 2 AND 500 AND description !~ '[[:cntrl:]]'),
    unit TEXT NOT NULL CHECK (unit IN ('un','m','m²','m³','kg','t','L','h','mês','km','t·km','m³·km')),
    quantity NUMERIC NOT NULL CHECK (quantity >= 0 AND quantity < 100000000000000 AND scale(quantity) <= 6),
    unit_price NUMERIC NOT NULL CHECK (unit_price >= 0 AND unit_price < 100000000000000 AND scale(unit_price) <= 6),
    line_total NUMERIC NOT NULL CHECK (line_total = trunc(quantity * unit_price, 2) AND scale(line_total) <= 2),
    origin_kind TEXT NOT NULL CHECK (origin_kind IN ('manual','catalog','copy')),
    origin_edition_id UUID,
    origin_item_id UUID,
    origin_revision_id UUID,
    removed_at TIMESTAMPTZ,
    removed_by UUID REFERENCES canteiro_auth.users(id),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, revision_id) REFERENCES canteiro.budget_revisions(tenant_id, id),
    FOREIGN KEY (tenant_id, node_id) REFERENCES canteiro.budget_nodes(tenant_id, id),
    FOREIGN KEY (tenant_id, origin_edition_id) REFERENCES canteiro.catalog_editions(tenant_id, id),
    FOREIGN KEY (tenant_id, origin_item_id) REFERENCES canteiro.budget_items(tenant_id, id),
    FOREIGN KEY (tenant_id, origin_revision_id) REFERENCES canteiro.budget_revisions(tenant_id, id),
    CHECK ((origin_kind = 'catalog') = (origin_edition_id IS NOT NULL)),
    CHECK ((origin_kind = 'copy') = (origin_item_id IS NOT NULL AND origin_revision_id IS NOT NULL)),
    CHECK ((removed_at IS NULL) = (removed_by IS NULL))
);
CREATE INDEX budget_items_revision ON canteiro.budget_items(tenant_id, revision_id, node_id, position);
CREATE INDEX budget_items_origin ON canteiro.budget_items(tenant_id, origin_item_id) WHERE origin_item_id IS NOT NULL;

-- Registro de cada operação da planilha, para desfazer. Só a marca de desfeita muda.
CREATE TABLE canteiro.budget_operations (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    revision_id UUID NOT NULL,
    kind TEXT NOT NULL CHECK (kind ~ '^[a-z_]{2,30}$'),
    summary TEXT NOT NULL CHECK (char_length(summary) BETWEEN 2 AND 300),
    actor_id UUID NOT NULL REFERENCES canteiro_auth.users(id),
    from_version BIGINT NOT NULL CHECK (from_version > 0),
    to_version BIGINT NOT NULL CHECK (to_version = from_version + 1),
    inverse JSONB NOT NULL,
    undone_by UUID,
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, revision_id) REFERENCES canteiro.budget_revisions(tenant_id, id),
    FOREIGN KEY (tenant_id, undone_by) REFERENCES canteiro.budget_operations(tenant_id, id),
    CONSTRAINT budget_operations_version UNIQUE (tenant_id, revision_id, to_version)
);

CREATE TABLE canteiro.budget_schedules (
    tenant_id UUID NOT NULL,
    revision_id UUID NOT NULL,
    start_date DATE NOT NULL,
    duration_days INTEGER NOT NULL CHECK (duration_days BETWEEN 1 AND 3660),
    calendar_policy TEXT NOT NULL DEFAULT 'DIAS_FIXOS_SICOP' CHECK (calendar_policy IN ('DIAS_FIXOS_SICOP','CALENDARIO_CIVIL')),
    civil_reason TEXT CHECK (civil_reason IS NULL OR (char_length(btrim(civil_reason)) BETWEEN 20 AND 500 AND civil_reason !~ '[[:cntrl:]]')),
    updated_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, revision_id),
    FOREIGN KEY (tenant_id, revision_id) REFERENCES canteiro.budget_revisions(tenant_id, id),
    CHECK ((calendar_policy = 'CALENDARIO_CIVIL') = (civil_reason IS NOT NULL))
);

CREATE TABLE canteiro.budget_schedule_periods (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    revision_id UUID NOT NULL,
    position INTEGER NOT NULL CHECK (position BETWEEN 1 AND 200),
    start_date DATE NOT NULL,
    end_date DATE NOT NULL,
    days INTEGER NOT NULL CHECK (days > 0),
    residual BOOLEAN NOT NULL,
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, revision_id) REFERENCES canteiro.budget_schedules(tenant_id, revision_id),
    CONSTRAINT budget_schedule_periods_position UNIQUE (tenant_id, revision_id, position),
    CHECK (end_date > start_date AND days = end_date - start_date)
);

CREATE TABLE canteiro.budget_schedule_cells (
    tenant_id UUID NOT NULL,
    revision_id UUID NOT NULL,
    group_id UUID NOT NULL,
    period_id UUID NOT NULL,
    percent NUMERIC NOT NULL CHECK (percent >= 0 AND percent <= 100 AND scale(percent) <= 2),
    PRIMARY KEY (tenant_id, group_id, period_id),
    FOREIGN KEY (tenant_id, revision_id) REFERENCES canteiro.budget_revisions(tenant_id, id),
    FOREIGN KEY (tenant_id, group_id) REFERENCES canteiro.budget_nodes(tenant_id, id),
    FOREIGN KEY (tenant_id, period_id) REFERENCES canteiro.budget_schedule_periods(tenant_id, id)
);

-- Orçamento e revisão escolhidos por pessoa (ORC02). Só preferência, nunca autorização.
CREATE TABLE canteiro.budget_selections (
    tenant_id UUID NOT NULL,
    user_id UUID NOT NULL,
    budget_id UUID NOT NULL,
    revision_id UUID NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, user_id),
    FOREIGN KEY (tenant_id, user_id) REFERENCES canteiro.organization_members(tenant_id, user_id),
    FOREIGN KEY (tenant_id, budget_id) REFERENCES canteiro.budgets(tenant_id, id),
    FOREIGN KEY (tenant_id, revision_id) REFERENCES canteiro.budget_revisions(tenant_id, id)
);

-- 1. Orçamento: referência de orçamento cujo pai é o contrato; criado pelo administrador.
--    Cabeçalho alterado por gestor com vínculo de edição; criação e autoria não mudam.
CREATE FUNCTION canteiro.guard_budget() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    IF TG_OP = 'INSERT' THEN
        IF NOT canteiro.actor_is_admin() OR NEW.created_by IS DISTINCT FROM canteiro.budget_actor()
           OR NEW.updated_by IS DISTINCT FROM NEW.created_by THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Só o administrador da empresa cria orçamentos, em nome próprio.';
        END IF;
        IF NEW.version <> 1 OR NOT EXISTS (SELECT 1 FROM canteiro.access_scopes s
            WHERE s.tenant_id = NEW.tenant_id AND s.id = NEW.id AND s.kind = 'budget' AND s.parent_id = NEW.contract_scope_id) THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'O orçamento usa uma referência de orçamento cujo contrato é o informado.';
        END IF;
        RETURN NEW;
    END IF;
    IF NEW.tenant_id IS DISTINCT FROM OLD.tenant_id OR NEW.id IS DISTINCT FROM OLD.id
       OR NEW.contract_scope_id IS DISTINCT FROM OLD.contract_scope_id OR NEW.created_by IS DISTINCT FROM OLD.created_by
       OR NEW.created_at IS DISTINCT FROM OLD.created_at THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Referência, contrato e autoria do orçamento não mudam.';
    END IF;
    IF NEW.version <> OLD.version + 1 OR NEW.updated_by IS DISTINCT FROM canteiro.budget_actor()
       OR NOT canteiro.budget_editor(NEW.id) THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Cabeçalho alterado só por gestor com vínculo de edição, avançando a versão.';
    END IF;
    IF NEW.technical_professional_id IS NOT NULL AND NEW.technical_professional_id IS DISTINCT FROM OLD.technical_professional_id
       AND NOT EXISTS (SELECT 1 FROM canteiro.professionals p WHERE p.tenant_id = NEW.tenant_id
           AND p.id = NEW.technical_professional_id AND p.status = 'active') THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'O responsável técnico é um profissional ativo da empresa.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_budget() FROM PUBLIC;
CREATE TRIGGER guard_budget BEFORE INSERT OR UPDATE ON canteiro.budgets
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_budget();

-- Gestores e grupos de serviço: só o administrador. Gestor precisa do vínculo de edição
-- vigente no orçamento ao ser incluído; inativar só registra quem, quando e por quê.
CREATE FUNCTION canteiro.guard_budget_manager() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    IF NOT canteiro.actor_is_admin() THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Só o administrador da empresa altera gestores do orçamento.';
    END IF;
    IF TG_OP = 'INSERT' THEN
        IF NEW.added_by IS DISTINCT FROM canteiro.budget_actor() OR NEW.inactivated_at IS NOT NULL THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Gestor incluído ativo, em nome de quem inclui.';
        END IF;
        IF NOT EXISTS (SELECT 1 FROM canteiro.access_grants g
            JOIN canteiro.organization_members m ON m.tenant_id = g.tenant_id AND m.user_id = g.user_id
            WHERE g.tenant_id = NEW.tenant_id AND g.user_id = NEW.user_id AND g.scope_id = NEW.budget_id
              AND 'edit_budget' = ANY(g.actions) AND g.revoked_at IS NULL AND g.valid_from <= clock_timestamp()
              AND (g.valid_until IS NULL OR g.valid_until > clock_timestamp())
              AND m.active AND (m.valid_until IS NULL OR m.valid_until > clock_timestamp())) THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'O gestor precisa de vínculo de edição vigente neste orçamento.';
        END IF;
        RETURN NEW;
    END IF;
    IF OLD.inactivated_at IS NOT NULL OR NEW.inactivated_by IS DISTINCT FROM canteiro.budget_actor()
       OR NEW.tenant_id IS DISTINCT FROM OLD.tenant_id OR NEW.budget_id IS DISTINCT FROM OLD.budget_id
       OR NEW.user_id IS DISTINCT FROM OLD.user_id OR NEW.added_by IS DISTINCT FROM OLD.added_by
       OR NEW.added_at IS DISTINCT FROM OLD.added_at THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Gestor inativado uma vez, em nome de quem inativa; o registro não muda.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_budget_manager() FROM PUBLIC;
CREATE TRIGGER guard_budget_manager BEFORE INSERT OR UPDATE ON canteiro.budget_managers
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_budget_manager();

CREATE FUNCTION canteiro.guard_budget_service_group() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    IF NOT canteiro.actor_is_admin() OR NEW.created_by IS DISTINCT FROM canteiro.budget_actor() OR NOT NEW.active THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Só o administrador cadastra grupos de serviço, ativos e em nome próprio.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_budget_service_group() FROM PUBLIC;
CREATE TRIGGER guard_budget_service_group BEFORE INSERT ON canteiro.budget_service_groups
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_budget_service_group();

-- 2. Variação por obra do contrato do orçamento: a obra-mãe do contrato ou obra com
--    vínculo vigente ao contrato. Criada pelo administrador ou por gestor com edição.
CREATE FUNCTION canteiro.guard_budget_variation() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE contract UUID;
BEGIN
    IF NEW.created_by IS DISTINCT FROM canteiro.budget_actor()
       OR NOT (canteiro.actor_is_admin() OR canteiro.budget_editor(NEW.budget_id)) THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Variação incluída pelo administrador ou por gestor com vínculo de edição.';
    END IF;
    SELECT b.contract_scope_id INTO contract FROM canteiro.budgets b WHERE b.tenant_id = NEW.tenant_id AND b.id = NEW.budget_id;
    IF NOT EXISTS (SELECT 1 FROM canteiro.access_scopes c WHERE c.tenant_id = NEW.tenant_id AND c.id = contract AND c.parent_id = NEW.work_id)
       AND NOT EXISTS (SELECT 1 FROM canteiro.work_links l WHERE l.tenant_id = NEW.tenant_id AND l.work_id = NEW.work_id
           AND l.kind = 'contract' AND l.target_id = contract AND l.ended_at IS NULL) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A variação é de uma obra do contrato do orçamento.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_budget_variation() FROM PUBLIC;
CREATE TRIGGER guard_budget_variation BEFORE INSERT ON canteiro.budget_variations
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_budget_variation();

-- 3. Revisão: nasce em conferência na versão 1, como primeira da variação (novas
--    revisões ficam para a issue 20). Depois, só a versão avança, de um em um, por quem
--    pode escrever na planilha. Situação e vínculo de contrato não mudam nesta etapa.
CREATE FUNCTION canteiro.guard_budget_revision() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    IF TG_OP = 'INSERT' THEN
        IF NEW.created_by IS DISTINCT FROM canteiro.budget_actor() OR NEW.updated_by IS DISTINCT FROM NEW.created_by
           OR NOT (canteiro.actor_is_admin() OR canteiro.budget_editor(NEW.budget_id)) THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Revisão incluída pelo administrador ou por gestor com vínculo de edição.';
        END IF;
        IF NEW.state <> 'in_review' OR NEW.contract_linked OR NEW.version <> 1 OR NEW.sequence <> 1
           OR NOT EXISTS (SELECT 1 FROM canteiro.budget_variations v WHERE v.tenant_id = NEW.tenant_id
               AND v.id = NEW.variation_id AND v.budget_id = NEW.budget_id) THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A revisão nasce em conferência, como primeira da variação do mesmo orçamento.';
        END IF;
        RETURN NEW;
    END IF;
    IF NEW.tenant_id IS DISTINCT FROM OLD.tenant_id OR NEW.id IS DISTINCT FROM OLD.id
       OR NEW.budget_id IS DISTINCT FROM OLD.budget_id OR NEW.variation_id IS DISTINCT FROM OLD.variation_id
       OR NEW.sequence IS DISTINCT FROM OLD.sequence OR NEW.state IS DISTINCT FROM OLD.state
       OR NEW.contract_linked IS DISTINCT FROM OLD.contract_linked OR NEW.created_by IS DISTINCT FROM OLD.created_by
       OR NEW.created_at IS DISTINCT FROM OLD.created_at THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Situação, sequência e vínculo de contrato da revisão não mudam nesta etapa.';
    END IF;
    IF NEW.version <> OLD.version + 1 OR NEW.updated_by IS DISTINCT FROM canteiro.budget_actor()
       OR NOT canteiro.budget_sheet_writable(NEW.id) THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'A revisão só muda com a reserva de edição vigente de gestor com vínculo de edição.';
    END IF;
    -- Marca da transação que avançou a versão, conferida ao fim pela planilha. O horário
    -- de início da transação vale também dentro de pontos de salvamento.
    NEW.updated_at := now();
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_budget_revision() FROM PUBLIC;
CREATE TRIGGER guard_budget_revision BEFORE INSERT OR UPDATE ON canteiro.budget_revisions
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_budget_revision();

-- Planilha e cronograma: qualquer inclusão, alteração ou remoção exige a revisão
-- gravável agora e o avanço da versão da revisão nesta mesma transação.
CREATE FUNCTION canteiro.guard_budget_sheet() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE revision UUID;
BEGIN
    IF TG_OP = 'DELETE' THEN revision := OLD.revision_id; ELSE revision := NEW.revision_id; END IF;
    IF TG_OP = 'UPDATE' AND NEW.revision_id IS DISTINCT FROM OLD.revision_id THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A linha não muda de revisão.';
    END IF;
    IF NOT canteiro.budget_sheet_writable(revision) THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'A planilha só muda com a reserva de edição vigente de gestor com vínculo de edição, em revisão em conferência.';
    END IF;
    IF TG_OP = 'DELETE' THEN RETURN OLD; END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_budget_sheet() FROM PUBLIC;

CREATE FUNCTION canteiro.budget_revision_advanced() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE revision UUID; advanced BOOLEAN;
BEGIN
    IF TG_OP = 'DELETE' THEN revision := OLD.revision_id; ELSE revision := NEW.revision_id; END IF;
    SELECT r.updated_at = now() AND r.updated_by = canteiro.budget_actor() INTO advanced
        FROM canteiro.budget_revisions r
        WHERE r.tenant_id = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID AND r.id = revision;
    IF advanced IS NOT TRUE THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Mudança na planilha avança a versão da revisão na mesma transação.';
    END IF;
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION canteiro.budget_revision_advanced() FROM PUBLIC;

DO $$
DECLARE t TEXT;
BEGIN
    FOREACH t IN ARRAY ARRAY['budget_nodes','budget_items','budget_schedules','budget_schedule_periods','budget_schedule_cells','budget_operations'] LOOP
        EXECUTE format('CREATE TRIGGER %I BEFORE INSERT OR UPDATE OR DELETE ON canteiro.%I FOR EACH ROW EXECUTE FUNCTION canteiro.guard_budget_sheet()', t || '_writable', t);
        EXECUTE format('CREATE CONSTRAINT TRIGGER %I AFTER INSERT OR UPDATE OR DELETE ON canteiro.%I DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION canteiro.budget_revision_advanced()', t || '_advanced', t);
    END LOOP;
END $$;

-- 4. Estrutura: pai vivo na mesma revisão, etapa em grupo e subetapa em etapa; tipo,
--    revisão e grupo de serviço não mudam; grupo de serviço ativo ao criar.
CREATE FUNCTION canteiro.guard_budget_node() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE parent RECORD;
BEGIN
    IF TG_OP = 'UPDATE' AND (NEW.kind IS DISTINCT FROM OLD.kind OR NEW.service_group_id IS DISTINCT FROM OLD.service_group_id
       OR NEW.created_by IS DISTINCT FROM OLD.created_by OR NEW.created_at IS DISTINCT FROM OLD.created_at
       OR (OLD.removed_at IS NOT NULL AND NEW.removed_at IS NOT NULL AND NEW.removed_at IS DISTINCT FROM OLD.removed_at)) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Tipo, grupo de serviço e autoria do nível não mudam.';
    END IF;
    IF TG_OP = 'INSERT' THEN
        IF NEW.created_by IS DISTINCT FROM canteiro.budget_actor() OR NEW.removed_at IS NOT NULL THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Nível incluído ativo, em nome de quem inclui.';
        END IF;
        IF NEW.kind = 'group' AND NOT EXISTS (SELECT 1 FROM canteiro.budget_service_groups g
            WHERE g.tenant_id = NEW.tenant_id AND g.id = NEW.service_group_id AND g.active) THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'O grupo exige um grupo de serviço ativo.';
        END IF;
    END IF;
    IF NEW.removed_at IS NOT NULL AND NEW.removed_by IS DISTINCT FROM canteiro.budget_actor()
       AND (TG_OP = 'INSERT' OR OLD.removed_at IS NULL) THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'A exclusão registra quem excluiu.';
    END IF;
    IF NEW.kind <> 'group' AND NEW.removed_at IS NULL THEN
        SELECT n.kind, n.revision_id, n.removed_at INTO parent FROM canteiro.budget_nodes n
            WHERE n.tenant_id = NEW.tenant_id AND n.id = NEW.parent_id;
        IF parent.revision_id IS DISTINCT FROM NEW.revision_id OR parent.removed_at IS NOT NULL
           OR parent.kind IS DISTINCT FROM (CASE NEW.kind WHEN 'stage' THEN 'group' ELSE 'stage' END) THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Etapa fica dentro de grupo e subetapa dentro de etapa, ativos e na mesma revisão.';
        END IF;
    END IF;
    IF NEW.removed_at IS NOT NULL AND (TG_OP = 'INSERT' OR OLD.removed_at IS NULL) AND (
        EXISTS (SELECT 1 FROM canteiro.budget_nodes c WHERE c.tenant_id = NEW.tenant_id AND c.parent_id = NEW.id AND c.removed_at IS NULL)
        OR EXISTS (SELECT 1 FROM canteiro.budget_items i WHERE i.tenant_id = NEW.tenant_id AND i.node_id = NEW.id AND i.removed_at IS NULL)) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Só um nível vazio é excluído.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_budget_node() FROM PUBLIC;
CREATE TRIGGER guard_budget_node BEFORE INSERT OR UPDATE ON canteiro.budget_nodes
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_budget_node();

-- 5. Serviço: nível vivo da mesma revisão; código, unidade, origem e autoria não mudam;
--    cópia aponta para uma linha da revisão de origem.
CREATE FUNCTION canteiro.guard_budget_item() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    IF TG_OP = 'UPDATE' AND (NEW.code IS DISTINCT FROM OLD.code OR NEW.unit IS DISTINCT FROM OLD.unit
       OR NEW.origin_kind IS DISTINCT FROM OLD.origin_kind OR NEW.origin_edition_id IS DISTINCT FROM OLD.origin_edition_id
       OR NEW.origin_item_id IS DISTINCT FROM OLD.origin_item_id OR NEW.origin_revision_id IS DISTINCT FROM OLD.origin_revision_id
       OR NEW.created_by IS DISTINCT FROM OLD.created_by OR NEW.created_at IS DISTINCT FROM OLD.created_at) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Código, unidade, origem e autoria do serviço não mudam.';
    END IF;
    IF TG_OP = 'INSERT' THEN
        IF NEW.created_by IS DISTINCT FROM canteiro.budget_actor() OR NEW.removed_at IS NOT NULL THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Serviço incluído ativo, em nome de quem inclui.';
        END IF;
        IF NEW.origin_kind = 'copy' AND NOT EXISTS (SELECT 1 FROM canteiro.budget_items o
            WHERE o.tenant_id = NEW.tenant_id AND o.id = NEW.origin_item_id AND o.revision_id = NEW.origin_revision_id) THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A cópia aponta para o serviço da revisão de origem.';
        END IF;
    END IF;
    IF NEW.removed_at IS NOT NULL AND NEW.removed_by IS DISTINCT FROM canteiro.budget_actor()
       AND (TG_OP = 'INSERT' OR OLD.removed_at IS NULL) THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'A exclusão registra quem excluiu.';
    END IF;
    IF NEW.removed_at IS NULL AND NOT EXISTS (SELECT 1 FROM canteiro.budget_nodes n
        WHERE n.tenant_id = NEW.tenant_id AND n.id = NEW.node_id AND n.revision_id = NEW.revision_id AND n.removed_at IS NULL) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'O serviço fica em grupo, etapa ou subetapa ativo da mesma revisão.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_budget_item() FROM PUBLIC;
CREATE TRIGGER guard_budget_item BEFORE INSERT OR UPDATE ON canteiro.budget_items
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_budget_item();

-- Operação registrada por quem a fez; só a marca de desfeita muda, uma vez.
CREATE FUNCTION canteiro.guard_budget_operation() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    IF TG_OP = 'INSERT' THEN
        IF NEW.actor_id IS DISTINCT FROM canteiro.budget_actor() OR NEW.undone_by IS NOT NULL THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Operação registrada em nome de quem a fez.';
        END IF;
        RETURN NEW;
    END IF;
    IF OLD.undone_by IS NOT NULL OR NEW.undone_by IS NULL OR OLD.actor_id IS DISTINCT FROM canteiro.budget_actor()
       OR (to_jsonb(NEW) - 'undone_by') IS DISTINCT FROM (to_jsonb(OLD) - 'undone_by') THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Operação desfeita uma vez, por quem a fez; o registro não muda.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_budget_operation() FROM PUBLIC;
CREATE TRIGGER guard_budget_operation BEFORE INSERT OR UPDATE ON canteiro.budget_operations
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_budget_operation();

-- 6. Cronograma: autor da gravação; célula de grupo ativo e período da mesma revisão.
CREATE FUNCTION canteiro.guard_budget_schedule() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    IF TG_TABLE_NAME = 'budget_schedules' THEN
        IF NEW.updated_by IS DISTINCT FROM canteiro.budget_actor() THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'O cronograma registra quem o gravou.';
        END IF;
        RETURN NEW;
    END IF;
    IF NOT EXISTS (SELECT 1 FROM canteiro.budget_nodes n WHERE n.tenant_id = NEW.tenant_id AND n.id = NEW.group_id
           AND n.revision_id = NEW.revision_id AND n.kind = 'group' AND n.removed_at IS NULL)
       OR NOT EXISTS (SELECT 1 FROM canteiro.budget_schedule_periods p WHERE p.tenant_id = NEW.tenant_id
           AND p.id = NEW.period_id AND p.revision_id = NEW.revision_id) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'O percentual é de um grupo ativo e de um período da mesma revisão.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_budget_schedule() FROM PUBLIC;
CREATE TRIGGER guard_budget_schedule BEFORE INSERT OR UPDATE ON canteiro.budget_schedules
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_budget_schedule();
CREATE TRIGGER guard_budget_schedule_cell BEFORE INSERT OR UPDATE ON canteiro.budget_schedule_cells
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_budget_schedule();

-- Isolamento por empresa em todas as tabelas novas.
DO $$
DECLARE t TEXT;
BEGIN
    FOREACH t IN ARRAY ARRAY['budget_service_groups','budgets','budget_managers','budget_variations','budget_revisions',
        'budget_nodes','budget_items','budget_operations','budget_schedules','budget_schedule_periods',
        'budget_schedule_cells','budget_selections'] LOOP
        EXECUTE format('ALTER TABLE canteiro.%I ENABLE ROW LEVEL SECURITY', t);
        EXECUTE format('ALTER TABLE canteiro.%I FORCE ROW LEVEL SECURITY', t);
        EXECUTE format('CREATE POLICY tenant_isolation ON canteiro.%I USING (tenant_id = NULLIF(current_setting(''canteiro.tenant_id'', true), '''')::UUID) WITH CHECK (tenant_id = NULLIF(current_setting(''canteiro.tenant_id'', true), '''')::UUID)', t);
        EXECUTE format('REVOKE ALL ON canteiro.%I FROM PUBLIC', t);
    END LOOP;
END $$;

-- Reserva de edição de revisão de orçamento: a reserva vigente de outra pessoa não é
-- tomada nem apagada por instrução direta. Retomar vale só depois do vencimento; encerrar a
-- reserva de outra pessoa vale só para o administrador (gestor inativado).
CREATE FUNCTION canteiro.guard_budget_allocation() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    IF OLD.entity_type <> 'budget_revision' THEN
        IF TG_OP = 'DELETE' THEN RETURN OLD; END IF;
        RETURN NEW;
    END IF;
    IF OLD.holder_id IS DISTINCT FROM canteiro.budget_actor() AND OLD.expires_at > clock_timestamp()
       AND (CASE WHEN TG_OP = 'UPDATE' THEN NEW.holder_id IS DISTINCT FROM OLD.holder_id
                 ELSE NOT canteiro.actor_is_admin() END) THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'A reserva de edição vigente de outra pessoa não é tomada antes de vencer.';
    END IF;
    IF TG_OP = 'DELETE' THEN RETURN OLD; END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_budget_allocation() FROM PUBLIC;
CREATE TRIGGER guard_budget_allocation BEFORE UPDATE OR DELETE ON canteiro.edit_allocations
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_budget_allocation();

-- Leitura do orçamento e de suas revisões: administrador ou vínculo vigente de consulta
-- ou de edição na referência exata do orçamento. Vínculo na obra ou no contrato não basta.
CREATE POLICY budget_reader ON canteiro.budgets AS RESTRICTIVE FOR SELECT
    USING (canteiro.actor_is_admin() OR canteiro.budget_grant(id, 'view') OR canteiro.budget_grant(id, 'edit_budget'));
CREATE POLICY budget_reader ON canteiro.budget_revisions AS RESTRICTIVE FOR SELECT
    USING (canteiro.actor_is_admin() OR canteiro.budget_grant(budget_id, 'view') OR canteiro.budget_grant(budget_id, 'edit_budget'));
-- Linhas, níveis, operações, cronograma, gestores e variações: só de revisão ou orçamento
-- que a pessoa lê. As funções consultam como a própria pessoa, sob as políticas acima.
CREATE FUNCTION canteiro.budget_revision_visible(p_tenant UUID, p_revision UUID) RETURNS boolean
    LANGUAGE sql STABLE SET search_path = pg_catalog AS $$
    SELECT EXISTS (SELECT 1 FROM canteiro.budget_revisions r WHERE r.tenant_id = p_tenant AND r.id = p_revision)
$$;
REVOKE ALL ON FUNCTION canteiro.budget_revision_visible(UUID, UUID) FROM PUBLIC;
CREATE FUNCTION canteiro.budget_visible(p_tenant UUID, p_budget UUID) RETURNS boolean
    LANGUAGE sql STABLE SET search_path = pg_catalog AS $$
    SELECT EXISTS (SELECT 1 FROM canteiro.budgets b WHERE b.tenant_id = p_tenant AND b.id = p_budget)
$$;
REVOKE ALL ON FUNCTION canteiro.budget_visible(UUID, UUID) FROM PUBLIC;
DO $$
DECLARE t TEXT;
BEGIN
    FOREACH t IN ARRAY ARRAY['budget_nodes','budget_items','budget_operations','budget_schedules',
        'budget_schedule_periods','budget_schedule_cells'] LOOP
        EXECUTE format('CREATE POLICY budget_reader ON canteiro.%I AS RESTRICTIVE FOR SELECT USING (canteiro.budget_revision_visible(tenant_id, revision_id))', t);
    END LOOP;
    FOREACH t IN ARRAY ARRAY['budget_managers','budget_variations'] LOOP
        EXECUTE format('CREATE POLICY budget_reader ON canteiro.%I AS RESTRICTIVE FOR SELECT USING (canteiro.budget_visible(tenant_id, budget_id))', t);
    END LOOP;
END $$;
-- Preferência de contexto só da própria pessoa.
CREATE POLICY own_selection ON canteiro.budget_selections AS RESTRICTIVE
    USING (user_id = canteiro.budget_actor()) WITH CHECK (user_id = canteiro.budget_actor());
