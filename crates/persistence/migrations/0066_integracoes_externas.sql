-- OP22. Integrações privadas com autorização por escopo. Nenhuma conta de
-- sistema público é conectada: não há campo de senha, e nomes, contas e
-- destinos que citem SICOP, SGPe ou domínio de governo são recusados.
CREATE TABLE canteiro.integration_connections (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('api_client','signature_provider','outbound_webhook')),
    label TEXT NOT NULL CHECK (char_length(btrim(label)) BETWEEN 2 AND 80 AND label !~* '(sicop|sgpe)'),
    account_ref TEXT NOT NULL CHECK (account_ref ~ '^[A-Za-z0-9._-]{1,120}$' AND account_ref !~* '(sicop|sgpe)'),
    scopes TEXT[] NOT NULL CHECK (scopes <@ ARRAY['contexto:ler','escopos:ler','documentos:ler','operacoes:ler']::TEXT[]
        AND cardinality(scopes)<=4),
    scope_ids UUID[] NOT NULL CHECK (cardinality(scope_ids)<=50),
    public_id TEXT NOT NULL UNIQUE CHECK (public_id ~ '^cx_[a-z2-7]{16}$'),
    destination_url TEXT CHECK (destination_url ~ '^https://[a-z0-9.-]+(:[0-9]{1,5})?(/[A-Za-z0-9._~/-]*)?$'
        AND destination_url !~* '(sicop|sgpe|\.gov\.br[:/]|\.gov\.br$)' AND char_length(destination_url)<=300),
    expires_on DATE NOT NULL,
    actor_id UUID NOT NULL,
    operation_key UUID NOT NULL,
    fingerprint BYTEA NOT NULL CHECK (octet_length(fingerprint)=32),
    reason TEXT NOT NULL CHECK (char_length(btrim(reason)) BETWEEN 2 AND 500),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,id),
    UNIQUE (tenant_id,operation_key),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id),
    CHECK ((kind='outbound_webhook')=(destination_url IS NOT NULL)),
    CHECK ((kind='api_client')=(cardinality(scopes)>0)),
    CHECK ((kind='api_client')=(cardinality(scope_ids)>0))
);
CREATE TABLE canteiro.integration_events (
    tenant_id UUID NOT NULL,
    connection_id UUID NOT NULL,
    version BIGINT NOT NULL CHECK (version BETWEEN 1 AND 10000),
    kind TEXT NOT NULL CHECK (kind IN ('secret_rotated','suspended','reactivated','revoked')),
    reason TEXT NOT NULL CHECK (char_length(btrim(reason)) BETWEEN 2 AND 500),
    actor_id UUID NOT NULL,
    operation_key UUID NOT NULL,
    fingerprint BYTEA NOT NULL CHECK (octet_length(fingerprint)=32),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,connection_id,version),
    UNIQUE (tenant_id,operation_key),
    FOREIGN KEY (tenant_id,connection_id) REFERENCES canteiro.integration_connections(tenant_id,id),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id)
);
-- O segredo de acesso à API é guardado só como resumo com chave do servidor.
-- O de aviso assinado precisa ser recalculado e fica cifrado. Nunca em claro.
CREATE TABLE canteiro.integration_secrets (
    tenant_id UUID NOT NULL,
    connection_id UUID NOT NULL,
    generation BIGINT NOT NULL CHECK (generation BETWEEN 1 AND 1000),
    prefix TEXT NOT NULL UNIQUE CHECK (prefix ~ '^[a-z2-7]{12}$'),
    secret_hash BYTEA CHECK (octet_length(secret_hash)=32),
    sealed_secret BYTEA CHECK (octet_length(sealed_secret) BETWEEN 29 AND 200),
    actor_id UUID NOT NULL,
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,connection_id,generation),
    FOREIGN KEY (tenant_id,connection_id) REFERENCES canteiro.integration_connections(tenant_id,id),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id),
    CHECK ((secret_hash IS NULL)<>(sealed_secret IS NULL))
);
CREATE TABLE canteiro.integration_calls (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    connection_id UUID NOT NULL,
    generation BIGINT NOT NULL,
    route TEXT NOT NULL CHECK (route ~ '^[a-z0-9/{}:_-]{1,80}$'),
    outcome TEXT NOT NULL CHECK (outcome IN ('ok','denied','not_found')),
    actor_id UUID NOT NULL,
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,id),
    FOREIGN KEY (tenant_id,connection_id,generation) REFERENCES canteiro.integration_secrets(tenant_id,connection_id,generation),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id)
);
CREATE INDEX integration_calls_connection ON canteiro.integration_calls(tenant_id,connection_id,recorded_at DESC);

