-- Revisões, cópia, duplicação e atualização de preços do orçamento (issue 20; decisão
-- 0018; política C360-ATUALIZACAO-1). A aplicação autoriza, calcula e mostra a prévia; o
-- banco repete, contra instruções diretas do papel de execução:
-- 1. nova revisão temporal na mesma variação: só gestor com vínculo de edição, a partir
--    de uma revisão da mesma variação, com o número seguinte, modo (duplicar mantendo
--    preços ou atualizar pela edição de referência), motivo, em conferência, sem contrato
--    e sem aprovação herdada; no máximo uma revisão em preparação por variação; origem,
--    modo, edição e motivo não mudam depois;
-- 2. na transação que cria a revisão, cada nível, serviço e o cronograma vêm da revisão de
--    origem: mesmos código, unidade, descrição, quantidade, posição, nível e origem; preço
--    igual ao da origem (duplicar) ou ao da edição escolhida quando ela tem o código na
--    mesma unidade (atualizar). Nada mais entra, muda ou sai nessa transação, e a ligação
--    com a origem não muda depois;
-- 3. atualização de preços na revisão em preparação (nunca na aprovada ou vinculada):
--    registro imutável com fator de 0 (exclusive) a 10, até 10 casas, índice coerente com
--    o fator, competência, motivo e alcance; cada linha parte do preço vigente e vai para
--    arredondar6(preço × fator); ao fim da transação a planilha tem esse preço, o resumo
--    confere com as linhas, "todos" cobre cada serviço ativo e acumular fator sobre linha
--    já atualizada exige a confirmação registrada.

-- 1. Revisão com origem.
ALTER TABLE canteiro.budget_revisions
    ADD COLUMN source_revision_id UUID,
    ADD COLUMN creation_mode TEXT CHECK (creation_mode IN ('duplicate','update')),
    ADD COLUMN price_edition_id UUID,
    ADD COLUMN creation_reason TEXT CHECK (creation_reason IS NULL OR
        (char_length(btrim(creation_reason)) BETWEEN 10 AND 500 AND creation_reason !~ '[[:cntrl:]]')),
    ADD CONSTRAINT budget_revisions_source FOREIGN KEY (tenant_id, source_revision_id)
        REFERENCES canteiro.budget_revisions(tenant_id, id),
    ADD CONSTRAINT budget_revisions_edition FOREIGN KEY (tenant_id, price_edition_id)
        REFERENCES canteiro.catalog_editions(tenant_id, id),
    ADD CONSTRAINT budget_revisions_lineage CHECK (
        (source_revision_id IS NULL) = (sequence = 1)
        AND (source_revision_id IS NULL) = (creation_mode IS NULL)
        AND (source_revision_id IS NULL) = (creation_reason IS NULL)
        AND (coalesce(creation_mode, '') = 'update') = (price_edition_id IS NOT NULL)
        AND (source_revision_id IS NULL OR source_revision_id <> id));
-- Uma revisão em preparação por variação (decisão 0018, R2).
CREATE UNIQUE INDEX budget_revisions_preparing ON canteiro.budget_revisions (tenant_id, variation_id)
    WHERE state = 'in_review';

-- Revisão criada nesta transação a partir de outra: a hora de início da transação é a da
-- criação e a versão ainda é a 1.
CREATE FUNCTION canteiro.budget_revision_creating(p_revision UUID) RETURNS boolean LANGUAGE sql STABLE
    SET search_path = pg_catalog AS $$
    SELECT EXISTS (SELECT 1 FROM canteiro.budget_revisions r
        WHERE r.tenant_id = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID
          AND r.id = p_revision AND r.source_revision_id IS NOT NULL AND r.version = 1 AND r.created_at = now())
$$;
REVOKE ALL ON FUNCTION canteiro.budget_revision_creating(UUID) FROM PUBLIC;

