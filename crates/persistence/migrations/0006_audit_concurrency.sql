-- Infraestrutura transversal da issue 9: auditoria encadeada, chaves de operação,
-- saída transacional de comunicações e alocação de edição. Tudo isolado por empresa.

-- Verdadeiro somente quando o papel corrente é o proprietário do esquema, isto é,
-- na migração ou dentro de função SECURITY DEFINER criada por ele. O papel de
-- execução nunca é membro do proprietário; a conexão confere isso ao iniciar.
CREATE FUNCTION canteiro.owner_context() RETURNS boolean LANGUAGE sql STABLE
    SET search_path = pg_catalog AS $$
    SELECT EXISTS (SELECT 1 FROM pg_namespace n JOIN pg_roles r ON r.oid = n.nspowner
        WHERE n.nspname = 'canteiro' AND r.rolname = current_user)
$$;
REVOKE ALL ON FUNCTION canteiro.owner_context() FROM PUBLIC;

-- Cabeça do encadeamento por empresa. Somente a função de gravação a altera.
CREATE TABLE canteiro.audit_heads (
    tenant_id UUID PRIMARY KEY REFERENCES canteiro.organizations(tenant_id),
    sequence BIGINT NOT NULL CHECK (sequence >= 0),
    hash BYTEA NOT NULL CHECK (octet_length(hash) = 32)
);
ALTER TABLE canteiro.audit_heads ENABLE ROW LEVEL SECURITY;
ALTER TABLE canteiro.audit_heads FORCE ROW LEVEL SECURITY;
CREATE POLICY owner_only ON canteiro.audit_heads
    USING (canteiro.owner_context()) WITH CHECK (canteiro.owner_context());

CREATE TABLE canteiro.audit_events (
    tenant_id UUID NOT NULL REFERENCES canteiro.organizations(tenant_id),
    sequence BIGINT NOT NULL CHECK (sequence > 0),
    id UUID NOT NULL,
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    occurred_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    actor_id UUID REFERENCES canteiro_auth.users(id),
    origin TEXT NOT NULL CHECK (origin IN ('web', 'job', 'migration')),
    operation_id UUID,
    scope_id UUID,
    entity_type TEXT NOT NULL CHECK (entity_type ~ '^[a-z][a-z_]{1,39}$'),
    entity_id UUID,
    entity_version BIGINT CHECK (entity_version > 0),
    previous_version BIGINT CHECK (previous_version > 0),
    action TEXT NOT NULL CHECK (action ~ '^[a-z][a-z_]{1,59}$'),
    reason TEXT NOT NULL DEFAULT '' CHECK (char_length(reason) <= 500),
    before JSONB CHECK (before IS NULL OR octet_length(before::text) <= 8000),
    after JSONB CHECK (after IS NULL OR octet_length(after::text) <= 8000),
    previous_hash BYTEA NOT NULL CHECK (octet_length(previous_hash) = 32),
    hash BYTEA NOT NULL CHECK (octet_length(hash) = 32),
    PRIMARY KEY (tenant_id, sequence),
    UNIQUE (tenant_id, id),
    CHECK (actor_id IS NOT NULL OR origin IN ('job', 'migration')),
    CHECK (previous_version IS NULL OR (entity_version IS NOT NULL AND previous_version < entity_version)),
    CHECK (occurred_at >= TIMESTAMPTZ '0001-01-01 00:00:00+00' AND occurred_at < TIMESTAMPTZ '10000-01-01 00:00:00+00')
);
CREATE INDEX audit_events_entity ON canteiro.audit_events(tenant_id, entity_type, entity_id, sequence);
CREATE INDEX audit_events_scope ON canteiro.audit_events(tenant_id, scope_id, sequence) WHERE scope_id IS NOT NULL;
CREATE INDEX audit_events_company_version ON canteiro.audit_events(tenant_id, (after->>'versao_empresa'), sequence) WHERE after ? 'versao_empresa';
ALTER TABLE canteiro.audit_events ENABLE ROW LEVEL SECURITY;
ALTER TABLE canteiro.audit_events FORCE ROW LEVEL SECURITY;
-- O autor gravado é sempre o ator autenticado da transação; trabalhos não têm autor pessoal.
CREATE POLICY tenant_isolation ON canteiro.audit_events
    USING (tenant_id = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID)
    WITH CHECK (tenant_id = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID
        AND origin IN ('web', 'job')
        AND actor_id IS NOT DISTINCT FROM NULLIF(current_setting('canteiro.actor_id', true), '')::UUID);