CREATE TABLE canteiro.external_operations (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    connection_id UUID NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('signature_request','webhook_delivery')),
    idempotency_key UUID NOT NULL UNIQUE,
    request JSONB NOT NULL CHECK (jsonb_typeof(request)='object' AND octet_length(request::TEXT)<=4000),
    actor_id UUID NOT NULL,
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,id),
    FOREIGN KEY (tenant_id,connection_id) REFERENCES canteiro.integration_connections(tenant_id,id),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id)
);
CREATE INDEX external_operations_connection ON canteiro.external_operations(tenant_id,connection_id,recorded_at DESC);
CREATE TABLE canteiro.external_attempts (
    tenant_id UUID NOT NULL,
    operation_id UUID NOT NULL,
    attempt SMALLINT NOT NULL CHECK (attempt BETWEEN 1 AND 6),
    action TEXT NOT NULL CHECK (action IN ('submit','lookup')),
    outcome TEXT NOT NULL CHECK (outcome IN ('accepted','rejected','timeout','unavailable','found','not_found','blocked')),
    provider_ref TEXT CHECK (provider_ref ~ '^[A-Za-z0-9._:-]{1,128}$'),
    actor_id UUID NOT NULL,
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,operation_id,attempt),
    FOREIGN KEY (tenant_id,operation_id) REFERENCES canteiro.external_operations(tenant_id,id),
    CHECK (action='lookup' OR outcome NOT IN ('found','not_found')),
    CHECK (action='submit' OR outcome NOT IN ('accepted','rejected'))
);

CREATE TABLE canteiro.signature_requests (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    connection_id UUID NOT NULL,
    operation_id UUID NOT NULL,
    scope_id UUID NOT NULL,
    document_id UUID NOT NULL,
    document_version BIGINT NOT NULL,
    document_sha256 TEXT NOT NULL,
    signer_name TEXT NOT NULL CHECK (char_length(btrim(signer_name)) BETWEEN 2 AND 160),
    signer_email TEXT NOT NULL CHECK (signer_email ~ '^[^@\s]{1,64}@[a-z0-9.-]{3,190}$'),
    actor_id UUID NOT NULL,
    operation_key UUID NOT NULL,
    fingerprint BYTEA NOT NULL CHECK (octet_length(fingerprint)=32),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,id),
    UNIQUE (tenant_id,id,connection_id),
    UNIQUE (tenant_id,operation_key),
    UNIQUE (tenant_id,operation_id),
    FOREIGN KEY (tenant_id,connection_id) REFERENCES canteiro.integration_connections(tenant_id,id),
    FOREIGN KEY (tenant_id,operation_id) REFERENCES canteiro.external_operations(tenant_id,id),
    FOREIGN KEY (tenant_id,scope_id) REFERENCES canteiro.access_scopes(tenant_id,id),
    FOREIGN KEY (tenant_id,document_id,document_version,document_sha256)
        REFERENCES canteiro.document_versions(tenant_id,document_id,version,sha256),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id)
);
CREATE INDEX signature_requests_scope ON canteiro.signature_requests(tenant_id,scope_id,recorded_at DESC);
CREATE TABLE canteiro.webhook_receipts (
    tenant_id UUID NOT NULL,
    connection_id UUID NOT NULL,
    event_id TEXT NOT NULL CHECK (event_id ~ '^[A-Za-z0-9._:-]{1,128}$'),
    request_id UUID NOT NULL,
    sequence BIGINT NOT NULL CHECK (sequence BETWEEN 1 AND 9007199254740991),
    payload_sha256 BYTEA NOT NULL CHECK (octet_length(payload_sha256)=32),
    outcome TEXT NOT NULL CHECK (outcome IN ('applied','stale','rejected')),
    actor_id UUID NOT NULL,
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    -- A chave do aviso é a própria proteção contra repetição.
    PRIMARY KEY (tenant_id,connection_id,event_id),
    FOREIGN KEY (tenant_id,request_id,connection_id) REFERENCES canteiro.signature_requests(tenant_id,id,connection_id),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id)
);
CREATE TABLE canteiro.signature_events (
    tenant_id UUID NOT NULL,
    request_id UUID NOT NULL,
    sequence BIGINT NOT NULL CHECK (sequence BETWEEN 1 AND 9007199254740991),
    state TEXT NOT NULL CHECK (state IN ('sent','signed','declined','expired')),
    reported_sha256 TEXT CHECK (reported_sha256 ~ '^[0-9a-f]{64}$'),
    origin TEXT NOT NULL CHECK (origin IN ('webhook','reconciliation')),
    event_id TEXT CHECK (event_id ~ '^[A-Za-z0-9._:-]{1,128}$'),
    actor_id UUID NOT NULL,
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,request_id,sequence),
    FOREIGN KEY (tenant_id,request_id) REFERENCES canteiro.signature_requests(tenant_id,id),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id),
    CHECK ((origin='webhook')=(event_id IS NOT NULL))
);

