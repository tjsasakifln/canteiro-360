-- Issue 17: composições, insumos, BDI e incidências. Decisão 0015 (P1 a P14), pendente de
-- confirmação. Regras de origem: ORC14, ORC16, ORC17 e ORC18 (SIC-001, Guia de Orçamento,
-- pp.20 e 32 a 49), conforme docs/regras/orcamentos-medicoes.md; as fórmulas são do
-- Canteiro 360 (política C360-PRECO-1, docs/regras/calculos.md §3.1), não do SICOP.
--
-- O banco garante, também contra SQL direto do papel de execução:
-- - isolamento por empresa; leitura só por quem lê catálogos (mesmas permissões da 0026);
-- - rascunho só por quem tem Preparar edições de catálogo, com a autoria registrada;
-- - publicação só por quem tem Revisar e disponibilizar edições e não editou a revisão;
-- - revisão publicada e seus componentes não mudam; nada é excluído;
-- - coeficientes, custos e preços não negativos; desconto de 0% a 100%; BDI, encargos e
--   incidências de 0% a 1.000%; incidência sem a própria linha nem a categoria de
--   incidências na base;
-- - composição não referencia a si mesma, direta ou indiretamente (trava por empresa);
-- - componente de outra composição só da revisão publicada vigente dela, ao publicar;
-- - edição de catálogo publicada e não retirada para publicar a revisão; item do código
--   existente na edição e unidade igual ou com conversão registrada;
-- - cálculo registrado imutável, só de revisões publicadas, com o PU recalculado pelo
--   banco a partir do custo direto e dos parâmetros da revisão do conjunto;
-- - composição usada por outra composição ativa não é arquivada.
-- O banco não refaz a soma das linhas (memória): isso é da aplicação, com testes de
-- domínio e vetores independentes (docs/validacao/ISSUE-017.md).

CREATE TABLE canteiro.pricing_parameter_sets (
    tenant_id UUID NOT NULL REFERENCES canteiro.organizations(tenant_id),
    id UUID NOT NULL,
    name TEXT NOT NULL CHECK (char_length(btrim(name)) BETWEEN 2 AND 120 AND name !~ '[[:cntrl:]]'),
    current_revision INTEGER,
    version BIGINT NOT NULL DEFAULT 1 CHECK (version > 0),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id)
);
CREATE UNIQUE INDEX pricing_parameter_sets_name ON canteiro.pricing_parameter_sets(tenant_id, lower(btrim(name)));

CREATE TABLE canteiro.pricing_parameter_revisions (
    tenant_id UUID NOT NULL,
    set_id UUID NOT NULL,
    revision INTEGER NOT NULL CHECK (revision BETWEEN 1 AND 9999),
    status TEXT NOT NULL DEFAULT 'draft' CHECK (status IN ('draft','published','superseded')),
    policy TEXT NOT NULL CHECK (policy = 'C360-PRECO-1'),
    base_month DATE NOT NULL CHECK (extract(day FROM base_month) = 1 AND base_month BETWEEN DATE '1990-01-01' AND DATE '2100-12-01'),
    reference_label TEXT NOT NULL CHECK (char_length(btrim(reference_label)) BETWEEN 2 AND 160 AND reference_label !~ '[[:cntrl:]]'),
    reference_salary NUMERIC(20,2) CHECK (reference_salary >= 0),
    hours_per_month NUMERIC(20,6) CHECK (hours_per_month > 0),
    charges_percent NUMERIC(12,6) CHECK (charges_percent BETWEEN 0 AND 1000),
    charges_mode TEXT NOT NULL CHECK (charges_mode IN ('apply','incorporated')),
    bdi_percent NUMERIC(12,6) NOT NULL CHECK (bdi_percent BETWEEN 0 AND 1000),
    bdi_mode TEXT NOT NULL CHECK (bdi_mode IN ('apply','incorporated')),
    discount_percent NUMERIC(12,6) NOT NULL CHECK (discount_percent BETWEEN 0 AND 100),
    equipment_interest_percent NUMERIC(12,6) CHECK (equipment_interest_percent BETWEEN 0 AND 1000),
    editors UUID[] NOT NULL CHECK (cardinality(editors) BETWEEN 1 AND 100),
    version BIGINT NOT NULL DEFAULT 1 CHECK (version > 0),
    published_by UUID REFERENCES canteiro_auth.users(id),
    published_at TIMESTAMPTZ,
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, set_id, revision),
    FOREIGN KEY (tenant_id, set_id) REFERENCES canteiro.pricing_parameter_sets(tenant_id, id),
    CHECK (charges_mode = 'incorporated' OR charges_percent IS NOT NULL),
    CHECK ((status = 'draft') = (published_at IS NULL AND published_by IS NULL)),
    CHECK (published_by IS NULL OR NOT (published_by = ANY (editors)))
);
CREATE UNIQUE INDEX pricing_parameter_one_draft ON canteiro.pricing_parameter_revisions(tenant_id, set_id) WHERE status = 'draft';
CREATE UNIQUE INDEX pricing_parameter_one_published ON canteiro.pricing_parameter_revisions(tenant_id, set_id) WHERE status = 'published';
ALTER TABLE canteiro.pricing_parameter_sets ADD FOREIGN KEY (tenant_id, id, current_revision)
    REFERENCES canteiro.pricing_parameter_revisions(tenant_id, set_id, revision) DEFERRABLE INITIALLY DEFERRED;