CREATE OR REPLACE FUNCTION canteiro.guard_budget_revision() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE src RECORD;
BEGIN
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
       OR NEW.sequence IS DISTINCT FROM OLD.sequence OR NEW.state IS DISTINCT FROM OLD.state
       OR NEW.contract_linked IS DISTINCT FROM OLD.contract_linked OR NEW.created_by IS DISTINCT FROM OLD.created_by
       OR NEW.created_at IS DISTINCT FROM OLD.created_at
       OR NEW.source_revision_id IS DISTINCT FROM OLD.source_revision_id OR NEW.creation_mode IS DISTINCT FROM OLD.creation_mode
       OR NEW.price_edition_id IS DISTINCT FROM OLD.price_edition_id OR NEW.creation_reason IS DISTINCT FROM OLD.creation_reason THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Situação, sequência, origem e vínculo de contrato da revisão não mudam nesta etapa.';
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

-- 2. Níveis e serviços com predecessora na revisão de origem.
ALTER TABLE canteiro.budget_nodes ADD COLUMN predecessor_node_id UUID,
    ADD CONSTRAINT budget_nodes_predecessor FOREIGN KEY (tenant_id, predecessor_node_id)
        REFERENCES canteiro.budget_nodes(tenant_id, id);
CREATE UNIQUE INDEX budget_nodes_predecessor_once ON canteiro.budget_nodes (tenant_id, revision_id, predecessor_node_id)
    WHERE predecessor_node_id IS NOT NULL;
ALTER TABLE canteiro.budget_items ADD COLUMN predecessor_item_id UUID,
    ADD CONSTRAINT budget_items_predecessor FOREIGN KEY (tenant_id, predecessor_item_id)
        REFERENCES canteiro.budget_items(tenant_id, id);
CREATE UNIQUE INDEX budget_items_predecessor_once ON canteiro.budget_items (tenant_id, revision_id, predecessor_item_id)
    WHERE predecessor_item_id IS NOT NULL;

CREATE FUNCTION canteiro.guard_budget_node_lineage() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE creating BOOLEAN; src UUID; p RECORD; parent_pred UUID;
BEGIN
    IF TG_OP = 'UPDATE' THEN
        IF NEW.predecessor_node_id IS DISTINCT FROM OLD.predecessor_node_id THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A ligação do nível com a revisão de origem não muda.';
        END IF;
        RETURN NEW;
    END IF;
    creating := canteiro.budget_revision_creating(NEW.revision_id);
    IF NEW.predecessor_node_id IS NULL THEN
        IF creating THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Na criação da revisão, cada nível vem da revisão de origem.';
        END IF;
        RETURN NEW;
    END IF;
    SELECT r.source_revision_id INTO src FROM canteiro.budget_revisions r
        WHERE r.tenant_id = NEW.tenant_id AND r.id = NEW.revision_id;
    IF NOT creating THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Nível ligado à origem só entra na operação que cria a revisão.';
    END IF;
    SELECT n.revision_id, n.kind, n.title, n.service_group_id, n.position, n.parent_id, n.removed_at INTO p
        FROM canteiro.budget_nodes n WHERE n.tenant_id = NEW.tenant_id AND n.id = NEW.predecessor_node_id;
    IF NOT FOUND OR p.revision_id IS DISTINCT FROM src OR p.removed_at IS NOT NULL OR p.kind IS DISTINCT FROM NEW.kind
       OR p.title IS DISTINCT FROM NEW.title OR p.service_group_id IS DISTINCT FROM NEW.service_group_id
       OR p.position IS DISTINCT FROM NEW.position THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'O nível copiado tem o tipo, o título, o grupo de serviço e a posição do nível ativo de origem.';
    END IF;
    IF NEW.parent_id IS NOT NULL THEN
        SELECT n.predecessor_node_id INTO parent_pred FROM canteiro.budget_nodes n
            WHERE n.tenant_id = NEW.tenant_id AND n.id = NEW.parent_id AND n.revision_id = NEW.revision_id;
    END IF;
    IF parent_pred IS DISTINCT FROM p.parent_id THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'O nível copiado fica sob a cópia do mesmo nível de origem.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_budget_node_lineage() FROM PUBLIC;
CREATE TRIGGER guard_budget_node_lineage BEFORE INSERT OR UPDATE ON canteiro.budget_nodes
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_budget_node_lineage();

-- Origem da linha (substitui a da migração 0032, que continua valendo para as linhas sem
-- predecessora).
CREATE OR REPLACE FUNCTION canteiro.guard_budget_item_origin() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE
    reference NUMERIC;
    found_rows INTEGER;
    o RECORD;
    rev RECORD;
    c RECORD;
    node_pred UUID;
    creating BOOLEAN;
    found_item BOOLEAN;
