-- Issue 16: catálogos de custos e preços de referência. Decisão 0014 (C1 a C14),
-- pendente de confirmação. Nenhuma regra vem do SICOP ou de norma.
--
-- O banco garante, também contra SQL direto do papel de execução:
-- - isolamento por empresa e leitura só por quem tem permissão de catálogo ou é
--   administrador; gravação só com a permissão do ato e autoria da pessoa da transação;
-- - permissões de catálogo concedidas e retiradas só por administrador vigente;
-- - item válido com código, descrição, categoria, unidade compatível com a categoria e
--   preço positivo ou ausente (nunca zero);
-- - linhas só entram numa importação em conferência; depois disso a importação e suas
--   linhas são imutáveis, com contagens e hash do conteúdo recalculados pelo banco;
-- - a edição só fica consultável ao ser disponibilizada de uma vez, a partir de uma
--   importação pronta, por outra pessoa com a permissão de revisão, sem licença vencida
--   e sem código que mude de categoria ou de unidade sem conversão registrada;
-- - edição disponibilizada é imutável: só pode ser retirada de novas escolhas, uma vez,
--   com motivo; nada é excluído.

ALTER TABLE canteiro.organization_capabilities DROP CONSTRAINT organization_capabilities_capability_check;
ALTER TABLE canteiro.organization_capabilities ADD CONSTRAINT organization_capabilities_capability_check
    CHECK (capability IN ('parties_view','parties_manage','personal_data_view','bank_view','bank_manage',
        'catalog_view','catalog_manage','catalog_review'));

-- Administrador vigente da empresa da transação.
CREATE FUNCTION canteiro.actor_is_admin() RETURNS boolean LANGUAGE sql STABLE
    SET search_path = pg_catalog AS $$
    SELECT EXISTS (
        SELECT 1 FROM canteiro.organization_members m
        WHERE m.tenant_id = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID
          AND m.user_id = NULLIF(current_setting('canteiro.actor_id', true), '')::UUID
          AND m.active AND m.role = 'administrator'
          AND (m.valid_until IS NULL OR m.valid_until > clock_timestamp()))
$$;
REVOKE ALL ON FUNCTION canteiro.actor_is_admin() FROM PUBLIC;

-- Quem lê catálogos: qualquer permissão de catálogo vigente ou administrador vigente.
CREATE FUNCTION canteiro.catalog_reader() RETURNS boolean LANGUAGE sql STABLE
    SET search_path = pg_catalog AS $$
    SELECT canteiro.actor_has('catalog_view') OR canteiro.actor_has('catalog_manage')
        OR canteiro.actor_has('catalog_review') OR canteiro.actor_is_admin()
$$;
REVOKE ALL ON FUNCTION canteiro.catalog_reader() FROM PUBLIC;

-- Permissões de catálogo: só administrador vigente concede ou retira.
CREATE FUNCTION canteiro.guard_catalog_capability() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    IF NEW.capability LIKE 'catalog\_%' AND NOT canteiro.actor_is_admin() THEN
        RAISE EXCEPTION USING ERRCODE = '42501',
            MESSAGE = 'Permissões de catálogo são concedidas e retiradas por administrador da empresa.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_catalog_capability() FROM PUBLIC;
CREATE TRIGGER organization_capabilities_catalog BEFORE INSERT OR UPDATE ON canteiro.organization_capabilities
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_catalog_capability();

-- Unidades e categorias (decisão 0014, C5). Mesma tabela de CatalogCategory::allows.
CREATE FUNCTION canteiro.catalog_unit_allowed(category TEXT, unit TEXT) RETURNS boolean LANGUAGE sql IMMUTABLE
    SET search_path = pg_catalog AS $$
    SELECT unit IN ('un','m','m²','m³','kg','t','L','h','mês','km','t·km','m³·km') AND CASE category
        WHEN 'labor' THEN unit IN ('h','mês')
        WHEN 'equipment' THEN unit IN ('h','mês')
        WHEN 'transport' THEN unit IN ('t·km','m³·km','km','un')
        WHEN 'material' THEN unit NOT IN ('h','mês','t·km','m³·km')
        WHEN 'service' THEN unit NOT IN ('t·km','m³·km')
        ELSE false END
$$;
REVOKE ALL ON FUNCTION canteiro.catalog_unit_allowed(TEXT, TEXT) FROM PUBLIC;

