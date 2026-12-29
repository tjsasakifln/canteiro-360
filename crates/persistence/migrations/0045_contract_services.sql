-- Serviços contratados e orçamento de referência (issue 24; CT-07, CT-08, CT-09; cálculos
-- 5.1 e 10; decisão 0022). Nenhuma migração anterior é editada; as funções mudam aqui.
-- A aplicação autoriza, calcula e confere a prévia; o banco repete, contra instrução
-- direta do papel de execução:
-- 1. fotografia econômica: ao incluir a obra com a base, o próprio banco copia os itens da
--    revisão aprovada ou da proposta escolhida para `contract_services`, separados do
--    catálogo e do orçamento editável, com título, unidade, quantidade, preço, total
--    truncado, data do preço e origem rastreável; o papel de execução não grava item com
--    preço;
-- 2. no rascunho, só a justificativa de origem do item muda, por gestor ativo; enviado ou
--    formalizado, nada muda (registro definitivo); apagar só junto com a obra;
-- 3. incidência percentual (5.1): título e item obrigatórios, taxa explícita, lista
--    versionada de títulos elegíveis, exclusões e inclusões explícitas de outra incidência,
--    nunca a própria nem em ciclo; base e total conferidos no banco;
-- 4. rateio da incidência entre as obras do contrato somando exatamente 100%;
-- 5. dimensões por obra com unidade (CT-08);
-- 6. prontidão: cada obra concilia com a base, item com unidade, preço e origem justificada,
--    incidências coerentes e valor informado igual à soma dos serviços (CT-07);
-- 7. ao formalizar, as revisões-base ficam marcadas como vinculadas a contrato.

-- ---------------------------------------------------------------------------------------
-- 1. Tabelas.
CREATE TABLE canteiro.contract_services (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    contract_id UUID NOT NULL,
    contract_work_id UUID,
    work_id UUID,
    kind TEXT NOT NULL CHECK (kind IN ('priced','incidence')),
    position INTEGER NOT NULL CHECK (position BETWEEN 1 AND 1000000),
    group_code TEXT NOT NULL CHECK (char_length(btrim(group_code)) BETWEEN 1 AND 20 AND group_code !~ '[[:cntrl:]]'),
    group_title TEXT NOT NULL CHECK (char_length(btrim(group_title)) BETWEEN 1 AND 200 AND group_title !~ '[[:cntrl:]]'),
    code TEXT NOT NULL CHECK (char_length(btrim(code)) BETWEEN 1 AND 40 AND code !~ '[[:cntrl:]]'),
    description TEXT NOT NULL CHECK (char_length(btrim(description)) BETWEEN 2 AND 500 AND description !~ '[[:cntrl:]]'),
    unit TEXT CHECK (unit IS NULL OR unit IN ('un','m','m²','m³','kg','t','L','h','mês','km','t·km','m³·km')),
    quantity NUMERIC NOT NULL CHECK (quantity >= 0 AND quantity < 100000000000000 AND scale(quantity) <= 6),
    unit_price NUMERIC CHECK (unit_price IS NULL OR (unit_price >= 0 AND unit_price < 1000000000000000000 AND scale(unit_price) <= 6)),
    line_total NUMERIC NOT NULL CHECK (line_total >= 0 AND line_total < 1000000000000000000 AND scale(line_total) <= 2),
    price_date DATE,
    source_kind TEXT NOT NULL CHECK (source_kind IN ('budget_revision','supplier_choice','incidence')),
    source_budget_id UUID,
    source_revision_id UUID,
    source_number INTEGER CHECK (source_number IS NULL OR source_number > 0),
    source_item_id UUID,
    source_decision_id UUID,
    source_proposal_id UUID,
    -- Origem raiz do preço: catálogo, digitado no orçamento ou proposta do fornecedor.
    source_origin TEXT CHECK (source_origin IS NULL OR source_origin IN ('catalog','manual','proposal')),
    source_catalog_edition_id UUID,
    origin_note TEXT CHECK (origin_note IS NULL OR (char_length(btrim(origin_note)) BETWEEN 10 AND 500 AND origin_note !~ '[[:cntrl:]]')),
    origin_noted_by UUID REFERENCES canteiro_auth.users(id),
    origin_noted_at TIMESTAMPTZ,
    rate NUMERIC CHECK (rate IS NULL OR (rate > 0 AND rate <= 1000 AND scale(rate) <= 6)),
    base_amount NUMERIC CHECK (base_amount IS NULL OR (base_amount >= 0 AND base_amount < 1000000000000000000 AND scale(base_amount) <= 2)),
    list_version INTEGER CHECK (list_version IS NULL OR list_version >= 1),
    list_changed_at TIMESTAMPTZ,
    version BIGINT NOT NULL DEFAULT 1 CHECK (version > 0),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    updated_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, contract_id) REFERENCES canteiro.contracts(tenant_id, id),
    FOREIGN KEY (tenant_id, contract_work_id) REFERENCES canteiro.contract_works(tenant_id, id),
    FOREIGN KEY (tenant_id, work_id) REFERENCES canteiro.access_scopes(tenant_id, id),
    FOREIGN KEY (tenant_id, source_item_id) REFERENCES canteiro.budget_items(tenant_id, id),
    FOREIGN KEY (tenant_id, source_revision_id) REFERENCES canteiro.budget_revisions(tenant_id, id),
    FOREIGN KEY (tenant_id, source_decision_id) REFERENCES canteiro.quotation_decisions(tenant_id, id),
    FOREIGN KEY (tenant_id, source_proposal_id) REFERENCES canteiro.quotation_proposals(tenant_id, id),
    FOREIGN KEY (tenant_id, source_catalog_edition_id) REFERENCES canteiro.catalog_editions(tenant_id, id),
    CONSTRAINT contract_services_position UNIQUE (tenant_id, contract_id, position),
    -- O total calculado não é digitado: é quantidade × preço truncado (item sem preço vale 0
    -- e impede a formalização).
    CHECK (kind <> 'priced' OR line_total = CASE WHEN unit_price IS NULL THEN 0 ELSE trunc(quantity * unit_price, 2) END),
    CHECK ((kind = 'incidence') = (source_kind = 'incidence')),
    CHECK ((kind = 'incidence') = (contract_work_id IS NULL) AND (contract_work_id IS NULL) = (work_id IS NULL)),
    CHECK ((kind = 'incidence') = (rate IS NOT NULL) AND (rate IS NULL) = (base_amount IS NULL)
           AND (rate IS NULL) = (list_version IS NULL) AND (rate IS NULL) = (list_changed_at IS NULL)),
    -- Incidência: uma unidade a preço igual ao total, para que o calculado siga Σ q × PU (CT-07).
    CHECK (kind <> 'incidence' OR (quantity = 1 AND unit_price = line_total AND line_total = trunc(base_amount * rate / 100, 2))),
    CHECK (kind <> 'incidence' OR (source_origin IS NULL AND origin_note IS NULL)),
    CHECK (kind <> 'priced' OR (source_origin IS NOT NULL AND source_number IS NOT NULL AND source_budget_id IS NOT NULL
           AND source_revision_id IS NOT NULL AND source_item_id IS NOT NULL)),
    CHECK ((source_kind = 'supplier_choice') = (source_decision_id IS NOT NULL) AND (source_decision_id IS NULL) = (source_proposal_id IS NULL)),
    CHECK ((source_origin = 'catalog') = (source_catalog_edition_id IS NOT NULL)),
    CHECK ((source_kind = 'supplier_choice') = (source_origin IS NOT DISTINCT FROM 'proposal') OR kind = 'incidence'),
    CHECK ((origin_note IS NULL) = (origin_noted_by IS NULL) AND (origin_note IS NULL) = (origin_noted_at IS NULL))
);
CREATE INDEX contract_services_work ON canteiro.contract_services(tenant_id, contract_work_id, position);
CREATE INDEX contract_services_contract ON canteiro.contract_services(tenant_id, contract_id, kind);

