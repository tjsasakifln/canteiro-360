-- Issue 12: carteira de empreendimentos, obras e ativos. A obra é a referência `work`
-- da issue 8 (mesmo identificador); o cadastro da obra fica em `canteiro.works`.
-- Tudo isolado por empresa, exceto a tabela pública de municípios (referência sem
-- dado de cliente, somente leitura para a aplicação).

-- Ato próprio para editar o cadastro da obra (concedível ao papel gestor).
ALTER TABLE canteiro.access_grants DROP CONSTRAINT access_grants_actions_check;
ALTER TABLE canteiro.access_grants ADD CONSTRAINT access_grants_actions_check CHECK (
    cardinality(actions) BETWEEN 1 AND 13
    AND actions <@ ARRAY['view','edit_budget','review_budget','record_execution','review_measurement',
        'propose_change','approve_budget','approve_change','authorize_payment','record_payment',
        'technical_accept','attach_document','edit_work']::TEXT[]);

-- Municípios: código de 7 dígitos com o prefixo da UF. Carregados pelo operador a partir
-- do arquivo oficial (canteiro-db load-municipalities). Em desenvolvimento e teste, um
-- conjunto fictício com códigos fora da faixa usada (dígitos 3 e 4 iguais a 99).
CREATE SCHEMA canteiro_ref;
REVOKE ALL ON SCHEMA canteiro_ref FROM PUBLIC;
CREATE FUNCTION canteiro_ref.uf_prefix(uf TEXT) RETURNS TEXT LANGUAGE sql IMMUTABLE
    SET search_path = pg_catalog AS $$
    SELECT CASE uf WHEN 'RO' THEN '11' WHEN 'AC' THEN '12' WHEN 'AM' THEN '13' WHEN 'RR' THEN '14'
        WHEN 'PA' THEN '15' WHEN 'AP' THEN '16' WHEN 'TO' THEN '17' WHEN 'MA' THEN '21' WHEN 'PI' THEN '22'
        WHEN 'CE' THEN '23' WHEN 'RN' THEN '24' WHEN 'PB' THEN '25' WHEN 'PE' THEN '26' WHEN 'AL' THEN '27'
        WHEN 'SE' THEN '28' WHEN 'BA' THEN '29' WHEN 'MG' THEN '31' WHEN 'ES' THEN '32' WHEN 'RJ' THEN '33'
        WHEN 'SP' THEN '35' WHEN 'PR' THEN '41' WHEN 'SC' THEN '42' WHEN 'RS' THEN '43' WHEN 'MS' THEN '50'
        WHEN 'MT' THEN '51' WHEN 'GO' THEN '52' WHEN 'DF' THEN '53' END
$$;
CREATE TABLE canteiro_ref.municipalities (
    code TEXT PRIMARY KEY CHECK (code ~ '^[1-5][0-9]{6}$'),
    name TEXT NOT NULL CHECK (char_length(btrim(name)) BETWEEN 2 AND 120 AND name !~ '[[:cntrl:]]'),
    uf TEXT NOT NULL,
    source TEXT NOT NULL CHECK (char_length(btrim(source)) BETWEEN 3 AND 200),
    CHECK (canteiro_ref.uf_prefix(uf) = substr(code, 1, 2))
);
CREATE INDEX municipalities_uf_name ON canteiro_ref.municipalities(uf, lower(name));
INSERT INTO canteiro_ref.municipalities(code, name, uf, source)
SELECT v.code, v.name, v.uf, 'FICTÍCIO: somente desenvolvimento e testes'
FROM (VALUES
    ('4299001', 'Município Fictício Alfa', 'SC'),
    ('4299002', 'Município Fictício Beta', 'SC'),
    ('4299003', 'Vila Fictícia Gama', 'SC'),
    ('4199001', 'Município Fictício Delta', 'PR'),
    ('4399001', 'Município Fictício Épsilon', 'RS'),
    ('3599001', 'Município Fictício Zeta', 'SP'),
    ('5399001', 'Região Fictícia Eta', 'DF')) AS v(code, name, uf)
WHERE EXISTS (SELECT 1 FROM canteiro_meta.environment WHERE singleton AND name IN ('development','test'));

