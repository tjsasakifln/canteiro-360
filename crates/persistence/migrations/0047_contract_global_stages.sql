-- Empreitada global por etapas (issue 25; EPG01, EPG02; cálculos 5 e 10; decisão 0023).
-- Nenhuma migração anterior é editada; as funções mudam aqui. A aplicação autoriza,
-- calcula e mostra; o banco repete, contra instrução direta do papel de execução:
-- 1. estrutura do preço global fotografada pelo banco ao incluir a obra: grupos e etapas
--    da revisão da base, com o nó de origem no orçamento, e cada item contratado ligado à
--    sua etapa (item de subetapa vai para a etapa; item direto no grupo fica fora de etapa);
-- 2. valor-base da etapa = soma exata dos itens dela, gravado na fotografia e conferido;
--    o rateio interno aos itens é só informação e não soma de novo ao contrato;
-- 3. critério de entrega da etapa: só no rascunho, por gestor ativo, com versão;
--    enviado ou formalizado, nada muda (registro definitivo);
-- 4. prontidão do contrato global: todo grupo com etapa, toda etapa com item, nenhum item
--    fora de etapa, nenhuma incidência percentual, toda etapa com critério e valor maior
--    que zero, e a soma das etapas igual ao total dos serviços (e, pela regra já existente,
--    ao valor informado);
-- 5. incidência percentual não entra em contrato global (decisão 0023, E5).

-- ---------------------------------------------------------------------------------------
-- 1. Tabelas.
CREATE TABLE canteiro.contract_stages (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    contract_id UUID NOT NULL,
    contract_work_id UUID NOT NULL,
    work_id UUID NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('group','stage')),
    parent_id UUID,
    position INTEGER NOT NULL CHECK (position BETWEEN 1 AND 1000000),
    group_code TEXT NOT NULL CHECK (char_length(btrim(group_code)) BETWEEN 1 AND 20 AND group_code !~ '[[:cntrl:]]'),
    title TEXT NOT NULL CHECK (char_length(btrim(title)) BETWEEN 1 AND 200 AND title !~ '[[:cntrl:]]'),
    source_revision_id UUID NOT NULL,
    source_node_id UUID NOT NULL,
    base_amount NUMERIC NOT NULL CHECK (base_amount >= 0 AND base_amount < 1000000000000000000 AND scale(base_amount) <= 2),
    criterion TEXT CHECK (criterion IS NULL OR (char_length(btrim(criterion)) BETWEEN 10 AND 1000 AND criterion !~ '[[:cntrl:]]')),
    criterion_by UUID REFERENCES canteiro_auth.users(id),
    criterion_at TIMESTAMPTZ,
    version BIGINT NOT NULL DEFAULT 1 CHECK (version > 0),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    updated_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, contract_id) REFERENCES canteiro.contracts(tenant_id, id),
    FOREIGN KEY (tenant_id, contract_work_id) REFERENCES canteiro.contract_works(tenant_id, id),
    FOREIGN KEY (tenant_id, work_id) REFERENCES canteiro.access_scopes(tenant_id, id),
    FOREIGN KEY (tenant_id, parent_id) REFERENCES canteiro.contract_stages(tenant_id, id),
    FOREIGN KEY (tenant_id, source_revision_id) REFERENCES canteiro.budget_revisions(tenant_id, id),
    FOREIGN KEY (tenant_id, source_node_id) REFERENCES canteiro.budget_nodes(tenant_id, id),
    CONSTRAINT contract_stages_node UNIQUE (tenant_id, contract_work_id, source_node_id),
    CONSTRAINT contract_stages_position UNIQUE (tenant_id, contract_work_id, position),
    CHECK ((kind = 'group') = (parent_id IS NULL)),
    CHECK (parent_id IS DISTINCT FROM id),
    -- O critério de entrega é da etapa; o grupo só agrupa.
    CHECK (kind = 'stage' OR criterion IS NULL),
    CHECK ((criterion IS NULL) = (criterion_by IS NULL) AND (criterion IS NULL) = (criterion_at IS NULL))
);
CREATE INDEX contract_stages_contract ON canteiro.contract_stages(tenant_id, contract_id, contract_work_id, position);