BEGIN
    IF TG_OP = 'UPDATE' THEN
        IF NEW.origin_unit_price IS DISTINCT FROM OLD.origin_unit_price THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'O preço de referência da linha não muda.';
        END IF;
        IF NEW.predecessor_item_id IS DISTINCT FROM OLD.predecessor_item_id THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A ligação do serviço com a revisão de origem não muda.';
        END IF;
        RETURN NEW;
    END IF;
    creating := canteiro.budget_revision_creating(NEW.revision_id);
    IF NEW.predecessor_item_id IS NOT NULL OR creating THEN
        IF NEW.predecessor_item_id IS NULL THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Na criação da revisão, cada serviço vem da revisão de origem.';
        END IF;
        IF NOT creating THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Serviço ligado à origem só entra na operação que cria a revisão.';
        END IF;
        SELECT r.source_revision_id, r.creation_mode, r.price_edition_id INTO rev FROM canteiro.budget_revisions r
            WHERE r.tenant_id = NEW.tenant_id AND r.id = NEW.revision_id;
        SELECT i.revision_id, i.node_id, i.position, i.code, i.description, i.unit, i.quantity, i.unit_price,
               i.origin_kind, i.origin_edition_id, i.origin_item_id, i.origin_revision_id, i.origin_unit_price, i.removed_at
            INTO o FROM canteiro.budget_items i WHERE i.tenant_id = NEW.tenant_id AND i.id = NEW.predecessor_item_id;
        found_item := FOUND;
        SELECT n.predecessor_node_id INTO node_pred FROM canteiro.budget_nodes n
            WHERE n.tenant_id = NEW.tenant_id AND n.id = NEW.node_id AND n.revision_id = NEW.revision_id;
        IF NOT found_item OR o.revision_id IS DISTINCT FROM rev.source_revision_id OR o.removed_at IS NOT NULL
           OR o.code IS DISTINCT FROM NEW.code OR o.unit IS DISTINCT FROM NEW.unit
           OR o.description IS DISTINCT FROM NEW.description OR o.quantity <> NEW.quantity
           OR o.position IS DISTINCT FROM NEW.position OR node_pred IS DISTINCT FROM o.node_id THEN
            RAISE EXCEPTION USING ERRCODE = '23514',
                MESSAGE = 'O serviço copiado tem o código, a unidade, a descrição, a quantidade, a posição e o nível do serviço ativo de origem.';
        END IF;
        IF rev.creation_mode = 'update' THEN
            SELECT max(r.unit) AS unit, max(r.unit_price) AS unit_price, count(*) AS n INTO c
            FROM canteiro.catalog_import_rows r
            JOIN canteiro.catalog_editions e ON e.tenant_id = r.tenant_id AND e.published_import_id = r.import_id
            WHERE r.tenant_id = NEW.tenant_id AND e.id = rev.price_edition_id AND e.status = 'published'
              AND e.withdrawn_at IS NULL AND r.code = NEW.code AND cardinality(r.problems) = 0;
            IF c.n = 1 AND c.unit_price IS NOT NULL AND c.unit = o.unit THEN
                IF NEW.unit_price <> c.unit_price OR NEW.origin_kind <> 'catalog'
                   OR NEW.origin_edition_id IS DISTINCT FROM rev.price_edition_id
                   OR NEW.origin_item_id IS NOT NULL OR NEW.origin_revision_id IS NOT NULL THEN
                    RAISE EXCEPTION USING ERRCODE = '23514',
                        MESSAGE = 'Na revisão com preços atualizados, o serviço que está na edição escolhida recebe o preço dela.';
                END IF;
                NEW.origin_unit_price := c.unit_price;
                RETURN NEW;
            END IF;
        END IF;
        IF NEW.unit_price <> o.unit_price OR NEW.origin_kind IS DISTINCT FROM o.origin_kind
           OR NEW.origin_edition_id IS DISTINCT FROM o.origin_edition_id OR NEW.origin_item_id IS DISTINCT FROM o.origin_item_id
           OR NEW.origin_revision_id IS DISTINCT FROM o.origin_revision_id THEN
            RAISE EXCEPTION USING ERRCODE = '23514',
                MESSAGE = 'O serviço copiado mantém o preço e a procedência da origem quando não há preço novo da edição.';
        END IF;
        NEW.origin_unit_price := o.origin_unit_price;
        RETURN NEW;
    END IF;
    IF NEW.origin_kind = 'catalog' THEN
        SELECT max(r.unit_price), count(*) INTO reference, found_rows
        FROM canteiro.catalog_import_rows r
        JOIN canteiro.catalog_editions e ON e.tenant_id = r.tenant_id AND e.published_import_id = r.import_id
        WHERE r.tenant_id = NEW.tenant_id AND e.id = NEW.origin_edition_id AND e.status = 'published'
          AND e.withdrawn_at IS NULL AND r.code = NEW.code AND cardinality(r.problems) = 0;
        IF found_rows <> 1 OR reference IS NULL OR reference <> NEW.unit_price THEN
            RAISE EXCEPTION USING ERRCODE = '23514',
                MESSAGE = 'Serviço do catálogo entra com o código e o preço da edição escolhida.';
        END IF;
        NEW.origin_unit_price := reference;
    ELSIF NEW.origin_kind = 'copy' THEN
        SELECT i.code, i.unit, i.quantity, i.unit_price, i.removed_at INTO o
        FROM canteiro.budget_items i
        WHERE i.tenant_id = NEW.tenant_id AND i.id = NEW.origin_item_id AND i.revision_id = NEW.origin_revision_id;
        IF NOT FOUND OR o.removed_at IS NOT NULL OR o.code IS DISTINCT FROM NEW.code OR o.unit IS DISTINCT FROM NEW.unit
           OR o.quantity <> NEW.quantity OR o.unit_price <> NEW.unit_price THEN
            RAISE EXCEPTION USING ERRCODE = '23514',
                MESSAGE = 'A cópia entra com o código, a unidade, a quantidade e o preço da linha de origem ativa.';
        END IF;
        NEW.origin_unit_price := o.unit_price;
    ELSE
        NEW.origin_unit_price := NULL;
    END IF;
    RETURN NEW;