-- Coordenadas: par completo, faixas válidas, no máximo 7 casas, sem o par 0,0 e com origem.
-- Quantidade exata: no máximo 6 casas e 14 dígitos inteiros. Colunas sem precisão fixa,
-- para que um valor com mais casas seja recusado em vez de arredondado em silêncio.
CREATE FUNCTION canteiro.exact_quantity(value NUMERIC) RETURNS boolean
    LANGUAGE sql IMMUTABLE SET search_path = pg_catalog AS $$
    SELECT coalesce(value IS NULL OR (scale(value) <= 6 AND abs(value) < 100000000000000), false)
$$;

CREATE FUNCTION canteiro.valid_point(lat NUMERIC, lon NUMERIC, origin TEXT) RETURNS boolean
    LANGUAGE sql IMMUTABLE SET search_path = pg_catalog AS $$
    -- coalesce: um CHECK aceitaria um resultado nulo (origem ausente com coordenada).
    SELECT coalesce((lat IS NULL AND lon IS NULL AND origin IS NULL)
        OR (lat IS NOT NULL AND lon IS NOT NULL AND origin IN ('manual','survey','document','import')
            AND lat BETWEEN -90 AND 90 AND lon BETWEEN -180 AND 180
            AND scale(lat) <= 7 AND scale(lon) <= 7 AND NOT (lat = 0 AND lon = 0)), false)
$$;

CREATE TABLE canteiro.cost_centers (
    tenant_id UUID NOT NULL REFERENCES canteiro.organizations(tenant_id),
    id UUID NOT NULL,
    code TEXT NOT NULL CHECK (code ~ '^[0-9A-Z._/-]{1,30}$'),
    name TEXT NOT NULL CHECK (char_length(btrim(name)) BETWEEN 2 AND 120 AND name !~ '[[:cntrl:]]'),
    version BIGINT NOT NULL DEFAULT 1 CHECK (version > 0),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    CONSTRAINT cost_centers_code UNIQUE (tenant_id, code)
);

CREATE TABLE canteiro.enterprises (
    tenant_id UUID NOT NULL REFERENCES canteiro.organizations(tenant_id),
    id UUID NOT NULL,
    title TEXT NOT NULL CHECK (char_length(btrim(title)) BETWEEN 2 AND 160 AND title !~ '[[:cntrl:]]'),
    code TEXT CHECK (code IS NULL OR code ~ '^[0-9A-Z._/-]{1,30}$'),
    client_party_id UUID,
    cost_center_id UUID,
    description TEXT CHECK (description IS NULL OR char_length(description) BETWEEN 1 AND 2000),
    version BIGINT NOT NULL DEFAULT 1 CHECK (version > 0),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    updated_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, client_party_id) REFERENCES canteiro.parties(tenant_id, id),
    FOREIGN KEY (tenant_id, cost_center_id) REFERENCES canteiro.cost_centers(tenant_id, id)
);
CREATE UNIQUE INDEX enterprises_code ON canteiro.enterprises(tenant_id, code) WHERE code IS NOT NULL;

CREATE TABLE canteiro.assets (
    tenant_id UUID NOT NULL REFERENCES canteiro.organizations(tenant_id),
    id UUID NOT NULL,
    name TEXT NOT NULL CHECK (char_length(btrim(name)) BETWEEN 2 AND 160 AND name !~ '[[:cntrl:]]'),
    kind TEXT NOT NULL CHECK (kind IN ('building','land','road','network','equipment','other')),
    tenure TEXT NOT NULL CHECK (tenure IN ('owned','leased','third_party')),
    holder_party_id UUID,
    municipality_code TEXT REFERENCES canteiro_ref.municipalities(code),
    cep TEXT CHECK (cep IS NULL OR cep ~ '^[0-9]{8}$'),
    street TEXT CHECK (street IS NULL OR char_length(street) BETWEEN 1 AND 200),
    number TEXT CHECK (number IS NULL OR char_length(number) BETWEEN 1 AND 20),
    district TEXT CHECK (district IS NULL OR char_length(district) BETWEEN 1 AND 120),
    latitude NUMERIC,
    longitude NUMERIC,
    coordinate_origin TEXT,
    version BIGINT NOT NULL DEFAULT 1 CHECK (version > 0),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    updated_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, holder_party_id) REFERENCES canteiro.parties(tenant_id, id),
    CHECK (tenure = 'owned' OR holder_party_id IS NOT NULL),
    CHECK (canteiro.valid_point(latitude, longitude, coordinate_origin))
);