CREATE TABLE canteiro.contract_stage_items (
    tenant_id UUID NOT NULL,
    service_id UUID NOT NULL,
    stage_id UUID NOT NULL,
    contract_id UUID NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    -- Um item pertence a uma etapa só: a decomposição não duplica valor.
    PRIMARY KEY (tenant_id, service_id),
    FOREIGN KEY (tenant_id, service_id) REFERENCES canteiro.contract_services(tenant_id, id),
    FOREIGN KEY (tenant_id, stage_id) REFERENCES canteiro.contract_stages(tenant_id, id),
    FOREIGN KEY (tenant_id, contract_id) REFERENCES canteiro.contracts(tenant_id, id)
);
CREATE INDEX contract_stage_items_stage ON canteiro.contract_stage_items(tenant_id, stage_id);

-- ---------------------------------------------------------------------------------------
-- 2. Fotografia da estrutura, depois da fotografia dos serviços (os gatilhos AFTER INSERT
--    de contract_works disparam em ordem alfabética: contract_work_snapshot antes de
--    contract_work_stages). Funções internas, sem tabela temporária (a sessão do papel de
--    execução não interfere na fotografia).

-- Item contratado da obra -> etapa e grupo do orçamento de origem. Item de subetapa vai
-- para a etapa; item direto no grupo fica sem etapa.
CREATE FUNCTION canteiro.contract_stage_map(p_tenant UUID, p_link UUID)
    RETURNS TABLE (service_id UUID, line_total NUMERIC, stage_node UUID, group_node UUID)
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT s.id, s.line_total,
        CASE n.kind WHEN 'stage' THEN n.id WHEN 'substage' THEN p.id END,
        CASE n.kind WHEN 'group' THEN n.id WHEN 'stage' THEN p.id ELSE gp.id END
    FROM canteiro.contract_services s
    JOIN canteiro.budget_items i ON i.tenant_id = s.tenant_id AND i.id = s.source_item_id
    JOIN canteiro.budget_nodes n ON n.tenant_id = i.tenant_id AND n.id = i.node_id
    LEFT JOIN canteiro.budget_nodes p ON p.tenant_id = n.tenant_id AND p.id = n.parent_id
    LEFT JOIN canteiro.budget_nodes gp ON gp.tenant_id = p.tenant_id AND gp.id = p.parent_id
    WHERE s.tenant_id = p_tenant AND s.contract_work_id = p_link AND s.kind = 'priced'
$$;
REVOKE ALL ON FUNCTION canteiro.contract_stage_map(UUID, UUID) FROM PUBLIC;