CREATE POLICY owner_maintenance ON canteiro.audit_events
    USING (canteiro.owner_context()) WITH CHECK (canteiro.owner_context());

-- Material do hash com prefixo de tamanho em cada campo, sem ambiguidade de separador.
CREATE FUNCTION canteiro.audit_material(e canteiro.audit_events) RETURNS bytea LANGUAGE sql STABLE
    SET search_path = pg_catalog AS $$
    SELECT convert_to(string_agg(octet_length(f)::text || ':' || f, '|' ORDER BY n), 'UTF8')
    FROM unnest(ARRAY[
        encode(e.previous_hash, 'hex'), e.tenant_id::text, e.sequence::text, e.id::text,
        to_char(e.recorded_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.US'),
        to_char(e.occurred_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.US'),
        coalesce(e.actor_id::text, ''), e.origin, coalesce(e.operation_id::text, ''),
        coalesce(e.scope_id::text, ''), e.entity_type, coalesce(e.entity_id::text, ''),
        coalesce(e.entity_version::text, ''), coalesce(e.previous_version::text, ''),
        e.action, e.reason, coalesce(e.before::text, ''), coalesce(e.after::text, '')
    ]) WITH ORDINALITY AS t(f, n)
$$;
REVOKE ALL ON FUNCTION canteiro.audit_material(canteiro.audit_events) FROM PUBLIC;

-- Sequência sem lacunas e hash encadeado. O bloqueio da cabeça serializa a gravação
-- por empresa até o fim da transação; um rollback devolve a cabeça ao estado anterior.
CREATE FUNCTION canteiro.audit_chain() RETURNS trigger LANGUAGE plpgsql SECURITY DEFINER
    SET search_path = pg_catalog AS $$
DECLARE head_sequence BIGINT; head_hash BYTEA;
BEGIN
    INSERT INTO canteiro.audit_heads(tenant_id, sequence, hash)
        VALUES (NEW.tenant_id, 0, decode(repeat('00', 32), 'hex'))
        ON CONFLICT (tenant_id) DO NOTHING;
    SELECT sequence, hash INTO STRICT head_sequence, head_hash
        FROM canteiro.audit_heads WHERE tenant_id = NEW.tenant_id FOR UPDATE;
    IF NEW.origin <> 'migration' THEN
        NEW.recorded_at := clock_timestamp();
    END IF;
    IF NEW.occurred_at > NEW.recorded_at + interval '1 minute' THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'O instante do evento não pode ser futuro.';
    END IF;
    NEW.sequence := head_sequence + 1;
    NEW.previous_hash := head_hash;
    NEW.hash := sha256(canteiro.audit_material(NEW));
    UPDATE canteiro.audit_heads SET sequence = NEW.sequence, hash = NEW.hash
        WHERE tenant_id = NEW.tenant_id;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.audit_chain() FROM PUBLIC;
CREATE TRIGGER audit_chain BEFORE INSERT ON canteiro.audit_events
    FOR EACH ROW EXECUTE FUNCTION canteiro.audit_chain();

-- Proteção que vale também para o proprietário: somente desativação administrativa
-- explícita do gatilho, fora da aplicação, permitiria mudar a trilha.
CREATE FUNCTION canteiro.reject_history_change() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Registros de auditoria não podem ser alterados ou removidos.';
END $$;
REVOKE ALL ON FUNCTION canteiro.reject_history_change() FROM PUBLIC;
CREATE TRIGGER audit_events_immutable BEFORE UPDATE OR DELETE ON canteiro.audit_events
    FOR EACH ROW EXECUTE FUNCTION canteiro.reject_history_change();
CREATE TRIGGER audit_events_no_truncate BEFORE TRUNCATE ON canteiro.audit_events
    FOR EACH STATEMENT EXECUTE FUNCTION canteiro.reject_history_change();
CREATE TRIGGER audit_heads_no_truncate BEFORE TRUNCATE ON canteiro.audit_heads
    FOR EACH STATEMENT EXECUTE FUNCTION canteiro.reject_history_change();

-- Conferência do encadeamento da empresa da transação, inclusive remoção do final.
CREATE FUNCTION canteiro.audit_verify(target UUID)
    RETURNS TABLE(checked BIGINT, head BIGINT, first_break BIGINT)
    LANGUAGE plpgsql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE e canteiro.audit_events; expected_hash BYTEA := decode(repeat('00', 32), 'hex');
    expected BIGINT := 1;
BEGIN
    IF target IS DISTINCT FROM NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Empresa fora do contexto da transação.';
    END IF;
    checked := 0;
    first_break := NULL;
    SELECT h.sequence INTO head FROM canteiro.audit_heads h WHERE h.tenant_id = target;
    head := coalesce(head, 0);
    FOR e IN SELECT * FROM canteiro.audit_events a WHERE a.tenant_id = target ORDER BY a.sequence LOOP
        IF e.sequence <> expected OR e.previous_hash <> expected_hash
           OR e.hash <> sha256(canteiro.audit_material(e)) THEN
            first_break := least(e.sequence, expected);
            RETURN NEXT;
            RETURN;
        END IF;
        expected_hash := e.hash;
        expected := expected + 1;
        checked := checked + 1;
    END LOOP;
    IF checked <> head THEN
        first_break := checked + 1;
    END IF;
    RETURN NEXT;
END $$;
REVOKE ALL ON FUNCTION canteiro.audit_verify(UUID) FROM PUBLIC;

-- Histórico das issues 7 e 8 incorporado à trilha nova, na ordem original, sem apagar a tabela anterior.
ALTER TABLE canteiro.organizations NO FORCE ROW LEVEL SECURITY;
ALTER TABLE canteiro.organization_audit NO FORCE ROW LEVEL SECURITY;
INSERT INTO canteiro.audit_events(tenant_id, sequence, id, recorded_at, occurred_at, actor_id, origin,
    entity_type, entity_id, action, after, previous_hash, hash)
SELECT a.tenant_id, 1, a.id, a.created_at, a.created_at, a.actor_id, 'migration', 'organization_record',
    a.subject_id, CASE WHEN a.event ~ '^[a-z][a-z_]{1,59}$' THEN a.event ELSE 'legacy_event' END,
    jsonb_build_object('detalhe', a.detail, 'origem', 'registro anterior'),
    decode(repeat('00', 32), 'hex'), decode(repeat('00', 32), 'hex')
FROM canteiro.organization_audit a
ORDER BY a.tenant_id, a.created_at, a.id;
ALTER TABLE canteiro.organization_audit FORCE ROW LEVEL SECURITY;
ALTER TABLE canteiro.organizations FORCE ROW LEVEL SECURITY;
CREATE TRIGGER organization_audit_immutable BEFORE UPDATE OR DELETE ON canteiro.organization_audit
    FOR EACH ROW EXECUTE FUNCTION canteiro.reject_history_change();

-- Chaves de operação: mesma chave e mesma entrada devolvem o resultado; entrada
-- diferente é conflito. A identidade da chave é durável; somente a resposta expira.
CREATE TABLE canteiro.operation_keys (
    tenant_id UUID NOT NULL REFERENCES canteiro.organizations(tenant_id),
    act TEXT NOT NULL CHECK (act ~ '^[a-z][a-z_.]{1,59}$'),
    key UUID NOT NULL CHECK (key NOT IN ('00000000-0000-0000-0000-000000000000', 'ffffffff-ffff-ffff-ffff-ffffffffffff')),
    actor_id UUID NOT NULL REFERENCES canteiro_auth.users(id),
    request_hash BYTEA NOT NULL CHECK (octet_length(request_hash) = 32),
    scope_id UUID,
    entity_type TEXT CHECK (entity_type IS NULL OR entity_type ~ '^[a-z][a-z_]{1,39}$'),
    entity_id UUID,
    result JSONB CHECK (result IS NULL OR octet_length(result::text) <= 4000),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    completed_at TIMESTAMPTZ,
    result_expires_at TIMESTAMPTZ NOT NULL,
    PRIMARY KEY (tenant_id, act, key),
    CHECK (result_expires_at > created_at)
);
CREATE INDEX operation_keys_expiry ON canteiro.operation_keys(result_expires_at) WHERE result IS NOT NULL;
ALTER TABLE canteiro.operation_keys ENABLE ROW LEVEL SECURITY;
ALTER TABLE canteiro.operation_keys FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON canteiro.operation_keys
    USING (tenant_id = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID)
    WITH CHECK (tenant_id = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID
        AND actor_id = NULLIF(current_setting('canteiro.actor_id', true), '')::UUID);
CREATE POLICY owner_maintenance ON canteiro.operation_keys
    USING (canteiro.owner_context()) WITH CHECK (canteiro.owner_context());
CREATE FUNCTION canteiro.protect_operation_key() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    IF TG_OP = 'DELETE' THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Chaves de operação são permanentes.';
    END IF;
    IF NEW.tenant_id IS DISTINCT FROM OLD.tenant_id OR NEW.act IS DISTINCT FROM OLD.act
       OR NEW.key IS DISTINCT FROM OLD.key OR NEW.actor_id IS DISTINCT FROM OLD.actor_id
       OR NEW.request_hash IS DISTINCT FROM OLD.request_hash OR NEW.created_at IS DISTINCT FROM OLD.created_at THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'A identidade da operação é permanente.';
    END IF;
    -- Uma resposta concluída só pode ser descartada após a expiração, pelo proprietário.
    IF OLD.completed_at IS NOT NULL AND NOT (canteiro.owner_context() AND NEW.result IS NULL
        AND NEW.completed_at IS NOT DISTINCT FROM OLD.completed_at
        AND NEW.entity_id IS NOT DISTINCT FROM OLD.entity_id AND NEW.entity_type IS NOT DISTINCT FROM OLD.entity_type
        AND NEW.scope_id IS NOT DISTINCT FROM OLD.scope_id) THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'O resultado de uma operação concluída é permanente.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.protect_operation_key() FROM PUBLIC;
CREATE TRIGGER protect_operation_key BEFORE UPDATE OR DELETE ON canteiro.operation_keys
    FOR EACH ROW EXECUTE FUNCTION canteiro.protect_operation_key();
CREATE FUNCTION canteiro.purge_operation_results() RETURNS BIGINT LANGUAGE sql SECURITY DEFINER
    SET search_path = pg_catalog AS $$
    WITH purged AS (UPDATE canteiro.operation_keys SET result = NULL
        WHERE result IS NOT NULL AND completed_at IS NOT NULL AND result_expires_at <= clock_timestamp()
        RETURNING 1)
    SELECT count(*) FROM purged
$$;
REVOKE ALL ON FUNCTION canteiro.purge_operation_results() FROM PUBLIC;

-- Saída transacional. A mensagem nasce na mesma transação do fato e é consumida depois.
CREATE TABLE canteiro.outbox (
    tenant_id UUID NOT NULL REFERENCES canteiro.organizations(tenant_id),
    id UUID NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('member_notice')),
    dedup_key TEXT NOT NULL CHECK (char_length(dedup_key) BETWEEN 8 AND 200),
    payload JSONB NOT NULL CHECK (octet_length(payload::text) <= 4000),
    status TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'delivered', 'failed')),
    attempts INTEGER NOT NULL DEFAULT 0 CHECK (attempts BETWEEN 0 AND 1000),
    available_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    lease_id UUID,
    lease_until TIMESTAMPTZ,
    last_error TEXT CHECK (last_error IS NULL OR last_error IN ('unavailable', 'rejected', 'recipient_missing')),
    version BIGINT NOT NULL DEFAULT 1 CHECK (version > 0),
    operation_id UUID,
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    delivered_at TIMESTAMPTZ,
    PRIMARY KEY (tenant_id, id),
    UNIQUE (tenant_id, dedup_key),
    CHECK ((status = 'delivered') = (delivered_at IS NOT NULL)),
    CHECK ((lease_id IS NULL) = (lease_until IS NULL))
);
CREATE INDEX outbox_ready ON canteiro.outbox(available_at) WHERE status = 'pending';
CREATE INDEX outbox_history ON canteiro.outbox(tenant_id, created_at DESC, id);
ALTER TABLE canteiro.outbox ENABLE ROW LEVEL SECURITY;
ALTER TABLE canteiro.outbox FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON canteiro.outbox
    USING (tenant_id = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID)
    WITH CHECK (tenant_id = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID);