CREATE FUNCTION canteiro.catalog_today() RETURNS date LANGUAGE sql STABLE
    SET search_path = pg_catalog AS $$
    SELECT (clock_timestamp() AT TIME ZONE 'America/Sao_Paulo')::date
$$;
REVOKE ALL ON FUNCTION canteiro.catalog_today() FROM PUBLIC;

CREATE TABLE canteiro.cost_catalogs (
    tenant_id UUID NOT NULL REFERENCES canteiro.organizations(tenant_id),
    id UUID NOT NULL,
    name TEXT NOT NULL CHECK (char_length(btrim(name)) BETWEEN 2 AND 160 AND name !~ '[[:cntrl:]]'),
    source_name TEXT NOT NULL CHECK (char_length(btrim(source_name)) BETWEEN 2 AND 160 AND source_name !~ '[[:cntrl:]]'),
    license_kind TEXT NOT NULL CHECK (license_kind IN ('own','public_reference','licensed')),
    license_holder TEXT CHECK (license_holder IS NULL OR (char_length(btrim(license_holder)) BETWEEN 2 AND 160 AND license_holder !~ '[[:cntrl:]]')),
    license_reference TEXT CHECK (license_reference IS NULL OR (char_length(btrim(license_reference)) BETWEEN 2 AND 300 AND license_reference !~ '[[:cntrl:]]')),
    license_url TEXT CHECK (license_url IS NULL OR (license_url ~ '^https://[^[:space:][:cntrl:]]+$' AND char_length(license_url) BETWEEN 12 AND 500)),
    license_accessed_on DATE,
    license_valid_until DATE,
    staleness_months SMALLINT NOT NULL DEFAULT 6 CHECK (staleness_months BETWEEN 1 AND 60),
    version BIGINT NOT NULL DEFAULT 1 CHECK (version > 0),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    updated_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    CHECK (license_kind <> 'public_reference' OR (license_url IS NOT NULL AND license_accessed_on IS NOT NULL)),
    CHECK (license_kind <> 'licensed' OR (license_holder IS NOT NULL AND license_reference IS NOT NULL))
);
CREATE UNIQUE INDEX cost_catalogs_name ON canteiro.cost_catalogs(tenant_id, lower(btrim(name)));

CREATE TABLE canteiro.catalog_editions (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    catalog_id UUID NOT NULL,
    competence DATE NOT NULL CHECK (extract(day FROM competence) = 1 AND competence BETWEEN DATE '1990-01-01' AND DATE '2100-12-01'),
    uf TEXT NOT NULL CHECK (canteiro_ref.uf_prefix(uf) IS NOT NULL),
    municipality_code TEXT REFERENCES canteiro_ref.municipalities(code),
    locality_label TEXT NOT NULL CHECK (char_length(btrim(locality_label)) BETWEEN 2 AND 120 AND locality_label !~ '[[:cntrl:]]'),
    regime TEXT NOT NULL CHECK (regime IN ('with_payroll_relief','without_payroll_relief','not_applicable')),
    revision SMALLINT NOT NULL CHECK (revision BETWEEN 1 AND 999),
    source_published_on DATE,
    status TEXT NOT NULL DEFAULT 'draft' CHECK (status IN ('draft','published')),
    published_at TIMESTAMPTZ,
    published_by UUID REFERENCES canteiro_auth.users(id),
    published_import_id UUID,
    item_count INTEGER CHECK (item_count IS NULL OR item_count > 0),
    content_hash BYTEA CHECK (content_hash IS NULL OR octet_length(content_hash) = 32),
    withdrawn_at TIMESTAMPTZ,
    withdrawn_by UUID REFERENCES canteiro_auth.users(id),
    withdrawn_reason TEXT CHECK (withdrawn_reason IS NULL OR (char_length(btrim(withdrawn_reason)) BETWEEN 10 AND 500 AND withdrawn_reason !~ '[[:cntrl:]]')),
    version BIGINT NOT NULL DEFAULT 1 CHECK (version > 0),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    updated_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, catalog_id) REFERENCES canteiro.cost_catalogs(tenant_id, id),
    UNIQUE NULLS NOT DISTINCT (tenant_id, catalog_id, competence, uf, municipality_code, regime, revision),
    CHECK (municipality_code IS NULL OR substr(municipality_code, 1, 2) = canteiro_ref.uf_prefix(uf)),
    CHECK ((status = 'published') = (published_at IS NOT NULL AND published_by IS NOT NULL
        AND published_import_id IS NOT NULL AND item_count IS NOT NULL AND content_hash IS NOT NULL)),
    CHECK ((withdrawn_at IS NULL) = (withdrawn_by IS NULL) AND (withdrawn_at IS NULL) = (withdrawn_reason IS NULL)),
    CHECK (withdrawn_at IS NULL OR status = 'published')
);
CREATE INDEX catalog_editions_series ON canteiro.catalog_editions(tenant_id, catalog_id, uf, regime, competence DESC, revision DESC);