-- Grupos e etapas a fotografar, em ordem (grupo, depois suas etapas), com o valor-base
-- exato. Base em revisão leva todos os grupos e etapas vivos; base em escolha de
-- fornecedor, os que têm itens cotados.
CREATE FUNCTION canteiro.contract_stage_nodes(p_tenant UUID, p_link UUID, p_revision UUID, p_whole BOOLEAN)
    RETURNS TABLE (node UUID, kind TEXT, parent UUID, pos INTEGER, code TEXT, title TEXT, base NUMERIC)
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    WITH m AS (SELECT * FROM canteiro.contract_stage_map(p_tenant, p_link))
    SELECT x.node, x.kind, x.parent,
        (row_number() OVER (ORDER BY x.group_pos, x.stage_pos NULLS FIRST, x.node))::INTEGER,
        x.code, x.title, x.base
    FROM (
        SELECT g.id AS node, 'group'::TEXT AS kind, NULL::UUID AS parent, g.position AS group_pos, NULL::INTEGER AS stage_pos,
            sg.code, g.title, coalesce((SELECT sum(m.line_total) FROM m WHERE m.group_node = g.id), 0) AS base
        FROM canteiro.budget_nodes g
        JOIN canteiro.budget_service_groups sg ON sg.tenant_id = g.tenant_id AND sg.id = g.service_group_id
        WHERE g.tenant_id = p_tenant AND g.revision_id = p_revision AND g.kind = 'group'
          AND ((p_whole AND g.removed_at IS NULL) OR g.id IN (SELECT m.group_node FROM m))
        UNION ALL
        SELECT st.id, 'stage', g.id, g.position, st.position, sg.code, st.title,
            coalesce((SELECT sum(m.line_total) FROM m WHERE m.stage_node = st.id), 0)
        FROM canteiro.budget_nodes st
        JOIN canteiro.budget_nodes g ON g.tenant_id = st.tenant_id AND g.id = st.parent_id AND g.kind = 'group'
        JOIN canteiro.budget_service_groups sg ON sg.tenant_id = g.tenant_id AND sg.id = g.service_group_id
        WHERE st.tenant_id = p_tenant AND st.revision_id = p_revision AND st.kind = 'stage'
          AND ((p_whole AND st.removed_at IS NULL AND g.removed_at IS NULL) OR st.id IN (SELECT m.stage_node FROM m))
    ) x
$$;
REVOKE ALL ON FUNCTION canteiro.contract_stage_nodes(UUID, UUID, UUID, BOOLEAN) FROM PUBLIC;

CREATE FUNCTION canteiro.contract_work_stages() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE prev TEXT := current_setting('canteiro.owner_reads_budget', true); rev UUID; whole BOOLEAN;
BEGIN
    PERFORM set_config('canteiro.owner_reads_budget', 'on', true);
    PERFORM set_config('canteiro.contract_staging', NEW.id::text, true);
    IF NEW.base_kind = 'budget_revision' THEN
        rev := NEW.base_id;
        whole := true;
    ELSE
        SELECT q.revision_id INTO rev FROM canteiro.quotation_decisions d
            JOIN canteiro.quotation_requests q ON q.tenant_id = d.tenant_id AND q.id = d.request_id
            WHERE d.tenant_id = NEW.tenant_id AND d.id = NEW.base_id;
        whole := false;
    END IF;
    INSERT INTO canteiro.contract_stages(tenant_id, id, contract_id, contract_work_id, work_id, kind, parent_id, position,
        group_code, title, source_revision_id, source_node_id, base_amount, created_by, updated_by)
    SELECT NEW.tenant_id, gen_random_uuid(), NEW.contract_id, NEW.id, NEW.work_id, 'group', NULL, n.pos,
        n.code, n.title, rev, n.node, n.base, NEW.created_by, NEW.created_by
    FROM canteiro.contract_stage_nodes(NEW.tenant_id, NEW.id, rev, whole) n WHERE n.kind = 'group';
    INSERT INTO canteiro.contract_stages(tenant_id, id, contract_id, contract_work_id, work_id, kind, parent_id, position,
        group_code, title, source_revision_id, source_node_id, base_amount, created_by, updated_by)
    SELECT NEW.tenant_id, gen_random_uuid(), NEW.contract_id, NEW.id, NEW.work_id, 'stage', g.id, n.pos,
        n.code, n.title, rev, n.node, n.base, NEW.created_by, NEW.created_by
    FROM canteiro.contract_stage_nodes(NEW.tenant_id, NEW.id, rev, whole) n
    JOIN canteiro.contract_stages g ON g.tenant_id = NEW.tenant_id AND g.contract_work_id = NEW.id AND g.source_node_id = n.parent
    WHERE n.kind = 'stage';
    INSERT INTO canteiro.contract_stage_items(tenant_id, service_id, stage_id, contract_id)
    SELECT NEW.tenant_id, m.service_id, st.id, NEW.contract_id
    FROM canteiro.contract_stage_map(NEW.tenant_id, NEW.id) m
    JOIN canteiro.contract_stages st ON st.tenant_id = NEW.tenant_id AND st.contract_work_id = NEW.id AND st.source_node_id = m.stage_node
    WHERE m.stage_node IS NOT NULL;
    PERFORM set_config('canteiro.contract_staging', '', true);
    PERFORM set_config('canteiro.owner_reads_budget', coalesce(prev, ''), true);
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION canteiro.contract_work_stages() FROM PUBLIC;
CREATE TRIGGER contract_work_stages AFTER INSERT ON canteiro.contract_works
    FOR EACH ROW EXECUTE FUNCTION canteiro.contract_work_stages();