CREATE TABLE canteiro.contract_incidence_bases (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    incidence_id UUID NOT NULL,
    list_version INTEGER NOT NULL CHECK (list_version >= 1),
    entry_kind TEXT NOT NULL CHECK (entry_kind IN ('title','exclude','incidence')),
    title_code TEXT CHECK (title_code IS NULL OR (char_length(btrim(title_code)) BETWEEN 1 AND 20 AND title_code !~ '[[:cntrl:]]')),
    -- Item excluído ou incidência incluída. Sem chave estrangeira: a versão antiga da lista
    -- continua no histórico mesmo depois que o item sai do rascunho com a obra.
    service_id UUID,
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, incidence_id) REFERENCES canteiro.contract_services(tenant_id, id),
    CHECK ((entry_kind = 'title') = (title_code IS NOT NULL) AND (entry_kind = 'title') = (service_id IS NULL)),
    -- A incidência não inclui nem exclui a si mesma.
    CHECK (service_id IS DISTINCT FROM incidence_id)
);
CREATE UNIQUE INDEX contract_incidence_bases_entry ON canteiro.contract_incidence_bases
    (tenant_id, incidence_id, list_version, entry_kind, coalesce(title_code, ''), coalesce(service_id, '00000000-0000-0000-0000-000000000000'::UUID));

CREATE TABLE canteiro.contract_service_allocations (
    tenant_id UUID NOT NULL,
    service_id UUID NOT NULL,
    list_version INTEGER NOT NULL CHECK (list_version >= 1),
    work_id UUID NOT NULL,
    percent NUMERIC NOT NULL CHECK (percent >= 0 AND percent <= 100 AND scale(percent) <= 6),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, service_id, list_version, work_id),
    FOREIGN KEY (tenant_id, service_id) REFERENCES canteiro.contract_services(tenant_id, id),
    FOREIGN KEY (tenant_id, work_id) REFERENCES canteiro.access_scopes(tenant_id, id)
);

CREATE TABLE canteiro.contract_work_dimensions (
    tenant_id UUID NOT NULL,
    contract_work_id UUID NOT NULL,
    unit TEXT NOT NULL CHECK (unit IN ('un','m','m²','m³','kg','t','L','h','mês','km','t·km','m³·km')),
    quantity NUMERIC NOT NULL CHECK (quantity > 0 AND quantity < 100000000000000 AND scale(quantity) <= 6),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, contract_work_id, unit),
    FOREIGN KEY (tenant_id, contract_work_id) REFERENCES canteiro.contract_works(tenant_id, id)
);

-- ---------------------------------------------------------------------------------------
-- Funções internas.

-- Contrato da linha, travado: em rascunho e com a pessoa da transação como gestora ativa.
CREATE FUNCTION canteiro.contract_draft_by_manager(p_tenant UUID, p_contract UUID) RETURNS boolean
    LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE st TEXT;
BEGIN
    SELECT c.state INTO st FROM canteiro.contracts c WHERE c.tenant_id = p_tenant AND c.id = p_contract FOR UPDATE;
    RETURN st = 'draft' AND canteiro.contract_actor() IS NOT NULL
        AND p_tenant = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID
        AND canteiro.contract_manager(p_contract);
END $$;
REVOKE ALL ON FUNCTION canteiro.contract_draft_by_manager(UUID, UUID) FROM PUBLIC;

-- Ciclo entre incidências pelas inclusões da versão vigente de cada lista, com uma
-- aresta adicional opcional (a que está sendo gravada).
CREATE FUNCTION canteiro.contract_incidence_cycle(p_tenant UUID, p_contract UUID, p_from UUID, p_to UUID)
    RETURNS boolean LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    WITH RECURSIVE edges(src, dst) AS (
        SELECT b.incidence_id, b.service_id FROM canteiro.contract_incidence_bases b
        JOIN canteiro.contract_services s ON s.tenant_id = b.tenant_id AND s.id = b.incidence_id
            AND s.list_version = b.list_version
        WHERE b.tenant_id = p_tenant AND s.contract_id = p_contract AND b.entry_kind = 'incidence'
        UNION
        SELECT p_from, p_to WHERE p_from IS NOT NULL AND p_to IS NOT NULL),
    walk(start, node, depth) AS (
        SELECT src, dst, 1 FROM edges
        UNION
        SELECT w.start, e.dst, w.depth + 1 FROM walk w JOIN edges e ON e.src = w.node WHERE w.depth < 1000)
    SELECT EXISTS (SELECT 1 FROM walk WHERE start = node)
$$;
REVOKE ALL ON FUNCTION canteiro.contract_incidence_cycle(UUID, UUID, UUID, UUID) FROM PUBLIC;