END $$;

-- Cronograma copiado na criação: o mesmo da origem.
CREATE FUNCTION canteiro.guard_budget_schedule_lineage() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE src UUID; ok BOOLEAN;
BEGIN
    IF NOT canteiro.budget_revision_creating(NEW.revision_id) THEN RETURN NEW; END IF;
    SELECT r.source_revision_id INTO src FROM canteiro.budget_revisions r
        WHERE r.tenant_id = NEW.tenant_id AND r.id = NEW.revision_id;
    IF TG_TABLE_NAME = 'budget_schedules' THEN
        ok := EXISTS (SELECT 1 FROM canteiro.budget_schedules s WHERE s.tenant_id = NEW.tenant_id AND s.revision_id = src
            AND s.start_date = NEW.start_date AND s.duration_days = NEW.duration_days
            AND s.calendar_policy = NEW.calendar_policy AND s.civil_reason IS NOT DISTINCT FROM NEW.civil_reason);
    ELSIF TG_TABLE_NAME = 'budget_schedule_periods' THEN
        ok := EXISTS (SELECT 1 FROM canteiro.budget_schedule_periods p WHERE p.tenant_id = NEW.tenant_id
            AND p.revision_id = src AND p.position = NEW.position AND p.start_date = NEW.start_date
            AND p.end_date = NEW.end_date AND p.days = NEW.days AND p.residual = NEW.residual);
    ELSE
        ok := EXISTS (SELECT 1 FROM canteiro.budget_schedule_cells c
            JOIN canteiro.budget_schedule_periods sp ON sp.tenant_id = c.tenant_id AND sp.id = c.period_id
            JOIN canteiro.budget_schedule_periods tp ON tp.tenant_id = c.tenant_id AND tp.id = NEW.period_id
                AND tp.revision_id = NEW.revision_id AND tp.position = sp.position
            JOIN canteiro.budget_nodes g ON g.tenant_id = c.tenant_id AND g.id = NEW.group_id
                AND g.revision_id = NEW.revision_id AND g.predecessor_node_id = c.group_id
            WHERE c.tenant_id = NEW.tenant_id AND c.revision_id = src AND c.percent = NEW.percent);
    END IF;
    IF NOT ok THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Na criação da revisão, o cronograma é o da revisão de origem.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_budget_schedule_lineage() FROM PUBLIC;