-- Retirar a obra do rascunho leva junto a estrutura dela. Dispara antes de
-- contract_work_unsnapshot (ordem alfabética), que apaga os itens referidos aqui.
CREATE FUNCTION canteiro.contract_work_unstage() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
BEGIN
    IF NOT canteiro.contract_draft_by_manager(OLD.tenant_id, OLD.contract_id) THEN
        PERFORM canteiro.contract_refuse('Obras e bases do contrato só mudam no rascunho, por gestor ativo.');
    END IF;
    PERFORM set_config('canteiro.contract_unstaging', OLD.id::text, true);
    DELETE FROM canteiro.contract_stage_items x USING canteiro.contract_stages st
        WHERE x.tenant_id = OLD.tenant_id AND st.tenant_id = x.tenant_id AND st.id = x.stage_id AND st.contract_work_id = OLD.id;
    DELETE FROM canteiro.contract_stages WHERE tenant_id = OLD.tenant_id AND contract_work_id = OLD.id AND kind = 'stage';
    DELETE FROM canteiro.contract_stages WHERE tenant_id = OLD.tenant_id AND contract_work_id = OLD.id AND kind = 'group';
    PERFORM set_config('canteiro.contract_unstaging', '', true);
    RETURN OLD;
END $$;
REVOKE ALL ON FUNCTION canteiro.contract_work_unstage() FROM PUBLIC;
CREATE TRIGGER a_contract_work_unstage BEFORE DELETE ON canteiro.contract_works
    FOR EACH ROW EXECUTE FUNCTION canteiro.contract_work_unstage();

-- ---------------------------------------------------------------------------------------
-- 3. Guardas.
CREATE FUNCTION canteiro.guard_contract_stage() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE actor UUID := canteiro.contract_actor();
BEGIN
    IF TG_OP = 'INSERT' THEN
        IF pg_trigger_depth() < 2 OR current_setting('canteiro.contract_staging', true) IS DISTINCT FROM NEW.contract_work_id::text THEN
            PERFORM canteiro.contract_refuse('Grupos e etapas do preço global vêm só da base incluída no rascunho; não são digitados.');
        END IF;
        NEW.version := 1;
        NEW.created_at := clock_timestamp();
        NEW.updated_at := NEW.created_at;
        NEW.criterion := NULL; NEW.criterion_by := NULL; NEW.criterion_at := NULL;
        RETURN NEW;
    END IF;
    IF TG_OP = 'DELETE' THEN
        IF pg_trigger_depth() < 2 OR current_setting('canteiro.contract_unstaging', true) IS DISTINCT FROM OLD.contract_work_id::text THEN
            PERFORM canteiro.contract_refuse('Etapa do contrato sai do rascunho só junto com a obra; enviada ou formalizada, não é apagada.');
        END IF;
        RETURN OLD;
    END IF;
    IF NOT canteiro.contract_draft_by_manager(NEW.tenant_id, NEW.contract_id) THEN
        PERFORM canteiro.contract_refuse('Etapas do contrato só mudam no rascunho, por gestor ativo. Enviado ou formalizado, o valor-base e a composição da etapa são definitivos; acréscimo segue por suplemento formal, em etapa própria.');
    END IF;
    IF NEW.updated_by IS DISTINCT FROM actor OR NEW.version <> OLD.version + 1
       OR (NEW.tenant_id, NEW.id, NEW.contract_id, NEW.contract_work_id, NEW.work_id, NEW.kind, NEW.parent_id, NEW.position,
           NEW.group_code, NEW.title, NEW.source_revision_id, NEW.source_node_id, NEW.base_amount, NEW.created_by, NEW.created_at)
          IS DISTINCT FROM (OLD.tenant_id, OLD.id, OLD.contract_id, OLD.contract_work_id, OLD.work_id, OLD.kind, OLD.parent_id, OLD.position,
           OLD.group_code, OLD.title, OLD.source_revision_id, OLD.source_node_id, OLD.base_amount, OLD.created_by, OLD.created_at) THEN
        PERFORM canteiro.contract_refuse('Estrutura, valor-base e origem da etapa vêm da base fotografada e não mudam; só o critério de entrega muda, com nova versão.');
    END IF;
    IF NEW.criterion IS NULL OR NEW.criterion_by IS DISTINCT FROM actor THEN
        PERFORM canteiro.contract_refuse('O critério de entrega é gravado pela pessoa da transação e não fica em branco.');
    END IF;
    NEW.criterion_at := clock_timestamp();
    NEW.updated_at := NEW.criterion_at;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_contract_stage() FROM PUBLIC;
