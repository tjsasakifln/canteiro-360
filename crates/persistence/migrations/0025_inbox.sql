-- Caixa de pendências, lembretes e comunicação (issue 15). Decisões do produto em
-- docs/decisoes/0013-pendencias-avisos.md; nenhuma regra desta migração vem do SICOP.
--
-- Um item é uma cobrança de ação a uma pessoa (destinatário explícito). O banco garante:
-- isolamento por empresa; um só item aberto por pessoa e dever; ocorrência do produtor
-- gravada uma vez (chave do evento); item fechado não reabre nem muda; silenciar,
-- marcar como lido e encaminhar só pela própria pessoa (autoria da transação); avisos
-- essenciais não silenciados; preferências gravadas só pela própria pessoa.

CREATE TABLE canteiro.inbox_items (
    tenant_id UUID NOT NULL REFERENCES canteiro.organizations(tenant_id),
    id UUID NOT NULL,
    recipient_id UUID NOT NULL REFERENCES canteiro_auth.users(id),
    duty_key TEXT NOT NULL CHECK (duty_key ~ '^[a-z_]{2,40}(:[0-9a-z_-]{1,40}){1,3}$'),
    category TEXT NOT NULL CHECK (category IN ('approval', 'deadline', 'task', 'notice')),
    impact TEXT NOT NULL CHECK (impact IN ('blocking', 'high', 'normal', 'low')),
    essential BOOLEAN NOT NULL,
    source_type TEXT NOT NULL CHECK (source_type IN ('technical_exception', 'technical_record', 'invitation')),
    source_id UUID NOT NULL,
    scope_id UUID,
    required_action TEXT CHECK (required_action IS NULL OR required_action IN ('manage_technical', 'approve_technical_exception')),
    excluded_users UUID[] NOT NULL DEFAULT '{}' CHECK (cardinality(excluded_users) <= 50),
    admin_only BOOLEAN NOT NULL DEFAULT false,
    due_on DATE CHECK (due_on BETWEEN DATE '2000-01-01' AND DATE '2999-12-31'),
    status TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'resolved', 'withdrawn', 'forwarded', 'dismissed')),
    closed_reason TEXT CHECK (closed_reason IS NULL OR closed_reason IN ('source_resolved', 'source_cancelled', 'access_revoked', 'forwarded', 'read')),
    closed_at TIMESTAMPTZ,
    forwarded_by UUID REFERENCES canteiro_auth.users(id),
    forward_note TEXT CHECK (forward_note IS NULL OR char_length(forward_note) BETWEEN 3 AND 500),
    forwarded_to UUID REFERENCES canteiro_auth.users(id),
    muted BOOLEAN NOT NULL DEFAULT false,
    occurrences INTEGER NOT NULL DEFAULT 1 CHECK (occurrences BETWEEN 1 AND 1000000),
    last_event_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    version BIGINT NOT NULL DEFAULT 1 CHECK (version > 0),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, scope_id) REFERENCES canteiro.access_scopes(tenant_id, id),
    CHECK ((status = 'open') = (closed_at IS NULL AND closed_reason IS NULL)),
    CHECK ((status = 'forwarded') = (forwarded_to IS NOT NULL)),
    CHECK (forward_note IS NULL OR forwarded_by IS NOT NULL),
    CHECK (NOT (essential AND muted)),
    CHECK (status <> 'dismissed' OR category = 'notice'),
    CHECK (required_action IS NULL OR scope_id IS NOT NULL),
    CHECK (forwarded_to IS DISTINCT FROM recipient_id AND forwarded_by IS DISTINCT FROM recipient_id)
);
-- Critério 1: um só item aberto por pessoa e dever.
CREATE UNIQUE INDEX inbox_items_open_duty ON canteiro.inbox_items(tenant_id, recipient_id, duty_key) WHERE status = 'open';
CREATE INDEX inbox_items_recipient ON canteiro.inbox_items(tenant_id, recipient_id, status, due_on, created_at);
CREATE INDEX inbox_items_source ON canteiro.inbox_items(tenant_id, source_type, source_id) WHERE status = 'open';
ALTER TABLE canteiro.inbox_items ENABLE ROW LEVEL SECURITY;
ALTER TABLE canteiro.inbox_items FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON canteiro.inbox_items
    USING (tenant_id = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID)
    WITH CHECK (tenant_id = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID);

-- A varredura enumera empresas pela função de definidor abaixo, como a saída transacional.
CREATE POLICY owner_sweep ON canteiro.inbox_items FOR SELECT USING (canteiro.owner_context());

CREATE FUNCTION canteiro.protect_inbox_item() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE
    actor UUID := NULLIF(current_setting('canteiro.actor_id', true), '')::UUID;