CREATE TABLE canteiro.compositions (
    tenant_id UUID NOT NULL REFERENCES canteiro.organizations(tenant_id),
    id UUID NOT NULL,
    code TEXT NOT NULL CHECK (code ~ '^[A-Za-z0-9][A-Za-z0-9._/-]{0,39}$'),
    description TEXT NOT NULL CHECK (char_length(btrim(description)) BETWEEN 2 AND 300 AND description !~ '[[:cntrl:]]'),
    unit TEXT NOT NULL CHECK (unit IN ('un','m','m²','m³','kg','t','L','h','mês','km','t·km','m³·km')),
    kind TEXT NOT NULL CHECK (kind IN ('service','transport')),
    status TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active','archived')),
    archived_reason TEXT CHECK (archived_reason IS NULL OR (char_length(btrim(archived_reason)) BETWEEN 10 AND 500 AND archived_reason !~ '[[:cntrl:]]')),
    archived_by UUID REFERENCES canteiro_auth.users(id),
    archived_at TIMESTAMPTZ,
    current_revision INTEGER,
    version BIGINT NOT NULL DEFAULT 1 CHECK (version > 0),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    CHECK ((status = 'archived') = (archived_at IS NOT NULL AND archived_by IS NOT NULL AND archived_reason IS NOT NULL))
);
CREATE UNIQUE INDEX compositions_code ON canteiro.compositions(tenant_id, upper(code));

CREATE TABLE canteiro.composition_revisions (
    tenant_id UUID NOT NULL,
    composition_id UUID NOT NULL,
    revision INTEGER NOT NULL CHECK (revision BETWEEN 1 AND 9999),
    status TEXT NOT NULL DEFAULT 'draft' CHECK (status IN ('draft','published','superseded')),
    policy TEXT NOT NULL CHECK (policy = 'C360-PRECO-1'),
    edition_id UUID NOT NULL,
    cost_mode TEXT NOT NULL CHECK (cost_mode IN ('formula','informed')),
    informed_cost NUMERIC(20,6) CHECK (informed_cost >= 0),
    informed_basis TEXT CHECK (informed_basis IN ('direct_cost','selling_price')),
    informed_origin TEXT CHECK (informed_origin IS NULL OR (char_length(btrim(informed_origin)) BETWEEN 5 AND 300 AND informed_origin !~ '[[:cntrl:]]')),
    productivity NUMERIC(20,6) CHECK (productivity > 0),
    editors UUID[] NOT NULL CHECK (cardinality(editors) BETWEEN 1 AND 100),
    version BIGINT NOT NULL DEFAULT 1 CHECK (version > 0),
    published_by UUID REFERENCES canteiro_auth.users(id),
    published_at TIMESTAMPTZ,
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, composition_id, revision),
    FOREIGN KEY (tenant_id, composition_id) REFERENCES canteiro.compositions(tenant_id, id),
    FOREIGN KEY (tenant_id, edition_id) REFERENCES canteiro.catalog_editions(tenant_id, id),
    CHECK ((cost_mode = 'informed') = (informed_cost IS NOT NULL AND informed_basis IS NOT NULL AND informed_origin IS NOT NULL)),
    CHECK (cost_mode = 'informed' OR (informed_cost IS NULL AND informed_basis IS NULL AND informed_origin IS NULL)),
    CHECK ((status = 'draft') = (published_at IS NULL AND published_by IS NULL)),
    CHECK (published_by IS NULL OR NOT (published_by = ANY (editors)))
);
CREATE UNIQUE INDEX composition_one_draft ON canteiro.composition_revisions(tenant_id, composition_id) WHERE status = 'draft';
CREATE UNIQUE INDEX composition_one_published ON canteiro.composition_revisions(tenant_id, composition_id) WHERE status = 'published';
ALTER TABLE canteiro.compositions ADD FOREIGN KEY (tenant_id, id, current_revision)
    REFERENCES canteiro.composition_revisions(tenant_id, composition_id, revision) DEFERRABLE INITIALLY DEFERRED;

