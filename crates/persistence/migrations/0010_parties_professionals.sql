-- Issue 11: clientes, fornecedores, contatos, contas bancárias restritas, profissionais
-- separados de usuários e designações sem acesso automático. Tudo isolado por empresa;
-- documentos únicos apenas dentro da empresa, nunca de forma global.

-- Capacidades de cadastro concedidas por pessoa na empresa. Revogar mantém a linha.
CREATE TABLE canteiro.organization_capabilities (
    tenant_id UUID NOT NULL,
    user_id UUID NOT NULL,
    capability TEXT NOT NULL CHECK (capability IN ('parties_view','parties_manage','personal_data_view','bank_view','bank_manage')),
    reason TEXT NOT NULL CHECK (char_length(btrim(reason)) BETWEEN 3 AND 500 AND reason !~ '[[:cntrl:]]'),
    granted_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    granted_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    revoked_at TIMESTAMPTZ,
    revoked_by UUID REFERENCES canteiro_auth.users(id),
    version BIGINT NOT NULL DEFAULT 1 CHECK (version > 0),
    PRIMARY KEY (tenant_id, user_id, capability),
    FOREIGN KEY (tenant_id, user_id) REFERENCES canteiro.organization_members(tenant_id, user_id),
    CHECK ((revoked_at IS NULL) = (revoked_by IS NULL))
);

-- Verdadeiro se a pessoa da transação tem a capacidade vigente e vínculo efetivo.
-- Executa com os direitos de quem consulta: a leitura continua sujeita ao isolamento.
CREATE FUNCTION canteiro.actor_has(cap TEXT) RETURNS boolean LANGUAGE sql STABLE
    SET search_path = pg_catalog AS $$
    SELECT EXISTS (
        SELECT 1 FROM canteiro.organization_capabilities c
        JOIN canteiro.organization_members m ON m.tenant_id = c.tenant_id AND m.user_id = c.user_id
        WHERE c.tenant_id = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID
          AND c.user_id = NULLIF(current_setting('canteiro.actor_id', true), '')::UUID
          AND c.revoked_at IS NULL AND m.active
          AND (m.valid_until IS NULL OR m.valid_until > clock_timestamp())
          AND (c.capability = cap OR (cap = 'bank_view' AND c.capability = 'bank_manage')))
$$;
REVOKE ALL ON FUNCTION canteiro.actor_has(TEXT) FROM PUBLIC;

CREATE TABLE canteiro.parties (
    tenant_id UUID NOT NULL REFERENCES canteiro.organizations(tenant_id),
    id UUID NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('person','company')),
    tax_id TEXT NOT NULL,
    name TEXT NOT NULL CHECK (char_length(btrim(name)) BETWEEN 2 AND 200 AND name !~ '[[:cntrl:]]'),
    trade_name TEXT CHECK (trade_name IS NULL OR (char_length(btrim(trade_name)) BETWEEN 1 AND 200 AND trade_name !~ '[[:cntrl:]]')),
    search_key TEXT NOT NULL CHECK (char_length(search_key) <= 420),
    is_client BOOLEAN NOT NULL,
    is_supplier BOOLEAN NOT NULL,
    email TEXT CHECK (email IS NULL OR (email = lower(email) AND char_length(email) BETWEEN 3 AND 254 AND email ~ '^[^@[:space:]]+@[^@[:space:]]+\.[^@[:space:]]+$')),
    phone TEXT CHECK (phone IS NULL OR phone ~ '^[0-9]{10,13}$'),
    street TEXT CHECK (street IS NULL OR char_length(street) BETWEEN 1 AND 200),
    number TEXT CHECK (number IS NULL OR char_length(number) BETWEEN 1 AND 20),
    complement TEXT CHECK (complement IS NULL OR char_length(complement) BETWEEN 1 AND 120),
    district TEXT CHECK (district IS NULL OR char_length(district) BETWEEN 1 AND 120),
    city TEXT CHECK (city IS NULL OR char_length(city) BETWEEN 1 AND 120),
    uf TEXT CHECK (uf IS NULL OR uf IN ('AC','AL','AM','AP','BA','CE','DF','ES','GO','MA','MG','MS','MT','PA','PB','PE','PI','PR','RJ','RN','RO','RR','RS','SC','SE','SP','TO')),
    cep TEXT CHECK (cep IS NULL OR cep ~ '^[0-9]{8}$'),
    status TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active','inactive')),
    status_reason TEXT CHECK (status_reason IS NULL OR char_length(btrim(status_reason)) BETWEEN 3 AND 500),
    version BIGINT NOT NULL DEFAULT 1 CHECK (version > 0),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    updated_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    -- CNPJ: 12 posições alfanuméricas e 2 numéricas; CPF: 11 dígitos. Sempre texto.
    CHECK ((kind = 'company' AND tax_id ~ '^[0-9A-Z]{12}[0-9]{2}$') OR (kind = 'person' AND tax_id ~ '^[0-9]{11}$')),
    CHECK (is_client OR is_supplier),
    CHECK ((status = 'inactive') = (status_reason IS NOT NULL)),
    CONSTRAINT parties_tax_id_unique UNIQUE (tenant_id, tax_id)
);
CREATE INDEX parties_search ON canteiro.parties(tenant_id, search_key text_pattern_ops);
CREATE INDEX parties_tax_prefix ON canteiro.parties(tenant_id, tax_id text_pattern_ops);

