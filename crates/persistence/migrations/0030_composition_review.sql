-- Correção da revisão independente da issue 17 (decisão 0015, P18 a P24, pendentes de
-- confirmação). Não altera dados registrados; substitui gatilhos e acrescenta regras:
-- - I-1: a publicação não muda o conteúdo do rascunho (parâmetros, custo informado,
--   edição, produtividade), também por SQL direto;
-- - I-2: cálculo registrado só por quem tem Revisar e disponibilizar edições e publicou,
--   na mesma transação, a revisão da composição ou do conjunto; memória com a política,
--   o custo direto e o PU iguais às colunas, linhas para composição calculada e soma das
--   linhas igual ao custo direto arredondado a 6 casas;
-- - I-3: preço de venda informado recebe o desconto (não o BDI); desconto de 100% marca
--   item gratuito também para preço de venda;
-- - M-5: composição e conjunto nascem ativos, na versão 1, sem revisão vigente e sem
--   arquivamento, por quem prepara;
-- - M-6: código, unidade, tipo e descrição da composição não mudam;
-- - M-7: as escritas no grafo de composições exigem o nível de isolamento padrão (leitura
--   confirmada), para que a trava por empresa valha também para a consulta recursiva;
-- - M-8: composição usada como componente fica na categoria do seu tipo (Serviço ou
--   Transporte).

-- I-1: conteúdo congelado fora do rascunho e na publicação.
CREATE OR REPLACE FUNCTION canteiro.freeze_parameter_values() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    IF NOT (OLD.status = 'draft' AND NEW.status = 'draft') AND (NEW.base_month, NEW.reference_label, NEW.reference_salary,
        NEW.hours_per_month, NEW.charges_percent, NEW.charges_mode, NEW.bdi_percent, NEW.bdi_mode, NEW.discount_percent,
        NEW.equipment_interest_percent) IS DISTINCT FROM (OLD.base_month, OLD.reference_label, OLD.reference_salary,
        OLD.hours_per_month, OLD.charges_percent, OLD.charges_mode, OLD.bdi_percent, OLD.bdi_mode,
        OLD.discount_percent, OLD.equipment_interest_percent) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Parâmetros publicados não mudam, nem na publicação; crie nova revisão.';
    END IF;
    RETURN NEW;
END $$;

CREATE OR REPLACE FUNCTION canteiro.check_composition_revision() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE
    stale INTEGER;
BEGIN
    IF TG_OP = 'UPDATE' AND NOT (OLD.status = 'draft' AND NEW.status = 'draft') AND (NEW.edition_id, NEW.cost_mode,
        NEW.informed_cost, NEW.informed_basis, NEW.informed_origin, NEW.productivity) IS DISTINCT FROM (OLD.edition_id,
        OLD.cost_mode, OLD.informed_cost, OLD.informed_basis, OLD.informed_origin, OLD.productivity) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Revisão publicada não muda, nem na publicação; crie nova revisão.';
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

-- M-7: a trava consultiva só protege a consulta recursiva quando cada comando lê uma
-- fotografia nova, o que só vale na leitura confirmada.
CREATE FUNCTION canteiro.composition_graph_guard(tenant UUID) RETURNS void LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    IF current_setting('transaction_isolation') <> 'read committed' THEN
        RAISE EXCEPTION USING ERRCODE = '0A000', MESSAGE = 'Alterações entre composições exigem o nível de isolamento padrão.';
    END IF;
    PERFORM pg_advisory_xact_lock(hashtext('canteiro.composition_graph'), hashtext(tenant::text));
END $$;
REVOKE ALL ON FUNCTION canteiro.composition_graph_guard(UUID) FROM PUBLIC;

-- M-7 e M-8: componentes; mesmas regras da 0028, com a categoria da filha fixada e a
-- trava do grafo pela função acima.
CREATE OR REPLACE FUNCTION canteiro.guard_composition_component() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE
    r_status TEXT;
    r_edition UUID;
    r_editors UUID[];
    child_status TEXT;
    child_kind TEXT;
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
        SELECT c.status, c.kind INTO child_status, child_kind FROM canteiro.compositions c
        WHERE c.tenant_id = NEW.tenant_id AND c.id = NEW.child_id;
        IF child_status IS DISTINCT FROM 'active' THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Composição arquivada não compõe outra.';
        END IF;
        IF NEW.category IS DISTINCT FROM child_kind THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Composição usada como componente fica na categoria do seu tipo.';
        END IF;
        PERFORM canteiro.composition_graph_guard(NEW.tenant_id);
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