CREATE TRIGGER guard_budget_schedule_lineage BEFORE INSERT ON canteiro.budget_schedules
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_budget_schedule_lineage();
CREATE TRIGGER guard_budget_schedule_lineage BEFORE INSERT ON canteiro.budget_schedule_periods
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_budget_schedule_lineage();
CREATE TRIGGER guard_budget_schedule_lineage BEFORE INSERT ON canteiro.budget_schedule_cells
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_budget_schedule_lineage();

-- Na transação que cria a revisão, o que foi copiado não muda nem sai, e nenhuma operação
-- ou atualização de preço entra.
CREATE FUNCTION canteiro.guard_budget_creating() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE revision UUID;
BEGIN
    IF TG_OP = 'DELETE' THEN revision := OLD.revision_id; ELSE revision := NEW.revision_id; END IF;
    IF canteiro.budget_revision_creating(revision) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A revisão criada agora não muda na mesma operação; altere depois, com a reserva de edição.';
    END IF;
    IF TG_OP = 'DELETE' THEN RETURN OLD; END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_budget_creating() FROM PUBLIC;
DO $$
DECLARE t TEXT;
BEGIN
    FOREACH t IN ARRAY ARRAY['budget_nodes','budget_items','budget_schedules','budget_schedule_periods','budget_schedule_cells'] LOOP
        EXECUTE format('CREATE TRIGGER %I BEFORE UPDATE OR DELETE ON canteiro.%I FOR EACH ROW EXECUTE FUNCTION canteiro.guard_budget_creating()', t || '_creating', t);
    END LOOP;
END $$;
CREATE TRIGGER budget_operations_creating BEFORE INSERT OR UPDATE OR DELETE ON canteiro.budget_operations
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_budget_creating();

-- Ao fim da transação que cria a revisão: a cópia está completa (cada nível e serviço
-- ativo da origem, o cronograma, seus períodos e os percentuais dos grupos copiados).
CREATE FUNCTION canteiro.check_budget_revision_copy() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE missing BOOLEAN;
BEGIN
    IF NEW.source_revision_id IS NULL THEN RETURN NULL; END IF;
    missing := EXISTS (SELECT 1 FROM canteiro.budget_nodes n WHERE n.tenant_id = NEW.tenant_id
            AND n.revision_id = NEW.source_revision_id AND n.removed_at IS NULL
            AND NOT EXISTS (SELECT 1 FROM canteiro.budget_nodes c WHERE c.tenant_id = n.tenant_id
                AND c.revision_id = NEW.id AND c.predecessor_node_id = n.id))
        OR EXISTS (SELECT 1 FROM canteiro.budget_items i WHERE i.tenant_id = NEW.tenant_id
            AND i.revision_id = NEW.source_revision_id AND i.removed_at IS NULL
            AND NOT EXISTS (SELECT 1 FROM canteiro.budget_items c WHERE c.tenant_id = i.tenant_id
                AND c.revision_id = NEW.id AND c.predecessor_item_id = i.id))
        OR (SELECT count(*) FROM canteiro.budget_schedules s WHERE s.tenant_id = NEW.tenant_id AND s.revision_id = NEW.source_revision_id)
           <> (SELECT count(*) FROM canteiro.budget_schedules s WHERE s.tenant_id = NEW.tenant_id AND s.revision_id = NEW.id)
        OR (SELECT count(*) FROM canteiro.budget_schedule_periods p WHERE p.tenant_id = NEW.tenant_id AND p.revision_id = NEW.source_revision_id)
           <> (SELECT count(*) FROM canteiro.budget_schedule_periods p WHERE p.tenant_id = NEW.tenant_id AND p.revision_id = NEW.id)
        OR (SELECT count(*) FROM canteiro.budget_schedule_cells c JOIN canteiro.budget_nodes g ON g.tenant_id = c.tenant_id
                AND g.id = c.group_id AND g.removed_at IS NULL
            WHERE c.tenant_id = NEW.tenant_id AND c.revision_id = NEW.source_revision_id)
           <> (SELECT count(*) FROM canteiro.budget_schedule_cells c WHERE c.tenant_id = NEW.tenant_id AND c.revision_id = NEW.id);
    IF missing THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A nova revisão leva cada nível, serviço e o cronograma da revisão de origem.';
    END IF;
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION canteiro.check_budget_revision_copy() FROM PUBLIC;
CREATE CONSTRAINT TRIGGER check_budget_revision_copy AFTER INSERT ON canteiro.budget_revisions
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION canteiro.check_budget_revision_copy();

