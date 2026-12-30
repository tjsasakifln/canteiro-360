-- OP07 a OP09. O vínculo com o ativo tem papel e prazo. Aprovar a demanda
-- autoriza elaborar a ordem, sem executar nem reservar saldo.
CREATE TABLE canteiro.maintenance_links (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    work_id UUID NOT NULL,
    user_id UUID NOT NULL,
    role TEXT NOT NULL CHECK (role IN ('requester','coordinator','inspector','executor')),
    starts_on DATE NOT NULL,
    ends_on DATE,
    -- Alçada do coordenador para autorizar uma ordem.
    approval_limit NUMERIC(26,2) CHECK (approval_limit>0),
    actor_id UUID NOT NULL,
    operation_key UUID NOT NULL,
    fingerprint BYTEA NOT NULL CHECK (octet_length(fingerprint)=32),
    reason TEXT NOT NULL CHECK (char_length(btrim(reason)) BETWEEN 2 AND 500),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,id),
    UNIQUE (tenant_id,operation_key),
    FOREIGN KEY (tenant_id,work_id) REFERENCES canteiro.portfolio_works(tenant_id,id),
    FOREIGN KEY (tenant_id,user_id) REFERENCES canteiro.organization_members(tenant_id,user_id),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id),
    CHECK (ends_on IS NULL OR ends_on>=starts_on),
    CHECK ((role='coordinator')=(approval_limit IS NOT NULL))
);
CREATE INDEX maintenance_links_work ON canteiro.maintenance_links(tenant_id,work_id,user_id);
CREATE TABLE canteiro.maintenance_link_ends (
    tenant_id UUID NOT NULL,
    link_id UUID NOT NULL,
    ended_on DATE NOT NULL,
    actor_id UUID NOT NULL,
    operation_key UUID NOT NULL,
    fingerprint BYTEA NOT NULL CHECK (octet_length(fingerprint)=32),
    reason TEXT NOT NULL CHECK (char_length(btrim(reason)) BETWEEN 2 AND 500),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,link_id),
    UNIQUE (tenant_id,operation_key),
    FOREIGN KEY (tenant_id,link_id) REFERENCES canteiro.maintenance_links(tenant_id,id),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id)
);

CREATE TABLE canteiro.maintenance_request_versions (
    tenant_id UUID NOT NULL,
    work_id UUID NOT NULL,
    request_id UUID NOT NULL,
    version BIGINT NOT NULL CHECK (version>0),
    sequence BIGINT NOT NULL CHECK (sequence>0),
    state TEXT NOT NULL CHECK (state IN ('draft','forwarded','approved','cancelled','discarded')),
    author_id UUID NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('corrective','preventive','emergency','improvement')),
    priority TEXT NOT NULL CHECK (priority IN ('low','normal','high','urgent')),
    observed_on DATE NOT NULL,
    description TEXT NOT NULL CHECK (char_length(btrim(description)) BETWEEN 5 AND 2000),
    photos JSONB NOT NULL CHECK (jsonb_typeof(photos)='array' AND jsonb_array_length(photos)<=20),
    actor_id UUID NOT NULL,
    operation_key UUID NOT NULL,
    fingerprint BYTEA NOT NULL CHECK (octet_length(fingerprint)=32),
    reason TEXT NOT NULL CHECK (char_length(btrim(reason)) BETWEEN 2 AND 500),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,request_id,version),
    UNIQUE (tenant_id,work_id,sequence,version),
    UNIQUE (tenant_id,operation_key),
    FOREIGN KEY (tenant_id,work_id) REFERENCES canteiro.portfolio_works(tenant_id,id),
    FOREIGN KEY (tenant_id,author_id) REFERENCES canteiro.organization_members(tenant_id,user_id),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id)
);
SELECT canteiro.protect_private_history(ARRAY['maintenance_links','maintenance_link_ends','maintenance_request_versions']);
CREATE VIEW canteiro.maintenance_requests WITH (security_invoker=true) AS
    SELECT DISTINCT ON (tenant_id,request_id) * FROM canteiro.maintenance_request_versions
    ORDER BY tenant_id,request_id,version DESC;
REVOKE ALL ON canteiro.maintenance_requests FROM PUBLIC;

