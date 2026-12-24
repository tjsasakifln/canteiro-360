-- Correções da revisão independente da issue 18 (orçamentos), da correção 016 (catálogos)
-- e da correção 017 (composições). O banco repete, contra instruções diretas do papel de
-- execução:
-- 1. (018, I2) serviço do catálogo entra com o código e o preço da edição escolhida, e a
--    cópia entra com código, unidade, quantidade e preço da linha de origem; o preço de
--    referência fica guardado na linha e não muda, para a tela mostrar quando o preço foi
--    alterado depois;
-- 2. (018, I3) serviço fica em etapa ou subetapa, nunca direto no grupo;
-- 3. (018, M1) reserva de edição de revisão de orçamento nunca vence mais de 300 s depois
--    do momento da gravação, não começa no futuro, a vigente de outra pessoa não é
--    alterada, e só é apagada pelo administrador quando essa pessoa não é mais gestora
--    ativa do orçamento;
-- 4. (016, M3) a data e o autor da alteração do catálogo são os da transação, e cada
--    alteração fica registrada; quem alterou o catálogo depois da criação da edição não a
--    disponibiliza, mesmo que outra pessoa altere o catálogo depois;
-- 5. (017, I1) o custo direto registrado de uma composição calculada é o que os
--    componentes gravados da revisão, os preços da edição, as conversões do catálogo e os
--    encargos do conjunto produzem pela política C360-PRECO-1, e cada linha da memória tem
--    o valor e a categoria do componente de mesma posição.

-- 1. Preço de referência da linha e conferência da origem na inclusão.
ALTER TABLE canteiro.budget_items ADD COLUMN origin_unit_price NUMERIC
    CHECK (origin_unit_price IS NULL OR (origin_unit_price >= 0 AND origin_unit_price < 100000000000000 AND scale(origin_unit_price) <= 6));

CREATE FUNCTION canteiro.guard_budget_item_origin() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE
    reference NUMERIC;
    found_rows INTEGER;
    o RECORD;
BEGIN
    IF TG_OP = 'UPDATE' THEN
        IF NEW.origin_unit_price IS DISTINCT FROM OLD.origin_unit_price THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'O preço de referência da linha não muda.';
        END IF;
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
REVOKE ALL ON FUNCTION canteiro.guard_budget_item_origin() FROM PUBLIC;
CREATE TRIGGER guard_budget_item_origin BEFORE INSERT OR UPDATE ON canteiro.budget_items
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_budget_item_origin();

-- 2. Serviço só em etapa ou subetapa ativa (decisão 0016, O8).
CREATE FUNCTION canteiro.guard_budget_item_level() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    IF NEW.removed_at IS NULL AND NOT EXISTS (SELECT 1 FROM canteiro.budget_nodes n
        WHERE n.tenant_id = NEW.tenant_id AND n.id = NEW.node_id AND n.kind IN ('stage','substage')) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'O serviço fica em etapa ou subetapa, não direto no grupo.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_budget_item_level() FROM PUBLIC;
CREATE TRIGGER guard_budget_item_level BEFORE INSERT OR UPDATE ON canteiro.budget_items
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_budget_item_level();

-- 3. Reserva de edição de revisão de orçamento.
CREATE OR REPLACE FUNCTION canteiro.guard_budget_allocation() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE
    actor UUID := canteiro.budget_actor();
    row_type TEXT;