-- 3. Atualização de preços por fator ou índice.
CREATE TABLE canteiro.budget_price_updates (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    revision_id UUID NOT NULL,
    operation_id UUID NOT NULL,
    policy TEXT NOT NULL CHECK (policy = 'C360-ATUALIZACAO-1'),
    basis TEXT NOT NULL CHECK (basis IN ('factor','index')),
    factor NUMERIC NOT NULL CHECK (factor > 0 AND factor <= 10 AND scale(factor) <= 10),
    index_name TEXT CHECK (index_name IS NULL OR (char_length(btrim(index_name)) BETWEEN 2 AND 80 AND index_name !~ '[[:cntrl:]]')),
    index_base NUMERIC CHECK (index_base IS NULL OR (index_base > 0 AND index_base < 10000000000 AND scale(index_base) <= 10)),
    index_current NUMERIC CHECK (index_current IS NULL OR (index_current > 0 AND index_current < 10000000000 AND scale(index_current) <= 10)),
    base_month DATE CHECK (base_month IS NULL OR extract(day FROM base_month) = 1),
    reference_month DATE NOT NULL CHECK (extract(day FROM reference_month) = 1),
    reason TEXT NOT NULL CHECK (char_length(btrim(reason)) BETWEEN 10 AND 500 AND reason !~ '[[:cntrl:]]'),
    scope TEXT NOT NULL CHECK (scope IN ('selection','all')),
    line_count INTEGER NOT NULL CHECK (line_count BETWEEN 1 AND 10000),
    total_before NUMERIC NOT NULL CHECK (scale(total_before) <= 2),
    total_after NUMERIC NOT NULL CHECK (scale(total_after) <= 2),
    accumulated BOOLEAN NOT NULL,
    actor_id UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, revision_id) REFERENCES canteiro.budget_revisions(tenant_id, id),
    CONSTRAINT budget_price_updates_operation FOREIGN KEY (tenant_id, operation_id)
        REFERENCES canteiro.budget_operations(tenant_id, id) DEFERRABLE INITIALLY DEFERRED,
    CONSTRAINT budget_price_updates_once UNIQUE (tenant_id, operation_id),
    CHECK ((basis = 'index') = (index_name IS NOT NULL AND index_base IS NOT NULL AND index_current IS NOT NULL AND base_month IS NOT NULL)),
    CHECK (basis = 'factor' OR factor = canteiro.pricing_round_ratio(index_current, index_base, 10)),
    CHECK (base_month IS NULL OR base_month <= reference_month)
);
CREATE INDEX budget_price_updates_revision ON canteiro.budget_price_updates (tenant_id, revision_id, created_at);

CREATE TABLE canteiro.budget_price_update_lines (
    tenant_id UUID NOT NULL,
    update_id UUID NOT NULL,
    item_id UUID NOT NULL,
    revision_id UUID NOT NULL,
    quantity NUMERIC NOT NULL,
    price_before NUMERIC NOT NULL CHECK (price_before >= 0 AND scale(price_before) <= 6),
    price_after NUMERIC NOT NULL CHECK (price_after >= 0 AND price_after < 100000000000000 AND scale(price_after) <= 6),
    total_before NUMERIC NOT NULL,
    total_after NUMERIC NOT NULL,
    PRIMARY KEY (tenant_id, update_id, item_id),
    FOREIGN KEY (tenant_id, update_id) REFERENCES canteiro.budget_price_updates(tenant_id, id),
    FOREIGN KEY (tenant_id, item_id) REFERENCES canteiro.budget_items(tenant_id, id),
    FOREIGN KEY (tenant_id, revision_id) REFERENCES canteiro.budget_revisions(tenant_id, id),
    CHECK (total_before = trunc(quantity * price_before, 2) AND total_after = trunc(quantity * price_after, 2))
);
CREATE INDEX budget_price_update_lines_item ON canteiro.budget_price_update_lines (tenant_id, item_id);