-- Base de uma incidência pela versão vigente da lista: itens com preço dos títulos
-- elegíveis, menos os excluídos, mais as incidências incluídas explicitamente (pelo total
-- gravado de cada uma). Nunca a própria incidência nem o total do contrato.
CREATE FUNCTION canteiro.contract_incidence_base(p_tenant UUID, p_incidence UUID) RETURNS NUMERIC
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    WITH i AS (SELECT * FROM canteiro.contract_services WHERE tenant_id = p_tenant AND id = p_incidence AND kind = 'incidence'),
    cur AS (SELECT b.* FROM canteiro.contract_incidence_bases b JOIN i ON b.incidence_id = i.id AND b.list_version = i.list_version
            WHERE b.tenant_id = p_tenant)
    SELECT coalesce((SELECT sum(p.line_total) FROM canteiro.contract_services p, i
            WHERE p.tenant_id = p_tenant AND p.contract_id = i.contract_id AND p.kind = 'priced'
              AND p.group_code IN (SELECT t.title_code FROM cur t WHERE t.entry_kind = 'title')
              AND p.id NOT IN (SELECT e.service_id FROM cur e WHERE e.entry_kind = 'exclude')), 0)
         + coalesce((SELECT sum(p.line_total) FROM canteiro.contract_services p, i
            WHERE p.tenant_id = p_tenant AND p.contract_id = i.contract_id AND p.kind = 'incidence' AND p.id <> i.id
              AND p.id IN (SELECT e.service_id FROM cur e WHERE e.entry_kind = 'incidence')), 0)
$$;
REVOKE ALL ON FUNCTION canteiro.contract_incidence_base(UUID, UUID) FROM PUBLIC;

-- Serviços prontos para formalizar (o que a ficha lista como pendência).
CREATE FUNCTION canteiro.contract_services_ready(p_tenant UUID, p_contract UUID) RETURNS boolean
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    WITH s AS (SELECT * FROM canteiro.contract_services WHERE tenant_id = p_tenant AND contract_id = p_contract),
    cur AS (SELECT b.* FROM canteiro.contract_incidence_bases b JOIN s ON s.id = b.incidence_id AND b.list_version = s.list_version
            WHERE b.tenant_id = p_tenant),
    al AS (SELECT a.* FROM canteiro.contract_service_allocations a JOIN s ON s.id = a.service_id AND a.list_version = s.list_version
           WHERE a.tenant_id = p_tenant)
    SELECT
        -- Cada obra tem serviços e eles somam exatamente a base fotografada.
        NOT EXISTS (SELECT 1 FROM canteiro.contract_works w WHERE w.tenant_id = p_tenant AND w.contract_id = p_contract
            AND (SELECT sum(x.line_total) FROM s x WHERE x.contract_work_id = w.id) IS DISTINCT FROM w.base_amount)
        -- Item com unidade, preço e origem justificada.
        AND NOT EXISTS (SELECT 1 FROM s WHERE s.kind = 'priced' AND (s.unit IS NULL OR s.unit_price IS NULL
            OR s.source_origin IS NULL OR (s.source_origin = 'manual' AND s.origin_note IS NULL)))
        AND NOT EXISTS (SELECT 1 FROM s WHERE s.kind = 'incidence' AND (s.unit IS NULL
            OR NOT EXISTS (SELECT 1 FROM cur WHERE cur.incidence_id = s.id AND cur.entry_kind = 'title')
            OR EXISTS (SELECT 1 FROM cur WHERE cur.incidence_id = s.id AND cur.entry_kind = 'title'
                AND NOT EXISTS (SELECT 1 FROM s p WHERE p.kind = 'priced' AND p.group_code = cur.title_code))
            OR EXISTS (SELECT 1 FROM cur WHERE cur.incidence_id = s.id AND cur.entry_kind = 'exclude'
                AND NOT EXISTS (SELECT 1 FROM s p WHERE p.id = cur.service_id AND p.kind = 'priced'
                    AND p.group_code IN (SELECT t.title_code FROM cur t WHERE t.incidence_id = s.id AND t.entry_kind = 'title')))
            OR EXISTS (SELECT 1 FROM cur WHERE cur.incidence_id = s.id AND cur.entry_kind = 'incidence'
                AND NOT EXISTS (SELECT 1 FROM s p WHERE p.id = cur.service_id AND p.kind = 'incidence'))
            OR s.base_amount IS DISTINCT FROM canteiro.contract_incidence_base(p_tenant, s.id)
            OR (SELECT coalesce(sum(a.percent), 0) FROM al a WHERE a.service_id = s.id) <> 100
            OR EXISTS (SELECT 1 FROM al a WHERE a.service_id = s.id AND NOT EXISTS (SELECT 1 FROM canteiro.contract_works w
                WHERE w.tenant_id = p_tenant AND w.contract_id = p_contract AND w.work_id = a.work_id))))
        AND NOT canteiro.contract_incidence_cycle(p_tenant, p_contract, NULL, NULL)
$$;
REVOKE ALL ON FUNCTION canteiro.contract_services_ready(UUID, UUID) FROM PUBLIC;

CREATE FUNCTION canteiro.contract_services_total(p_tenant UUID, p_contract UUID) RETURNS NUMERIC
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT sum(s.line_total) FROM canteiro.contract_services s WHERE s.tenant_id = p_tenant AND s.contract_id = p_contract
$$;
REVOKE ALL ON FUNCTION canteiro.contract_services_total(UUID, UUID) FROM PUBLIC;

-- Prontidão (substitui a da 0042): o informado passa a ser comparado com a soma dos
-- serviços contratados, e os serviços precisam estar prontos.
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
          -- Sem tolerância: o informado é exatamente a soma dos serviços contratados (CT-07).
          AND c.declared_value = canteiro.contract_services_total(c.tenant_id, c.id)
          AND c.document_id IS NOT NULL
          AND canteiro.contract_document_signed(c.tenant_id, c.id, c.document_id, c.document_version_id, c.document_sha256)
          AND EXISTS (SELECT 1 FROM canteiro.contract_managers g WHERE g.tenant_id = c.tenant_id AND g.contract_id = c.id AND g.inactivated_at IS NULL))
$$;