CREATE POLICY owner_dispatch ON canteiro.outbox FOR SELECT USING (canteiro.owner_context());
CREATE FUNCTION canteiro.protect_outbox() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    IF TG_OP = 'DELETE' THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Mensagens registradas não podem ser removidas.';
    END IF;
    IF NEW.tenant_id IS DISTINCT FROM OLD.tenant_id OR NEW.id IS DISTINCT FROM OLD.id
       OR NEW.kind IS DISTINCT FROM OLD.kind OR NEW.dedup_key IS DISTINCT FROM OLD.dedup_key
       OR NEW.payload IS DISTINCT FROM OLD.payload OR NEW.created_at IS DISTINCT FROM OLD.created_at
       OR (OLD.status = 'delivered') THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Mensagem entregue ou conteúdo registrado não pode mudar.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.protect_outbox() FROM PUBLIC;
CREATE TRIGGER protect_outbox BEFORE UPDATE OR DELETE ON canteiro.outbox
    FOR EACH ROW EXECUTE FUNCTION canteiro.protect_outbox();
-- Somente identificadores prontos atravessam empresas; o conteúdo exige o contexto da empresa.
CREATE FUNCTION canteiro.outbox_ready(maximum INTEGER) RETURNS TABLE(tenant_id UUID, id UUID)
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT o.tenant_id, o.id FROM canteiro.outbox o
    WHERE o.status = 'pending' AND o.available_at <= clock_timestamp()
      AND (o.lease_until IS NULL OR o.lease_until <= clock_timestamp())
    ORDER BY o.available_at, o.created_at, o.id
    LIMIT least(greatest(maximum, 1), 100)