CREATE FUNCTION canteiro.guard_budget_price_update() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    IF TG_OP <> 'INSERT' THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'O registro da atualização de preços não muda nem sai.';
    END IF;
    IF NEW.actor_id IS DISTINCT FROM canteiro.budget_actor() THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'A atualização de preços registra quem a fez.';
    END IF;
    NEW.created_at := now();
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_budget_price_update() FROM PUBLIC;
CREATE TRIGGER guard_budget_price_update BEFORE INSERT OR UPDATE OR DELETE ON canteiro.budget_price_updates
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_budget_price_update();

CREATE FUNCTION canteiro.guard_budget_price_update_line() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE u RECORD; i RECORD;
BEGIN
    IF TG_OP <> 'INSERT' THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A linha da atualização de preços não muda nem sai.';
    END IF;
    SELECT x.revision_id, x.factor, x.created_at INTO u FROM canteiro.budget_price_updates x
        WHERE x.tenant_id = NEW.tenant_id AND x.id = NEW.update_id;
    IF NOT FOUND OR u.revision_id IS DISTINCT FROM NEW.revision_id OR u.created_at <> now() THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A linha pertence a uma atualização de preços desta mesma operação.';
    END IF;
    SELECT s.revision_id, s.quantity, s.unit_price, s.removed_at INTO i FROM canteiro.budget_items s
        WHERE s.tenant_id = NEW.tenant_id AND s.id = NEW.item_id;
    IF NOT FOUND OR i.revision_id IS DISTINCT FROM NEW.revision_id OR i.removed_at IS NOT NULL
       OR i.quantity <> NEW.quantity OR i.unit_price <> NEW.price_before THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A linha parte da quantidade e do preço atuais de um serviço ativo da revisão.';
    END IF;
    IF NEW.price_after <> round(NEW.price_before * u.factor, 6) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'O preço novo é o preço atual vezes o fator, arredondado a 6 casas.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_budget_price_update_line() FROM PUBLIC;
CREATE TRIGGER guard_budget_price_update_line BEFORE INSERT OR UPDATE OR DELETE ON canteiro.budget_price_update_lines
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_budget_price_update_line();

-- Ao fim da transação: a planilha tem o preço novo de cada linha.
CREATE FUNCTION canteiro.check_budget_price_update_line() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM canteiro.budget_items s WHERE s.tenant_id = NEW.tenant_id AND s.id = NEW.item_id
        AND s.removed_at IS NULL AND s.unit_price = NEW.price_after AND s.line_total = NEW.total_after) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A planilha fica com o preço atualizado de cada linha registrada.';
    END IF;
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION canteiro.check_budget_price_update_line() FROM PUBLIC;
CREATE CONSTRAINT TRIGGER check_budget_price_update_line AFTER INSERT ON canteiro.budget_price_update_lines
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION canteiro.check_budget_price_update_line();