BEGIN
    IF TG_OP = 'INSERT' THEN row_type := NEW.entity_type; ELSE row_type := OLD.entity_type; END IF;
    IF row_type <> 'budget_revision' OR (TG_OP = 'UPDATE' AND NEW.entity_type <> 'budget_revision') THEN
        IF TG_OP = 'UPDATE' AND NEW.entity_type IS DISTINCT FROM OLD.entity_type THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'A reserva de edição não muda de objeto.';
        END IF;
        IF TG_OP = 'DELETE' THEN RETURN OLD; END IF;
        RETURN NEW;
    END IF;
    -- Vigente de outra pessoa: não muda; só o administrador apaga, e só de quem não é mais
    -- gestor ativo do orçamento da revisão.
    IF TG_OP <> 'INSERT' AND OLD.holder_id IS DISTINCT FROM actor AND OLD.expires_at > clock_timestamp() THEN
        IF TG_OP = 'UPDATE' THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'A reserva de edição vigente de outra pessoa não é tomada antes de vencer.';
        END IF;
        IF NOT canteiro.actor_is_admin() OR EXISTS (
            SELECT 1 FROM canteiro.budget_revisions r
            JOIN canteiro.budget_managers m ON m.tenant_id = r.tenant_id AND m.budget_id = r.budget_id
            WHERE r.tenant_id = OLD.tenant_id AND r.id = OLD.entity_id
              AND m.user_id = OLD.holder_id AND m.inactivated_at IS NULL) THEN
            RAISE EXCEPTION USING ERRCODE = '42501',
                MESSAGE = 'A reserva de edição vigente só é encerrada pelo administrador ao inativar o gestor.';
        END IF;
    END IF;
    IF TG_OP = 'DELETE' THEN RETURN OLD; END IF;
    -- Gravada agora: começa e é renovada no passado imediato e vence em até 300 s.
    IF NEW.acquired_at > clock_timestamp() OR NEW.renewed_at > clock_timestamp()
       OR NEW.expires_at > clock_timestamp() + interval '300 seconds' THEN
        RAISE EXCEPTION USING ERRCODE = '23514',
            MESSAGE = 'A reserva de edição da planilha vence em até 300 segundos a partir de agora.';
    END IF;
    RETURN NEW;
END $$;
DROP TRIGGER guard_budget_allocation ON canteiro.edit_allocations;
CREATE TRIGGER guard_budget_allocation BEFORE INSERT OR UPDATE OR DELETE ON canteiro.edit_allocations
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_budget_allocation();

-- 4. Autoria das alterações do catálogo.
CREATE TABLE canteiro.cost_catalog_changes (
    tenant_id UUID NOT NULL,
    catalog_id UUID NOT NULL,
    changed_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    changed_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    FOREIGN KEY (tenant_id, catalog_id) REFERENCES canteiro.cost_catalogs(tenant_id, id)
);
CREATE INDEX cost_catalog_changes_catalog ON canteiro.cost_catalog_changes(tenant_id, catalog_id, changed_at);
ALTER TABLE canteiro.cost_catalog_changes ENABLE ROW LEVEL SECURITY;
ALTER TABLE canteiro.cost_catalog_changes FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON canteiro.cost_catalog_changes
    USING (tenant_id = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID)
    WITH CHECK (tenant_id = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID);
CREATE POLICY catalog_read ON canteiro.cost_catalog_changes AS RESTRICTIVE FOR SELECT
    USING (canteiro.catalog_reader());
CREATE POLICY catalog_change_author ON canteiro.cost_catalog_changes AS RESTRICTIVE FOR INSERT
    WITH CHECK (changed_by = NULLIF(current_setting('canteiro.actor_id', true), '')::UUID);
CREATE TRIGGER cost_catalog_changes_no_truncate BEFORE TRUNCATE ON canteiro.cost_catalog_changes
    FOR EACH STATEMENT EXECUTE FUNCTION canteiro.reject_history_change();
REVOKE ALL ON canteiro.cost_catalog_changes FROM PUBLIC;
-- Registros anteriores: a última alteração conhecida de cada catálogo.
ALTER TABLE canteiro.cost_catalog_changes NO FORCE ROW LEVEL SECURITY;
INSERT INTO canteiro.cost_catalog_changes(tenant_id, catalog_id, changed_by, changed_at)
    SELECT tenant_id, id, updated_by, updated_at FROM canteiro.cost_catalogs;
ALTER TABLE canteiro.cost_catalog_changes FORCE ROW LEVEL SECURITY;

CREATE FUNCTION canteiro.stamp_cost_catalog() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE actor UUID := NULLIF(current_setting('canteiro.actor_id', true), '')::UUID;
BEGIN
    IF NEW.updated_by IS DISTINCT FROM actor THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'A alteração do catálogo registra quem a fez.';
    END IF;
    NEW.updated_at := clock_timestamp();
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.stamp_cost_catalog() FROM PUBLIC;
CREATE TRIGGER cost_catalogs_stamp BEFORE INSERT OR UPDATE ON canteiro.cost_catalogs
    FOR EACH ROW EXECUTE FUNCTION canteiro.stamp_cost_catalog();