CREATE TRIGGER guard_contract_stage BEFORE INSERT OR UPDATE OR DELETE ON canteiro.contract_stages
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_contract_stage();

CREATE FUNCTION canteiro.guard_contract_stage_item() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
BEGIN
    IF TG_OP = 'UPDATE' THEN
        PERFORM canteiro.contract_refuse('O item fica na etapa da base fotografada; não muda de etapa.');
    END IF;
    IF TG_OP = 'INSERT' THEN
        IF pg_trigger_depth() < 2 OR NOT EXISTS (SELECT 1 FROM canteiro.contract_stages st
               WHERE st.tenant_id = NEW.tenant_id AND st.id = NEW.stage_id AND st.contract_id = NEW.contract_id
                 AND st.kind = 'stage' AND current_setting('canteiro.contract_staging', true) = st.contract_work_id::text)
           OR NOT EXISTS (SELECT 1 FROM canteiro.contract_services s JOIN canteiro.contract_stages st
               ON st.tenant_id = s.tenant_id AND st.id = NEW.stage_id AND st.contract_work_id = s.contract_work_id
               WHERE s.tenant_id = NEW.tenant_id AND s.id = NEW.service_id AND s.kind = 'priced') THEN
            PERFORM canteiro.contract_refuse('O item entra na etapa só pela fotografia da base, na mesma obra.');
        END IF;
        NEW.created_at := clock_timestamp();
        RETURN NEW;
    END IF;
    IF pg_trigger_depth() < 2 OR NOT EXISTS (SELECT 1 FROM canteiro.contract_stages st
           WHERE st.tenant_id = OLD.tenant_id AND st.id = OLD.stage_id
             AND current_setting('canteiro.contract_unstaging', true) = st.contract_work_id::text) THEN
        PERFORM canteiro.contract_refuse('O item sai da etapa só junto com a obra, no rascunho.');
    END IF;
    RETURN OLD;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_contract_stage_item() FROM PUBLIC;
CREATE TRIGGER guard_contract_stage_item BEFORE INSERT OR UPDATE OR DELETE ON canteiro.contract_stage_items
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_contract_stage_item();