BEGIN
    IF TG_OP = 'DELETE' THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Itens da caixa de pendências não são removidos.';
    END IF;
    IF NEW.tenant_id IS DISTINCT FROM OLD.tenant_id OR NEW.id IS DISTINCT FROM OLD.id
       OR NEW.recipient_id IS DISTINCT FROM OLD.recipient_id OR NEW.duty_key IS DISTINCT FROM OLD.duty_key
       OR NEW.category IS DISTINCT FROM OLD.category OR NEW.impact IS DISTINCT FROM OLD.impact
       OR NEW.essential IS DISTINCT FROM OLD.essential OR NEW.source_type IS DISTINCT FROM OLD.source_type
       OR NEW.source_id IS DISTINCT FROM OLD.source_id OR NEW.scope_id IS DISTINCT FROM OLD.scope_id
       OR NEW.required_action IS DISTINCT FROM OLD.required_action
       OR NEW.excluded_users IS DISTINCT FROM OLD.excluded_users
       OR NEW.admin_only IS DISTINCT FROM OLD.admin_only OR NEW.created_at IS DISTINCT FROM OLD.created_at THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'A identidade do item não muda.';
    END IF;
    -- Encaminhamento para quem já tem o item aberto: registra quem encaminhou e o recado,
    -- sem contar como nova ocorrência. Só a própria pessoa que encaminha se registra.
    IF NEW.forwarded_by IS DISTINCT FROM OLD.forwarded_by OR NEW.forward_note IS DISTINCT FROM OLD.forward_note THEN
        IF NEW.forwarded_by IS NULL OR NEW.forwarded_by IS DISTINCT FROM actor
           OR NEW.occurrences <> OLD.occurrences THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Só quem encaminha registra o próprio encaminhamento.';
        END IF;
    END IF;
    IF OLD.status <> 'open' THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Item fechado não reabre nem muda.';
    END IF;
    IF NEW.version <> OLD.version + 1 THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A versão do item avança uma a cada alteração.';
    END IF;
    -- Atos da própria pessoa: silenciar, marcar como lido e encaminhar.
    IF (NEW.muted IS DISTINCT FROM OLD.muted OR NEW.status IN ('dismissed', 'forwarded'))
       AND actor IS DISTINCT FROM OLD.recipient_id THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Só o destinatário silencia, marca como lido ou encaminha o item.';
    END IF;
    IF (NEW.status = 'dismissed') <> (NEW.closed_reason IS NOT DISTINCT FROM 'read')
       OR (NEW.status = 'forwarded') <> (NEW.closed_reason IS NOT DISTINCT FROM 'forwarded') THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Motivo de fechamento incoerente com a situação.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.protect_inbox_item() FROM PUBLIC;
CREATE TRIGGER protect_inbox_item BEFORE UPDATE OR DELETE ON canteiro.inbox_items
    FOR EACH ROW EXECUTE FUNCTION canteiro.protect_inbox_item();

-- Ocorrências do produtor. A chave do evento é gravada uma única vez (critério 1).
CREATE TABLE canteiro.inbox_events (
    tenant_id UUID NOT NULL REFERENCES canteiro.organizations(tenant_id),
    event_key TEXT NOT NULL CHECK (event_key ~ '^[a-z_]{2,40}(:[0-9a-z_-]{1,40}){1,5}$'),
    duty_key TEXT NOT NULL CHECK (duty_key ~ '^[a-z_]{2,40}(:[0-9a-z_-]{1,40}){1,3}$'),
    kind TEXT NOT NULL CHECK (kind IN ('raised', 'resolved', 'cancelled')),
    recipients INTEGER NOT NULL CHECK (recipients BETWEEN 0 AND 10000),
    actor_id UUID REFERENCES canteiro_auth.users(id),
    occurred_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, event_key)
);
ALTER TABLE canteiro.inbox_events ENABLE ROW LEVEL SECURITY;
ALTER TABLE canteiro.inbox_events FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON canteiro.inbox_events
    USING (tenant_id = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID)
    WITH CHECK (tenant_id = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID);
CREATE TRIGGER inbox_events_immutable BEFORE UPDATE OR DELETE ON canteiro.inbox_events
    FOR EACH ROW EXECUTE FUNCTION canteiro.reject_history_change();

-- Preferências por categoria: "quiet" deixa de comunicar itens não essenciais; o item
-- continua na caixa.
CREATE TABLE canteiro.notification_preferences (
    tenant_id UUID NOT NULL REFERENCES canteiro.organizations(tenant_id),
    user_id UUID NOT NULL REFERENCES canteiro_auth.users(id),
    category TEXT NOT NULL CHECK (category IN ('approval', 'deadline', 'task', 'notice')),
    quiet BOOLEAN NOT NULL,
    version BIGINT NOT NULL DEFAULT 1 CHECK (version > 0),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, user_id, category)
);
ALTER TABLE canteiro.notification_preferences ENABLE ROW LEVEL SECURITY;
ALTER TABLE canteiro.notification_preferences FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON canteiro.notification_preferences
    USING (tenant_id = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID)
    WITH CHECK (tenant_id = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID
        AND user_id = NULLIF(current_setting('canteiro.actor_id', true), '')::UUID);

-- Comunicação dos itens pela saída transacional da issue 9.
ALTER TABLE canteiro.outbox DROP CONSTRAINT outbox_kind_check;
ALTER TABLE canteiro.outbox ADD CONSTRAINT outbox_kind_check CHECK (kind IN ('member_notice', 'inbox_notice'));
ALTER TABLE canteiro.outbox DROP CONSTRAINT outbox_last_error_check;
ALTER TABLE canteiro.outbox ADD CONSTRAINT outbox_last_error_check
    CHECK (last_error IS NULL OR last_error IN ('unavailable', 'rejected', 'recipient_missing', 'not_pending'));

-- Somente identificadores atravessam empresas, como em canteiro.outbox_ready.
CREATE FUNCTION canteiro.inbox_sweep_tenants(maximum INTEGER) RETURNS TABLE(tenant_id UUID)
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT DISTINCT i.tenant_id FROM canteiro.inbox_items i
    WHERE i.status = 'open'
    ORDER BY i.tenant_id
    LIMIT least(greatest(maximum, 1), 1000)
$$;
REVOKE ALL ON FUNCTION canteiro.inbox_sweep_tenants(INTEGER) FROM PUBLIC;

REVOKE ALL ON canteiro.inbox_items, canteiro.inbox_events, canteiro.notification_preferences FROM PUBLIC;
