-- OP14, OP20, REL01, REL03 e REL04. Favoritos guardam só a referência: o nome
-- é lido do registro, com a permissão do momento. A fila de relatórios guarda
-- o pedido; o arquivo pronto pertence a quem pediu.
CREATE TABLE canteiro.saved_items (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('record','task','filter')),
    scope_id UUID,
    task TEXT CHECK (char_length(task) BETWEEN 2 AND 60),
    name TEXT CHECK (char_length(btrim(name)) BETWEEN 2 AND 120),
    filter JSONB CHECK (jsonb_typeof(filter)='object' AND octet_length(filter::TEXT)<=4000),
    actor_id UUID NOT NULL,
    operation_key UUID NOT NULL,
    fingerprint BYTEA NOT NULL CHECK (octet_length(fingerprint)=32),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,id),
    UNIQUE (tenant_id,id,actor_id),
    UNIQUE (tenant_id,operation_key),
    FOREIGN KEY (tenant_id,scope_id) REFERENCES canteiro.access_scopes(tenant_id,id),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id),
    CHECK ((kind='task')=(task IS NOT NULL) AND (kind='filter')=(filter IS NOT NULL)
        AND (kind='filter')=(name IS NOT NULL) AND (kind<>'record' OR scope_id IS NOT NULL))
);
CREATE INDEX saved_items_actor ON canteiro.saved_items(tenant_id,actor_id,recorded_at DESC);
CREATE TABLE canteiro.saved_item_removals (
    tenant_id UUID NOT NULL,
    item_id UUID NOT NULL,
    actor_id UUID NOT NULL,
    operation_key UUID NOT NULL,
    fingerprint BYTEA NOT NULL CHECK (octet_length(fingerprint)=32),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,item_id),
    UNIQUE (tenant_id,operation_key),
    FOREIGN KEY (tenant_id,item_id,actor_id) REFERENCES canteiro.saved_items(tenant_id,id,actor_id)
);
CREATE TABLE canteiro.report_requests (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    kind TEXT NOT NULL CHECK (char_length(kind) BETWEEN 2 AND 40),
    filter JSONB NOT NULL CHECK (jsonb_typeof(filter)='object' AND octet_length(filter::TEXT)<=4000),
    actor_id UUID NOT NULL,
    operation_key UUID NOT NULL,
    fingerprint BYTEA NOT NULL CHECK (octet_length(fingerprint)=32),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,id),
    UNIQUE (tenant_id,id,actor_id),
    UNIQUE (tenant_id,operation_key),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id)
);
CREATE INDEX report_requests_actor ON canteiro.report_requests(tenant_id,actor_id,recorded_at DESC);
CREATE TABLE canteiro.report_results (
    tenant_id UUID NOT NULL,
    request_id UUID NOT NULL,
    actor_id UUID NOT NULL,
    reason TEXT CHECK (reason IN ('access','limit','render','timeout')),
    document TEXT CHECK (octet_length(document)<=33554432),
    pdf BYTEA CHECK (octet_length(pdf)<=67108864 AND substring(pdf FOR 5)=decode('255044462d','hex')),
    xlsx BYTEA CHECK (octet_length(xlsx)<=50331648 AND substring(xlsx FOR 4)=decode('504b0304','hex')),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,request_id),
    FOREIGN KEY (tenant_id,request_id,actor_id) REFERENCES canteiro.report_requests(tenant_id,id,actor_id),
    CHECK ((reason IS NULL)=(document IS NOT NULL) AND (reason IS NULL)=(pdf IS NOT NULL) AND (reason IS NULL)=(xlsx IS NOT NULL))
);
SELECT canteiro.protect_private_history(ARRAY['saved_items','saved_item_removals','report_requests','report_results']);
DO $$
DECLARE t TEXT;
BEGIN
    FOREACH t IN ARRAY ARRAY['saved_items','saved_item_removals','report_requests','report_results'] LOOP
        EXECUTE format('CREATE POLICY owner_only ON canteiro.%I AS RESTRICTIVE
            USING (actor_id=NULLIF(current_setting(''canteiro.actor_id'',true),'''')::UUID)
            WITH CHECK (actor_id=NULLIF(current_setting(''canteiro.actor_id'',true),'''')::UUID)',t);
    END LOOP;
END $$;

CREATE TABLE canteiro_meta.report_queue (
    tenant_id UUID NOT NULL,
    request_id UUID NOT NULL,
    actor_id UUID NOT NULL,
    enqueued_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    attempt SMALLINT NOT NULL DEFAULT 0 CHECK (attempt BETWEEN 0 AND 3),
    lease UUID,
    leased_until TIMESTAMPTZ,
    done BOOLEAN NOT NULL DEFAULT false,
    PRIMARY KEY (tenant_id,request_id),
    CHECK ((lease IS NULL)=(leased_until IS NULL) AND (NOT done OR lease IS NULL))
);
CREATE INDEX report_queue_claim ON canteiro_meta.report_queue(enqueued_at,request_id) WHERE NOT done;
REVOKE ALL ON canteiro_meta.report_queue FROM PUBLIC;

CREATE FUNCTION canteiro_meta.enqueue_report() RETURNS TRIGGER
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,pg_temp SET row_security=on AS $$
BEGIN
    INSERT INTO canteiro_meta.report_queue(tenant_id,request_id,actor_id) VALUES (NEW.tenant_id,NEW.id,NEW.actor_id);
    RETURN NULL;
END $$;
CREATE TRIGGER queue_report AFTER INSERT ON canteiro.report_requests
    FOR EACH ROW EXECUTE FUNCTION canteiro_meta.enqueue_report();

CREATE FUNCTION canteiro_meta.record_report(q canteiro_meta.report_queue,p_document TEXT,p_pdf BYTEA,p_xlsx BYTEA,p_reason TEXT)
RETURNS VOID LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,pg_temp SET row_security=on AS $$
DECLARE
    prev_tenant TEXT := COALESCE(current_setting('canteiro.tenant_id',true),'');
    prev_actor TEXT := COALESCE(current_setting('canteiro.actor_id',true),'');
BEGIN
    PERFORM set_config('canteiro.tenant_id',q.tenant_id::TEXT,true), set_config('canteiro.actor_id',q.actor_id::TEXT,true);
    INSERT INTO canteiro.report_results(tenant_id,request_id,actor_id,document,pdf,xlsx,reason)
        VALUES (q.tenant_id,q.request_id,q.actor_id,p_document,p_pdf,p_xlsx,p_reason);
    UPDATE canteiro_meta.report_queue SET done=true,lease=NULL,leased_until=NULL
        WHERE (tenant_id,request_id)=(q.tenant_id,q.request_id);
    PERFORM set_config('canteiro.tenant_id',prev_tenant,true), set_config('canteiro.actor_id',prev_actor,true);
END $$;

CREATE FUNCTION canteiro_meta.claim_report()
RETURNS TABLE(task_tenant UUID,task_id UUID,task_actor UUID,task_lease UUID)
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,pg_temp SET row_security=on AS $$
DECLARE
    q canteiro_meta.report_queue%ROWTYPE;
    new_lease UUID := gen_random_uuid();
BEGIN
    SELECT * INTO q FROM canteiro_meta.report_queue s
        WHERE NOT s.done AND (s.leased_until IS NULL OR s.leased_until<=clock_timestamp())
        ORDER BY s.enqueued_at,s.request_id LIMIT 1 FOR UPDATE SKIP LOCKED;
    IF NOT FOUND THEN RETURN; END IF;
    IF q.attempt=3 THEN
        PERFORM canteiro_meta.record_report(q,NULL,NULL,NULL,'timeout');
        RETURN;
    END IF;
    UPDATE canteiro_meta.report_queue SET attempt=q.attempt+1,lease=new_lease,leased_until=clock_timestamp()+interval '3 minutes'
        WHERE (tenant_id,request_id)=(q.tenant_id,q.request_id);
    RETURN QUERY SELECT q.tenant_id,q.request_id,q.actor_id,new_lease;
END $$;

CREATE FUNCTION canteiro_meta.finish_report(p_tenant UUID,p_id UUID,p_lease UUID,p_document TEXT,p_pdf BYTEA,p_xlsx BYTEA,p_reason TEXT)
RETURNS BOOLEAN LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,pg_temp SET row_security=on AS $$
DECLARE q canteiro_meta.report_queue%ROWTYPE;
BEGIN
    SELECT * INTO q FROM canteiro_meta.report_queue
        WHERE (tenant_id,request_id,lease)=(p_tenant,p_id,p_lease) AND NOT done AND leased_until>clock_timestamp() FOR UPDATE;
    IF NOT FOUND OR p_reason='timeout' THEN RETURN false; END IF;
    PERFORM canteiro_meta.record_report(q,p_document,p_pdf,p_xlsx,p_reason);
    RETURN true;
END $$;
REVOKE ALL ON FUNCTION canteiro_meta.enqueue_report(), canteiro_meta.claim_report(),
    canteiro_meta.record_report(canteiro_meta.report_queue,TEXT,BYTEA,BYTEA,TEXT),
    canteiro_meta.finish_report(UUID,UUID,UUID,TEXT,BYTEA,BYTEA,TEXT) FROM PUBLIC;

-- Texto comparável: sem acento e em minúsculas, igual ao da aplicação.
CREATE FUNCTION canteiro.folded(value TEXT) RETURNS TEXT
LANGUAGE sql IMMUTABLE SET search_path=pg_catalog,pg_temp AS $$
    SELECT translate(lower(value),'áàâãäéèêëíìîïóòôõöúùûüç','aaaaaeeeeiiiiooooouuuuc')
$$;
REVOKE ALL ON FUNCTION canteiro.folded(TEXT) FROM PUBLIC;