-- Incidência percentual não entra em contrato global (decisão 0023, E5): a soma das
-- etapas precisa fechar o preço global sem parcela fora de etapa.
CREATE FUNCTION canteiro.guard_contract_global_incidence() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
BEGIN
    IF NEW.kind = 'incidence' AND EXISTS (SELECT 1 FROM canteiro.contracts c
           WHERE c.tenant_id = NEW.tenant_id AND c.id = NEW.contract_id AND c.regime = 'global_price') THEN
        PERFORM canteiro.contract_refuse('Contrato por preço global não recebe incidência percentual: o preço global é a soma das etapas. Use o regime de preço unitário para remunerar por incidência.');
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_contract_global_incidence() FROM PUBLIC;
CREATE TRIGGER a_contract_global_incidence BEFORE INSERT ON canteiro.contract_services
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_contract_global_incidence();

DO $$
DECLARE t TEXT;
BEGIN
    FOREACH t IN ARRAY ARRAY['contract_stages','contract_stage_items'] LOOP
        EXECUTE format('ALTER TABLE canteiro.%I ENABLE ROW LEVEL SECURITY', t);
        EXECUTE format('ALTER TABLE canteiro.%I FORCE ROW LEVEL SECURITY', t);
        EXECUTE format('CREATE POLICY tenant_isolation ON canteiro.%I USING (tenant_id = NULLIF(current_setting(''canteiro.tenant_id'', true), '''')::UUID) WITH CHECK (tenant_id = NULLIF(current_setting(''canteiro.tenant_id'', true), '''')::UUID)', t);
        -- Leitura só com Consultar na referência do contrato (o dono lê pelas funções internas).
        EXECUTE format('CREATE POLICY contract_reader ON canteiro.%I AS RESTRICTIVE FOR SELECT USING (canteiro.owner_context() OR canteiro.budget_grant(contract_id, ''view''))', t);
        EXECUTE format('REVOKE ALL ON canteiro.%I FROM PUBLIC', t);
        EXECUTE format('CREATE TRIGGER %I BEFORE TRUNCATE ON canteiro.%I FOR EACH STATEMENT EXECUTE FUNCTION canteiro.reject_history_change()', t || '_no_truncate', t);
    END LOOP;
END $$;

-- ---------------------------------------------------------------------------------------
-- 4. Prontidão do contrato global (EPG02). Para preço unitário não há exigência de etapa.
CREATE FUNCTION canteiro.contract_stages_ready(p_tenant UUID, p_contract UUID) RETURNS boolean
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    WITH st AS (SELECT * FROM canteiro.contract_stages WHERE tenant_id = p_tenant AND contract_id = p_contract),
    it AS (SELECT x.stage_id, s.id, s.line_total FROM canteiro.contract_stage_items x
           JOIN canteiro.contract_services s ON s.tenant_id = x.tenant_id AND s.id = x.service_id
           WHERE x.tenant_id = p_tenant AND x.contract_id = p_contract)
    SELECT EXISTS (SELECT 1 FROM canteiro.contracts c WHERE c.tenant_id = p_tenant AND c.id = p_contract)
       AND (EXISTS (SELECT 1 FROM canteiro.contracts c WHERE c.tenant_id = p_tenant AND c.id = p_contract AND c.regime <> 'global_price')
        OR (EXISTS (SELECT 1 FROM st WHERE st.kind = 'stage')
            -- Grupo sem etapa.
            AND NOT EXISTS (SELECT 1 FROM st g WHERE g.kind = 'group' AND NOT EXISTS (SELECT 1 FROM st s WHERE s.parent_id = g.id))
            -- Etapa sem item, sem critério ou sem valor.
            AND NOT EXISTS (SELECT 1 FROM st s WHERE s.kind = 'stage' AND (s.criterion IS NULL OR s.base_amount <= 0
                OR NOT EXISTS (SELECT 1 FROM it WHERE it.stage_id = s.id)
                OR s.base_amount IS DISTINCT FROM (SELECT sum(it.line_total) FROM it WHERE it.stage_id = s.id)))
            -- Item fora de etapa e incidência.
            AND NOT EXISTS (SELECT 1 FROM canteiro.contract_services s WHERE s.tenant_id = p_tenant AND s.contract_id = p_contract
                AND (s.kind = 'incidence' OR NOT EXISTS (SELECT 1 FROM it WHERE it.id = s.id)))
            -- A soma das etapas fecha o preço global, sem somar o rateio interno de novo.
            AND (SELECT sum(s.base_amount) FROM st s WHERE s.kind = 'stage')
                = canteiro.contract_services_total(p_tenant, p_contract)))