CREATE TABLE canteiro.works (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    nature TEXT NOT NULL CHECK (nature IN ('building','linear','other')),
    code TEXT CHECK (code IS NULL OR code ~ '^[0-9A-Z._/-]{1,30}$'),
    enterprise_id UUID,
    cost_center_id UUID,
    description TEXT CHECK (description IS NULL OR char_length(description) BETWEEN 1 AND 2000),
    road TEXT CHECK (road IS NULL OR (char_length(btrim(road)) BETWEEN 1 AND 40 AND road !~ '[[:cntrl:]]')),
    dimension NUMERIC CHECK (canteiro.exact_quantity(dimension) AND (dimension IS NULL OR dimension > 0)),
    dimension_unit TEXT CHECK (dimension_unit IS NULL OR dimension_unit IN ('m','m2','un')),
    municipality_code TEXT REFERENCES canteiro_ref.municipalities(code),
    cep TEXT CHECK (cep IS NULL OR cep ~ '^[0-9]{8}$'),
    street TEXT CHECK (street IS NULL OR char_length(street) BETWEEN 1 AND 200),
    number TEXT CHECK (number IS NULL OR char_length(number) BETWEEN 1 AND 20),
    district TEXT CHECK (district IS NULL OR char_length(district) BETWEEN 1 AND 120),
    latitude NUMERIC,
    longitude NUMERIC,
    coordinate_origin TEXT,
    segments_revision BIGINT NOT NULL DEFAULT 0 CHECK (segments_revision >= 0),
    allocation_revision BIGINT NOT NULL DEFAULT 0 CHECK (allocation_revision >= 0),
    version BIGINT NOT NULL DEFAULT 1 CHECK (version > 0),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    updated_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, id) REFERENCES canteiro.access_scopes(tenant_id, id),
    FOREIGN KEY (tenant_id, enterprise_id) REFERENCES canteiro.enterprises(tenant_id, id),
    FOREIGN KEY (tenant_id, cost_center_id) REFERENCES canteiro.cost_centers(tenant_id, id),
    CHECK ((dimension IS NULL) = (dimension_unit IS NULL)),
    CHECK (nature = 'linear' OR road IS NULL),
    CHECK (nature <> 'linear' OR dimension_unit IS NULL OR dimension_unit = 'm'),
    CHECK (canteiro.valid_point(latitude, longitude, coordinate_origin))
);
CREATE UNIQUE INDEX works_code ON canteiro.works(tenant_id, code) WHERE code IS NOT NULL;

-- A obra só pode ser a referência de obra da mesma empresa.
CREATE FUNCTION canteiro.check_work_scope() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM canteiro.access_scopes WHERE tenant_id = NEW.tenant_id AND id = NEW.id AND kind = 'work') THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'O cadastro de obra exige uma referência de obra da mesma empresa.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.check_work_scope() FROM PUBLIC;
CREATE TRIGGER check_work_scope BEFORE INSERT ON canteiro.works
    FOR EACH ROW EXECUTE FUNCTION canteiro.check_work_scope();