CREATE TABLE canteiro.party_contacts (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    party_id UUID NOT NULL,
    name TEXT NOT NULL CHECK (char_length(btrim(name)) BETWEEN 2 AND 200 AND name !~ '[[:cntrl:]]'),
    role_title TEXT CHECK (role_title IS NULL OR char_length(btrim(role_title)) BETWEEN 1 AND 120),
    email TEXT CHECK (email IS NULL OR (email = lower(email) AND char_length(email) BETWEEN 3 AND 254)),
    phone TEXT CHECK (phone IS NULL OR phone ~ '^[0-9]{10,13}$'),
    active BOOLEAN NOT NULL DEFAULT true,
    version BIGINT NOT NULL DEFAULT 1 CHECK (version > 0),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, party_id) REFERENCES canteiro.parties(tenant_id, id),
    CHECK (email IS NOT NULL OR phone IS NOT NULL)
);
CREATE INDEX party_contacts_party ON canteiro.party_contacts(tenant_id, party_id);

-- Conta bancária: a linha aponta a revisão vigente; cada alteração é nova revisão.
CREATE TABLE canteiro.party_bank_accounts (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    party_id UUID NOT NULL,
    current_revision BIGINT NOT NULL DEFAULT 1 CHECK (current_revision > 0),
    version BIGINT NOT NULL DEFAULT 1 CHECK (version > 0),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, party_id) REFERENCES canteiro.parties(tenant_id, id),
    CHECK (version = current_revision)
);
CREATE INDEX party_bank_accounts_party ON canteiro.party_bank_accounts(tenant_id, party_id);

-- Revisões permanentes. O número da conta fica cifrado; a máscara serve à exibição.
-- Comprovantes futuros referenciam (conta, revisão) e não mudam com uma nova revisão.
CREATE TABLE canteiro.party_bank_account_revisions (
    tenant_id UUID NOT NULL,
    account_id UUID NOT NULL,
    revision BIGINT NOT NULL CHECK (revision > 0),
    bank_code TEXT NOT NULL CHECK (bank_code ~ '^[0-9]{3}$'),
    branch TEXT NOT NULL CHECK (branch ~ '^[0-9]{1,5}(-[0-9X])?$'),
    account_type TEXT NOT NULL CHECK (account_type IN ('checking','savings','payment')),
    account_sealed BYTEA NOT NULL CHECK (octet_length(account_sealed) BETWEEN 16 AND 256),
    account_mask TEXT NOT NULL CHECK (account_mask ~ '^\*{4}[0-9X]{1,4}$'),
    holder_name TEXT NOT NULL CHECK (char_length(btrim(holder_name)) BETWEEN 2 AND 200),
    holder_tax_id TEXT NOT NULL,
    reason TEXT NOT NULL CHECK (char_length(btrim(reason)) BETWEEN 3 AND 500 AND reason !~ '[[:cntrl:]]'),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, account_id, revision),
    FOREIGN KEY (tenant_id, account_id) REFERENCES canteiro.party_bank_accounts(tenant_id, id)
);