CREATE TABLE canteiro.organization_exports (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    purpose TEXT NOT NULL CHECK (char_length(btrim(purpose)) BETWEEN 2 AND 200),
    destination_id UUID,
    archive BYTEA NOT NULL CHECK (octet_length(archive)<=67108864 AND substring(archive FOR 4)=decode('504b0304','hex')),
    archive_sha256 TEXT NOT NULL CHECK (archive_sha256 ~ '^[0-9a-f]{64}$'),
    manifest_signature TEXT NOT NULL CHECK (manifest_signature ~ '^[A-Za-z0-9_-]{43}$'),
    table_count INTEGER NOT NULL CHECK (table_count>0),
    row_count BIGINT NOT NULL CHECK (row_count>=0),
    actor_id UUID NOT NULL,
    operation_key UUID NOT NULL,
    fingerprint BYTEA NOT NULL CHECK (octet_length(fingerprint)=32),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,id),
    UNIQUE (tenant_id,operation_key),
    FOREIGN KEY (tenant_id,destination_id) REFERENCES canteiro.integration_connections(tenant_id,id),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id)
);
CREATE TABLE canteiro.organization_export_downloads (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    export_id UUID NOT NULL,
    actor_id UUID NOT NULL,
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,id),
    FOREIGN KEY (tenant_id,export_id) REFERENCES canteiro.organization_exports(tenant_id,id),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id)
);
SELECT canteiro.protect_private_history(ARRAY['integration_connections','integration_events','integration_secrets',
    'integration_calls','external_operations','external_attempts','signature_requests','webhook_receipts',
    'signature_events','organization_exports','organization_export_downloads']);

CREATE FUNCTION canteiro.integration_situation(tenant UUID, connection UUID) RETURNS TEXT
LANGUAGE sql STABLE SET search_path=pg_catalog,pg_temp AS $$
    SELECT CASE
        WHEN EXISTS (SELECT 1 FROM canteiro.integration_events e
            WHERE (e.tenant_id,e.connection_id,e.kind)=(c.tenant_id,c.id,'revoked')) THEN 'revoked'
        WHEN c.expires_on<(clock_timestamp() AT TIME ZONE 'America/Sao_Paulo')::DATE THEN 'expired'
        WHEN (SELECT e.kind FROM canteiro.integration_events e
            WHERE (e.tenant_id,e.connection_id)=(c.tenant_id,c.id) AND e.kind IN ('suspended','reactivated')
            ORDER BY e.version DESC LIMIT 1)='suspended' THEN 'suspended'
        ELSE 'active' END
    FROM canteiro.integration_connections c WHERE (c.tenant_id,c.id)=(tenant,connection)
$$;
REVOKE ALL ON FUNCTION canteiro.integration_situation(UUID,UUID) FROM PUBLIC;

CREATE FUNCTION canteiro.integration_administrator(tenant UUID, actor UUID) RETURNS BOOLEAN
LANGUAGE sql STABLE SET search_path=pg_catalog,pg_temp AS $$
    SELECT EXISTS (SELECT 1 FROM canteiro.organization_members m
        WHERE (m.tenant_id,m.user_id,m.role)=(tenant,actor,'administrator') AND m.active
          AND (m.valid_until IS NULL OR m.valid_until>clock_timestamp()))
$$;
REVOKE ALL ON FUNCTION canteiro.integration_administrator(UUID,UUID) FROM PUBLIC;

CREATE FUNCTION canteiro.integration_connection_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE today DATE := (clock_timestamp() AT TIME ZONE 'America/Sao_Paulo')::DATE;
BEGIN
    IF NOT canteiro.integration_administrator(NEW.tenant_id,NEW.actor_id) THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Só quem administra a empresa cria conexões externas.';
    END IF;
    IF NEW.expires_on<=today OR NEW.expires_on>today+366 THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Escolha uma validade entre amanhã e um ano.';
    END IF;
    IF EXISTS (SELECT 1 FROM unnest(NEW.scope_ids) s(id) WHERE NOT EXISTS (SELECT 1 FROM canteiro.access_scopes a
        WHERE (a.tenant_id,a.id)=(NEW.tenant_id,s.id))) THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Escolha obras e contratos desta empresa.';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER integration_connection_guard BEFORE INSERT ON canteiro.integration_connections
    FOR EACH ROW EXECUTE FUNCTION canteiro.integration_connection_guard();

CREATE FUNCTION canteiro.integration_event_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE s TEXT;
BEGIN
    PERFORM pg_advisory_xact_lock(hashtextextended(NEW.tenant_id::TEXT||NEW.connection_id::TEXT,6101));
    IF NEW.version<>1+COALESCE((SELECT max(e.version) FROM canteiro.integration_events e
        WHERE (e.tenant_id,e.connection_id)=(NEW.tenant_id,NEW.connection_id)),0) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='A conexão mudou. Atualize a página.';
    END IF;
    IF NOT canteiro.integration_administrator(NEW.tenant_id,NEW.actor_id) THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Só quem administra a empresa altera conexões externas.';
    END IF;
    s := canteiro.integration_situation(NEW.tenant_id,NEW.connection_id);
    IF s='revoked' THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Esta conexão foi revogada. Crie uma nova conexão se ainda precisar dela.';
    END IF;
    IF NEW.kind='suspended' AND s<>'active' THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Só uma conexão ativa pode ser suspensa.';
    END IF;
    IF NEW.kind='reactivated' AND s<>'suspended' THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Só uma conexão suspensa e dentro da validade pode ser reativada.';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER integration_event_guard BEFORE INSERT ON canteiro.integration_events
    FOR EACH ROW EXECUTE FUNCTION canteiro.integration_event_guard();