-- Vínculos: encerrados com motivo, nunca apagados. Um vínculo vigente por par.
CREATE TABLE canteiro.work_links (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    work_id UUID NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('asset','contract')),
    target_id UUID NOT NULL,
    asset_id UUID GENERATED ALWAYS AS (CASE WHEN kind = 'asset' THEN target_id END) STORED,
    contract_id UUID GENERATED ALWAYS AS (CASE WHEN kind = 'contract' THEN target_id END) STORED,
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    ended_at TIMESTAMPTZ,
    ended_by UUID REFERENCES canteiro_auth.users(id),
    end_reason TEXT CHECK (end_reason IS NULL OR (char_length(btrim(end_reason)) BETWEEN 3 AND 500 AND end_reason !~ '[[:cntrl:]]')),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, work_id) REFERENCES canteiro.works(tenant_id, id),
    FOREIGN KEY (tenant_id, asset_id) REFERENCES canteiro.assets(tenant_id, id),
    FOREIGN KEY (tenant_id, contract_id) REFERENCES canteiro.access_scopes(tenant_id, id),
    CHECK ((ended_at IS NULL) = (ended_by IS NULL) AND (ended_at IS NULL) = (end_reason IS NULL))
);
CREATE UNIQUE INDEX work_links_current ON canteiro.work_links(tenant_id, work_id, kind, target_id) WHERE ended_at IS NULL;
CREATE INDEX work_links_target ON canteiro.work_links(tenant_id, kind, target_id) WHERE ended_at IS NULL;

CREATE FUNCTION canteiro.check_work_link() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    IF NEW.kind = 'contract' AND NOT EXISTS (SELECT 1 FROM canteiro.access_scopes
        WHERE tenant_id = NEW.tenant_id AND id = NEW.target_id AND kind = 'contract') THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'O vínculo de contrato exige uma referência de contrato da mesma empresa.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.check_work_link() FROM PUBLIC;
CREATE TRIGGER check_work_link BEFORE INSERT ON canteiro.work_links
    FOR EACH ROW EXECUTE FUNCTION canteiro.check_work_link();

-- Identificação externa da obra (sistema e código de outro cadastro).
CREATE TABLE canteiro.work_external_ids (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    work_id UUID NOT NULL,
    system TEXT NOT NULL CHECK (char_length(btrim(system)) BETWEEN 2 AND 40 AND system !~ '[[:cntrl:]]'),
    value TEXT NOT NULL CHECK (char_length(btrim(value)) BETWEEN 1 AND 80 AND value !~ '[[:cntrl:]]'),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    ended_at TIMESTAMPTZ,
    ended_by UUID REFERENCES canteiro_auth.users(id),
    end_reason TEXT CHECK (end_reason IS NULL OR (char_length(btrim(end_reason)) BETWEEN 3 AND 500 AND end_reason !~ '[[:cntrl:]]')),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, work_id) REFERENCES canteiro.works(tenant_id, id),
    CHECK ((ended_at IS NULL) = (ended_by IS NULL) AND (ended_at IS NULL) = (end_reason IS NULL))
);
CREATE UNIQUE INDEX work_external_ids_current ON canteiro.work_external_ids(tenant_id, upper(system), upper(value)) WHERE ended_at IS NULL;

-- Trechos e subtrechos de obra linear: cada gravação é uma revisão inteira e permanente.
CREATE TABLE canteiro.work_segments (
    tenant_id UUID NOT NULL,
    work_id UUID NOT NULL,
    revision BIGINT NOT NULL CHECK (revision > 0),
    position INTEGER NOT NULL CHECK (position BETWEEN 1 AND 200),
    code TEXT NOT NULL CHECK (code ~ '^[0-9A-Z._/-]{1,30}$'),
    parent_code TEXT CHECK (parent_code IS NULL OR parent_code ~ '^[0-9A-Z._/-]{1,30}$'),
    description TEXT CHECK (description IS NULL OR char_length(description) BETWEEN 1 AND 300),
    municipality_code TEXT REFERENCES canteiro_ref.municipalities(code),
    start_chainage NUMERIC CHECK (canteiro.exact_quantity(start_chainage) AND (start_chainage IS NULL OR start_chainage >= 0)),
    end_chainage NUMERIC CHECK (canteiro.exact_quantity(end_chainage)),
    extension NUMERIC CHECK (canteiro.exact_quantity(extension) AND (extension IS NULL OR extension > 0)),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, work_id, revision, code),
    FOREIGN KEY (tenant_id, work_id) REFERENCES canteiro.works(tenant_id, id),
    CHECK (parent_code IS NULL OR parent_code <> code),
    CHECK (end_chainage IS NULL OR start_chainage IS NULL OR end_chainage > start_chainage)
);