$$;
REVOKE ALL ON FUNCTION canteiro.outbox_ready(INTEGER) FROM PUBLIC;

-- Destino interno das comunicações. A origem única impede aviso duplicado.
CREATE TABLE canteiro.notices (
    tenant_id UUID NOT NULL REFERENCES canteiro.organizations(tenant_id),
    id UUID NOT NULL,
    source_id UUID NOT NULL,
    recipient_id UUID NOT NULL REFERENCES canteiro_auth.users(id),
    title TEXT NOT NULL CHECK (char_length(title) BETWEEN 2 AND 160),
    body TEXT NOT NULL CHECK (char_length(body) BETWEEN 2 AND 600),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    UNIQUE (tenant_id, source_id),
    FOREIGN KEY (tenant_id, source_id) REFERENCES canteiro.outbox(tenant_id, id)
);
CREATE INDEX notices_recipient ON canteiro.notices(tenant_id, recipient_id, created_at DESC);
ALTER TABLE canteiro.notices ENABLE ROW LEVEL SECURITY;
ALTER TABLE canteiro.notices FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON canteiro.notices
    USING (tenant_id = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID)
    WITH CHECK (tenant_id = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID);

-- Alocação de edição: melhora a experiência; a proteção contra corrida continua na versão.
CREATE TABLE canteiro.edit_allocations (
    tenant_id UUID NOT NULL REFERENCES canteiro.organizations(tenant_id),
    entity_type TEXT NOT NULL CHECK (entity_type ~ '^[a-z][a-z_]{1,39}$'),
    entity_id UUID NOT NULL,
    holder_id UUID NOT NULL REFERENCES canteiro_auth.users(id),
    session_id UUID NOT NULL REFERENCES canteiro_auth.sessions(id),
    lease_id UUID NOT NULL,
    base_version BIGINT NOT NULL CHECK (base_version > 0),
    acquired_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    renewed_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    expires_at TIMESTAMPTZ NOT NULL,
    PRIMARY KEY (tenant_id, entity_type, entity_id),
    CHECK (expires_at > renewed_at AND expires_at <= renewed_at + interval '30 minutes')
);
ALTER TABLE canteiro.edit_allocations ENABLE ROW LEVEL SECURITY;
ALTER TABLE canteiro.edit_allocations FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON canteiro.edit_allocations
    USING (tenant_id = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID)
    WITH CHECK (tenant_id = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID
        AND holder_id = NULLIF(current_setting('canteiro.actor_id', true), '')::UUID);

REVOKE ALL ON canteiro.audit_heads, canteiro.audit_events, canteiro.operation_keys,
    canteiro.outbox, canteiro.notices, canteiro.edit_allocations FROM PUBLIC;