CREATE TABLE canteiro.composition_components (
    tenant_id UUID NOT NULL,
    composition_id UUID NOT NULL,
    revision INTEGER NOT NULL,
    position INTEGER NOT NULL CHECK (position BETWEEN 1 AND 200),
    kind TEXT NOT NULL CHECK (kind IN ('item','crew','child','transport','incidence')),
    category TEXT NOT NULL CHECK (category IN ('fuel','material','labor','equipment','service','transport','incidence')),
    item_code TEXT CHECK (item_code IS NULL OR item_code ~ '^[A-Za-z0-9][A-Za-z0-9._/-]{0,39}$'),
    line_unit TEXT CHECK (line_unit IS NULL OR line_unit IN ('un','m','m²','m³','kg','t','L','h','mês','km','t·km','m³·km')),
    coefficient NUMERIC(20,6) CHECK (coefficient >= 0),
    equipment_use TEXT CHECK (equipment_use IS NULL OR equipment_use IN ('productive','unproductive')),
    child_id UUID,
    child_revision INTEGER,
    mass NUMERIC(20,6) CHECK (mass >= 0),
    distance NUMERIC(20,6) CHECK (distance >= 0),
    distance_unit TEXT CHECK (distance_unit IS NULL OR distance_unit IN ('km','m')),
    distance_confirmed BOOLEAN NOT NULL DEFAULT false,
    incidence_rate NUMERIC(12,6) CHECK (incidence_rate BETWEEN 0 AND 1000),
    base_positions INTEGER[] NOT NULL DEFAULT '{}' CHECK (cardinality(base_positions) <= 200),
    base_categories TEXT[] NOT NULL DEFAULT '{}' CHECK (base_categories <@ ARRAY['fuel','material','labor','equipment','service','transport']::TEXT[]),
    PRIMARY KEY (tenant_id, composition_id, revision, position),
    FOREIGN KEY (tenant_id, composition_id, revision) REFERENCES canteiro.composition_revisions(tenant_id, composition_id, revision),
    FOREIGN KEY (tenant_id, child_id, child_revision) REFERENCES canteiro.composition_revisions(tenant_id, composition_id, revision),
    CHECK ((kind = 'child') = (child_id IS NOT NULL AND child_revision IS NOT NULL)),
    CHECK (child_id IS DISTINCT FROM composition_id),
    CHECK ((kind IN ('item','crew','transport')) = (item_code IS NOT NULL)),
    CHECK ((kind = 'incidence') = (incidence_rate IS NOT NULL)),
    CHECK ((kind = 'incidence') = (category = 'incidence')),
    CHECK (kind IN ('incidence','transport') OR coefficient IS NOT NULL),
    CHECK ((kind = 'item') = (line_unit IS NOT NULL)),
    CHECK ((kind = 'transport') = (mass IS NOT NULL AND distance IS NOT NULL AND distance_unit IS NOT NULL)),
    CHECK (distance_unit IS DISTINCT FROM 'm' OR distance_confirmed),
    CHECK (kind <> 'crew' OR category IN ('labor','equipment')),
    CHECK (equipment_use IS NULL OR category = 'equipment'),
    CHECK (kind = 'incidence' OR (cardinality(base_positions) = 0 AND cardinality(base_categories) = 0)),
    CHECK (kind <> 'incidence' OR cardinality(base_positions) + cardinality(base_categories) > 0),
    -- Critério 3: a base da incidência não inclui a própria linha.
    CHECK (NOT (position = ANY (base_positions)))
);
CREATE INDEX composition_components_child ON canteiro.composition_components(tenant_id, child_id) WHERE child_id IS NOT NULL;
CREATE INDEX composition_components_code ON canteiro.composition_components(tenant_id, item_code) WHERE item_code IS NOT NULL;