CREATE FUNCTION canteiro.integration_secret_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE k TEXT;
BEGIN
    PERFORM pg_advisory_xact_lock(hashtextextended(NEW.tenant_id::TEXT||NEW.connection_id::TEXT,6101));
    IF NEW.generation<>1+COALESCE((SELECT max(s.generation) FROM canteiro.integration_secrets s
        WHERE (s.tenant_id,s.connection_id)=(NEW.tenant_id,NEW.connection_id)),0) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='A conexão mudou. Atualize a página.';
    END IF;
    IF canteiro.integration_situation(NEW.tenant_id,NEW.connection_id)='revoked' THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Esta conexão foi revogada. Crie uma nova conexão se ainda precisar dela.';
    END IF;
    SELECT c.kind INTO k FROM canteiro.integration_connections c WHERE (c.tenant_id,c.id)=(NEW.tenant_id,NEW.connection_id);
    IF (k='api_client')<>(NEW.secret_hash IS NOT NULL) THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='O segredo não corresponde ao tipo de conexão.';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER integration_secret_guard BEFORE INSERT ON canteiro.integration_secrets
    FOR EACH ROW EXECUTE FUNCTION canteiro.integration_secret_guard();

CREATE FUNCTION canteiro.external_operation_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE k TEXT;
BEGIN
    SELECT c.kind INTO k FROM canteiro.integration_connections c WHERE (c.tenant_id,c.id)=(NEW.tenant_id,NEW.connection_id);
    IF (NEW.kind='signature_request' AND k<>'signature_provider') OR (NEW.kind='webhook_delivery' AND k<>'outbound_webhook')
        OR canteiro.integration_situation(NEW.tenant_id,NEW.connection_id)<>'active' THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Escolha uma conexão ativa do tipo adequado.';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER external_operation_guard BEFORE INSERT ON canteiro.external_operations
    FOR EACH ROW EXECUTE FUNCTION canteiro.external_operation_guard();

-- Depois de envio sem resposta, o pedido de assinatura só é repetido se a
-- consulta ao provedor disser que ele não recebeu. Mesma regra da aplicação.
CREATE FUNCTION canteiro.external_attempt_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE
    op canteiro.external_operations%ROWTYPE;
    last canteiro.external_attempts%ROWTYPE;
    n INTEGER;
BEGIN
    PERFORM pg_advisory_xact_lock(hashtextextended(NEW.tenant_id::TEXT||NEW.operation_id::TEXT,6103));
    SELECT * INTO op FROM canteiro.external_operations o WHERE (o.tenant_id,o.id)=(NEW.tenant_id,NEW.operation_id);
    SELECT count(*) INTO n FROM canteiro.external_attempts a WHERE (a.tenant_id,a.operation_id)=(NEW.tenant_id,NEW.operation_id);
    SELECT * INTO last FROM canteiro.external_attempts a WHERE (a.tenant_id,a.operation_id)=(NEW.tenant_id,NEW.operation_id)
        ORDER BY a.attempt DESC LIMIT 1;
    IF NEW.attempt<>n+1 THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='A operação mudou. Consulte a situação antes de continuar.';
    END IF;
    IF n>0 AND last.outcome IN ('accepted','found','rejected','blocked') THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Esta operação externa já terminou.';
    END IF;
    IF op.kind='signature_request' THEN
        IF NEW.action='submit' AND n>0 AND NOT (last.action='lookup' AND last.outcome='not_found') THEN
            RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Consulte o resultado no provedor antes de enviar de novo.';
        END IF;
        IF NEW.action='lookup' AND n=0 THEN
            RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Não há envio a consultar.';
        END IF;
    ELSIF NEW.action='lookup' THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='O aviso para sistema externo não tem consulta de resultado.';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER external_attempt_guard BEFORE INSERT ON canteiro.external_attempts
    FOR EACH ROW EXECUTE FUNCTION canteiro.external_attempt_guard();