CREATE TABLE canteiro.catalog_imports (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    edition_id UUID NOT NULL,
    catalog_id UUID NOT NULL,
    status TEXT NOT NULL DEFAULT 'validating' CHECK (status IN ('validating','ready','invalid','failed','published','discarded')),
    file_format TEXT NOT NULL CHECK (file_format = 'C360-CATALOGO-1'),
    numeric_convention TEXT NOT NULL CHECK (numeric_convention IN ('pt_br','canonical')),
    file_name TEXT NOT NULL CHECK (char_length(file_name) BETWEEN 1 AND 200 AND file_name !~ '[[:cntrl:]]'),
    file_size INTEGER NOT NULL CHECK (file_size BETWEEN 1 AND 4194304),
    file_sha256 BYTEA NOT NULL CHECK (octet_length(file_sha256) = 32),
    -- Arquivo recebido, guardado como prova da importação e para nova conferência.
    file_content BYTEA NOT NULL CHECK (octet_length(file_content) BETWEEN 1 AND 4194304),
    row_count INTEGER CHECK (row_count IS NULL OR row_count >= 0),
    error_count INTEGER CHECK (error_count IS NULL OR error_count >= 0),
    content_hash BYTEA CHECK (content_hash IS NULL OR octet_length(content_hash) = 32),
    failure TEXT CHECK (failure IS NULL OR failure IN ('encoding','header','empty','too_many_rows','columns')),
    discarded_at TIMESTAMPTZ,
    discarded_by UUID REFERENCES canteiro_auth.users(id),
    discarded_reason TEXT CHECK (discarded_reason IS NULL OR (char_length(btrim(discarded_reason)) BETWEEN 10 AND 500 AND discarded_reason !~ '[[:cntrl:]]')),
    version BIGINT NOT NULL DEFAULT 1 CHECK (version > 0),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, edition_id) REFERENCES canteiro.catalog_editions(tenant_id, id),
    FOREIGN KEY (tenant_id, catalog_id) REFERENCES canteiro.cost_catalogs(tenant_id, id),
    CHECK (file_size = octet_length(file_content)),
    CHECK (status = 'validating' OR row_count IS NOT NULL),
    CHECK (status NOT IN ('ready','published') OR (error_count = 0 AND row_count > 0 AND content_hash IS NOT NULL)),
    CHECK (status <> 'invalid' OR error_count > 0),
    -- O motivo da falha fica também depois do descarte.
    CHECK (status <> 'failed' OR failure IS NOT NULL),
    CHECK (failure IS NULL OR status IN ('failed','discarded')),
    CHECK ((status = 'discarded') = (discarded_at IS NOT NULL AND discarded_by IS NOT NULL AND discarded_reason IS NOT NULL))
);
-- Uma importação em andamento por edição.
CREATE UNIQUE INDEX catalog_imports_active ON canteiro.catalog_imports(tenant_id, edition_id)
    WHERE status IN ('validating','ready','invalid');
CREATE UNIQUE INDEX catalog_imports_published ON canteiro.catalog_imports(tenant_id, edition_id)
    WHERE status = 'published';
ALTER TABLE canteiro.catalog_editions ADD FOREIGN KEY (tenant_id, published_import_id)
    REFERENCES canteiro.catalog_imports(tenant_id, id);