-- ---------------------------------------------------------------------------------------
-- 2. Fotografia: o banco copia os itens da base ao incluir a obra.
CREATE FUNCTION canteiro.contract_work_snapshot() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE prev TEXT := current_setting('canteiro.owner_reads_budget', true); start_at INTEGER; approved_on DATE;
BEGIN
    PERFORM set_config('canteiro.owner_reads_budget', 'on', true);
    PERFORM set_config('canteiro.contract_snapshot', NEW.id::text, true);
    SELECT coalesce(max(s.position), 0) INTO start_at FROM canteiro.contract_services s
        WHERE s.tenant_id = NEW.tenant_id AND s.contract_id = NEW.contract_id;
    IF NEW.base_kind = 'budget_revision' THEN
        SELECT (a.created_at AT TIME ZONE 'America/Sao_Paulo')::date INTO approved_on FROM canteiro.budget_review_acts a
            WHERE a.tenant_id = NEW.tenant_id AND a.revision_id = NEW.base_id AND a.action = 'approve'
            ORDER BY a.created_at DESC, a.id DESC LIMIT 1;
        INSERT INTO canteiro.contract_services(tenant_id, id, contract_id, contract_work_id, work_id, kind, position,
            group_code, group_title, code, description, unit, quantity, unit_price, line_total, price_date,
            source_kind, source_budget_id, source_revision_id, source_number, source_item_id, source_origin,
            source_catalog_edition_id, created_by, updated_by)
        SELECT NEW.tenant_id, gen_random_uuid(), NEW.contract_id, NEW.id, NEW.work_id, 'priced',
            start_at + row_number() OVER (ORDER BY gp.position, sp.position NULLS FIRST, np.position NULLS FIRST, i.position, i.id)::INTEGER,
            sg.code, g.title, i.code, i.description, i.unit, i.quantity, i.unit_price, i.line_total,
            CASE WHEN root.origin_kind = 'catalog' THEN ed.competence ELSE approved_on END,
            'budget_revision', NEW.budget_id, r.id, r.sequence, i.id,
            CASE root.origin_kind WHEN 'catalog' THEN 'catalog' ELSE 'manual' END,
            CASE WHEN root.origin_kind = 'catalog' THEN root.origin_edition_id END,
            NEW.created_by, NEW.created_by
        FROM canteiro.budget_items i
        JOIN canteiro.budget_revisions r ON r.tenant_id = i.tenant_id AND r.id = i.revision_id
        JOIN canteiro.budget_nodes n ON n.tenant_id = i.tenant_id AND n.id = i.node_id
        LEFT JOIN canteiro.budget_nodes s1 ON s1.tenant_id = n.tenant_id AND s1.id = n.parent_id
        LEFT JOIN canteiro.budget_nodes s2 ON s2.tenant_id = s1.tenant_id AND s2.id = s1.parent_id
        JOIN canteiro.budget_nodes g ON g.tenant_id = i.tenant_id AND g.id = coalesce(s2.id, s1.id, n.id) AND g.kind = 'group'
        JOIN canteiro.budget_service_groups sg ON sg.tenant_id = g.tenant_id AND sg.id = g.service_group_id
        -- Posições: grupo, etapa, subetapa (as ausentes ficam antes) e item.
        CROSS JOIN LATERAL (SELECT g.position AS position) gp
        CROSS JOIN LATERAL (SELECT CASE WHEN s2.id IS NOT NULL THEN s1.position WHEN s1.id IS NOT NULL THEN n.position END AS position) sp
        CROSS JOIN LATERAL (SELECT CASE WHEN s2.id IS NOT NULL THEN n.position END AS position) np
        -- Origem raiz: segue as cópias entre revisões até o item digitado ou do catálogo.
        CROSS JOIN LATERAL (
            WITH RECURSIVE chain(id, origin_kind, origin_item_id, origin_edition_id, depth) AS (
                SELECT i.id, i.origin_kind, i.origin_item_id, i.origin_edition_id, 1
                UNION ALL
                SELECT x.id, x.origin_kind, x.origin_item_id, x.origin_edition_id, chain.depth + 1
                FROM canteiro.budget_items x JOIN chain ON x.tenant_id = i.tenant_id AND x.id = chain.origin_item_id
                WHERE chain.origin_kind = 'copy' AND chain.depth < 1000)
            SELECT c.origin_kind, c.origin_edition_id FROM chain c WHERE c.origin_kind <> 'copy' ORDER BY c.depth LIMIT 1) root
        LEFT JOIN canteiro.catalog_editions ed ON ed.tenant_id = i.tenant_id AND ed.id = root.origin_edition_id
        WHERE i.tenant_id = NEW.tenant_id AND i.revision_id = NEW.base_id AND i.removed_at IS NULL;
    ELSE
        INSERT INTO canteiro.contract_services(tenant_id, id, contract_id, contract_work_id, work_id, kind, position,
            group_code, group_title, code, description, unit, quantity, unit_price, line_total, price_date,
            source_kind, source_budget_id, source_revision_id, source_number, source_item_id, source_decision_id,
            source_proposal_id, source_origin, created_by, updated_by)
        SELECT NEW.tenant_id, gen_random_uuid(), NEW.contract_id, NEW.id, NEW.work_id, 'priced',
            start_at + row_number() OVER (ORDER BY qi.position, qi.id)::INTEGER,
            sg.code, g.title, qi.code, qi.description, qi.unit, qi.quantity, l.unit_price,
            CASE WHEN l.unit_price IS NULL THEN 0 ELSE trunc(qi.quantity * l.unit_price, 2) END,
            (p.submitted_at AT TIME ZONE 'America/Sao_Paulo')::date,
            'supplier_choice', NEW.budget_id, q.revision_id, p.number, qi.budget_item_id, d.id, p.id, 'proposal',
            NEW.created_by, NEW.created_by
        FROM canteiro.quotation_decisions d
        JOIN canteiro.quotation_requests q ON q.tenant_id = d.tenant_id AND q.id = d.request_id
        JOIN canteiro.quotation_proposals p ON p.tenant_id = d.tenant_id AND p.id = d.proposal_id
        JOIN canteiro.quotation_items qi ON qi.tenant_id = d.tenant_id AND qi.request_id = d.request_id
        LEFT JOIN canteiro.quotation_proposal_lines l ON l.tenant_id = p.tenant_id AND l.proposal_id = p.id
            AND l.item_id = qi.id AND l.status = 'quoted'
        JOIN canteiro.budget_items i ON i.tenant_id = qi.tenant_id AND i.id = qi.budget_item_id
        JOIN canteiro.budget_nodes g ON g.tenant_id = i.tenant_id AND g.id = canteiro.budget_node_group(i.tenant_id, i.node_id)
        JOIN canteiro.budget_service_groups sg ON sg.tenant_id = g.tenant_id AND sg.id = g.service_group_id
        WHERE d.tenant_id = NEW.tenant_id AND d.id = NEW.base_id;
    END IF;
    PERFORM set_config('canteiro.contract_snapshot', '', true);
    PERFORM set_config('canteiro.owner_reads_budget', coalesce(prev, ''), true);
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION canteiro.contract_work_snapshot() FROM PUBLIC;
CREATE TRIGGER contract_work_snapshot AFTER INSERT ON canteiro.contract_works
    FOR EACH ROW EXECUTE FUNCTION canteiro.contract_work_snapshot();