CREATE FUNCTION canteiro.signature_request_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE active BIGINT;
BEGIN
    SELECT d.active_version INTO active FROM canteiro.documents d
        WHERE (d.tenant_id,d.id,d.scope_id)=(NEW.tenant_id,NEW.document_id,NEW.scope_id);
    IF NOT FOUND THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Selecione um arquivo guardado nesta obra ou contrato.';
    END IF;
    IF active<>NEW.document_version THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Esta revisão foi substituída. Peça a assinatura da revisão atual.';
    END IF;
    IF NOT EXISTS (SELECT 1 FROM canteiro.external_operations o WHERE (o.tenant_id,o.id,o.connection_id,o.kind)
        =(NEW.tenant_id,NEW.operation_id,NEW.connection_id,'signature_request')) THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Escolha um provedor de assinatura ativo.';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER signature_request_guard BEFORE INSERT ON canteiro.signature_requests
    FOR EACH ROW EXECUTE FUNCTION canteiro.signature_request_guard();

CREATE FUNCTION canteiro.signature_event_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE r canteiro.signature_requests%ROWTYPE;
BEGIN
    PERFORM pg_advisory_xact_lock(hashtextextended(NEW.tenant_id::TEXT||NEW.request_id::TEXT,6102));
    SELECT * INTO r FROM canteiro.signature_requests x WHERE (x.tenant_id,x.id)=(NEW.tenant_id,NEW.request_id);
    IF NEW.sequence<=COALESCE((SELECT max(e.sequence) FROM canteiro.signature_events e
        WHERE (e.tenant_id,e.request_id)=(NEW.tenant_id,NEW.request_id)),0) THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Este aviso é anterior ao último registrado para o pedido e não muda a situação.';
    END IF;
    IF EXISTS (SELECT 1 FROM canteiro.signature_events e WHERE (e.tenant_id,e.request_id)=(NEW.tenant_id,NEW.request_id)
        AND e.state<>'sent') THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Este pedido de assinatura já foi concluído.';
    END IF;
    IF NEW.state='signed' AND NEW.reported_sha256 IS DISTINCT FROM r.document_sha256 THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='O resumo informado pelo provedor não confere com a revisão pedida. A assinatura não foi registrada.';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER signature_event_guard BEFORE INSERT ON canteiro.signature_events
    FOR EACH ROW EXECUTE FUNCTION canteiro.signature_event_guard();

CREATE FUNCTION canteiro.organization_export_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    IF NOT canteiro.integration_administrator(NEW.tenant_id,NEW.actor_id) THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Só quem administra a empresa pede a exportação completa.';
    END IF;
    IF NEW.destination_id IS NOT NULL AND (NOT EXISTS (SELECT 1 FROM canteiro.integration_connections c
        WHERE (c.tenant_id,c.id,c.kind)=(NEW.tenant_id,NEW.destination_id,'outbound_webhook'))
        OR canteiro.integration_situation(NEW.tenant_id,NEW.destination_id)<>'active') THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Escolha um aviso para sistema externo ativo.';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER organization_export_guard BEFORE INSERT ON canteiro.organization_exports
    FOR EACH ROW EXECUTE FUNCTION canteiro.organization_export_guard();
REVOKE ALL ON FUNCTION canteiro.integration_connection_guard(), canteiro.integration_event_guard(),
    canteiro.integration_secret_guard(), canteiro.external_operation_guard(), canteiro.external_attempt_guard(),
    canteiro.signature_request_guard(), canteiro.signature_event_guard(), canteiro.organization_export_guard() FROM PUBLIC;

-- Diretório sem dados de negócio: liga prefixo de credencial e identificador
-- público de aviso à empresa, para a consulta protegida abaixo.
CREATE TABLE canteiro_meta.integration_keys (
    key TEXT PRIMARY KEY CHECK (key ~ '^([a-z2-7]{12}|cx_[a-z2-7]{16})$'),
    tenant_id UUID NOT NULL,
    connection_id UUID NOT NULL
);
REVOKE ALL ON canteiro_meta.integration_keys FROM PUBLIC;
CREATE FUNCTION canteiro_meta.register_integration_key() RETURNS TRIGGER
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,pg_temp SET row_security=on AS $$
BEGIN
    IF TG_TABLE_NAME='integration_connections' THEN
        INSERT INTO canteiro_meta.integration_keys VALUES (NEW.public_id,NEW.tenant_id,NEW.id);
    ELSE
        INSERT INTO canteiro_meta.integration_keys VALUES (NEW.prefix,NEW.tenant_id,NEW.connection_id);
    END IF;
    RETURN NULL;
END $$;
CREATE TRIGGER register_public_id AFTER INSERT ON canteiro.integration_connections
    FOR EACH ROW EXECUTE FUNCTION canteiro_meta.register_integration_key();
CREATE TRIGGER register_prefix AFTER INSERT ON canteiro.integration_secrets
    FOR EACH ROW EXECUTE FUNCTION canteiro_meta.register_integration_key();

-- Credencial de API: só devolve a conexão quando o resumo confere, a geração
-- é a atual e a conexão está ativa. Prefixo inexistente e resumo errado
-- respondem igual, sem linha.
CREATE FUNCTION canteiro_meta.integration_credential(p_prefix TEXT, p_hash BYTEA)
RETURNS TABLE(tenant UUID, connection UUID, generation BIGINT, scopes TEXT[], scope_ids UUID[], responsible UUID)
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,pg_temp SET row_security=on AS $$
DECLARE
    k canteiro_meta.integration_keys%ROWTYPE;
    prev TEXT := COALESCE(current_setting('canteiro.tenant_id',true),'');
