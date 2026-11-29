-- REL05/REL06 e UX14. A fila guarda somente a chave do caderno. O pedido,
-- a revisão de origem, as tentativas e o arquivo concluído são preservados.
CREATE TABLE canteiro.measurement_book_jobs (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    contract_id UUID NOT NULL,
    work_id UUID NOT NULL,
    measurement_id UUID NOT NULL,
    definitive_version BIGINT NOT NULL CHECK (definitive_version>0),
    requested_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    organization_name TEXT NOT NULL CHECK (char_length(btrim(organization_name)) BETWEEN 2 AND 160),
    release_id UUID,
    release_state TEXT NOT NULL CHECK (release_state IN ('released','pending','awaiting_final_receipt')),
    requested_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    retry_of UUID,
    PRIMARY KEY (tenant_id,id),
    UNIQUE (tenant_id,contract_id,work_id,measurement_id,definitive_version,id),
    FOREIGN KEY (tenant_id,contract_id,work_id,measurement_id,definitive_version)
        REFERENCES canteiro.measurement_finalizations(tenant_id,contract_id,work_id,measurement_id,definitive_version),
    FOREIGN KEY (tenant_id,contract_id,work_id,measurement_id,definitive_version,retry_of)
        REFERENCES canteiro.measurement_book_jobs(tenant_id,contract_id,work_id,measurement_id,definitive_version,id),
    CHECK ((release_state='released')=(release_id IS NOT NULL) AND id IS DISTINCT FROM retry_of)
);
CREATE INDEX measurement_book_jobs_origin ON canteiro.measurement_book_jobs
    (tenant_id,contract_id,work_id,measurement_id,definitive_version,requested_at DESC,id);
CREATE TABLE canteiro.measurement_book_operations (
    tenant_id UUID NOT NULL,
    actor_id UUID NOT NULL REFERENCES canteiro_auth.users(id),
    operation_key UUID NOT NULL,
    job_id UUID NOT NULL,
    retry_of UUID,
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,actor_id,operation_key),
    FOREIGN KEY (tenant_id,job_id) REFERENCES canteiro.measurement_book_jobs(tenant_id,id),
    FOREIGN KEY (tenant_id,retry_of) REFERENCES canteiro.measurement_book_jobs(tenant_id,id)
);
CREATE TABLE canteiro.measurement_book_events (
    tenant_id UUID NOT NULL,
    job_id UUID NOT NULL,
    attempt SMALLINT NOT NULL CHECK (attempt BETWEEN 1 AND 4),
    stage TEXT NOT NULL CHECK (stage IN ('processing','interrupted','ready','failed')),
    reason TEXT CHECK (reason IN ('snapshot','photo','limit','render','timeout')),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,job_id,attempt,stage),
    FOREIGN KEY (tenant_id,job_id) REFERENCES canteiro.measurement_book_jobs(tenant_id,id),
    CHECK ((stage IN ('interrupted','failed'))=(reason IS NOT NULL))
);
CREATE TABLE canteiro.measurement_book_artifacts (
    tenant_id UUID NOT NULL,
    job_id UUID NOT NULL,
    pdf BYTEA NOT NULL CHECK (octet_length(pdf) BETWEEN 5 AND 67108864 AND substring(pdf FOR 5)=decode('255044462d','hex')),
    xlsx BYTEA NOT NULL CHECK (octet_length(xlsx) BETWEEN 4 AND 50331648 AND substring(xlsx FOR 4)=decode('504b0304','hex')),
    stored_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,job_id),
    FOREIGN KEY (tenant_id,job_id) REFERENCES canteiro.measurement_book_jobs(tenant_id,id)
);
CREATE TABLE canteiro_meta.measurement_book_queue (
    tenant_id UUID NOT NULL,
    job_id UUID NOT NULL,
    enqueued_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    attempt SMALLINT NOT NULL DEFAULT 0 CHECK (attempt BETWEEN 0 AND 4),
    lease UUID,
    leased_until TIMESTAMPTZ,
    done BOOLEAN NOT NULL DEFAULT false,
    PRIMARY KEY (tenant_id,job_id),
    FOREIGN KEY (tenant_id,job_id) REFERENCES canteiro.measurement_book_jobs(tenant_id,id),
    CHECK ((lease IS NULL)=(leased_until IS NULL) AND (NOT done OR lease IS NULL))
);
CREATE INDEX measurement_book_claim ON canteiro_meta.measurement_book_queue(enqueued_at,job_id) WHERE NOT done;
REVOKE ALL ON canteiro_meta.measurement_book_queue FROM PUBLIC;