CREATE TABLE canteiro.catalog_unit_conversions (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    catalog_id UUID NOT NULL,
    code TEXT NOT NULL CHECK (code ~ '^[A-Za-z0-9][A-Za-z0-9._/-]{0,39}$'),
    from_unit TEXT NOT NULL CHECK (from_unit IN ('un','m','m²','m³','kg','t','L','h','mês','km','t·km','m³·km')),
    to_unit TEXT NOT NULL CHECK (to_unit IN ('un','m','m²','m³','kg','t','L','h','mês','km','t·km','m³·km')),
    -- 1 to_unit = factor from_unit.
    factor NUMERIC(20,10) NOT NULL CHECK (factor > 0),
    justification TEXT NOT NULL CHECK (char_length(btrim(justification)) BETWEEN 10 AND 500 AND justification !~ '[[:cntrl:]]'),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, catalog_id) REFERENCES canteiro.cost_catalogs(tenant_id, id),
    CHECK (from_unit <> to_unit)
);
-- Uma conversão por código e par de unidades, em qualquer sentido.
CREATE UNIQUE INDEX catalog_unit_conversions_pair ON canteiro.catalog_unit_conversions
    (tenant_id, catalog_id, code, LEAST(from_unit, to_unit), GREATEST(from_unit, to_unit));

-- Linhas do arquivo. Uma linha sem problema é um item válido; os itens de uma edição
-- disponibilizada são as linhas da importação que a disponibilizou.
CREATE TABLE canteiro.catalog_import_rows (
    tenant_id UUID NOT NULL,
    import_id UUID NOT NULL,
    line_number INTEGER NOT NULL CHECK (line_number >= 2),
    catalog_id UUID NOT NULL,
    code TEXT,
    description TEXT,
    category TEXT,
    unit TEXT,
    unit_price NUMERIC(20,6),
    raw TEXT NOT NULL CHECK (char_length(raw) <= 1000),
    problems TEXT[] NOT NULL DEFAULT '{}' CHECK (cardinality(problems) <= 10),
    -- Unidade das edições disponibilizadas quando a linha exige conversão.
    previous_unit TEXT CHECK (previous_unit IS NULL OR previous_unit IN ('un','m','m²','m³','kg','t','L','h','mês','km','t·km','m³·km')),
    PRIMARY KEY (tenant_id, import_id, line_number),
    FOREIGN KEY (tenant_id, import_id) REFERENCES canteiro.catalog_imports(tenant_id, id),
    CHECK (cardinality(problems) > 0 OR (
        code ~ '^[A-Za-z0-9][A-Za-z0-9._/-]{0,39}$'
        AND char_length(btrim(description)) BETWEEN 2 AND 300 AND description !~ '[[:cntrl:]]'
        AND category IN ('material','labor','equipment','service','transport')
        AND canteiro.catalog_unit_allowed(category, unit)
        AND (unit_price IS NULL OR unit_price > 0)
        AND previous_unit IS NULL))
);
CREATE UNIQUE INDEX catalog_import_rows_code ON canteiro.catalog_import_rows(tenant_id, import_id, code)
    WHERE cardinality(problems) = 0;
CREATE INDEX catalog_import_rows_catalog_code ON canteiro.catalog_import_rows(tenant_id, catalog_id, code);

-- Registros de catálogo são permanentes: corrige-se por nova revisão ou nova importação.
CREATE FUNCTION canteiro.reject_catalog_change() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Registros de catálogo são permanentes; corrija por nova revisão da edição ou nova importação.';
END $$;
REVOKE ALL ON FUNCTION canteiro.reject_catalog_change() FROM PUBLIC;

DO $$
DECLARE t TEXT;
BEGIN
    FOREACH t IN ARRAY ARRAY['cost_catalogs','catalog_editions','catalog_imports','catalog_unit_conversions','catalog_import_rows'] LOOP
        EXECUTE format('ALTER TABLE canteiro.%I ENABLE ROW LEVEL SECURITY', t);
        EXECUTE format('ALTER TABLE canteiro.%I FORCE ROW LEVEL SECURITY', t);
        EXECUTE format('CREATE POLICY tenant_isolation ON canteiro.%I USING (tenant_id = NULLIF(current_setting(''canteiro.tenant_id'', true), '''')::UUID) WITH CHECK (tenant_id = NULLIF(current_setting(''canteiro.tenant_id'', true), '''')::UUID)', t);
        EXECUTE format('CREATE POLICY catalog_read ON canteiro.%I AS RESTRICTIVE FOR SELECT USING (canteiro.catalog_reader())', t);
        EXECUTE format('REVOKE ALL ON canteiro.%I FROM PUBLIC', t);
        EXECUTE format('CREATE TRIGGER %I BEFORE DELETE ON canteiro.%I FOR EACH ROW EXECUTE FUNCTION canteiro.reject_catalog_change()', t || '_no_delete', t);
        EXECUTE format('CREATE TRIGGER %I BEFORE TRUNCATE ON canteiro.%I FOR EACH STATEMENT EXECUTE FUNCTION canteiro.reject_catalog_change()', t || '_no_truncate', t);
    END LOOP;