BEGIN
    SELECT * INTO k FROM canteiro_meta.integration_keys x WHERE x.key=p_prefix AND p_prefix ~ '^[a-z2-7]{12}$';
    IF NOT FOUND THEN RETURN; END IF;
    PERFORM set_config('canteiro.tenant_id',k.tenant_id::TEXT,true);
    RETURN QUERY SELECT c.tenant_id,c.id,s.generation,c.scopes,c.scope_ids,c.actor_id
        FROM canteiro.integration_secrets s
        JOIN canteiro.integration_connections c ON (c.tenant_id,c.id)=(s.tenant_id,s.connection_id)
        WHERE s.tenant_id=k.tenant_id AND s.prefix=p_prefix AND s.secret_hash=p_hash AND c.kind='api_client'
          AND s.generation=(SELECT max(x.generation) FROM canteiro.integration_secrets x
              WHERE (x.tenant_id,x.connection_id)=(s.tenant_id,s.connection_id))
          AND canteiro.integration_situation(c.tenant_id,c.id)='active';
    PERFORM set_config('canteiro.tenant_id',prev,true);
END $$;

-- Aviso recebido: devolve o segredo cifrado da geração atual de um provedor
-- de assinatura ativo. A verificação da assinatura é feita pela aplicação.
CREATE FUNCTION canteiro_meta.webhook_connection(p_public_id TEXT)
RETURNS TABLE(tenant UUID, connection UUID, generation BIGINT, sealed_secret BYTEA, responsible UUID)
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,pg_temp SET row_security=on AS $$
DECLARE
    k canteiro_meta.integration_keys%ROWTYPE;
    prev TEXT := COALESCE(current_setting('canteiro.tenant_id',true),'');
BEGIN
    SELECT * INTO k FROM canteiro_meta.integration_keys x WHERE x.key=p_public_id AND p_public_id ~ '^cx_[a-z2-7]{16}$';
    IF NOT FOUND THEN RETURN; END IF;
    PERFORM set_config('canteiro.tenant_id',k.tenant_id::TEXT,true);
    RETURN QUERY SELECT c.tenant_id,c.id,s.generation,s.sealed_secret,c.actor_id
        FROM canteiro.integration_connections c
        JOIN canteiro.integration_secrets s ON (s.tenant_id,s.connection_id)=(c.tenant_id,c.id)
        WHERE (c.tenant_id,c.id)=(k.tenant_id,k.connection_id) AND c.kind='signature_provider'
          AND s.generation=(SELECT max(x.generation) FROM canteiro.integration_secrets x
              WHERE (x.tenant_id,x.connection_id)=(c.tenant_id,c.id))
          AND canteiro.integration_situation(c.tenant_id,c.id)='active';
    PERFORM set_config('canteiro.tenant_id',prev,true);
END $$;

-- Fila de operações externas. A reserva registra a ação antes da chamada; se
-- o processo cair, a reserva vencida vira tentativa sem resposta.
CREATE TABLE canteiro_meta.external_queue (
    tenant_id UUID NOT NULL,
    operation_id UUID NOT NULL,
    actor_id UUID NOT NULL,
    kind TEXT NOT NULL,
    enqueued_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    lease UUID,
    leased_until TIMESTAMPTZ,
    in_flight TEXT CHECK (in_flight IN ('submit','lookup')),
    done BOOLEAN NOT NULL DEFAULT false,
    PRIMARY KEY (tenant_id,operation_id),
    CHECK ((lease IS NULL)=(leased_until IS NULL) AND (NOT done OR lease IS NULL) AND (lease IS NOT NULL OR in_flight IS NULL))
);
CREATE INDEX external_queue_claim ON canteiro_meta.external_queue(enqueued_at,operation_id) WHERE NOT done;
REVOKE ALL ON canteiro_meta.external_queue FROM PUBLIC;

CREATE FUNCTION canteiro_meta.enqueue_external_operation() RETURNS TRIGGER
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,pg_temp SET row_security=on AS $$
BEGIN
    INSERT INTO canteiro_meta.external_queue(tenant_id,operation_id,actor_id,kind)
        VALUES (NEW.tenant_id,NEW.id,NEW.actor_id,NEW.kind);
    RETURN NULL;
END $$;
CREATE TRIGGER queue_external_operation AFTER INSERT ON canteiro.external_operations
    FOR EACH ROW EXECUTE FUNCTION canteiro_meta.enqueue_external_operation();