-- Rateio de localidade: cabeçalho e linhas permanentes por revisão. A soma é conferida
-- no fim da transação (defesa em profundidade; a mensagem ao usuário vem da aplicação).
CREATE TABLE canteiro.work_allocations (
    tenant_id UUID NOT NULL,
    work_id UUID NOT NULL,
    revision BIGINT NOT NULL CHECK (revision > 0),
    dimension NUMERIC CHECK (canteiro.exact_quantity(dimension) AND (dimension IS NULL OR dimension > 0)),
    dimension_unit TEXT CHECK (dimension_unit IS NULL OR dimension_unit IN ('m','m2','un')),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, work_id, revision),
    FOREIGN KEY (tenant_id, work_id) REFERENCES canteiro.works(tenant_id, id),
    CHECK ((dimension IS NULL) = (dimension_unit IS NULL))
);
CREATE TABLE canteiro.work_allocation_lines (
    tenant_id UUID NOT NULL,
    work_id UUID NOT NULL,
    revision BIGINT NOT NULL,
    position INTEGER NOT NULL CHECK (position BETWEEN 1 AND 200),
    municipality_code TEXT NOT NULL REFERENCES canteiro_ref.municipalities(code),
    percent NUMERIC NOT NULL CHECK (canteiro.exact_quantity(percent) AND percent > 0 AND percent <= 100),
    dimension NUMERIC CHECK (canteiro.exact_quantity(dimension) AND (dimension IS NULL OR dimension > 0)),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    PRIMARY KEY (tenant_id, work_id, revision, municipality_code),
    FOREIGN KEY (tenant_id, work_id, revision) REFERENCES canteiro.work_allocations(tenant_id, work_id, revision)
);

CREATE FUNCTION canteiro.check_work_allocation() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE header canteiro.work_allocations; total_percent NUMERIC; total_dimension NUMERIC; lines BIGINT; with_dimension BIGINT;
BEGIN
    SELECT * INTO header FROM canteiro.work_allocations
        WHERE tenant_id = NEW.tenant_id AND work_id = NEW.work_id AND revision = NEW.revision;
    SELECT count(*), count(dimension), coalesce(sum(percent), 0), sum(dimension)
        INTO lines, with_dimension, total_percent, total_dimension
        FROM canteiro.work_allocation_lines
        WHERE tenant_id = NEW.tenant_id AND work_id = NEW.work_id AND revision = NEW.revision;
    IF lines = 0 OR total_percent <> 100
       OR (header.dimension IS NULL AND with_dimension <> 0)
       OR (header.dimension IS NOT NULL AND (with_dimension <> lines OR total_dimension <> header.dimension)) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'O rateio da obra precisa fechar 100% e a dimensão total.';
    END IF;
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION canteiro.check_work_allocation() FROM PUBLIC;
CREATE CONSTRAINT TRIGGER check_work_allocation AFTER INSERT ON canteiro.work_allocations
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION canteiro.check_work_allocation();

-- Revisões de trechos e rateio são permanentes.
CREATE FUNCTION canteiro.reject_portfolio_revision_change() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Revisões de trechos e de rateio são permanentes; grave uma nova revisão.';
END $$;
REVOKE ALL ON FUNCTION canteiro.reject_portfolio_revision_change() FROM PUBLIC;
DO $$
DECLARE t TEXT;
BEGIN
    FOREACH t IN ARRAY ARRAY['work_segments','work_allocations','work_allocation_lines'] LOOP
        EXECUTE format('CREATE TRIGGER %I BEFORE UPDATE OR DELETE ON canteiro.%I FOR EACH ROW EXECUTE FUNCTION canteiro.reject_portfolio_revision_change()', t || '_immutable', t);
        EXECUTE format('CREATE TRIGGER %I BEFORE TRUNCATE ON canteiro.%I FOR EACH STATEMENT EXECUTE FUNCTION canteiro.reject_portfolio_revision_change()', t || '_no_truncate', t);
    END LOOP;
END $$;