END $$;

-- Autoria e permissão do ato, também em SQL direto.
CREATE POLICY catalog_insert ON canteiro.cost_catalogs AS RESTRICTIVE FOR INSERT
    WITH CHECK (canteiro.actor_has('catalog_manage')
        AND created_by = NULLIF(current_setting('canteiro.actor_id', true), '')::UUID
        AND updated_by = created_by);
-- USING também vale para travar a linha (FOR UPDATE/SHARE): a revisão trava o catálogo
-- ao disponibilizar, sem poder alterá-lo (WITH CHECK).
CREATE POLICY catalog_update ON canteiro.cost_catalogs AS RESTRICTIVE FOR UPDATE
    USING (canteiro.actor_has('catalog_manage') OR canteiro.actor_has('catalog_review'))
    WITH CHECK (canteiro.actor_has('catalog_manage')
        AND updated_by = NULLIF(current_setting('canteiro.actor_id', true), '')::UUID);
CREATE POLICY catalog_insert ON canteiro.catalog_editions AS RESTRICTIVE FOR INSERT
    WITH CHECK (canteiro.actor_has('catalog_manage')
        AND created_by = NULLIF(current_setting('canteiro.actor_id', true), '')::UUID
        AND updated_by = created_by);
CREATE POLICY catalog_update ON canteiro.catalog_editions AS RESTRICTIVE FOR UPDATE
    USING (canteiro.actor_has('catalog_manage') OR canteiro.actor_has('catalog_review'))
    WITH CHECK (canteiro.actor_has('catalog_review')
        AND updated_by = NULLIF(current_setting('canteiro.actor_id', true), '')::UUID);
CREATE POLICY catalog_insert ON canteiro.catalog_imports AS RESTRICTIVE FOR INSERT
    WITH CHECK (canteiro.actor_has('catalog_manage')
        AND created_by = NULLIF(current_setting('canteiro.actor_id', true), '')::UUID);
CREATE POLICY catalog_update ON canteiro.catalog_imports AS RESTRICTIVE FOR UPDATE
    USING (canteiro.actor_has('catalog_manage') OR canteiro.actor_has('catalog_review'));
CREATE POLICY catalog_insert ON canteiro.catalog_unit_conversions AS RESTRICTIVE FOR INSERT
    WITH CHECK (canteiro.actor_has('catalog_manage')
        AND created_by = NULLIF(current_setting('canteiro.actor_id', true), '')::UUID);
CREATE POLICY catalog_insert ON canteiro.catalog_import_rows AS RESTRICTIVE FOR INSERT
    WITH CHECK (canteiro.actor_has('catalog_manage'));

-- Catálogo: identidade e autoria permanentes; versão avança de um em um.
CREATE FUNCTION canteiro.protect_cost_catalog() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    IF NEW.tenant_id IS DISTINCT FROM OLD.tenant_id OR NEW.id IS DISTINCT FROM OLD.id
       OR NEW.created_by IS DISTINCT FROM OLD.created_by OR NEW.created_at IS DISTINCT FROM OLD.created_at
       OR NEW.version IS DISTINCT FROM OLD.version + 1 THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Alteração de catálogo fora das regras de identidade e versão.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.protect_cost_catalog() FROM PUBLIC;
CREATE TRIGGER cost_catalogs_identity BEFORE UPDATE ON canteiro.cost_catalogs
    FOR EACH ROW EXECUTE FUNCTION canteiro.protect_cost_catalog();

-- Edição: nasce em preparação; só é disponibilizada pela revisão; depois, só retirada.
CREATE FUNCTION canteiro.protect_catalog_edition() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE
    actor UUID := NULLIF(current_setting('canteiro.actor_id', true), '')::UUID;
    imp RECORD;
    cat RECORD;