-- Retirar a obra do rascunho leva junto os itens dela e as dimensões (a guarda da obra
-- confere rascunho e gestor e desfaz tudo se recusar).
CREATE FUNCTION canteiro.contract_work_unsnapshot() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
BEGIN
    IF NOT canteiro.contract_draft_by_manager(OLD.tenant_id, OLD.contract_id) THEN
        PERFORM canteiro.contract_refuse('Obras e bases do contrato só mudam no rascunho, por gestor ativo.');
    END IF;
    IF EXISTS (SELECT 1 FROM canteiro.contract_incidence_bases b
               JOIN canteiro.contract_services i ON i.tenant_id = b.tenant_id AND i.id = b.incidence_id AND i.list_version = b.list_version
               JOIN canteiro.contract_services x ON x.tenant_id = b.tenant_id AND x.id = b.service_id
               WHERE b.tenant_id = OLD.tenant_id AND b.entry_kind = 'exclude' AND x.contract_work_id = OLD.id) THEN
        PERFORM canteiro.contract_refuse('Uma incidência exclui item desta obra. Retire a exclusão na incidência antes de retirar a obra.');
    END IF;
    PERFORM set_config('canteiro.contract_unsnapshot', OLD.id::text, true);
    DELETE FROM canteiro.contract_work_dimensions WHERE tenant_id = OLD.tenant_id AND contract_work_id = OLD.id;
    DELETE FROM canteiro.contract_services WHERE tenant_id = OLD.tenant_id AND contract_work_id = OLD.id;
    PERFORM set_config('canteiro.contract_unsnapshot', '', true);
    RETURN OLD;
END $$;
REVOKE ALL ON FUNCTION canteiro.contract_work_unsnapshot() FROM PUBLIC;
CREATE TRIGGER contract_work_unsnapshot BEFORE DELETE ON canteiro.contract_works
    FOR EACH ROW EXECUTE FUNCTION canteiro.contract_work_unsnapshot();

-- ---------------------------------------------------------------------------------------
-- 3. Guarda dos serviços contratados.
CREATE FUNCTION canteiro.guard_contract_service() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE actor UUID := canteiro.contract_actor(); row_value RECORD;
BEGIN
    row_value := CASE WHEN TG_OP = 'DELETE' THEN OLD ELSE NEW END;
    IF TG_OP = 'INSERT' AND NEW.kind = 'priced' THEN
        -- Só a fotografia feita pelo banco ao incluir a obra.
        IF pg_trigger_depth() < 2 OR current_setting('canteiro.contract_snapshot', true) IS DISTINCT FROM NEW.contract_work_id::text THEN
            PERFORM canteiro.contract_refuse('Item contratado com preço vem só da base incluída no rascunho; não é digitado.');
        END IF;
        NEW.created_at := clock_timestamp();
        NEW.updated_at := NEW.created_at;
        NEW.version := 1;
        NEW.origin_note := NULL; NEW.origin_noted_by := NULL; NEW.origin_noted_at := NULL;
        RETURN NEW;
    END IF;
    IF TG_OP = 'DELETE' AND OLD.kind = 'priced' THEN
        IF pg_trigger_depth() < 2 OR current_setting('canteiro.contract_unsnapshot', true) IS DISTINCT FROM OLD.contract_work_id::text THEN
            PERFORM canteiro.contract_refuse('Item contratado sai do rascunho só junto com a obra; formalizado, não é apagado.');
        END IF;
        PERFORM set_config('canteiro.contract_service_cascade', OLD.id::text, true);
        DELETE FROM canteiro.contract_incidence_bases WHERE tenant_id = OLD.tenant_id AND incidence_id = OLD.id;
        DELETE FROM canteiro.contract_service_allocations WHERE tenant_id = OLD.tenant_id AND service_id = OLD.id;
        PERFORM set_config('canteiro.contract_service_cascade', '', true);
        RETURN OLD;
    END IF;
    IF NOT canteiro.contract_draft_by_manager(row_value.tenant_id, row_value.contract_id) THEN
        PERFORM canteiro.contract_refuse('Serviços contratados só mudam no rascunho, por gestor ativo. Enviado ou formalizado, o item é definitivo; a correção segue por ato próprio.');
    END IF;
    IF TG_OP = 'INSERT' THEN
        IF NEW.created_by IS DISTINCT FROM actor OR NEW.updated_by IS DISTINCT FROM actor OR NEW.version <> 1 OR NEW.list_version <> 1 THEN
            PERFORM canteiro.contract_refuse('A incidência é incluída pela pessoa da transação, na primeira versão da lista.');
        END IF;
        NEW.created_at := clock_timestamp();
        NEW.updated_at := NEW.created_at;
        NEW.list_changed_at := now();
        RETURN NEW;
    END IF;
    IF TG_OP = 'DELETE' THEN
        IF EXISTS (SELECT 1 FROM canteiro.contract_incidence_bases b
                   JOIN canteiro.contract_services i ON i.tenant_id = b.tenant_id AND i.id = b.incidence_id AND i.list_version = b.list_version
                   WHERE b.tenant_id = OLD.tenant_id AND b.service_id = OLD.id AND b.entry_kind = 'incidence' AND i.id <> OLD.id) THEN
            PERFORM canteiro.contract_refuse('Outra incidência inclui esta na base. Retire a inclusão antes.');
        END IF;
        PERFORM set_config('canteiro.contract_service_cascade', OLD.id::text, true);
        DELETE FROM canteiro.contract_incidence_bases WHERE tenant_id = OLD.tenant_id AND incidence_id = OLD.id;
        DELETE FROM canteiro.contract_service_allocations WHERE tenant_id = OLD.tenant_id AND service_id = OLD.id;
        PERFORM set_config('canteiro.contract_service_cascade', '', true);
        RETURN OLD;
    END IF;
    -- Atualização no rascunho.
    IF NEW.updated_by IS DISTINCT FROM actor OR NEW.version <> OLD.version + 1
       OR (NEW.tenant_id, NEW.id, NEW.contract_id, NEW.contract_work_id, NEW.work_id, NEW.kind, NEW.position, NEW.source_kind,
           NEW.source_budget_id, NEW.source_revision_id, NEW.source_number, NEW.source_item_id, NEW.source_decision_id,
           NEW.source_proposal_id, NEW.source_origin, NEW.source_catalog_edition_id, NEW.price_date, NEW.created_by, NEW.created_at)
          IS DISTINCT FROM (OLD.tenant_id, OLD.id, OLD.contract_id, OLD.contract_work_id, OLD.work_id, OLD.kind, OLD.position,
           OLD.source_kind, OLD.source_budget_id, OLD.source_revision_id, OLD.source_number, OLD.source_item_id,
           OLD.source_decision_id, OLD.source_proposal_id, OLD.source_origin, OLD.source_catalog_edition_id, OLD.price_date,
           OLD.created_by, OLD.created_at) THEN
        PERFORM canteiro.contract_refuse('Origem, posição, autoria e vínculo do item contratado são permanentes; cada mudança avança a versão.');
    END IF;
    IF OLD.kind = 'priced' THEN
        -- A fotografia econômica não muda: só a justificativa da origem.
        IF (NEW.group_code, NEW.group_title, NEW.code, NEW.description, NEW.unit, NEW.quantity, NEW.unit_price, NEW.line_total)
           IS DISTINCT FROM (OLD.group_code, OLD.group_title, OLD.code, OLD.description, OLD.unit, OLD.quantity, OLD.unit_price, OLD.line_total) THEN
            PERFORM canteiro.contract_refuse('Quantidade, preço, unidade e total do item contratado vêm da base fotografada e não mudam.');
        END IF;
        IF NEW.origin_note IS DISTINCT FROM OLD.origin_note THEN
            IF NEW.origin_note IS NULL OR NEW.origin_noted_by IS DISTINCT FROM actor THEN
                PERFORM canteiro.contract_refuse('A justificativa da origem é da pessoa da transação.');
            END IF;
            NEW.origin_noted_at := clock_timestamp();
        ELSIF (NEW.origin_noted_by, NEW.origin_noted_at) IS DISTINCT FROM (OLD.origin_noted_by, OLD.origin_noted_at) THEN
            PERFORM canteiro.contract_refuse('A autoria da justificativa não muda sem nova justificativa.');
        END IF;
    ELSE
        IF NEW.list_version NOT IN (OLD.list_version, OLD.list_version + 1) THEN
            PERFORM canteiro.contract_refuse('A lista da incidência avança uma versão por vez.');
        END IF;
        NEW.list_changed_at := CASE WHEN NEW.list_version <> OLD.list_version THEN now() ELSE OLD.list_changed_at END;
    END IF;
    NEW.updated_at := clock_timestamp();
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_contract_service() FROM PUBLIC;
CREATE TRIGGER guard_contract_service BEFORE INSERT OR UPDATE OR DELETE ON canteiro.contract_services
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_contract_service();