$$;
REVOKE ALL ON FUNCTION canteiro.contract_stages_ready(UUID, UUID) FROM PUBLIC;

-- Prontidão (substitui a da 0045, que continua igual mais a estrutura do preço global).
CREATE OR REPLACE FUNCTION canteiro.contract_ready(p_tenant UUID, p_contract UUID) RETURNS boolean LANGUAGE sql STABLE
    SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT EXISTS (
        SELECT 1 FROM canteiro.contracts c
        WHERE c.tenant_id = p_tenant AND c.id = p_contract
          AND c.counterparty_id IS NOT NULL AND canteiro.contract_party_fits(c.tenant_id, c.counterparty_id, c.perspective)
          AND c.signature_date IS NOT NULL AND c.signature_date <= canteiro.contract_today()
          AND c.valid_from IS NOT NULL AND c.valid_to IS NOT NULL AND c.term_quantity IS NOT NULL
          AND c.execution_start >= c.valid_from AND c.execution_end <= c.valid_to
          AND c.readjust_kind IS NOT NULL AND c.calendar_policy IS NOT NULL
          AND c.retention_percent IS NOT NULL AND c.retention_basis IS NOT NULL
          AND (c.kind <> 'maintenance' OR c.maintenance_limit IS NOT NULL)
          AND (c.kind <> 'design' OR c.deliverables IS NOT NULL)
          AND c.declared_value IS NOT NULL
          AND EXISTS (SELECT 1 FROM canteiro.access_policies p WHERE p.tenant_id = c.tenant_id AND p.scope_id = c.id AND p.action = 'approve_change')
          AND EXISTS (SELECT 1 FROM canteiro.access_policies p WHERE p.tenant_id = c.tenant_id AND p.scope_id = c.id AND p.action = 'authorize_payment')
          AND EXISTS (SELECT 1 FROM canteiro.contract_works w WHERE w.tenant_id = c.tenant_id AND w.contract_id = c.id)
          AND canteiro.contract_choices_fit(c.tenant_id, c.id, c.perspective, c.counterparty_id)
          AND canteiro.contract_services_ready(c.tenant_id, c.id)
          AND canteiro.contract_stages_ready(c.tenant_id, c.id)
          -- Sem tolerância: o informado é exatamente a soma dos serviços contratados (CT-07).
          AND c.declared_value = canteiro.contract_services_total(c.tenant_id, c.id)
          AND c.document_id IS NOT NULL
          AND canteiro.contract_document_signed(c.tenant_id, c.id, c.document_id, c.document_version_id, c.document_sha256)
          AND EXISTS (SELECT 1 FROM canteiro.contract_managers g WHERE g.tenant_id = c.tenant_id AND g.contract_id = c.id AND g.inactivated_at IS NULL))
$$;

-- Conferência da estrutura lida pela ficha: só a quem tem vínculo no contrato, na empresa
-- da sessão.
CREATE FUNCTION canteiro.contract_stage_checks(p_tenant UUID, p_contract UUID) RETURNS boolean
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT canteiro.contract_caller(p_tenant, p_contract) AND canteiro.contract_stages_ready(p_tenant, p_contract)
$$;
REVOKE ALL ON FUNCTION canteiro.contract_stage_checks(UUID, UUID) FROM PUBLIC;

COMMENT ON TABLE canteiro.contract_stages IS 'Grupos e etapas do preço global, fotografados da base ao incluir a obra (issue 25).';
COMMENT ON TABLE canteiro.contract_stage_items IS 'Item contratado na sua etapa; a decomposição interna não soma de novo ao contrato (issue 25).';