BEGIN
    IF TG_OP = 'INSERT' THEN
        IF NEW.status <> 'draft' OR NEW.published_at IS NOT NULL OR NEW.withdrawn_at IS NOT NULL OR NEW.version <> 1 THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Edição nova começa em preparação.';
        END IF;
        RETURN NEW;
    END IF;
    IF NEW.tenant_id IS DISTINCT FROM OLD.tenant_id OR NEW.id IS DISTINCT FROM OLD.id
       OR NEW.catalog_id IS DISTINCT FROM OLD.catalog_id OR NEW.competence IS DISTINCT FROM OLD.competence
       OR NEW.uf IS DISTINCT FROM OLD.uf OR NEW.municipality_code IS DISTINCT FROM OLD.municipality_code
       OR NEW.locality_label IS DISTINCT FROM OLD.locality_label OR NEW.regime IS DISTINCT FROM OLD.regime
       OR NEW.revision IS DISTINCT FROM OLD.revision OR NEW.source_published_on IS DISTINCT FROM OLD.source_published_on
       OR NEW.created_by IS DISTINCT FROM OLD.created_by OR NEW.created_at IS DISTINCT FROM OLD.created_at
       OR NEW.version IS DISTINCT FROM OLD.version + 1 OR NEW.updated_by IS DISTINCT FROM actor THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'A identidade da edição não muda.';
    END IF;
    IF OLD.status = 'published' THEN
        IF NEW.status <> 'published' OR NEW.published_at IS DISTINCT FROM OLD.published_at
           OR NEW.published_by IS DISTINCT FROM OLD.published_by
           OR NEW.published_import_id IS DISTINCT FROM OLD.published_import_id
           OR NEW.item_count IS DISTINCT FROM OLD.item_count OR NEW.content_hash IS DISTINCT FROM OLD.content_hash
           OR OLD.withdrawn_at IS NOT NULL OR NEW.withdrawn_at IS NULL OR NEW.withdrawn_by IS DISTINCT FROM actor THEN
            RAISE EXCEPTION USING ERRCODE = '42501',
                MESSAGE = 'Edição disponibilizada não muda; ela só pode ser retirada de novas escolhas, uma vez.';
        END IF;
        RETURN NEW;
    END IF;
    -- Preparação para disponibilizada.
    IF NEW.status <> 'published' OR NEW.withdrawn_at IS NOT NULL OR NEW.published_by IS DISTINCT FROM actor THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Edição em preparação só muda ao ser disponibilizada.';
    END IF;
    -- Serializa as disponibilizações do mesmo catálogo.
    SELECT * INTO cat FROM canteiro.cost_catalogs
        WHERE tenant_id = NEW.tenant_id AND id = NEW.catalog_id FOR UPDATE;
    IF cat.license_valid_until IS NOT NULL AND cat.license_valid_until < canteiro.catalog_today() THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A licença de uso da base venceu; nova edição não é disponibilizada.';
    END IF;
    SELECT * INTO imp FROM canteiro.catalog_imports
        WHERE tenant_id = NEW.tenant_id AND id = NEW.published_import_id FOR UPDATE;
    IF NOT FOUND OR imp.edition_id <> NEW.id OR imp.status <> 'ready'
       OR imp.row_count IS DISTINCT FROM NEW.item_count OR imp.content_hash IS DISTINCT FROM NEW.content_hash THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A edição só é disponibilizada a partir da importação pronta, com o mesmo conteúdo conferido.';
    END IF;
    IF actor IN (OLD.created_by, imp.created_by) THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Quem preparou a edição ou enviou o arquivo não a disponibiliza.';
    END IF;
    -- Mesmo código não muda de categoria, nem de unidade sem conversão registrada, em
    -- relação a qualquer edição já disponibilizada do catálogo.
    IF EXISTS (
        SELECT 1 FROM canteiro.catalog_import_rows r
        JOIN canteiro.catalog_import_rows q ON q.tenant_id = r.tenant_id AND q.catalog_id = r.catalog_id AND q.code = r.code
        JOIN canteiro.catalog_imports qi ON qi.tenant_id = q.tenant_id AND qi.id = q.import_id AND qi.status = 'published'
        WHERE r.tenant_id = NEW.tenant_id AND r.import_id = imp.id
          AND (q.category <> r.category OR (q.unit <> r.unit AND NOT EXISTS (
              SELECT 1 FROM canteiro.catalog_unit_conversions c
              WHERE c.tenant_id = r.tenant_id AND c.catalog_id = r.catalog_id AND c.code = r.code
                AND LEAST(c.from_unit, c.to_unit) = LEAST(q.unit, r.unit)
                AND GREATEST(c.from_unit, c.to_unit) = GREATEST(q.unit, r.unit))))) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Há código que muda de categoria ou de unidade sem conversão registrada.';
    END IF;
    -- Quem registrou conversão usada por esta edição também não a disponibiliza.
    IF EXISTS (
        SELECT 1 FROM canteiro.catalog_import_rows r
        JOIN canteiro.catalog_import_rows q ON q.tenant_id = r.tenant_id AND q.catalog_id = r.catalog_id AND q.code = r.code AND q.unit <> r.unit
        JOIN canteiro.catalog_imports qi ON qi.tenant_id = q.tenant_id AND qi.id = q.import_id AND qi.status = 'published'
        JOIN canteiro.catalog_unit_conversions c ON c.tenant_id = r.tenant_id AND c.catalog_id = r.catalog_id AND c.code = r.code
            AND LEAST(c.from_unit, c.to_unit) = LEAST(q.unit, r.unit) AND GREATEST(c.from_unit, c.to_unit) = GREATEST(q.unit, r.unit)
        WHERE r.tenant_id = NEW.tenant_id AND r.import_id = imp.id AND c.created_by = actor) THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Quem registrou uma conversão usada pela edição não a disponibiliza.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.protect_catalog_edition() FROM PUBLIC;
