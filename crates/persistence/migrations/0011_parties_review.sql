-- Revisão da issue 11. Autoria conferida pelo banco nas tabelas de cadastro (como em
-- 0007) e histórico permanente de concessões e retiradas das permissões de cadastro.
-- A cifragem com chave própria dos dados de cadastro é da aplicação e não muda o esquema.

-- Autor gravado é sempre a pessoa da transação, inclusive em inserção direta.
CREATE POLICY author_insert ON canteiro.parties AS RESTRICTIVE FOR INSERT
    WITH CHECK (created_by = NULLIF(current_setting('canteiro.actor_id', true), '')::UUID
        AND updated_by = NULLIF(current_setting('canteiro.actor_id', true), '')::UUID);
CREATE POLICY author_update ON canteiro.parties AS RESTRICTIVE FOR UPDATE
    USING (true)
    WITH CHECK (updated_by = NULLIF(current_setting('canteiro.actor_id', true), '')::UUID);
CREATE POLICY author_insert ON canteiro.professionals AS RESTRICTIVE FOR INSERT
    WITH CHECK (created_by = NULLIF(current_setting('canteiro.actor_id', true), '')::UUID
        AND updated_by = NULLIF(current_setting('canteiro.actor_id', true), '')::UUID);
CREATE POLICY author_update ON canteiro.professionals AS RESTRICTIVE FOR UPDATE
    USING (true)
    WITH CHECK (updated_by = NULLIF(current_setting('canteiro.actor_id', true), '')::UUID);
DO $$
DECLARE t TEXT;
BEGIN
    FOREACH t IN ARRAY ARRAY['party_contacts','party_bank_accounts','party_bank_account_revisions',
        'professional_designations'] LOOP
        EXECUTE format('CREATE POLICY author_insert ON canteiro.%I AS RESTRICTIVE FOR INSERT WITH CHECK (created_by = NULLIF(current_setting(''canteiro.actor_id'', true), '''')::UUID)', t);
    END LOOP;
END $$;
-- Concessão: quem concede é a pessoa da transação; retirada idem.
CREATE POLICY author_insert ON canteiro.organization_capabilities AS RESTRICTIVE FOR INSERT
    WITH CHECK (revoked_at IS NULL
        AND granted_by = NULLIF(current_setting('canteiro.actor_id', true), '')::UUID);
CREATE POLICY author_update ON canteiro.organization_capabilities AS RESTRICTIVE FOR UPDATE
    USING (true)
    WITH CHECK ((revoked_at IS NULL AND granted_by = NULLIF(current_setting('canteiro.actor_id', true), '')::UUID)
        OR (revoked_at IS NOT NULL AND revoked_by = NULLIF(current_setting('canteiro.actor_id', true), '')::UUID));

COMMENT ON TABLE canteiro.organization_capabilities IS
    'Situação atual de cada permissão de cadastro por pessoa. Cada concessão e retirada fica em organization_capability_history.';

-- Histórico permanente: uma linha por versão da concessão, com motivo e autor.
CREATE TABLE canteiro.organization_capability_history (
    tenant_id UUID NOT NULL,
    user_id UUID NOT NULL,
    capability TEXT NOT NULL,
    version BIGINT NOT NULL CHECK (version > 0),
    event TEXT NOT NULL CHECK (event IN ('granted','revoked')),
    reason TEXT NOT NULL CHECK (char_length(btrim(reason)) BETWEEN 3 AND 500),
    actor_id UUID NOT NULL REFERENCES canteiro_auth.users(id),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, user_id, capability, version),
    FOREIGN KEY (tenant_id, user_id, capability)
        REFERENCES canteiro.organization_capabilities(tenant_id, user_id, capability)
);
-- Situação já existente entra como a primeira linha conhecida.
INSERT INTO canteiro.organization_capability_history(tenant_id, user_id, capability, version, event, reason, actor_id, recorded_at)
SELECT tenant_id, user_id, capability, version,
       CASE WHEN revoked_at IS NULL THEN 'granted' ELSE 'revoked' END, reason,
       coalesce(revoked_by, granted_by), coalesce(revoked_at, granted_at)
FROM canteiro.organization_capabilities;
ALTER TABLE canteiro.organization_capability_history ENABLE ROW LEVEL SECURITY;
ALTER TABLE canteiro.organization_capability_history FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON canteiro.organization_capability_history
    USING (tenant_id = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID)
    WITH CHECK (tenant_id = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID);
REVOKE ALL ON canteiro.organization_capability_history FROM PUBLIC;

CREATE FUNCTION canteiro.record_capability_history() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    INSERT INTO canteiro.organization_capability_history(tenant_id, user_id, capability, version, event, reason, actor_id)
    VALUES (NEW.tenant_id, NEW.user_id, NEW.capability, NEW.version,
        CASE WHEN NEW.revoked_at IS NULL THEN 'granted' ELSE 'revoked' END, NEW.reason,
        CASE WHEN NEW.revoked_at IS NULL THEN NEW.granted_by ELSE NEW.revoked_by END);
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION canteiro.record_capability_history() FROM PUBLIC;
CREATE TRIGGER organization_capabilities_history AFTER INSERT OR UPDATE ON canteiro.organization_capabilities
    FOR EACH ROW EXECUTE FUNCTION canteiro.record_capability_history();

CREATE FUNCTION canteiro.reject_capability_history_change() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'O histórico de permissões de cadastro é permanente.';
END $$;
REVOKE ALL ON FUNCTION canteiro.reject_capability_history_change() FROM PUBLIC;
CREATE TRIGGER organization_capability_history_immutable BEFORE UPDATE OR DELETE ON canteiro.organization_capability_history
    FOR EACH ROW EXECUTE FUNCTION canteiro.reject_capability_history_change();
CREATE TRIGGER organization_capability_history_no_truncate BEFORE TRUNCATE ON canteiro.organization_capability_history
    FOR EACH STATEMENT EXECUTE FUNCTION canteiro.reject_capability_history_change();