-- M-5, M-6 e M-7: composição.
CREATE OR REPLACE FUNCTION canteiro.guard_composition() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    IF TG_OP = 'DELETE' THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Composições não são removidas; arquive com motivo.';
    END IF;
    IF TG_OP = 'INSERT' THEN
        IF NOT canteiro.actor_has('catalog_manage') OR NEW.created_by IS DISTINCT FROM canteiro.pricing_actor() THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Composição só por quem prepara, em nome próprio.';
        END IF;
        IF NEW.status <> 'active' OR NEW.version <> 1 OR NEW.current_revision IS NOT NULL OR NEW.archived_by IS NOT NULL
           OR NEW.archived_at IS NOT NULL OR NEW.archived_reason IS NOT NULL THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Composição nasce ativa, na versão 1, sem revisão vigente.';
        END IF;
        RETURN NEW;
    END IF;
    IF NEW.code IS DISTINCT FROM OLD.code OR NEW.kind IS DISTINCT FROM OLD.kind OR NEW.unit IS DISTINCT FROM OLD.unit
       OR NEW.description IS DISTINCT FROM OLD.description
       OR NEW.created_by IS DISTINCT FROM OLD.created_by OR NEW.created_at IS DISTINCT FROM OLD.created_at THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Código, descrição, unidade e tipo da composição não mudam.';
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
        PERFORM canteiro.composition_graph_guard(NEW.tenant_id);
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
DROP TRIGGER guard_composition ON canteiro.compositions;
CREATE TRIGGER guard_composition BEFORE INSERT OR UPDATE OR DELETE ON canteiro.compositions
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_composition();

-- M-5: conjunto de parâmetros.
CREATE OR REPLACE FUNCTION canteiro.guard_parameter_set() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    IF TG_OP = 'DELETE' THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Conjuntos de parâmetros não são removidos.';
    END IF;
    IF TG_OP = 'INSERT' THEN
        IF NOT canteiro.actor_has('catalog_manage') OR NEW.created_by IS DISTINCT FROM canteiro.pricing_actor() THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Conjunto só por quem prepara, em nome próprio.';
        END IF;
        IF NEW.version <> 1 OR NEW.current_revision IS NOT NULL THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Conjunto nasce na versão 1, sem revisão vigente.';
        END IF;
        RETURN NEW;
    END IF;
    IF NEW.created_by IS DISTINCT FROM OLD.created_by OR NEW.created_at IS DISTINCT FROM OLD.created_at
       OR NEW.name IS DISTINCT FROM OLD.name OR NEW.version <> OLD.version + 1 THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A versão do conjunto avança uma a cada alteração.';
    END IF;
    IF NEW.current_revision IS DISTINCT FROM OLD.current_revision AND NOT EXISTS (
        SELECT 1 FROM canteiro.pricing_parameter_revisions r WHERE r.tenant_id = NEW.tenant_id
          AND r.set_id = NEW.id AND r.revision = NEW.current_revision AND r.status = 'published') THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A revisão vigente é a publicada.';
    END IF;
    RETURN NEW;
END $$;
DROP TRIGGER guard_parameter_set ON canteiro.pricing_parameter_sets;
CREATE TRIGGER guard_parameter_set BEFORE INSERT OR UPDATE OR DELETE ON canteiro.pricing_parameter_sets
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_parameter_set();

-- I-2: cálculo registrado só por quem revisa.
CREATE POLICY pricing_calculation_reviewer ON canteiro.composition_calculations AS RESTRICTIVE FOR INSERT
    WITH CHECK (canteiro.actor_has('catalog_review'));

