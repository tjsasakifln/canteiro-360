-- BR08. Cada compartilhamento entrega um item a uma pessoa, com finalidade e
-- prazo. Ele não concede consulta ao registro nem a outros compartilhamentos.
CREATE TABLE canteiro.portal_shares (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    scope_id UUID NOT NULL,
    recipient_id UUID NOT NULL,
    purpose TEXT NOT NULL CHECK (purpose IN ('view','accept','upload','propose')),
    title TEXT NOT NULL CHECK (char_length(btrim(title)) BETWEEN 2 AND 200),
    message TEXT NOT NULL CHECK (char_length(btrim(message)) BETWEEN 2 AND 2000),
    expires_on DATE NOT NULL,
    document_id UUID,
    document_version BIGINT,
    document_sha256 TEXT,
    actor_id UUID NOT NULL,
    operation_key UUID NOT NULL,
    fingerprint BYTEA NOT NULL CHECK (octet_length(fingerprint)=32),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,id),
    UNIQUE (tenant_id,operation_key),
    FOREIGN KEY (tenant_id,scope_id) REFERENCES canteiro.access_scopes(tenant_id,id),
    FOREIGN KEY (tenant_id,recipient_id) REFERENCES canteiro.organization_members(tenant_id,user_id),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id),
    FOREIGN KEY (tenant_id,document_id,document_version,document_sha256)
        REFERENCES canteiro.document_versions(tenant_id,document_id,version,sha256),
    CHECK (recipient_id<>actor_id),
    CHECK (purpose NOT IN ('view','accept') OR document_id IS NOT NULL),
    CHECK ((document_id IS NULL)=(document_version IS NULL) AND (document_id IS NULL)=(document_sha256 IS NULL))
);
CREATE INDEX portal_shares_recipient ON canteiro.portal_shares(tenant_id,recipient_id,recorded_at DESC);
CREATE INDEX portal_shares_scope ON canteiro.portal_shares(tenant_id,scope_id,recorded_at DESC);
CREATE TABLE canteiro.portal_events (
    tenant_id UUID NOT NULL,
    share_id UUID NOT NULL,
    version BIGINT NOT NULL CHECK (version>0),
    kind TEXT NOT NULL CHECK (kind IN ('opened','accepted','declined','uploaded','proposed','revoked')),
    payload JSONB NOT NULL CHECK (jsonb_typeof(payload)='object' AND octet_length(payload::TEXT)<=20000),
    actor_id UUID NOT NULL,
    operation_key UUID NOT NULL,
    fingerprint BYTEA NOT NULL CHECK (octet_length(fingerprint)=32),
    reason TEXT NOT NULL CHECK (char_length(btrim(reason)) BETWEEN 2 AND 500),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,share_id,version),
    UNIQUE (tenant_id,operation_key),
    FOREIGN KEY (tenant_id,share_id) REFERENCES canteiro.portal_shares(tenant_id,id),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id)
);
SELECT canteiro.protect_private_history(ARRAY['portal_shares','portal_events']);

CREATE FUNCTION canteiro.portal_active(tenant UUID, share UUID) RETURNS BOOLEAN
LANGUAGE sql STABLE SET search_path=pg_catalog,pg_temp AS $$
    SELECT EXISTS (SELECT 1 FROM canteiro.portal_shares s WHERE (s.tenant_id,s.id)=(tenant,share)
        AND s.expires_on>=(clock_timestamp() AT TIME ZONE 'America/Sao_Paulo')::DATE
        AND NOT EXISTS (SELECT 1 FROM canteiro.portal_events e
            WHERE (e.tenant_id,e.share_id,e.kind)=(s.tenant_id,s.id,'revoked')))
$$;
REVOKE ALL ON FUNCTION canteiro.portal_active(UUID,UUID) FROM PUBLIC;

CREATE FUNCTION canteiro.portal_share_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE today DATE := (clock_timestamp() AT TIME ZONE 'America/Sao_Paulo')::DATE;
BEGIN
    IF NEW.expires_on<today OR NEW.expires_on>today+366 THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Use um prazo entre hoje e um ano.';
    END IF;
    IF NEW.document_id IS NOT NULL AND NOT EXISTS (SELECT 1 FROM canteiro.documents d
        WHERE (d.tenant_id,d.id,d.scope_id)=(NEW.tenant_id,NEW.document_id,NEW.scope_id)) THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Selecione um arquivo guardado neste registro.';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER portal_share_guard BEFORE INSERT ON canteiro.portal_shares
    FOR EACH ROW EXECUTE FUNCTION canteiro.portal_share_guard();
CREATE FUNCTION canteiro.portal_event_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE s canteiro.portal_shares%ROWTYPE;
BEGIN
    PERFORM pg_advisory_xact_lock(hashtextextended(NEW.tenant_id::TEXT||NEW.share_id::TEXT,61));
    SELECT * INTO s FROM canteiro.portal_shares x WHERE (x.tenant_id,x.id)=(NEW.tenant_id,NEW.share_id);
    IF NEW.version<>1+COALESCE((SELECT max(e.version) FROM canteiro.portal_events e
        WHERE (e.tenant_id,e.share_id)=(NEW.tenant_id,NEW.share_id)),0) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='O compartilhamento mudou. Atualize a página.';
    END IF;
    IF NOT canteiro.portal_active(NEW.tenant_id,NEW.share_id) THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Este compartilhamento foi encerrado.';
    END IF;
    IF NEW.kind<>'revoked' AND (NEW.actor_id<>s.recipient_id
        OR (NEW.kind='opened' AND s.document_id IS NULL)
        OR (NEW.kind IN ('accepted','declined') AND s.purpose<>'accept')
        OR (NEW.kind='uploaded' AND s.purpose<>'upload') OR (NEW.kind='proposed' AND s.purpose<>'propose')) THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Este compartilhamento não permite esta ação.';
    END IF;
    IF NEW.kind IN ('accepted','declined') AND EXISTS (SELECT 1 FROM canteiro.portal_events e
        WHERE (e.tenant_id,e.share_id)=(NEW.tenant_id,NEW.share_id) AND e.kind IN ('accepted','declined')) THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Este item já recebeu sua resposta.';
    END IF;
    IF NEW.kind='uploaded' AND NOT EXISTS (SELECT 1 FROM canteiro.document_uploads u
        WHERE (u.tenant_id,u.id,u.scope_id,u.actor_id)=(NEW.tenant_id,(NEW.payload->>'upload')::UUID,s.scope_id,NEW.actor_id)) THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='O envio precisa ser seu e deste compartilhamento.';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER portal_event_guard BEFORE INSERT ON canteiro.portal_events
    FOR EACH ROW EXECUTE FUNCTION canteiro.portal_event_guard();
REVOKE ALL ON FUNCTION canteiro.portal_share_guard(), canteiro.portal_event_guard() FROM PUBLIC;

ALTER TABLE canteiro.user_notices DROP CONSTRAINT user_notices_kind_check;
ALTER TABLE canteiro.user_notices ADD CONSTRAINT user_notices_kind_check CHECK (
    kind IN ('technical_obligation','invitation','approval','deadline','assigned_task','contract_start','maintenance','project_record')
);