-- Lista e rateio: gravados na versão nova da lista, na mesma transação que a avançou;
-- nunca alterados; apagados só junto com a incidência no rascunho.
CREATE FUNCTION canteiro.guard_contract_incidence_entry() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE i RECORD; parent UUID; t RECORD;
BEGIN
    IF TG_OP = 'UPDATE' THEN
        PERFORM canteiro.contract_refuse('A lista versionada da incidência não é alterada; grave uma versão nova.');
    END IF;
    parent := ((CASE WHEN TG_OP = 'DELETE' THEN to_jsonb(OLD) ELSE to_jsonb(NEW) END)
        ->> (CASE WHEN TG_TABLE_NAME = 'contract_incidence_bases' THEN 'incidence_id' ELSE 'service_id' END))::UUID;
    IF TG_OP = 'DELETE' THEN
        IF pg_trigger_depth() < 2 OR current_setting('canteiro.contract_service_cascade', true) IS DISTINCT FROM parent::text THEN
            PERFORM canteiro.contract_refuse('A lista da incidência só sai junto com a incidência, no rascunho.');
        END IF;
        RETURN OLD;
    END IF;
    SELECT * INTO i FROM canteiro.contract_services s WHERE s.tenant_id = NEW.tenant_id AND s.id = parent;
    IF NOT FOUND OR i.kind <> 'incidence' OR NOT canteiro.contract_draft_by_manager(i.tenant_id, i.contract_id) THEN
        PERFORM canteiro.contract_refuse('A lista da incidência muda só no rascunho, por gestor ativo.');
    END IF;
    IF NEW.created_by IS DISTINCT FROM canteiro.contract_actor() OR NEW.list_version <> i.list_version OR i.list_changed_at <> now() THEN
        PERFORM canteiro.contract_refuse('A lista é gravada pela pessoa da transação, na versão que ela acabou de abrir.');
    END IF;
    IF TG_TABLE_NAME = 'contract_incidence_bases' THEN
        IF NEW.entry_kind IN ('exclude','incidence') THEN
            SELECT * INTO t FROM canteiro.contract_services s WHERE s.tenant_id = NEW.tenant_id AND s.id = NEW.service_id;
            IF NOT FOUND OR t.contract_id <> i.contract_id
               OR t.kind <> (CASE NEW.entry_kind WHEN 'exclude' THEN 'priced' ELSE 'incidence' END) THEN
                PERFORM canteiro.contract_refuse('Exclusão aponta item com preço e inclusão aponta outra incidência, do mesmo contrato.');
            END IF;
            IF NEW.entry_kind = 'incidence' AND canteiro.contract_incidence_cycle(i.tenant_id, i.contract_id, i.id, NEW.service_id) THEN
                PERFORM canteiro.contract_refuse('As incidências não podem incidir uma sobre a outra em ciclo.');
            END IF;
        END IF;
    ELSIF NOT EXISTS (SELECT 1 FROM canteiro.contract_works w WHERE w.tenant_id = NEW.tenant_id
                      AND w.contract_id = i.contract_id AND w.work_id = NEW.work_id) THEN
        PERFORM canteiro.contract_refuse('O rateio vale só entre as obras do contrato.');
    END IF;
    NEW.created_at := clock_timestamp();
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_contract_incidence_entry() FROM PUBLIC;
CREATE TRIGGER guard_contract_incidence_entry BEFORE INSERT OR UPDATE OR DELETE ON canteiro.contract_incidence_bases
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_contract_incidence_entry();
CREATE TRIGGER guard_contract_incidence_entry BEFORE INSERT OR UPDATE OR DELETE ON canteiro.contract_service_allocations
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_contract_incidence_entry();