-- I-2 e I-3: cálculo registrado.
CREATE OR REPLACE FUNCTION canteiro.check_composition_calculation() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE
    p RECORD;
    c RECORD;
    actor UUID := canteiro.pricing_actor();
    current_xid xid := pg_current_xact_id()::xid;
    expected NUMERIC;
    bdi NUMERIC;
    lines JSONB;
    total NUMERIC;
BEGIN
    SELECT r.status, r.published_by, r.bdi_mode, r.bdi_percent, r.discount_percent, r.xmin AS row_xid INTO p
    FROM canteiro.pricing_parameter_revisions r
    WHERE r.tenant_id = NEW.tenant_id AND r.set_id = NEW.set_id AND r.revision = NEW.set_revision;
    SELECT r.status, r.published_by, r.cost_mode, r.informed_cost, r.informed_basis, r.xmin AS row_xid INTO c
    FROM canteiro.composition_revisions r
    WHERE r.tenant_id = NEW.tenant_id AND r.composition_id = NEW.composition_id AND r.revision = NEW.revision;
    IF p.status IS DISTINCT FROM 'published' OR c.status IS DISTINCT FROM 'published'
       OR NEW.created_by IS DISTINCT FROM actor THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Cálculo só de revisões publicadas, em nome próprio.';
    END IF;
    -- Quem grava o cálculo publicou, nesta transação, a composição ou o conjunto.
    IF NOT ((c.published_by = actor AND c.row_xid = current_xid) OR (p.published_by = actor AND p.row_xid = current_xid)) THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'O cálculo é registrado só na publicação, por quem publicou.';
    END IF;
    IF c.cost_mode = 'informed' AND (NEW.direct_cost <> c.informed_cost OR NEW.basis <> c.informed_basis) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Custo informado diferente do registrado na revisão.';
    END IF;
    IF c.cost_mode = 'formula' AND NEW.basis <> 'direct_cost' THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Composição calculada tem base de custo direto.';
    END IF;
    bdi := CASE WHEN p.bdi_mode = 'apply' AND NEW.basis = 'direct_cost' THEN p.bdi_percent ELSE 0 END;
    expected := round(NEW.direct_cost * (1 + bdi / 100) * (1 - p.discount_percent / 100), 6);
    IF NEW.unit_price <> expected OR NEW.free <> (p.discount_percent = 100) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Preço unitário diferente da política C360-PRECO-1 para estes parâmetros.';
    END IF;
    -- Memória coerente com as colunas.
    lines := NEW.memory -> 'memory' -> 'lines';
    IF NEW.memory -> 'memory' ->> 'policy' IS DISTINCT FROM 'C360-PRECO-1'
       OR NEW.memory -> 'memory' ->> 'basis' IS DISTINCT FROM NEW.basis
       OR jsonb_typeof(lines) IS DISTINCT FROM 'array'
       OR (NEW.memory -> 'memory' ->> 'direct_cost') !~ '^[0-9]{1,14}(\.[0-9]{1,6})?$'
       OR (NEW.memory -> 'memory' ->> 'direct_cost')::NUMERIC <> NEW.direct_cost
       OR (NEW.memory -> 'price' ->> 'unit_price') !~ '^[0-9]{1,14}(\.[0-9]{1,6})?$'
       OR (NEW.memory -> 'price' ->> 'unit_price')::NUMERIC <> NEW.unit_price
       OR (NEW.memory -> 'price' -> 'free') IS DISTINCT FROM to_jsonb(NEW.free) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A memória do cálculo não corresponde ao custo e ao preço registrados.';
    END IF;
    IF c.cost_mode = 'formula' THEN
        IF jsonb_array_length(lines) = 0 OR EXISTS (SELECT 1 FROM jsonb_array_elements(lines) l
                WHERE jsonb_typeof(l -> 'value') IS DISTINCT FROM 'string'
                   OR (l ->> 'value') !~ '^-?[0-9]{1,18}(\.[0-9]{1,10})?$') THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A memória da composição calculada precisa das linhas com valor.';
        END IF;
        SELECT sum((l ->> 'value')::NUMERIC) INTO total FROM jsonb_array_elements(lines) l;
        IF round(total, 6) <> NEW.direct_cost THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A soma das linhas da memória difere do custo direto.';
        END IF;
    END IF;
    RETURN NEW;
END $$;