CREATE FUNCTION canteiro.log_cost_catalog_change() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    INSERT INTO canteiro.cost_catalog_changes(tenant_id, catalog_id, changed_by, changed_at)
        VALUES (NEW.tenant_id, NEW.id, NEW.updated_by, NEW.updated_at);
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION canteiro.log_cost_catalog_change() FROM PUBLIC;
CREATE TRIGGER cost_catalogs_log AFTER INSERT OR UPDATE ON canteiro.cost_catalogs
    FOR EACH ROW EXECUTE FUNCTION canteiro.log_cost_catalog_change();

CREATE FUNCTION canteiro.guard_edition_catalog_changes() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE actor UUID := NULLIF(current_setting('canteiro.actor_id', true), '')::UUID;
BEGIN
    IF OLD.status = 'draft' AND NEW.status = 'published' AND EXISTS (
        SELECT 1 FROM canteiro.cost_catalog_changes c
        WHERE c.tenant_id = NEW.tenant_id AND c.catalog_id = NEW.catalog_id
          AND c.changed_by = actor AND c.changed_at > OLD.created_at) THEN
        RAISE EXCEPTION USING ERRCODE = '42501',
            MESSAGE = 'Quem alterou o catálogo depois da criação da edição não a disponibiliza.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_edition_catalog_changes() FROM PUBLIC;
CREATE TRIGGER catalog_editions_changes BEFORE UPDATE ON canteiro.catalog_editions
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_edition_catalog_changes();

-- 5. Custo direto da composição calculada, refeito no banco a partir do conteúdo gravado.
-- Arredondamento de n / d a s casas, empate para longe do zero, exato.
CREATE FUNCTION canteiro.pricing_round_ratio(n NUMERIC, d NUMERIC, s INTEGER) RETURNS NUMERIC
    LANGUAGE plpgsql IMMUTABLE STRICT SET search_path = pg_catalog AS $$
DECLARE num NUMERIC; den NUMERIC; q NUMERIC; r NUMERIC;
BEGIN
    IF d = 0 THEN RETURN NULL; END IF;
    num := abs(n) * (10::NUMERIC ^ s);
    den := abs(d);
    q := div(num, den);
    r := num - q * den;
    IF 2 * r >= den THEN q := q + 1; END IF;
    RETURN sign(n) * sign(d) * q * ('1e-' || s)::NUMERIC;
END $$;
REVOKE ALL ON FUNCTION canteiro.pricing_round_ratio(NUMERIC, NUMERIC, INTEGER) FROM PUBLIC;

-- Espelho de `canteiro_domain::composition::compute` (decisão 0015, P19 e P23): linhas a
-- 10 casas, empate para longe do zero; incidências depois das linhas comuns, sobre as
-- bases já calculadas; custo direto a 6 casas. Devolve custo nulo quando a aplicação
-- também recusaria o cálculo (preço ausente, conversão ausente, produtividade ausente,
-- ciclo, profundidade, filha com preço de venda).
CREATE FUNCTION canteiro.composition_cost(p_tenant UUID, p_composition UUID, p_revision INTEGER,
    p_charges NUMERIC, p_depth INTEGER, OUT cost NUMERIC, OUT basis TEXT, OUT line_values JSONB)
    LANGUAGE plpgsql STABLE SET search_path = pg_catalog AS $$
DECLARE
    r RECORD;
    k RECORD;
    it RECORD;
    cv RECORD;
    ch RECORD;
    found_rows INTEGER;
    vals JSONB := '{}';
    cats JSONB := '{}';
    v NUMERIC;
    base NUMERIC;
    progressed BOOLEAN;