CREATE TABLE canteiro.professionals (
    tenant_id UUID NOT NULL REFERENCES canteiro.organizations(tenant_id),
    id UUID NOT NULL,
    name TEXT NOT NULL CHECK (char_length(btrim(name)) BETWEEN 2 AND 200 AND name !~ '[[:cntrl:]]'),
    search_key TEXT NOT NULL CHECK (char_length(search_key) <= 420),
    cpf TEXT CHECK (cpf IS NULL OR cpf ~ '^[0-9]{11}$'),
    council TEXT CHECK (council IS NULL OR council IN ('crea','cau','cft','other')),
    registration TEXT CHECK (registration IS NULL OR registration ~ '^[0-9A-Z./-]{1,30}$'),
    registration_uf TEXT CHECK (registration_uf IS NULL OR registration_uf IN ('AC','AL','AM','AP','BA','CE','DF','ES','GO','MA','MG','MS','MT','PA','PB','PE','PI','PR','RJ','RN','RO','RR','RS','SC','SE','SP','TO')),
    profession TEXT CHECK (profession IS NULL OR char_length(btrim(profession)) BETWEEN 2 AND 120),
    email TEXT CHECK (email IS NULL OR (email = lower(email) AND char_length(email) BETWEEN 3 AND 254)),
    phone TEXT CHECK (phone IS NULL OR phone ~ '^[0-9]{10,13}$'),
    status TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active','inactive')),
    status_reason TEXT CHECK (status_reason IS NULL OR char_length(btrim(status_reason)) BETWEEN 3 AND 500),
    version BIGINT NOT NULL DEFAULT 1 CHECK (version > 0),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    updated_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    CHECK ((council IS NULL) = (registration IS NULL) AND (registration IS NULL) = (registration_uf IS NULL)),
    CHECK (cpf IS NOT NULL OR registration IS NOT NULL),
    CHECK ((status = 'inactive') = (status_reason IS NOT NULL))
);
CREATE UNIQUE INDEX professionals_cpf ON canteiro.professionals(tenant_id, cpf) WHERE cpf IS NOT NULL;
CREATE UNIQUE INDEX professionals_registration ON canteiro.professionals(tenant_id, council, registration_uf, registration) WHERE registration IS NOT NULL;
CREATE INDEX professionals_search ON canteiro.professionals(tenant_id, search_key text_pattern_ops);

-- Designação numa obra ou contrato. Não cria vínculo, concessão nem acesso.
CREATE TABLE canteiro.professional_designations (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    scope_id UUID NOT NULL,
    professional_id UUID NOT NULL,
    function TEXT NOT NULL CHECK (function IN ('technical_responsible','inspector','manager','other')),
    starts_on DATE NOT NULL,
    ends_on DATE,
    status TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active','ended')),
    version BIGINT NOT NULL DEFAULT 1 CHECK (version > 0),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, scope_id) REFERENCES canteiro.access_scopes(tenant_id, id),
    FOREIGN KEY (tenant_id, professional_id) REFERENCES canteiro.professionals(tenant_id, id),
    CHECK (ends_on IS NULL OR ends_on >= starts_on),
    CHECK (status = 'active' OR ends_on IS NOT NULL)
);
CREATE INDEX professional_designations_scope ON canteiro.professional_designations(tenant_id, scope_id);
CREATE INDEX professional_designations_professional ON canteiro.professional_designations(tenant_id, professional_id);

-- Isolamento por empresa em todas as tabelas novas.
DO $$
DECLARE t TEXT;
BEGIN
    FOREACH t IN ARRAY ARRAY['organization_capabilities','parties','party_contacts','party_bank_accounts',
        'party_bank_account_revisions','professionals','professional_designations'] LOOP
        EXECUTE format('ALTER TABLE canteiro.%I ENABLE ROW LEVEL SECURITY', t);
        EXECUTE format('ALTER TABLE canteiro.%I FORCE ROW LEVEL SECURITY', t);
        EXECUTE format('CREATE POLICY tenant_isolation ON canteiro.%I USING (tenant_id = NULLIF(current_setting(''canteiro.tenant_id'', true), '''')::UUID) WITH CHECK (tenant_id = NULLIF(current_setting(''canteiro.tenant_id'', true), '''')::UUID)', t);
        EXECUTE format('REVOKE ALL ON canteiro.%I FROM PUBLIC', t);
    END LOOP;