CREATE TRIGGER catalog_editions_guard BEFORE INSERT OR UPDATE ON canteiro.catalog_editions
    FOR EACH ROW EXECUTE FUNCTION canteiro.protect_catalog_edition();

-- Importação: transições fixas; contagens e hash conferidos pelo banco ao concluir a
-- conferência; disponibilizada só junto com a edição.
CREATE FUNCTION canteiro.protect_catalog_import() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE
    actor UUID := NULLIF(current_setting('canteiro.actor_id', true), '')::UUID;
    ed RECORD;
    counted INTEGER;
    errors INTEGER;
    digest BYTEA;
BEGIN
    IF TG_OP = 'INSERT' THEN
        SELECT * INTO ed FROM canteiro.catalog_editions WHERE tenant_id = NEW.tenant_id AND id = NEW.edition_id FOR SHARE;
        IF NOT FOUND OR ed.status <> 'draft' OR ed.catalog_id <> NEW.catalog_id OR NEW.status <> 'validating'
           OR NEW.row_count IS NOT NULL OR NEW.error_count IS NOT NULL OR NEW.content_hash IS NOT NULL
           OR NEW.discarded_at IS NOT NULL OR NEW.version <> 1
           OR NEW.file_sha256 IS DISTINCT FROM sha256(NEW.file_content) THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'A importação começa em conferência, numa edição em preparação.';
        END IF;
        RETURN NEW;
    END IF;
    IF NEW.tenant_id IS DISTINCT FROM OLD.tenant_id OR NEW.id IS DISTINCT FROM OLD.id
       OR NEW.edition_id IS DISTINCT FROM OLD.edition_id OR NEW.catalog_id IS DISTINCT FROM OLD.catalog_id
       OR NEW.file_format IS DISTINCT FROM OLD.file_format OR NEW.numeric_convention IS DISTINCT FROM OLD.numeric_convention
       OR NEW.file_name IS DISTINCT FROM OLD.file_name OR NEW.file_size IS DISTINCT FROM OLD.file_size
       OR NEW.file_sha256 IS DISTINCT FROM OLD.file_sha256 OR NEW.file_content IS DISTINCT FROM OLD.file_content
       OR NEW.created_by IS DISTINCT FROM OLD.created_by OR NEW.created_at IS DISTINCT FROM OLD.created_at
       OR NEW.version IS DISTINCT FROM OLD.version + 1 THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'O arquivo e a autoria da importação não mudam.';
    END IF;
    IF NOT ((OLD.status = 'validating' AND NEW.status IN ('ready','invalid','failed'))
            OR (OLD.status = 'ready' AND NEW.status IN ('published','discarded'))
            OR (OLD.status IN ('invalid','failed') AND NEW.status = 'discarded')) THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Mudança de situação da importação não permitida.';
    END IF;
    IF OLD.status = 'validating' THEN
        IF NEW.created_by IS DISTINCT FROM actor THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'A conferência é concluída por quem enviou o arquivo.';
        END IF;
        SELECT count(*), count(*) FILTER (WHERE cardinality(problems) > 0) INTO counted, errors
            FROM canteiro.catalog_import_rows WHERE tenant_id = NEW.tenant_id AND import_id = NEW.id;
        IF NEW.row_count IS DISTINCT FROM counted OR NEW.error_count IS DISTINCT FROM errors
           OR (NEW.status = 'failed' AND counted <> 0) THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'As contagens da importação não conferem com as linhas gravadas.';
        END IF;
        IF NEW.status = 'ready' THEN
            SELECT sha256(convert_to(string_agg(code || '|' || description || '|' || category || '|' || unit || '|'
                    || coalesce(unit_price::text, ''), E'\n' ORDER BY code COLLATE "C"), 'UTF8'))
                INTO digest FROM canteiro.catalog_import_rows WHERE tenant_id = NEW.tenant_id AND import_id = NEW.id;
            IF NEW.content_hash IS DISTINCT FROM digest THEN
                RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'O hash do conteúdo não confere com as linhas gravadas.';
            END IF;
        ELSIF NEW.content_hash IS NOT NULL THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Importação com problema não tem hash de conteúdo para revisão.';
        END IF;
    ELSIF NEW.row_count IS DISTINCT FROM OLD.row_count OR NEW.error_count IS DISTINCT FROM OLD.error_count
          OR NEW.content_hash IS DISTINCT FROM OLD.content_hash OR NEW.failure IS DISTINCT FROM OLD.failure THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'O resultado da conferência não muda.';
    END IF;
    IF NEW.status = 'published' THEN
        SELECT * INTO ed FROM canteiro.catalog_editions WHERE tenant_id = NEW.tenant_id AND id = NEW.edition_id;
        IF ed.status <> 'published' OR ed.published_import_id <> NEW.id THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'A importação só é marcada disponibilizada junto com a edição.';
        END IF;
    END IF;
    IF NEW.status = 'discarded' AND NEW.discarded_by IS DISTINCT FROM actor THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'O descarte é registrado em nome de quem descarta.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.protect_catalog_import() FROM PUBLIC;