BEGIN
    cost := NULL; basis := NULL; line_values := NULL;
    IF p_depth > 32 THEN RETURN; END IF;
    SELECT x.cost_mode, x.informed_cost, x.informed_basis, x.productivity, x.edition_id INTO r
    FROM canteiro.composition_revisions x
    WHERE x.tenant_id = p_tenant AND x.composition_id = p_composition AND x.revision = p_revision;
    IF NOT FOUND THEN RETURN; END IF;
    IF r.cost_mode = 'informed' THEN
        cost := r.informed_cost; basis := r.informed_basis; line_values := '{}';
        RETURN;
    END IF;
    FOR k IN SELECT * FROM canteiro.composition_components c
             WHERE c.tenant_id = p_tenant AND c.composition_id = p_composition AND c.revision = p_revision
               AND c.kind <> 'incidence' ORDER BY c.position LOOP
        IF k.kind IN ('item','crew','transport') THEN
            SELECT max(q.unit) AS unit, max(q.unit_price) AS unit_price, count(*) AS n INTO it
            FROM canteiro.catalog_import_rows q
            JOIN canteiro.catalog_editions e ON e.tenant_id = q.tenant_id AND e.published_import_id = q.import_id
                AND e.status = 'published'
            WHERE q.tenant_id = p_tenant AND e.id = r.edition_id AND q.code = k.item_code AND cardinality(q.problems) = 0;
            IF it.n <> 1 OR it.unit_price IS NULL THEN RETURN; END IF;
        END IF;
        IF k.kind = 'item' THEN
            IF k.line_unit = it.unit THEN
                v := round(k.coefficient * it.unit_price, 10);
            ELSE
                SELECT max(c.from_unit) AS from_unit, max(c.factor) AS factor, count(*) AS n INTO cv
                FROM canteiro.catalog_unit_conversions c
                JOIN canteiro.catalog_editions e ON e.tenant_id = c.tenant_id AND e.catalog_id = c.catalog_id
                WHERE c.tenant_id = p_tenant AND e.id = r.edition_id AND c.code = k.item_code
                  AND LEAST(c.from_unit, c.to_unit) = LEAST(k.line_unit, it.unit)
                  AND GREATEST(c.from_unit, c.to_unit) = GREATEST(k.line_unit, it.unit);
                IF cv.n <> 1 THEN RETURN; END IF;
                IF cv.from_unit = it.unit THEN
                    v := round(k.coefficient * cv.factor * it.unit_price, 10);
                ELSE
                    v := canteiro.pricing_round_ratio(k.coefficient * it.unit_price, cv.factor, 10);
                END IF;
            END IF;
            IF k.category = 'labor' AND p_charges IS NOT NULL THEN
                v := round(v * p_charges, 10);
            END IF;
        ELSIF k.kind = 'crew' THEN
            IF r.productivity IS NULL THEN RETURN; END IF;
            v := round(k.coefficient * it.unit_price, 10);
            IF k.category = 'labor' AND p_charges IS NOT NULL THEN
                v := round(v * p_charges, 10);
            END IF;
            v := canteiro.pricing_round_ratio(v, r.productivity, 10);
        ELSIF k.kind = 'child' THEN
            SELECT * INTO ch FROM canteiro.composition_cost(p_tenant, k.child_id, k.child_revision, p_charges, p_depth + 1);
            IF ch.cost IS NULL OR ch.basis IS DISTINCT FROM 'direct_cost' THEN RETURN; END IF;
            v := round(k.coefficient * ch.cost, 10);
        ELSE
            IF k.distance_unit = 'm' AND NOT k.distance_confirmed THEN RETURN; END IF;
            v := round(k.mass * (CASE WHEN k.distance_unit = 'm' THEN k.distance * 0.001 ELSE k.distance END)
                       * it.unit_price, 10);
        END IF;
        IF v IS NULL THEN RETURN; END IF;
        vals := vals || jsonb_build_object(k.position::TEXT, v::TEXT);
        cats := cats || jsonb_build_object(k.position::TEXT, k.category);
    END LOOP;
    IF NOT EXISTS (SELECT 1 FROM canteiro.composition_components c
                   WHERE c.tenant_id = p_tenant AND c.composition_id = p_composition AND c.revision = p_revision) THEN
        RETURN;
    END IF;
    -- Incidências: base é a posição pedida ou a categoria comum pedida, já calculadas.
    LOOP
        progressed := false;
        FOR k IN SELECT * FROM canteiro.composition_components c
                 WHERE c.tenant_id = p_tenant AND c.composition_id = p_composition AND c.revision = p_revision
                   AND c.kind = 'incidence' AND NOT (vals ? c.position::TEXT) ORDER BY c.position LOOP
            IF EXISTS (SELECT 1 FROM unnest(k.base_positions) b WHERE NOT EXISTS (
                    SELECT 1 FROM canteiro.composition_components x WHERE x.tenant_id = p_tenant
                      AND x.composition_id = p_composition AND x.revision = p_revision AND x.position = b)) THEN
                RETURN;
            END IF;
            IF EXISTS (SELECT 1 FROM unnest(k.base_positions) b WHERE NOT (vals ? b::TEXT)) THEN
                CONTINUE;
            END IF;
            SELECT coalesce(sum(e.value::NUMERIC), 0) INTO base FROM jsonb_each_text(vals) e
            WHERE e.key::INTEGER = ANY (k.base_positions)
               OR ((cats ->> e.key) = ANY (k.base_categories) AND (cats ->> e.key) <> 'incidence');
            v := round(base * k.incidence_rate * 0.01, 10);
            IF v IS NULL THEN RETURN; END IF;
            vals := vals || jsonb_build_object(k.position::TEXT, v::TEXT);
            cats := cats || jsonb_build_object(k.position::TEXT, 'incidence');
            progressed := true;
        END LOOP;
        EXIT WHEN NOT progressed;
    END LOOP;
    SELECT count(*) INTO found_rows FROM canteiro.composition_components c
    WHERE c.tenant_id = p_tenant AND c.composition_id = p_composition AND c.revision = p_revision
      AND NOT (vals ? c.position::TEXT);
    IF found_rows > 0 THEN RETURN; END IF;
    SELECT round(sum(e.value::NUMERIC), 6) INTO cost FROM jsonb_each_text(vals) e;
    basis := 'direct_cost';
    line_values := vals;