-- Dimensões por obra, só no rascunho, por gestor.
CREATE FUNCTION canteiro.guard_contract_work_dimension() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE row_value RECORD; owner_contract UUID;
BEGIN
    row_value := CASE WHEN TG_OP = 'DELETE' THEN OLD ELSE NEW END;
    IF TG_OP = 'DELETE' AND pg_trigger_depth() >= 2
       AND current_setting('canteiro.contract_unsnapshot', true) = OLD.contract_work_id::text THEN
        RETURN OLD;
    END IF;
    SELECT w.contract_id INTO owner_contract FROM canteiro.contract_works w
        WHERE w.tenant_id = row_value.tenant_id AND w.id = row_value.contract_work_id;
    IF owner_contract IS NULL OR NOT canteiro.contract_draft_by_manager(row_value.tenant_id, owner_contract) THEN
        PERFORM canteiro.contract_refuse('Dimensões da obra mudam só no rascunho, por gestor ativo.');
    END IF;
    IF TG_OP = 'DELETE' THEN
        RETURN OLD;
    END IF;
    IF NEW.created_by IS DISTINCT FROM canteiro.contract_actor()
       OR (TG_OP = 'UPDATE' AND (NEW.tenant_id, NEW.contract_work_id, NEW.unit) IS DISTINCT FROM (OLD.tenant_id, OLD.contract_work_id, OLD.unit)) THEN
        PERFORM canteiro.contract_refuse('A dimensão é da pessoa da transação e mantém obra e unidade.');
    END IF;
    NEW.created_at := clock_timestamp();
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_contract_work_dimension() FROM PUBLIC;
CREATE TRIGGER guard_contract_work_dimension BEFORE INSERT OR UPDATE OR DELETE ON canteiro.contract_work_dimensions
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_contract_work_dimension();

DO $$
DECLARE t TEXT;
BEGIN
    FOREACH t IN ARRAY ARRAY['contract_services','contract_incidence_bases','contract_service_allocations','contract_work_dimensions'] LOOP
        EXECUTE format('ALTER TABLE canteiro.%I ENABLE ROW LEVEL SECURITY', t);
        EXECUTE format('ALTER TABLE canteiro.%I FORCE ROW LEVEL SECURITY', t);
        EXECUTE format('CREATE POLICY tenant_isolation ON canteiro.%I USING (tenant_id = NULLIF(current_setting(''canteiro.tenant_id'', true), '''')::UUID) WITH CHECK (tenant_id = NULLIF(current_setting(''canteiro.tenant_id'', true), '''')::UUID)', t);
        EXECUTE format('REVOKE ALL ON canteiro.%I FROM PUBLIC', t);
        EXECUTE format('CREATE TRIGGER %I BEFORE TRUNCATE ON canteiro.%I FOR EACH STATEMENT EXECUTE FUNCTION canteiro.reject_history_change()', t || '_no_truncate', t);
    END LOOP;
END $$;

-- Leitura só com Consultar na referência do contrato (o dono lê pelas funções internas).
CREATE POLICY contract_reader ON canteiro.contract_services AS RESTRICTIVE FOR SELECT
    USING (canteiro.owner_context() OR canteiro.budget_grant(contract_id, 'view'));
CREATE POLICY contract_reader ON canteiro.contract_incidence_bases AS RESTRICTIVE FOR SELECT
    USING (canteiro.owner_context() OR EXISTS (SELECT 1 FROM canteiro.contract_services s
        WHERE s.tenant_id = contract_incidence_bases.tenant_id AND s.id = contract_incidence_bases.incidence_id));
CREATE POLICY contract_reader ON canteiro.contract_service_allocations AS RESTRICTIVE FOR SELECT
    USING (canteiro.owner_context() OR EXISTS (SELECT 1 FROM canteiro.contract_services s
        WHERE s.tenant_id = contract_service_allocations.tenant_id AND s.id = contract_service_allocations.service_id));
CREATE POLICY contract_reader ON canteiro.contract_work_dimensions AS RESTRICTIVE FOR SELECT
    USING (canteiro.owner_context() OR EXISTS (SELECT 1 FROM canteiro.contract_works w
        WHERE w.tenant_id = contract_work_dimensions.tenant_id AND w.id = contract_work_dimensions.contract_work_id));

-- Conferência dos serviços lida pela ficha: só a quem tem vínculo no contrato, na empresa
-- da sessão.
CREATE FUNCTION canteiro.contract_service_checks(p_tenant UUID, p_contract UUID, OUT services_ready boolean, OUT services_total NUMERIC)
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT s.ok AND canteiro.contract_services_ready(p_tenant, p_contract),
        CASE WHEN s.ok THEN canteiro.contract_services_total(p_tenant, p_contract) END
    FROM (SELECT canteiro.contract_caller(p_tenant, p_contract) AS ok) s
$$;
REVOKE ALL ON FUNCTION canteiro.contract_service_checks(UUID, UUID) FROM PUBLIC;

-- ---------------------------------------------------------------------------------------
-- 7. Revisão-base vinculada a contrato, marcada na formalização.
CREATE FUNCTION canteiro.contract_link_revisions() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE prev TEXT := current_setting('canteiro.owner_reads_budget', true);
BEGIN
    IF OLD.state = 'submitted' AND NEW.state = 'formalized' THEN
        PERFORM set_config('canteiro.owner_reads_budget', 'on', true);
        PERFORM set_config('canteiro.contract_linking', NEW.id::text, true);
        UPDATE canteiro.budget_revisions r SET contract_linked = true
            WHERE r.tenant_id = NEW.tenant_id AND NOT r.contract_linked AND r.id IN (
                SELECT w.base_id FROM canteiro.contract_works w
                WHERE w.tenant_id = NEW.tenant_id AND w.contract_id = NEW.id AND w.base_kind = 'budget_revision');
        PERFORM set_config('canteiro.contract_linking', '', true);
        PERFORM set_config('canteiro.owner_reads_budget', coalesce(prev, ''), true);
    END IF;
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION canteiro.contract_link_revisions() FROM PUBLIC;
CREATE TRIGGER contract_link_revisions AFTER UPDATE ON canteiro.contracts
    FOR EACH ROW EXECUTE FUNCTION canteiro.contract_link_revisions();