CREATE FUNCTION canteiro_meta.record_external_attempt(q canteiro_meta.external_queue, p_action TEXT, p_outcome TEXT, p_ref TEXT)
RETURNS VOID LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,pg_temp SET row_security=on AS $$
DECLARE
    prev_tenant TEXT := COALESCE(current_setting('canteiro.tenant_id',true),'');
    prev_actor TEXT := COALESCE(current_setting('canteiro.actor_id',true),'');
    n INTEGER;
BEGIN
    PERFORM set_config('canteiro.tenant_id',q.tenant_id::TEXT,true), set_config('canteiro.actor_id',q.actor_id::TEXT,true);
    SELECT count(*) INTO n FROM canteiro.external_attempts a WHERE (a.tenant_id,a.operation_id)=(q.tenant_id,q.operation_id);
    INSERT INTO canteiro.external_attempts(tenant_id,operation_id,attempt,action,outcome,provider_ref,actor_id)
        VALUES (q.tenant_id,q.operation_id,n+1,p_action,p_outcome,p_ref,q.actor_id);
    UPDATE canteiro_meta.external_queue SET in_flight=NULL,lease=NULL,leased_until=NULL,
        done=(p_outcome IN ('accepted','found','rejected','blocked') OR n+1>=6)
        WHERE (tenant_id,operation_id)=(q.tenant_id,q.operation_id);
    PERFORM set_config('canteiro.tenant_id',prev_tenant,true), set_config('canteiro.actor_id',prev_actor,true);
END $$;

CREATE FUNCTION canteiro_meta.claim_external_operation(p_kinds TEXT[])
RETURNS TABLE(task_tenant UUID,task_id UUID,task_actor UUID,task_lease UUID)
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,pg_temp SET row_security=on AS $$
DECLARE
    q canteiro_meta.external_queue%ROWTYPE;
    new_lease UUID := gen_random_uuid();
BEGIN
    SELECT * INTO q FROM canteiro_meta.external_queue s
        WHERE NOT s.done AND s.kind=ANY(p_kinds) AND (s.leased_until IS NULL OR s.leased_until<=clock_timestamp())
        ORDER BY s.enqueued_at,s.operation_id LIMIT 1 FOR UPDATE SKIP LOCKED;
    IF NOT FOUND THEN RETURN; END IF;
    IF q.in_flight IS NOT NULL THEN
        -- A chamada anterior pode ter produzido efeito sem resposta.
        PERFORM canteiro_meta.record_external_attempt(q,q.in_flight,'timeout',NULL);
        SELECT * INTO q FROM canteiro_meta.external_queue s WHERE (s.tenant_id,s.operation_id)=(q.tenant_id,q.operation_id);
        IF q.done THEN RETURN; END IF;
    END IF;
    UPDATE canteiro_meta.external_queue SET lease=new_lease,leased_until=clock_timestamp()+interval '2 minutes',in_flight=NULL
        WHERE (tenant_id,operation_id)=(q.tenant_id,q.operation_id);
    RETURN QUERY SELECT q.tenant_id,q.operation_id,q.actor_id,new_lease;
END $$;

-- Reserva a ação imediatamente antes da chamada externa. O aviso para sistema
-- externo só sai se o destino continua ativo; caso contrário fica bloqueado.
CREATE FUNCTION canteiro_meta.start_external_attempt(p_tenant UUID, p_id UUID, p_lease UUID, p_action TEXT)
RETURNS BOOLEAN LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,pg_temp SET row_security=on AS $$
DECLARE
    q canteiro_meta.external_queue%ROWTYPE;
    prev TEXT := COALESCE(current_setting('canteiro.tenant_id',true),'');
    allowed BOOLEAN;
    last canteiro.external_attempts%ROWTYPE;
BEGIN
    SELECT * INTO q FROM canteiro_meta.external_queue
        WHERE (tenant_id,operation_id,lease)=(p_tenant,p_id,p_lease) AND NOT done AND in_flight IS NULL
          AND leased_until>clock_timestamp() FOR UPDATE;
    IF NOT FOUND OR p_action NOT IN ('submit','lookup') THEN RETURN false; END IF;
    PERFORM set_config('canteiro.tenant_id',q.tenant_id::TEXT,true);
    -- A ordem é conferida antes da chamada, não só ao registrar o desfecho.
    SELECT * INTO last FROM canteiro.external_attempts a WHERE (a.tenant_id,a.operation_id)=(q.tenant_id,q.operation_id)
        ORDER BY a.attempt DESC LIMIT 1;
    IF q.kind='signature_request' THEN
        IF p_action='submit' AND FOUND AND NOT (last.action='lookup' AND last.outcome='not_found') THEN
            RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Consulte o resultado no provedor antes de enviar de novo.';
        END IF;
        IF p_action='lookup' AND NOT FOUND THEN
            RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Não há envio a consultar.';
        END IF;
    ELSIF p_action='lookup' THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='O aviso para sistema externo não tem consulta de resultado.';
    END IF;
    SELECT canteiro.integration_situation(o.tenant_id,o.connection_id)='active' INTO allowed
        FROM canteiro.external_operations o WHERE (o.tenant_id,o.id)=(q.tenant_id,q.operation_id);
    PERFORM set_config('canteiro.tenant_id',prev,true);
    IF NOT COALESCE(allowed,false) THEN
        PERFORM canteiro_meta.record_external_attempt(q,p_action,'blocked',NULL);
        RETURN false;
    END IF;
    UPDATE canteiro_meta.external_queue SET in_flight=p_action WHERE (tenant_id,operation_id)=(q.tenant_id,q.operation_id);
    RETURN true;