CREATE TABLE canteiro.composition_calculations (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    composition_id UUID NOT NULL,
    revision INTEGER NOT NULL,
    set_id UUID NOT NULL,
    set_revision INTEGER NOT NULL,
    policy TEXT NOT NULL CHECK (policy = 'C360-PRECO-1'),
    basis TEXT NOT NULL CHECK (basis IN ('direct_cost','selling_price')),
    direct_cost NUMERIC(20,6) NOT NULL CHECK (direct_cost >= 0),
    unit_price NUMERIC(20,6) NOT NULL CHECK (unit_price >= 0),
    free BOOLEAN NOT NULL,
    memory JSONB NOT NULL CHECK (jsonb_typeof(memory) = 'object' AND octet_length(memory::text) <= 262144),
    input_hash BYTEA NOT NULL CHECK (octet_length(input_hash) = 32),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    UNIQUE (tenant_id, composition_id, revision, set_id, set_revision),
    FOREIGN KEY (tenant_id, composition_id, revision) REFERENCES canteiro.composition_revisions(tenant_id, composition_id, revision),
    FOREIGN KEY (tenant_id, set_id, set_revision) REFERENCES canteiro.pricing_parameter_revisions(tenant_id, set_id, revision)
);

DO $$
DECLARE t TEXT;
BEGIN
    FOREACH t IN ARRAY ARRAY['pricing_parameter_sets','pricing_parameter_revisions','compositions','composition_revisions','composition_components','composition_calculations'] LOOP
        EXECUTE format('ALTER TABLE canteiro.%I ENABLE ROW LEVEL SECURITY', t);
        EXECUTE format('ALTER TABLE canteiro.%I FORCE ROW LEVEL SECURITY', t);
        EXECUTE format('CREATE POLICY tenant_isolation ON canteiro.%I USING (tenant_id = NULLIF(current_setting(''canteiro.tenant_id'', true), '''')::UUID) WITH CHECK (tenant_id = NULLIF(current_setting(''canteiro.tenant_id'', true), '''')::UUID)', t);
        EXECUTE format('CREATE POLICY pricing_read ON canteiro.%I AS RESTRICTIVE FOR SELECT USING (canteiro.catalog_reader())', t);
        EXECUTE format('CREATE POLICY pricing_insert ON canteiro.%I AS RESTRICTIVE FOR INSERT WITH CHECK (canteiro.actor_has(''catalog_manage'') OR canteiro.actor_has(''catalog_review''))', t);
        IF t <> 'composition_components' THEN
            EXECUTE format('CREATE POLICY pricing_author ON canteiro.%I AS RESTRICTIVE FOR INSERT WITH CHECK (created_by = NULLIF(current_setting(''canteiro.actor_id'', true), '''')::UUID)', t);
        END IF;
        EXECUTE format('CREATE TRIGGER %I BEFORE TRUNCATE ON canteiro.%I FOR EACH STATEMENT EXECUTE FUNCTION canteiro.reject_history_change()', t || '_no_truncate', t);
        EXECUTE format('CREATE POLICY pricing_update ON canteiro.%I AS RESTRICTIVE FOR UPDATE USING (canteiro.actor_has(''catalog_manage'') OR canteiro.actor_has(''catalog_review''))', t);
        EXECUTE format('REVOKE ALL ON canteiro.%I FROM PUBLIC', t);
    END LOOP;
END $$;

CREATE FUNCTION canteiro.pricing_actor() RETURNS UUID LANGUAGE sql STABLE
    SET search_path = pg_catalog AS $$
    SELECT NULLIF(current_setting('canteiro.actor_id', true), '')::UUID
$$;
REVOKE ALL ON FUNCTION canteiro.pricing_actor() FROM PUBLIC;

-- Revisões (de composição e de conjunto de parâmetros): rascunho por quem prepara, com a
-- autoria acumulada; publicação por outra pessoa que revisa; publicada só vira substituída.
CREATE FUNCTION canteiro.guard_pricing_revision() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE
    actor UUID := canteiro.pricing_actor();
BEGIN
    IF TG_OP = 'DELETE' THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Revisões de preço não são removidas.';
    END IF;
    IF TG_OP = 'INSERT' THEN
        IF NEW.status <> 'draft' OR NEW.version <> 1 OR NEW.editors <> ARRAY[actor]
           OR NEW.created_by IS DISTINCT FROM actor OR NOT canteiro.actor_has('catalog_manage') THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Rascunho só por quem prepara, em nome próprio.';
        END IF;
        RETURN NEW;
    END IF;
    IF NEW.version <> OLD.version + 1 THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A versão da revisão avança uma a cada alteração.';
    END IF;
    IF NEW.created_by IS DISTINCT FROM OLD.created_by OR NEW.created_at IS DISTINCT FROM OLD.created_at
       OR NEW.revision IS DISTINCT FROM OLD.revision OR NEW.policy IS DISTINCT FROM OLD.policy THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'A identidade da revisão não muda.';
    END IF;
    IF OLD.status = 'draft' AND NEW.status = 'draft' THEN
        IF NOT canteiro.actor_has('catalog_manage') OR NOT (OLD.editors <@ NEW.editors)
           OR NOT (actor = ANY (NEW.editors)) OR NOT (NEW.editors <@ (OLD.editors || actor)) THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Só quem prepara altera o rascunho, e a autoria é acumulada.';
        END IF;
        RETURN NEW;
    END IF;
    IF OLD.status = 'draft' AND NEW.status = 'published' THEN
        IF NOT canteiro.actor_has('catalog_review') OR actor = ANY (OLD.editors)
           OR NEW.published_by IS DISTINCT FROM actor OR NEW.editors <> OLD.editors THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Outra pessoa, com a permissão de revisão e que não editou a revisão, publica.';
        END IF;
        RETURN NEW;
    END IF;
    IF OLD.status = 'published' AND NEW.status = 'superseded' THEN
        IF NOT canteiro.actor_has('catalog_review') THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Só quem revisa substitui a revisão publicada, ao publicar outra.';
        END IF;
        IF NEW.published_by IS DISTINCT FROM OLD.published_by OR NEW.published_at IS DISTINCT FROM OLD.published_at
           OR NEW.editors <> OLD.editors THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Revisão publicada não muda; só é substituída.';
        END IF;
        RETURN NEW;
    END IF;
    RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Revisão publicada não muda; só é substituída por outra.';
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_pricing_revision() FROM PUBLIC;
CREATE TRIGGER guard_pricing_revision BEFORE INSERT OR UPDATE OR DELETE ON canteiro.pricing_parameter_revisions
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_pricing_revision();
CREATE TRIGGER guard_pricing_revision BEFORE INSERT OR UPDATE OR DELETE ON canteiro.composition_revisions
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_pricing_revision();

-- Conteúdo da revisão publicada de parâmetros não muda (o gatilho genérico confere a
-- situação; aqui, os valores).
CREATE FUNCTION canteiro.freeze_parameter_values() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    IF OLD.status <> 'draft' AND (NEW.base_month, NEW.reference_label, NEW.reference_salary, NEW.hours_per_month,
        NEW.charges_percent, NEW.charges_mode, NEW.bdi_percent, NEW.bdi_mode, NEW.discount_percent,
        NEW.equipment_interest_percent) IS DISTINCT FROM (OLD.base_month, OLD.reference_label, OLD.reference_salary,
        OLD.hours_per_month, OLD.charges_percent, OLD.charges_mode, OLD.bdi_percent, OLD.bdi_mode,
        OLD.discount_percent, OLD.equipment_interest_percent) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Parâmetros publicados não mudam; crie nova revisão.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.freeze_parameter_values() FROM PUBLIC;
CREATE TRIGGER freeze_parameter_values BEFORE UPDATE ON canteiro.pricing_parameter_revisions
    FOR EACH ROW EXECUTE FUNCTION canteiro.freeze_parameter_values();

-- Revisão de composição: valores congelados fora do rascunho; publicação confere a
-- edição do catálogo e os componentes de outras composições.
CREATE FUNCTION canteiro.check_composition_revision() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE
    stale INTEGER;
BEGIN
    IF TG_OP = 'UPDATE' AND OLD.status <> 'draft' AND (NEW.edition_id, NEW.cost_mode, NEW.informed_cost, NEW.informed_basis,
        NEW.informed_origin, NEW.productivity) IS DISTINCT FROM (OLD.edition_id, OLD.cost_mode, OLD.informed_cost,
        OLD.informed_basis, OLD.informed_origin, OLD.productivity) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Revisão publicada não muda; crie nova revisão.';
    END IF;
    IF (TG_OP = 'INSERT' OR NEW.status = 'published') AND NOT EXISTS (SELECT 1 FROM canteiro.compositions c
            WHERE c.tenant_id = NEW.tenant_id AND c.id = NEW.composition_id AND c.status = 'active') THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Composição arquivada não recebe nova revisão.';
    END IF;
    IF TG_OP = 'UPDATE' AND OLD.status = 'draft' AND NEW.status = 'published' THEN
        IF NOT EXISTS (SELECT 1 FROM canteiro.catalog_editions e WHERE e.tenant_id = NEW.tenant_id
                AND e.id = NEW.edition_id AND e.status = 'published' AND e.withdrawn_at IS NULL) THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A edição do catálogo precisa estar disponível e não retirada.';
        END IF;
        SELECT count(*) INTO stale FROM canteiro.composition_components c
        LEFT JOIN canteiro.composition_revisions r ON r.tenant_id = c.tenant_id AND r.composition_id = c.child_id AND r.revision = c.child_revision
        WHERE c.tenant_id = NEW.tenant_id AND c.composition_id = NEW.composition_id AND c.revision = NEW.revision
          AND c.kind = 'child' AND r.status IS DISTINCT FROM 'published';
        IF stale > 0 THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Componente de outra composição só pela revisão publicada vigente dela.';
        END IF;
        IF NEW.cost_mode = 'formula' AND NOT EXISTS (SELECT 1 FROM canteiro.composition_components c
                WHERE c.tenant_id = NEW.tenant_id AND c.composition_id = NEW.composition_id AND c.revision = NEW.revision) THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Composição calculada precisa de componentes.';
        END IF;
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.check_composition_revision() FROM PUBLIC;
CREATE TRIGGER check_composition_revision BEFORE INSERT OR UPDATE ON canteiro.composition_revisions
    FOR EACH ROW EXECUTE FUNCTION canteiro.check_composition_revision();

-- Componentes só mudam em rascunho, por quem prepara; item existe na edição da revisão,
-- com a mesma unidade ou com conversão registrada; nenhum ciclo entre composições.
CREATE FUNCTION canteiro.guard_composition_component() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE
    r_status TEXT;
    r_edition UUID;
    r_editors UUID[];
    child_status TEXT;
    row_unit TEXT;
    row_category TEXT;
    cycle BOOLEAN;
BEGIN
    SELECT r.status, r.edition_id, r.editors INTO r_status, r_edition, r_editors FROM canteiro.composition_revisions r
    WHERE r.tenant_id = COALESCE(NEW.tenant_id, OLD.tenant_id)
      AND r.composition_id = COALESCE(NEW.composition_id, OLD.composition_id)
      AND r.revision = COALESCE(NEW.revision, OLD.revision);
    IF r_status IS DISTINCT FROM 'draft' OR NOT canteiro.actor_has('catalog_manage')
       OR NOT (canteiro.pricing_actor() = ANY (r_editors)) THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Componentes só mudam no rascunho, por quem o edita.';
    END IF;
    IF TG_OP = 'DELETE' THEN
        RETURN OLD;
    END IF;
    IF NEW.item_code IS NOT NULL THEN
        SELECT ir.unit, ir.category INTO row_unit, row_category
        FROM canteiro.catalog_editions e
        JOIN canteiro.catalog_import_rows ir ON ir.tenant_id = e.tenant_id AND ir.import_id = e.published_import_id
        WHERE e.tenant_id = NEW.tenant_id AND e.id = r_edition AND e.status = 'published'
          AND ir.code = NEW.item_code AND cardinality(ir.problems) = 0;
        IF row_unit IS NULL THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'O item não existe na edição do catálogo da revisão.';
        END IF;
        IF NOT (CASE row_category WHEN 'material' THEN NEW.category IN ('material','fuel') ELSE NEW.category = row_category END) THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A categoria do componente não corresponde à do item do catálogo.';
        END IF;
        IF NEW.kind = 'crew' AND row_unit <> 'h' THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Integrante de equipe usa item com preço por hora.';
        END IF;
        IF NEW.kind = 'transport' AND row_unit <> 't·km' THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Transporte por fórmula usa item com preço por t·km.';
        END IF;
        IF NEW.kind = 'item' AND NEW.line_unit <> row_unit AND NOT EXISTS (
            SELECT 1 FROM canteiro.catalog_unit_conversions v JOIN canteiro.catalog_editions e
              ON e.tenant_id = v.tenant_id AND e.catalog_id = v.catalog_id
            WHERE v.tenant_id = NEW.tenant_id AND e.id = r_edition AND v.code = NEW.item_code
              AND LEAST(v.from_unit, v.to_unit) = LEAST(NEW.line_unit, row_unit)
              AND GREATEST(v.from_unit, v.to_unit) = GREATEST(NEW.line_unit, row_unit)) THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Unidade diferente da do item exige conversão registrada.';
        END IF;
    END IF;
    IF NEW.child_id IS NOT NULL THEN
        SELECT c.status INTO child_status FROM canteiro.compositions c WHERE c.tenant_id = NEW.tenant_id AND c.id = NEW.child_id;
        IF child_status IS DISTINCT FROM 'active' THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Composição arquivada não compõe outra.';
        END IF;
        -- Escritas no grafo da empresa em série; a busca usa os rascunhos e as publicadas.
        PERFORM pg_advisory_xact_lock(hashtext('canteiro.composition_graph'), hashtext(NEW.tenant_id::text));
        WITH RECURSIVE reach(id) AS (
            SELECT NEW.child_id
            UNION
            SELECT c.child_id FROM reach
            JOIN canteiro.composition_revisions r ON r.tenant_id = NEW.tenant_id AND r.composition_id = reach.id
                AND r.status IN ('draft','published')
            JOIN canteiro.composition_components c ON c.tenant_id = r.tenant_id AND c.composition_id = r.composition_id
                AND c.revision = r.revision AND c.child_id IS NOT NULL
        )
        SELECT EXISTS (SELECT 1 FROM reach WHERE id = NEW.composition_id) INTO cycle;
        IF cycle THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A composição não pode depender de si mesma.';
        END IF;
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_composition_component() FROM PUBLIC;
CREATE TRIGGER guard_composition_component BEFORE INSERT OR UPDATE OR DELETE ON canteiro.composition_components
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_composition_component();

-- Composição: identidade imutável; arquivar exige motivo e recusa composição usada por
-- outra composição ativa (rascunho ou publicada vigente).
CREATE FUNCTION canteiro.guard_composition() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    IF TG_OP = 'DELETE' THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Composições não são removidas; arquive com motivo.';
    END IF;
    IF NEW.code IS DISTINCT FROM OLD.code OR NEW.kind IS DISTINCT FROM OLD.kind OR NEW.unit IS DISTINCT FROM OLD.unit
       OR NEW.created_by IS DISTINCT FROM OLD.created_by OR NEW.created_at IS DISTINCT FROM OLD.created_at THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Código, unidade e tipo da composição não mudam.';
    END IF;
    IF OLD.status = 'archived' AND NEW IS DISTINCT FROM OLD THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Composição arquivada não muda.';
    END IF;
    IF NEW.version <> OLD.version + 1 THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A versão da composição avança uma a cada alteração.';
    END IF;
    IF NEW.status = 'archived' AND OLD.status = 'active' THEN
        IF NEW.archived_by IS DISTINCT FROM canteiro.pricing_actor() OR NOT canteiro.actor_has('catalog_manage') THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Arquivamento em nome próprio.';
        END IF;
        PERFORM pg_advisory_xact_lock(hashtext('canteiro.composition_graph'), hashtext(NEW.tenant_id::text));
        IF EXISTS (SELECT 1 FROM canteiro.composition_components c
            JOIN canteiro.composition_revisions r ON r.tenant_id = c.tenant_id AND r.composition_id = c.composition_id
                AND r.revision = c.revision AND r.status IN ('draft','published')
            JOIN canteiro.compositions p ON p.tenant_id = r.tenant_id AND p.id = r.composition_id AND p.status = 'active'
            WHERE c.tenant_id = NEW.tenant_id AND c.child_id = NEW.id) THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Composição usada por outra composição ativa não é arquivada.';
        END IF;
    END IF;
    IF NEW.current_revision IS DISTINCT FROM OLD.current_revision AND NOT EXISTS (
        SELECT 1 FROM canteiro.composition_revisions r WHERE r.tenant_id = NEW.tenant_id
          AND r.composition_id = NEW.id AND r.revision = NEW.current_revision AND r.status = 'published') THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A revisão vigente é a publicada.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_composition() FROM PUBLIC;
CREATE TRIGGER guard_composition BEFORE UPDATE OR DELETE ON canteiro.compositions
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_composition();

CREATE FUNCTION canteiro.guard_parameter_set() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    IF TG_OP = 'DELETE' THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Conjuntos de parâmetros não são removidos.';
    END IF;
    IF NEW.created_by IS DISTINCT FROM OLD.created_by OR NEW.version <> OLD.version + 1 THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A versão do conjunto avança uma a cada alteração.';
    END IF;
    IF NEW.current_revision IS DISTINCT FROM OLD.current_revision AND NOT EXISTS (
        SELECT 1 FROM canteiro.pricing_parameter_revisions r WHERE r.tenant_id = NEW.tenant_id
          AND r.set_id = NEW.id AND r.revision = NEW.current_revision AND r.status = 'published') THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A revisão vigente é a publicada.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_parameter_set() FROM PUBLIC;
CREATE TRIGGER guard_parameter_set BEFORE UPDATE OR DELETE ON canteiro.pricing_parameter_sets
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_parameter_set();

-- Cálculo registrado: só de revisões publicadas; PU conferido pelo banco a partir do
-- custo direto e dos parâmetros (critério 1 e 5); imutável.
CREATE FUNCTION canteiro.check_composition_calculation() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE
    p RECORD;
    c RECORD;
    expected NUMERIC;
    bdi NUMERIC;
BEGIN
    SELECT * INTO p FROM canteiro.pricing_parameter_revisions r
    WHERE r.tenant_id = NEW.tenant_id AND r.set_id = NEW.set_id AND r.revision = NEW.set_revision;
    SELECT * INTO c FROM canteiro.composition_revisions r
    WHERE r.tenant_id = NEW.tenant_id AND r.composition_id = NEW.composition_id AND r.revision = NEW.revision;
    IF p.status IS DISTINCT FROM 'published' OR c.status IS DISTINCT FROM 'published'
       OR NEW.created_by IS DISTINCT FROM canteiro.pricing_actor() THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Cálculo só de revisões publicadas, em nome próprio.';
    END IF;
    IF c.cost_mode = 'informed' AND (NEW.direct_cost <> c.informed_cost OR NEW.basis <> c.informed_basis) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Custo informado diferente do registrado na revisão.';
    END IF;
    IF c.cost_mode = 'formula' AND NEW.basis <> 'direct_cost' THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Composição calculada tem base de custo direto.';
    END IF;
    IF NEW.basis = 'selling_price' THEN
        expected := NEW.direct_cost;
    ELSE
        bdi := CASE WHEN p.bdi_mode = 'apply' THEN p.bdi_percent ELSE 0 END;
        expected := round(NEW.direct_cost * (1 + bdi / 100) * (1 - p.discount_percent / 100), 6);
    END IF;
    IF NEW.unit_price <> expected OR NEW.free <> (NEW.basis = 'direct_cost' AND p.discount_percent = 100) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Preço unitário diferente da política C360-PRECO-1 para estes parâmetros.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.check_composition_calculation() FROM PUBLIC;
CREATE TRIGGER check_composition_calculation BEFORE INSERT ON canteiro.composition_calculations
    FOR EACH ROW EXECUTE FUNCTION canteiro.check_composition_calculation();
CREATE TRIGGER composition_calculations_immutable BEFORE UPDATE OR DELETE ON canteiro.composition_calculations
    FOR EACH ROW EXECUTE FUNCTION canteiro.reject_history_change();