DO $$
DECLARE name TEXT;
BEGIN
    FOREACH name IN ARRAY ARRAY['measurement_book_jobs','measurement_book_operations','measurement_book_events','measurement_book_artifacts'] LOOP
        EXECUTE format('ALTER TABLE canteiro.%I ENABLE ROW LEVEL SECURITY',name);
        EXECUTE format('ALTER TABLE canteiro.%I FORCE ROW LEVEL SECURITY',name);
        EXECUTE format('REVOKE ALL ON TABLE canteiro.%I FROM PUBLIC',name);
        EXECUTE format('CREATE POLICY book_tenant ON canteiro.%I USING (tenant_id=NULLIF(current_setting(''canteiro.tenant_id'',true),'''')::UUID) WITH CHECK (tenant_id=NULLIF(current_setting(''canteiro.tenant_id'',true),'''')::UUID)',name);
        EXECUTE format('CREATE TRIGGER no_book_history_rewrite BEFORE UPDATE OR DELETE OR TRUNCATE ON canteiro.%I FOR EACH STATEMENT EXECUTE FUNCTION canteiro.reject_history_rewrite()',name);
    END LOOP;
END $$;
CREATE POLICY book_request_actor ON canteiro.measurement_book_jobs AS RESTRICTIVE FOR INSERT
    WITH CHECK (
        requested_by=NULLIF(current_setting('canteiro.actor_id',true),'')::UUID
        AND EXISTS (
            SELECT 1 FROM canteiro.measurement_finalizations f
            LEFT JOIN canteiro.measurement_final_releases p USING (tenant_id,contract_id,work_id,measurement_id,definitive_version)
            WHERE (f.tenant_id,f.contract_id,f.work_id,f.measurement_id,f.definitive_version)=
                (measurement_book_jobs.tenant_id,measurement_book_jobs.contract_id,measurement_book_jobs.work_id,measurement_book_jobs.measurement_id,measurement_book_jobs.definitive_version)
            AND f.recorded_at<=measurement_book_jobs.requested_at
            AND CASE WHEN f.purpose='final' THEN measurement_book_jobs.release_state='awaiting_final_receipt'
                WHEN p.id IS NULL OR p.recorded_at>measurement_book_jobs.requested_at THEN measurement_book_jobs.release_state='pending'
                ELSE measurement_book_jobs.release_state='released' AND measurement_book_jobs.release_id=p.id END
        )
    );
CREATE POLICY book_operation_actor ON canteiro.measurement_book_operations AS RESTRICTIVE
    USING (actor_id=NULLIF(current_setting('canteiro.actor_id',true),'')::UUID)
    WITH CHECK (actor_id=NULLIF(current_setting('canteiro.actor_id',true),'')::UUID);

CREATE FUNCTION canteiro.canonical_measurement_book_cut() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    NEW.requested_at := clock_timestamp();
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.canonical_measurement_book_cut() FROM PUBLIC;
CREATE TRIGGER canonical_measurement_book_cut BEFORE INSERT ON canteiro.measurement_book_jobs
    FOR EACH ROW EXECUTE FUNCTION canteiro.canonical_measurement_book_cut();

CREATE FUNCTION canteiro_meta.enqueue_measurement_book() RETURNS TRIGGER
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,pg_temp SET row_security=on AS $$
BEGIN
    INSERT INTO canteiro_meta.measurement_book_queue(tenant_id,job_id) VALUES (NEW.tenant_id,NEW.id);
    RETURN NULL;
END $$;
CREATE TRIGGER queue_measurement_book AFTER INSERT ON canteiro.measurement_book_jobs
    FOR EACH ROW EXECUTE FUNCTION canteiro_meta.enqueue_measurement_book();

CREATE FUNCTION canteiro_meta.claim_measurement_book()
RETURNS TABLE(task_tenant UUID,task_id UUID,task_lease UUID)
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,pg_temp SET row_security=on AS $$
DECLARE
    q canteiro_meta.measurement_book_queue%ROWTYPE;
    prev TEXT := COALESCE(current_setting('canteiro.tenant_id',true),'');
    claimed_at TIMESTAMPTZ := clock_timestamp();
    new_lease UUID := gen_random_uuid();