-- A guarda da revisão (0038) aceita agora uma só mudança nova: a marca de vínculo, feita
-- dentro da formalização, numa revisão aprovada que é base do contrato formalizado. O resto
-- do texto é o da 0038.
CREATE OR REPLACE FUNCTION canteiro.guard_budget_revision() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE src RECORD; act TEXT;
BEGIN
    IF TG_OP = 'UPDATE' AND NOT OLD.contract_linked AND NEW.contract_linked THEN
        IF pg_trigger_depth() < 2 OR (to_jsonb(NEW) - 'contract_linked') IS DISTINCT FROM (to_jsonb(OLD) - 'contract_linked')
           OR OLD.state <> 'approved' OR NOT EXISTS (
               SELECT 1 FROM canteiro.contract_works w JOIN canteiro.contracts c ON c.tenant_id = w.tenant_id AND c.id = w.contract_id
               WHERE w.tenant_id = NEW.tenant_id AND w.base_kind = 'budget_revision' AND w.base_id = NEW.id
                 AND c.state = 'formalized' AND c.id::text = current_setting('canteiro.contract_linking', true)) THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Sequência, origem, autoria e vínculo de contrato da revisão não mudam.';
        END IF;
        RETURN NEW;
    END IF;
    IF TG_OP = 'INSERT' THEN
        IF NEW.created_by IS DISTINCT FROM canteiro.budget_actor() OR NEW.updated_by IS DISTINCT FROM NEW.created_by
           OR NOT (canteiro.actor_is_admin() OR canteiro.budget_editor(NEW.budget_id)) THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Revisão incluída pelo administrador ou por gestor com vínculo de edição.';
        END IF;
        IF NEW.state <> 'in_review' OR NEW.contract_linked OR NEW.version <> 1
           OR NOT EXISTS (SELECT 1 FROM canteiro.budget_variations v WHERE v.tenant_id = NEW.tenant_id
               AND v.id = NEW.variation_id AND v.budget_id = NEW.budget_id) THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A revisão nasce em conferência, sem contrato e sem aprovação, na variação do mesmo orçamento.';
        END IF;
        IF NEW.sequence = 1 THEN
            IF NEW.source_revision_id IS NOT NULL THEN
                RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A primeira revisão da variação não tem revisão de origem.';
            END IF;
            RETURN NEW;
        END IF;
        -- Nova revisão temporal (issue 20): só gestor com vínculo de edição.
        IF NOT canteiro.budget_editor(NEW.budget_id) THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Nova revisão só por gestor com vínculo de edição neste orçamento.';
        END IF;
        SELECT r.variation_id, r.budget_id INTO src FROM canteiro.budget_revisions r
            WHERE r.tenant_id = NEW.tenant_id AND r.id = NEW.source_revision_id;
        IF NOT FOUND OR src.variation_id IS DISTINCT FROM NEW.variation_id OR src.budget_id IS DISTINCT FROM NEW.budget_id THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A nova revisão parte de uma revisão da mesma variação.';
        END IF;
        IF NEW.sequence IS DISTINCT FROM (SELECT max(r.sequence) + 1 FROM canteiro.budget_revisions r
            WHERE r.tenant_id = NEW.tenant_id AND r.variation_id = NEW.variation_id) THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A nova revisão recebe o número seguinte da variação.';
        END IF;
        IF NEW.creation_mode = 'update' AND NOT EXISTS (SELECT 1 FROM canteiro.catalog_editions e
            WHERE e.tenant_id = NEW.tenant_id AND e.id = NEW.price_edition_id AND e.status = 'published' AND e.withdrawn_at IS NULL) THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A atualização usa uma edição de catálogo disponibilizada e não retirada.';
        END IF;
        -- Marca da transação que criou a revisão: as linhas copiadas são gravadas nela.
        NEW.created_at := now();
        NEW.updated_at := now();
        RETURN NEW;
    END IF;
    IF NEW.tenant_id IS DISTINCT FROM OLD.tenant_id OR NEW.id IS DISTINCT FROM OLD.id
       OR NEW.budget_id IS DISTINCT FROM OLD.budget_id OR NEW.variation_id IS DISTINCT FROM OLD.variation_id
       OR NEW.sequence IS DISTINCT FROM OLD.sequence
       OR NEW.contract_linked IS DISTINCT FROM OLD.contract_linked OR NEW.created_by IS DISTINCT FROM OLD.created_by
       OR NEW.created_at IS DISTINCT FROM OLD.created_at
       OR NEW.source_revision_id IS DISTINCT FROM OLD.source_revision_id OR NEW.creation_mode IS DISTINCT FROM OLD.creation_mode
       OR NEW.price_edition_id IS DISTINCT FROM OLD.price_edition_id OR NEW.creation_reason IS DISTINCT FROM OLD.creation_reason THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Sequência, origem, autoria e vínculo de contrato da revisão não mudam.';
    END IF;
    -- Situação (issue 21): só com o ato registrado de quem age, nesta transação e na versão
    -- atual; muda só a situação, a versão seguinte e o autor. O horário da última
    -- alteração da planilha não muda, e a planilha não muda junto.
    IF NEW.state IS DISTINCT FROM OLD.state THEN
        act := CASE
            WHEN OLD.state = 'in_review' AND NEW.state = 'finalized' THEN 'finalize'
            WHEN OLD.state = 'finalized' AND NEW.state = 'in_review' THEN 'return'
            WHEN OLD.state = 'finalized' AND NEW.state = 'approved' THEN 'approve'
            WHEN OLD.state = 'approved' AND NEW.state = 'in_review' AND NOT OLD.contract_linked THEN 'unapprove'
        END;
        IF act IS NULL OR canteiro.budget_actor() IS NULL OR NEW.updated_by IS DISTINCT FROM canteiro.budget_actor()
           OR NEW.version <> OLD.version + 1 OR NEW.updated_at IS DISTINCT FROM OLD.updated_at
           OR OLD.updated_at >= now()
           OR NOT EXISTS (SELECT 1 FROM canteiro.budget_review_acts a WHERE a.tenant_id = NEW.tenant_id
               AND a.revision_id = NEW.id AND a.action = act AND a.revision_version = OLD.version
               AND a.actor_id = canteiro.budget_actor() AND a.created_at >= now()) THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'A situação da revisão muda só com o ato registrado de quem age, na versão atual, sem mudar a planilha junto.';
        END IF;
        RETURN NEW;
    END IF;
    IF OLD.source_revision_id IS NOT NULL AND OLD.created_at = now() THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A revisão criada agora não muda na mesma operação; altere depois, com a reserva de edição.';
    END IF;
    IF NEW.version <> OLD.version + 1 OR NEW.updated_by IS DISTINCT FROM canteiro.budget_actor()
       OR NOT canteiro.budget_sheet_writable(NEW.id) THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'A revisão só muda com a reserva de edição vigente de gestor com vínculo de edição.';
    END IF;
    NEW.updated_at := now();
    RETURN NEW;
END $$;

COMMENT ON FUNCTION canteiro.guard_budget_revision() IS 'Guarda da revisão (0038), com a marca de vínculo a contrato feita na formalização (0045).';