END $$;

CREATE FUNCTION canteiro_meta.finish_external_attempt(p_tenant UUID, p_id UUID, p_lease UUID, p_outcome TEXT, p_ref TEXT)
RETURNS BOOLEAN LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,pg_temp SET row_security=on AS $$
DECLARE q canteiro_meta.external_queue%ROWTYPE;
BEGIN
    SELECT * INTO q FROM canteiro_meta.external_queue
        WHERE (tenant_id,operation_id,lease)=(p_tenant,p_id,p_lease) AND NOT done AND in_flight IS NOT NULL
          AND leased_until>clock_timestamp() FOR UPDATE;
    IF NOT FOUND THEN RETURN false; END IF;
    PERFORM canteiro_meta.record_external_attempt(q,q.in_flight,p_outcome,p_ref);
    RETURN true;
END $$;
REVOKE ALL ON FUNCTION canteiro_meta.register_integration_key(), canteiro_meta.integration_credential(TEXT,BYTEA),
    canteiro_meta.webhook_connection(TEXT), canteiro_meta.enqueue_external_operation(),
    canteiro_meta.record_external_attempt(canteiro_meta.external_queue,TEXT,TEXT,TEXT),
    canteiro_meta.claim_external_operation(TEXT[]), canteiro_meta.start_external_attempt(UUID,UUID,UUID,TEXT),
    canteiro_meta.finish_external_attempt(UUID,UUID,UUID,TEXT,TEXT) FROM PUBLIC;

-- Reconciliação: pedidos de assinatura sem desfecho são conferidos com o
-- provedor de tempos em tempos, pela mesma regra de ordem dos avisos.
CREATE TABLE canteiro_meta.signature_watch (
    tenant_id UUID NOT NULL,
    request_id UUID NOT NULL,
    actor_id UUID NOT NULL,
    checked_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    done BOOLEAN NOT NULL DEFAULT false,
    PRIMARY KEY (tenant_id,request_id)
);
CREATE INDEX signature_watch_claim ON canteiro_meta.signature_watch(checked_at) WHERE NOT done;
REVOKE ALL ON canteiro_meta.signature_watch FROM PUBLIC;
CREATE FUNCTION canteiro_meta.watch_signature() RETURNS TRIGGER
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,pg_temp SET row_security=on AS $$
BEGIN
    IF TG_TABLE_NAME='signature_requests' THEN
        INSERT INTO canteiro_meta.signature_watch(tenant_id,request_id,actor_id)
            SELECT NEW.tenant_id,NEW.id,c.actor_id FROM canteiro.integration_connections c
            WHERE (c.tenant_id,c.id)=(NEW.tenant_id,NEW.connection_id);
    ELSIF NEW.state<>'sent' THEN
        UPDATE canteiro_meta.signature_watch SET done=true WHERE (tenant_id,request_id)=(NEW.tenant_id,NEW.request_id);
    END IF;
    RETURN NULL;
END $$;
CREATE TRIGGER watch_signature_request AFTER INSERT ON canteiro.signature_requests
    FOR EACH ROW EXECUTE FUNCTION canteiro_meta.watch_signature();
CREATE TRIGGER watch_signature_event AFTER INSERT ON canteiro.signature_events
    FOR EACH ROW EXECUTE FUNCTION canteiro_meta.watch_signature();
CREATE FUNCTION canteiro_meta.claim_signature_check(p_minutes INTEGER)
RETURNS TABLE(task_tenant UUID,task_id UUID,task_actor UUID)
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,pg_temp SET row_security=on AS $$
DECLARE w canteiro_meta.signature_watch%ROWTYPE;
BEGIN
    SELECT * INTO w FROM canteiro_meta.signature_watch s
        WHERE NOT s.done AND s.checked_at<=clock_timestamp()-make_interval(mins=>GREATEST(p_minutes,0))
        ORDER BY s.checked_at,s.request_id LIMIT 1 FOR UPDATE SKIP LOCKED;
    IF NOT FOUND THEN RETURN; END IF;
    UPDATE canteiro_meta.signature_watch SET checked_at=clock_timestamp() WHERE (tenant_id,request_id)=(w.tenant_id,w.request_id);
    RETURN QUERY SELECT w.tenant_id,w.request_id,w.actor_id;
END $$;
REVOKE ALL ON FUNCTION canteiro_meta.watch_signature(), canteiro_meta.claim_signature_check(INTEGER) FROM PUBLIC;