-- Ao fim da transação: resumo, operação, alcance e acúmulo conferem.
CREATE FUNCTION canteiro.check_budget_price_update() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE lines INTEGER; before_sum NUMERIC; after_sum NUMERIC; actives INTEGER; covered INTEGER; prior BOOLEAN;
BEGIN
    SELECT count(*), coalesce(sum(l.total_before), 0), coalesce(sum(l.total_after), 0) INTO lines, before_sum, after_sum
        FROM canteiro.budget_price_update_lines l WHERE l.tenant_id = NEW.tenant_id AND l.update_id = NEW.id;
    IF lines <> NEW.line_count OR before_sum <> NEW.total_before OR after_sum <> NEW.total_after THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'O resumo da atualização de preços confere com as linhas.';
    END IF;
    IF NOT EXISTS (SELECT 1 FROM canteiro.budget_operations o
        JOIN canteiro.budget_revisions r ON r.tenant_id = o.tenant_id AND r.id = o.revision_id
        WHERE o.tenant_id = NEW.tenant_id AND o.id = NEW.operation_id AND o.revision_id = NEW.revision_id
          AND o.kind = 'prices_update' AND o.actor_id = NEW.actor_id AND o.to_version = r.version) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A atualização de preços é a operação que gerou a versão atual da revisão.';
    END IF;
    IF NEW.scope = 'all' THEN
        SELECT count(*) INTO actives FROM canteiro.budget_items s
            WHERE s.tenant_id = NEW.tenant_id AND s.revision_id = NEW.revision_id AND s.removed_at IS NULL;
        SELECT count(*) INTO covered FROM canteiro.budget_items s
            JOIN canteiro.budget_price_update_lines l ON l.tenant_id = s.tenant_id AND l.item_id = s.id AND l.update_id = NEW.id
            WHERE s.tenant_id = NEW.tenant_id AND s.revision_id = NEW.revision_id AND s.removed_at IS NULL;
        IF actives <> covered OR actives <> lines THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A atualização em todos os serviços atinge cada serviço ativo da revisão.';
        END IF;
    END IF;
    prior := EXISTS (SELECT 1 FROM canteiro.budget_price_update_lines l
        JOIN canteiro.budget_price_update_lines p ON p.tenant_id = l.tenant_id AND p.item_id = l.item_id AND p.update_id <> l.update_id
        JOIN canteiro.budget_price_updates u ON u.tenant_id = p.tenant_id AND u.id = p.update_id
        JOIN canteiro.budget_operations o ON o.tenant_id = u.tenant_id AND o.id = u.operation_id
        WHERE l.tenant_id = NEW.tenant_id AND l.update_id = NEW.id AND o.undone_by IS NULL);
    IF prior AND NOT NEW.accumulated THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Aplicar outro fator a serviço já atualizado nesta revisão exige a confirmação do acúmulo.';
    END IF;
    IF NEW.accumulated AND NOT prior THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A atualização só é registrada como acumulada quando atinge serviço já atualizado nesta revisão.';
    END IF;
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION canteiro.check_budget_price_update() FROM PUBLIC;
CREATE CONSTRAINT TRIGGER check_budget_price_update AFTER INSERT ON canteiro.budget_price_updates
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION canteiro.check_budget_price_update();

-- Mesmas regras de escrita da planilha (revisão gravável e versão avançada), e nada disso
-- na transação que cria a revisão.
DO $$
DECLARE t TEXT;
BEGIN
    FOREACH t IN ARRAY ARRAY['budget_price_updates','budget_price_update_lines'] LOOP
        EXECUTE format('CREATE TRIGGER %I BEFORE INSERT OR UPDATE OR DELETE ON canteiro.%I FOR EACH ROW EXECUTE FUNCTION canteiro.guard_budget_sheet()', t || '_writable', t);
        EXECUTE format('CREATE CONSTRAINT TRIGGER %I AFTER INSERT OR UPDATE OR DELETE ON canteiro.%I DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION canteiro.budget_revision_advanced()', t || '_advanced', t);
        EXECUTE format('CREATE TRIGGER %I BEFORE INSERT ON canteiro.%I FOR EACH ROW EXECUTE FUNCTION canteiro.guard_budget_creating()', t || '_creating', t);
        EXECUTE format('CREATE TRIGGER %I BEFORE TRUNCATE ON canteiro.%I FOR EACH STATEMENT EXECUTE FUNCTION canteiro.reject_history_change()', t || '_no_truncate', t);
        EXECUTE format('ALTER TABLE canteiro.%I ENABLE ROW LEVEL SECURITY', t);
        EXECUTE format('ALTER TABLE canteiro.%I FORCE ROW LEVEL SECURITY', t);
        EXECUTE format('CREATE POLICY tenant_isolation ON canteiro.%I USING (tenant_id = NULLIF(current_setting(''canteiro.tenant_id'', true), '''')::UUID) WITH CHECK (tenant_id = NULLIF(current_setting(''canteiro.tenant_id'', true), '''')::UUID)', t);
        EXECUTE format('CREATE POLICY budget_reader ON canteiro.%I AS RESTRICTIVE FOR SELECT USING (canteiro.budget_revision_visible(tenant_id, revision_id))', t);
        EXECUTE format('REVOKE ALL ON canteiro.%I FROM PUBLIC', t);
    END LOOP;
END $$;