CREATE TRIGGER catalog_imports_guard BEFORE INSERT OR UPDATE ON canteiro.catalog_imports
    FOR EACH ROW EXECUTE FUNCTION canteiro.protect_catalog_import();

-- Linhas: só entram numa importação em conferência, do mesmo catálogo; nunca mudam.
CREATE FUNCTION canteiro.guard_catalog_import_row() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE imp RECORD;
BEGIN
    SELECT status, catalog_id, created_by INTO imp FROM canteiro.catalog_imports
        WHERE tenant_id = NEW.tenant_id AND id = NEW.import_id FOR SHARE;
    IF NOT FOUND OR imp.status <> 'validating' OR imp.catalog_id <> NEW.catalog_id
       OR imp.created_by IS DISTINCT FROM NULLIF(current_setting('canteiro.actor_id', true), '')::UUID THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Linhas só entram na importação em conferência, por quem enviou o arquivo.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_catalog_import_row() FROM PUBLIC;
CREATE TRIGGER catalog_import_rows_guard BEFORE INSERT ON canteiro.catalog_import_rows
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_catalog_import_row();

CREATE TRIGGER catalog_import_rows_immutable BEFORE UPDATE ON canteiro.catalog_import_rows
    FOR EACH ROW EXECUTE FUNCTION canteiro.reject_catalog_change();
CREATE TRIGGER catalog_unit_conversions_immutable BEFORE UPDATE ON canteiro.catalog_unit_conversions
    FOR EACH ROW EXECUTE FUNCTION canteiro.reject_catalog_change();

COMMENT ON TABLE canteiro.catalog_import_rows IS
    'Linhas de cada importação. Itens de uma edição disponibilizada = linhas da importação indicada em catalog_editions.published_import_id.';