END $$;
REVOKE ALL ON FUNCTION canteiro.composition_cost(UUID, UUID, INTEGER, NUMERIC, INTEGER) FROM PUBLIC;

CREATE FUNCTION canteiro.check_composition_cost() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE
    p RECORD;
    c RECORD;
    charges NUMERIC;
    lines JSONB;
BEGIN
    SELECT r.charges_mode, r.charges_percent INTO p FROM canteiro.pricing_parameter_revisions r
    WHERE r.tenant_id = NEW.tenant_id AND r.set_id = NEW.set_id AND r.revision = NEW.set_revision;
    SELECT r.cost_mode INTO c FROM canteiro.composition_revisions r
    WHERE r.tenant_id = NEW.tenant_id AND r.composition_id = NEW.composition_id AND r.revision = NEW.revision;
    IF c.cost_mode IS DISTINCT FROM 'formula' THEN RETURN NEW; END IF;
    charges := CASE WHEN p.charges_mode = 'apply' THEN 1 + p.charges_percent * 0.01 END;
    SELECT * INTO c FROM canteiro.composition_cost(NEW.tenant_id, NEW.composition_id, NEW.revision, charges, 0);
    IF c.cost IS NULL OR c.cost <> NEW.direct_cost THEN
        RAISE EXCEPTION USING ERRCODE = '23514',
            MESSAGE = 'O custo direto não é o que os componentes da revisão e os preços da edição produzem.';
    END IF;
    lines := NEW.memory -> 'memory' -> 'lines';
    IF jsonb_typeof(lines) IS DISTINCT FROM 'array'
       OR jsonb_array_length(lines) <> (SELECT count(*) FROM jsonb_object_keys(c.line_values))
       OR EXISTS (
           SELECT 1 FROM jsonb_array_elements(lines) l
           LEFT JOIN canteiro.composition_components k ON k.tenant_id = NEW.tenant_id
               AND k.composition_id = NEW.composition_id AND k.revision = NEW.revision
               AND k.position::TEXT = (l ->> 'position')
           WHERE k.position IS NULL OR (l ->> 'category') IS DISTINCT FROM k.category
              OR (l ->> 'value') !~ '^-?[0-9]{1,18}(\.[0-9]{1,10})?$'
              OR (l ->> 'value')::NUMERIC IS DISTINCT FROM (c.line_values ->> k.position::TEXT)::NUMERIC)
       OR (SELECT count(DISTINCT l ->> 'position') FROM jsonb_array_elements(lines) l) <> jsonb_array_length(lines) THEN
        RAISE EXCEPTION USING ERRCODE = '23514',
            MESSAGE = 'Cada linha da memória tem o valor e a categoria do componente de mesma posição.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.check_composition_cost() FROM PUBLIC;
CREATE TRIGGER check_composition_cost BEFORE INSERT ON canteiro.composition_calculations
    FOR EACH ROW EXECUTE FUNCTION canteiro.check_composition_cost();