BEGIN
    SELECT * INTO q FROM canteiro_meta.measurement_book_queue s
    WHERE NOT s.done AND (s.leased_until IS NULL OR s.leased_until<=claimed_at)
    ORDER BY s.enqueued_at,s.job_id LIMIT 1 FOR UPDATE SKIP LOCKED;
    IF NOT FOUND THEN RETURN; END IF;
    PERFORM set_config('canteiro.tenant_id',q.tenant_id::TEXT,true);
    IF q.attempt=4 THEN
        INSERT INTO canteiro.measurement_book_events (tenant_id,job_id,attempt,stage,reason)
        VALUES (q.tenant_id,q.job_id,q.attempt,'failed','timeout');
        UPDATE canteiro_meta.measurement_book_queue SET done=true,lease=NULL,leased_until=NULL
        WHERE (tenant_id,job_id)=(q.tenant_id,q.job_id);
        PERFORM set_config('canteiro.tenant_id',prev,true);
        RETURN;
    END IF;
    IF q.attempt>0 THEN
        INSERT INTO canteiro.measurement_book_events (tenant_id,job_id,attempt,stage,reason)
        VALUES (q.tenant_id,q.job_id,q.attempt,'interrupted','timeout');
    END IF;
    UPDATE canteiro_meta.measurement_book_queue SET attempt=q.attempt+1,lease=new_lease,leased_until=claimed_at+interval '3 minutes'
    WHERE (tenant_id,job_id)=(q.tenant_id,q.job_id);
    INSERT INTO canteiro.measurement_book_events (tenant_id,job_id,attempt,stage)
    VALUES (q.tenant_id,q.job_id,q.attempt+1,'processing');
    PERFORM set_config('canteiro.tenant_id',prev,true);
    RETURN QUERY SELECT q.tenant_id,q.job_id,new_lease;
END $$;

CREATE FUNCTION canteiro_meta.finish_measurement_book(p_tenant UUID,p_job UUID,p_lease UUID,p_pdf BYTEA,p_xlsx BYTEA,p_reason TEXT)
RETURNS BOOLEAN LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,pg_temp SET row_security=on AS $$
DECLARE
    q canteiro_meta.measurement_book_queue%ROWTYPE;
    prev TEXT := COALESCE(current_setting('canteiro.tenant_id',true),'');
BEGIN
    IF (p_pdf IS NULL) IS DISTINCT FROM (p_xlsx IS NULL)
        OR (p_pdf IS NULL) IS DISTINCT FROM (p_reason IS NOT NULL)
        OR (p_reason IS NOT NULL AND p_reason NOT IN ('snapshot','photo','limit','render')) THEN RETURN false; END IF;
    SELECT * INTO q FROM canteiro_meta.measurement_book_queue
    WHERE (tenant_id,job_id,lease)=(p_tenant,p_job,p_lease) AND NOT done AND leased_until>clock_timestamp() FOR UPDATE;
    IF NOT FOUND THEN RETURN false; END IF;
    PERFORM set_config('canteiro.tenant_id',p_tenant::TEXT,true);
    IF p_reason IS NULL THEN
        INSERT INTO canteiro.measurement_book_artifacts (tenant_id,job_id,pdf,xlsx) VALUES (p_tenant,p_job,p_pdf,p_xlsx);
    END IF;
    INSERT INTO canteiro.measurement_book_events (tenant_id,job_id,attempt,stage,reason)
    VALUES (p_tenant,p_job,q.attempt,CASE WHEN p_reason IS NULL THEN 'ready' ELSE 'failed' END,p_reason);
    UPDATE canteiro_meta.measurement_book_queue SET done=true,lease=NULL,leased_until=NULL
    WHERE (tenant_id,job_id)=(p_tenant,p_job);
    PERFORM set_config('canteiro.tenant_id',prev,true);
    RETURN true;
END $$;
REVOKE ALL ON FUNCTION canteiro_meta.enqueue_measurement_book(),canteiro_meta.claim_measurement_book(),
    canteiro_meta.finish_measurement_book(UUID,UUID,UUID,BYTEA,BYTEA,TEXT) FROM PUBLIC;