END $$;

-- Contas bancárias: além da empresa, só quem tem a capacidade vigente lê ou grava.
-- Nem o administrador as recebe de forma implícita.
DO $$
DECLARE t TEXT;
BEGIN
    FOREACH t IN ARRAY ARRAY['party_bank_accounts','party_bank_account_revisions'] LOOP
        EXECUTE format('CREATE POLICY bank_read ON canteiro.%I AS RESTRICTIVE FOR SELECT USING (canteiro.actor_has(''bank_view''))', t);
        EXECUTE format('CREATE POLICY bank_insert ON canteiro.%I AS RESTRICTIVE FOR INSERT WITH CHECK (canteiro.actor_has(''bank_manage''))', t);
        EXECUTE format('CREATE POLICY bank_update ON canteiro.%I AS RESTRICTIVE FOR UPDATE USING (canteiro.actor_has(''bank_manage'')) WITH CHECK (canteiro.actor_has(''bank_manage''))', t);
    END LOOP;
END $$;

-- Cadastros não são excluídos; o histórico de vínculos depende deles.
CREATE FUNCTION canteiro.reject_party_delete() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Cadastros não são excluídos; inative com motivo.';
END $$;
REVOKE ALL ON FUNCTION canteiro.reject_party_delete() FROM PUBLIC;
DO $$
DECLARE t TEXT;
BEGIN
    FOREACH t IN ARRAY ARRAY['parties','party_contacts','party_bank_accounts','professionals',
        'professional_designations','organization_capabilities'] LOOP
        EXECUTE format('CREATE TRIGGER %I BEFORE DELETE ON canteiro.%I FOR EACH ROW EXECUTE FUNCTION canteiro.reject_party_delete()', t || '_no_delete', t);
        EXECUTE format('CREATE TRIGGER %I BEFORE TRUNCATE ON canteiro.%I FOR EACH STATEMENT EXECUTE FUNCTION canteiro.reject_party_delete()', t || '_no_truncate', t);
    END LOOP;
END $$;

-- Identidade do cadastro permanente; versão avança de um em um.
CREATE FUNCTION canteiro.protect_party_identity() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    IF NEW.tenant_id IS DISTINCT FROM OLD.tenant_id OR NEW.version IS DISTINCT FROM OLD.version + 1
       OR to_jsonb(NEW)->>'id' IS DISTINCT FROM to_jsonb(OLD)->>'id'
       OR to_jsonb(NEW)->>'user_id' IS DISTINCT FROM to_jsonb(OLD)->>'user_id'
       OR to_jsonb(NEW)->>'capability' IS DISTINCT FROM to_jsonb(OLD)->>'capability'
       OR to_jsonb(NEW)->>'created_by' IS DISTINCT FROM to_jsonb(OLD)->>'created_by'
       OR to_jsonb(NEW)->>'created_at' IS DISTINCT FROM to_jsonb(OLD)->>'created_at'
       OR (TG_TABLE_NAME = 'parties' AND (to_jsonb(NEW)->>'kind' IS DISTINCT FROM to_jsonb(OLD)->>'kind'
            OR to_jsonb(NEW)->>'tax_id' IS DISTINCT FROM to_jsonb(OLD)->>'tax_id'))
       OR (TG_TABLE_NAME = 'party_contacts' AND to_jsonb(NEW)->>'party_id' IS DISTINCT FROM to_jsonb(OLD)->>'party_id')
       OR (TG_TABLE_NAME = 'party_bank_accounts' AND (to_jsonb(NEW)->>'party_id' IS DISTINCT FROM to_jsonb(OLD)->>'party_id'
            OR (to_jsonb(NEW)->>'current_revision')::BIGINT IS DISTINCT FROM (to_jsonb(OLD)->>'current_revision')::BIGINT + 1))
       OR (TG_TABLE_NAME = 'professional_designations' AND (to_jsonb(NEW)->>'scope_id' IS DISTINCT FROM to_jsonb(OLD)->>'scope_id'
            OR to_jsonb(NEW)->>'professional_id' IS DISTINCT FROM to_jsonb(OLD)->>'professional_id'
            OR to_jsonb(NEW)->>'function' IS DISTINCT FROM to_jsonb(OLD)->>'function'
            OR to_jsonb(OLD)->>'status' = 'ended')) THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Alteração de cadastro fora das regras de identidade e versão.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.protect_party_identity() FROM PUBLIC;