CREATE FUNCTION canteiro.maintenance_role(tenant UUID, work UUID, person UUID, wanted TEXT) RETURNS BOOLEAN
LANGUAGE sql STABLE SET search_path=pg_catalog,pg_temp AS $$
    SELECT EXISTS (SELECT 1 FROM canteiro.maintenance_links l
        LEFT JOIN canteiro.maintenance_link_ends e ON (e.tenant_id,e.link_id)=(l.tenant_id,l.id)
        CROSS JOIN (SELECT (clock_timestamp() AT TIME ZONE 'America/Sao_Paulo')::DATE AS today) d
        WHERE (l.tenant_id,l.work_id,l.user_id)=(tenant,work,person) AND (wanted IS NULL OR l.role=wanted)
          AND d.today>=l.starts_on AND (l.ends_on IS NULL OR d.today<=l.ends_on)
          AND (e.ended_on IS NULL OR d.today<e.ended_on))
$$;
REVOKE ALL ON FUNCTION canteiro.maintenance_role(UUID,UUID,UUID,TEXT) FROM PUBLIC;

CREATE FUNCTION canteiro.maintenance_request_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE prior canteiro.maintenance_request_versions%ROWTYPE;
BEGIN
    PERFORM pg_advisory_xact_lock(hashtextextended(NEW.tenant_id::TEXT||NEW.work_id::TEXT,56));
    SELECT * INTO prior FROM canteiro.maintenance_request_versions v
    WHERE (v.tenant_id,v.request_id)=(NEW.tenant_id,NEW.request_id) ORDER BY v.version DESC LIMIT 1;
    IF NEW.version<>COALESCE(prior.version,0)+1
       OR NEW.observed_on>(clock_timestamp() AT TIME ZONE 'America/Sao_Paulo')::DATE
       OR (prior.version IS NULL AND (NEW.state<>'draft' OR NEW.author_id<>NEW.actor_id
            OR NEW.sequence<>1+COALESCE((SELECT max(v.sequence) FROM canteiro.maintenance_request_versions v
                WHERE (v.tenant_id,v.work_id)=(NEW.tenant_id,NEW.work_id)),0)))
       OR (prior.version IS NOT NULL AND ((prior.work_id,prior.sequence,prior.author_id)
            IS DISTINCT FROM (NEW.work_id,NEW.sequence,NEW.author_id)
            OR (prior.state,NEW.state) NOT IN (('draft','draft'),('draft','forwarded'),('draft','discarded'),
                ('forwarded','approved'),('forwarded','cancelled'),('approved','cancelled'))))
       -- Depois do envio, o conteúdo analisado não muda.
       OR (prior.state IN ('forwarded','approved') AND (prior.kind,prior.priority,prior.observed_on,prior.description,prior.photos)
            IS DISTINCT FROM (NEW.kind,NEW.priority,NEW.observed_on,NEW.description,NEW.photos)) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Confira a versão e a situação do pedido.';
    END IF;
    IF NEW.state IN ('draft','forwarded','discarded') THEN
        IF NEW.actor_id<>NEW.author_id OR NOT canteiro.maintenance_role(NEW.tenant_id,NEW.work_id,NEW.actor_id,'requester') THEN
            RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Somente quem solicita, com vínculo vigente neste ativo, prepara o pedido.';
        END IF;
    ELSIF NOT canteiro.maintenance_role(NEW.tenant_id,NEW.work_id,NEW.actor_id,'coordinator') THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='A análise da demanda cabe à coordenação vinculada a este ativo.';
    END IF;
    IF NEW.state='forwarded' AND NEW.kind IN ('corrective','emergency') AND jsonb_array_length(NEW.photos)=0 THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Este tipo de pedido exige ao menos uma foto do problema. O rascunho foi mantido.';
    END IF;
    IF EXISTS (SELECT 1 FROM jsonb_array_elements(NEW.photos) p WHERE NOT EXISTS (
        SELECT 1 FROM canteiro.documents d JOIN canteiro.document_versions f ON (f.tenant_id,f.document_id)=(d.tenant_id,d.id)
        WHERE (f.tenant_id,f.document_id,f.version)=(NEW.tenant_id,(p->>'id')::UUID,(p->>'version')::BIGINT)
          AND d.scope_id=NEW.work_id AND f.content_type IN ('image/jpeg','image/png'))) THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Selecione fotos guardadas neste ativo.';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER maintenance_request_guard BEFORE INSERT ON canteiro.maintenance_request_versions
    FOR EACH ROW EXECUTE FUNCTION canteiro.maintenance_request_guard();
REVOKE ALL ON FUNCTION canteiro.maintenance_request_guard() FROM PUBLIC;

ALTER TABLE canteiro.user_notices DROP CONSTRAINT user_notices_kind_check;
ALTER TABLE canteiro.user_notices ADD CONSTRAINT user_notices_kind_check CHECK (
    kind IN ('technical_obligation','invitation','approval','deadline','assigned_task','contract_start','maintenance')
);