-- Cadastros e vínculos da carteira não são excluídos.
DO $$
DECLARE t TEXT;
BEGIN
    FOREACH t IN ARRAY ARRAY['cost_centers','enterprises','assets','works','work_links','work_external_ids'] LOOP
        EXECUTE format('CREATE TRIGGER %I BEFORE DELETE ON canteiro.%I FOR EACH ROW EXECUTE FUNCTION canteiro.reject_party_delete()', t || '_no_delete', t);
        EXECUTE format('CREATE TRIGGER %I BEFORE TRUNCATE ON canteiro.%I FOR EACH STATEMENT EXECUTE FUNCTION canteiro.reject_party_delete()', t || '_no_truncate', t);
    END LOOP;
END $$;

-- Versão avança de um em um e a identidade não muda; vínculo encerrado não reabre.
CREATE FUNCTION canteiro.protect_portfolio_identity() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    IF NEW.tenant_id IS DISTINCT FROM OLD.tenant_id
       OR to_jsonb(NEW)->>'id' IS DISTINCT FROM to_jsonb(OLD)->>'id'
       OR to_jsonb(NEW)->>'created_by' IS DISTINCT FROM to_jsonb(OLD)->>'created_by'
       OR to_jsonb(NEW)->>'created_at' IS DISTINCT FROM to_jsonb(OLD)->>'created_at'
       OR (TG_TABLE_NAME IN ('cost_centers','enterprises','assets','works')
           AND (to_jsonb(NEW)->>'version')::BIGINT IS DISTINCT FROM (to_jsonb(OLD)->>'version')::BIGINT + 1)
       OR (TG_TABLE_NAME IN ('work_links','work_external_ids')
           AND (to_jsonb(OLD)->>'ended_at' IS NOT NULL
                OR to_jsonb(NEW)->>'work_id' IS DISTINCT FROM to_jsonb(OLD)->>'work_id')) THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Alteração da carteira fora das regras de identidade e versão.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.protect_portfolio_identity() FROM PUBLIC;
DO $$
DECLARE t TEXT;
BEGIN
    FOREACH t IN ARRAY ARRAY['cost_centers','enterprises','assets','works','work_links','work_external_ids'] LOOP
        EXECUTE format('CREATE TRIGGER %I BEFORE UPDATE ON canteiro.%I FOR EACH ROW EXECUTE FUNCTION canteiro.protect_portfolio_identity()', t || '_identity', t);
    END LOOP;
END $$;

-- Isolamento por empresa e autoria pela pessoa da transação.
DO $$
DECLARE t TEXT;
BEGIN
    FOREACH t IN ARRAY ARRAY['cost_centers','enterprises','assets','works','work_links','work_external_ids',
        'work_segments','work_allocations','work_allocation_lines'] LOOP
        EXECUTE format('ALTER TABLE canteiro.%I ENABLE ROW LEVEL SECURITY', t);
        EXECUTE format('ALTER TABLE canteiro.%I FORCE ROW LEVEL SECURITY', t);
        EXECUTE format('CREATE POLICY tenant_isolation ON canteiro.%I USING (tenant_id = NULLIF(current_setting(''canteiro.tenant_id'', true), '''')::UUID) WITH CHECK (tenant_id = NULLIF(current_setting(''canteiro.tenant_id'', true), '''')::UUID)', t);
        EXECUTE format('CREATE POLICY author_insert ON canteiro.%I AS RESTRICTIVE FOR INSERT WITH CHECK (created_by = NULLIF(current_setting(''canteiro.actor_id'', true), '''')::UUID)', t);
        EXECUTE format('REVOKE ALL ON canteiro.%I FROM PUBLIC', t);
    END LOOP;
    FOREACH t IN ARRAY ARRAY['enterprises','assets','works'] LOOP
        EXECUTE format('CREATE POLICY author_update ON canteiro.%I AS RESTRICTIVE FOR UPDATE USING (true) WITH CHECK (updated_by = NULLIF(current_setting(''canteiro.actor_id'', true), '''')::UUID)', t);
    END LOOP;
    FOREACH t IN ARRAY ARRAY['work_links','work_external_ids'] LOOP
        EXECUTE format('CREATE POLICY author_update ON canteiro.%I AS RESTRICTIVE FOR UPDATE USING (true) WITH CHECK (ended_by = NULLIF(current_setting(''canteiro.actor_id'', true), '''')::UUID)', t);
    END LOOP;
END $$;