DO $$
DECLARE t TEXT;
BEGIN
    FOREACH t IN ARRAY ARRAY['parties','party_contacts','party_bank_accounts','professionals',
        'professional_designations','organization_capabilities'] LOOP
        EXECUTE format('CREATE TRIGGER %I BEFORE UPDATE ON canteiro.%I FOR EACH ROW EXECUTE FUNCTION canteiro.protect_party_identity()', t || '_identity', t);
    END LOOP;
END $$;

-- Revisão bancária: permanente, sequencial, titular igual à própria parte.
CREATE FUNCTION canteiro.reject_bank_revision_change() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Revisões de conta bancária são permanentes.';
END $$;
REVOKE ALL ON FUNCTION canteiro.reject_bank_revision_change() FROM PUBLIC;
CREATE TRIGGER party_bank_account_revisions_immutable BEFORE UPDATE OR DELETE ON canteiro.party_bank_account_revisions
    FOR EACH ROW EXECUTE FUNCTION canteiro.reject_bank_revision_change();
CREATE TRIGGER party_bank_account_revisions_no_truncate BEFORE TRUNCATE ON canteiro.party_bank_account_revisions
    FOR EACH STATEMENT EXECUTE FUNCTION canteiro.reject_bank_revision_change();

CREATE FUNCTION canteiro.check_bank_revision() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE holder TEXT; last_revision BIGINT;
BEGIN
    SELECT p.tax_id INTO holder FROM canteiro.party_bank_accounts a
        JOIN canteiro.parties p ON p.tenant_id = a.tenant_id AND p.id = a.party_id
        WHERE a.tenant_id = NEW.tenant_id AND a.id = NEW.account_id;
    SELECT max(revision) INTO last_revision FROM canteiro.party_bank_account_revisions
        WHERE tenant_id = NEW.tenant_id AND account_id = NEW.account_id;
    IF holder IS DISTINCT FROM NEW.holder_tax_id THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'O titular da conta deve ser a própria parte.';
    END IF;
    IF NEW.revision IS DISTINCT FROM coalesce(last_revision, 0) + 1 THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'As revisões da conta são sequenciais.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.check_bank_revision() FROM PUBLIC;
CREATE TRIGGER check_bank_revision BEFORE INSERT ON canteiro.party_bank_account_revisions
    FOR EACH ROW EXECUTE FUNCTION canteiro.check_bank_revision();

-- Designação: só em obra ou contrato; responsável técnico exige registro e cadastro ativo.
CREATE FUNCTION canteiro.check_designation() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE scope_kind TEXT; p canteiro.professionals;
BEGIN
    SELECT kind INTO scope_kind FROM canteiro.access_scopes WHERE tenant_id = NEW.tenant_id AND id = NEW.scope_id;
    SELECT * INTO p FROM canteiro.professionals WHERE tenant_id = NEW.tenant_id AND id = NEW.professional_id;
    IF scope_kind IS DISTINCT FROM 'work' AND scope_kind IS DISTINCT FROM 'contract' THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Designações valem para obra ou contrato.';
    END IF;
    IF p.status IS DISTINCT FROM 'active'
       OR (NEW.function = 'technical_responsible' AND p.registration IS NULL) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Profissional inativo ou sem registro para responsável técnico.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.check_designation() FROM PUBLIC;
CREATE TRIGGER check_designation BEFORE INSERT ON canteiro.professional_designations
    FOR EACH ROW EXECUTE FUNCTION canteiro.check_designation();
