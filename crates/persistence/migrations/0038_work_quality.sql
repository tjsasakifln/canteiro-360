-- OP15: fatos, anexos e comprovantes pertencem à revisão exata, sem efeitos financeiros.
CREATE TABLE canteiro.work_quality_versions (
    tenant_id UUID NOT NULL,
    work_id UUID NOT NULL,
    contract_id UUID NOT NULL,
    occurrence_id UUID NOT NULL,
    version BIGINT NOT NULL CHECK (version>0),
    actor_id UUID NOT NULL,
    reason TEXT NOT NULL CHECK (char_length(btrim(reason)) BETWEEN 2 AND 500),
    action TEXT NOT NULL CHECK (action IN ('save','correct','accept')),
    snapshot_hash TEXT NOT NULL CHECK (snapshot_hash ~ '^[a-f0-9]{64}$'),
    payload TEXT NOT NULL CHECK (octet_length(payload)<=100000 AND jsonb_typeof(payload::jsonb)='object'),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,work_id,contract_id,occurrence_id,version),
    UNIQUE (tenant_id,work_id,contract_id,occurrence_id,version,snapshot_hash),
    FOREIGN KEY (tenant_id,contract_id,work_id) REFERENCES canteiro.contract_start_order_works(tenant_id,contract_id,work_id),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id),
    CHECK (version<>1 OR action='save')
);
CREATE TABLE canteiro.work_quality_operations (
    tenant_id UUID NOT NULL,
    operation_key UUID NOT NULL,
    actor_id UUID NOT NULL,
    work_id UUID NOT NULL,
    contract_id UUID NOT NULL,
    occurrence_id UUID NOT NULL,
    version BIGINT NOT NULL,
    fingerprint BYTEA NOT NULL CHECK (octet_length(fingerprint)=32),
    PRIMARY KEY (tenant_id,operation_key),
    FOREIGN KEY (tenant_id,work_id,contract_id,occurrence_id,version)
      REFERENCES canteiro.work_quality_versions(tenant_id,work_id,contract_id,occurrence_id,version),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id)
);
CREATE TABLE canteiro.work_quality_dispatches (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    work_id UUID NOT NULL,
    contract_id UUID NOT NULL,
    occurrence_id UUID NOT NULL,
    version BIGINT NOT NULL,
    snapshot_hash TEXT NOT NULL,
    report_hash TEXT NOT NULL CHECK (report_hash ~ '^[a-f0-9]{64}$'),
    sender_id UUID NOT NULL,
    recipient_id UUID NOT NULL,
    recipient_email TEXT NOT NULL CHECK (char_length(recipient_email) BETWEEN 3 AND 254
        AND recipient_email !~ '[[:space:][:cntrl:]]' AND strpos(recipient_email,'@')>1),
    reason TEXT NOT NULL CHECK (char_length(btrim(reason)) BETWEEN 2 AND 500),
    queued_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,id),
    UNIQUE (tenant_id,id,recipient_id),
    UNIQUE (tenant_id,work_id,contract_id,occurrence_id,version),
    FOREIGN KEY (tenant_id,work_id,contract_id,occurrence_id,version,snapshot_hash)
      REFERENCES canteiro.work_quality_versions(tenant_id,work_id,contract_id,occurrence_id,version,snapshot_hash),
    FOREIGN KEY (tenant_id,sender_id) REFERENCES canteiro.organization_members(tenant_id,user_id),
    FOREIGN KEY (tenant_id,recipient_id) REFERENCES canteiro.organization_members(tenant_id,user_id),
    CHECK (sender_id<>recipient_id)
);
CREATE INDEX work_quality_recipient ON canteiro.work_quality_dispatches(tenant_id,recipient_id,work_id,contract_id,occurrence_id,version DESC);
CREATE TABLE canteiro.work_quality_answers (
    tenant_id UUID NOT NULL,
    dispatch_id UUID NOT NULL,
    actor_id UUID NOT NULL,
    answer TEXT NOT NULL CHECK (char_length(btrim(answer)) BETWEEN 2 AND 2000),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,dispatch_id),
    FOREIGN KEY (tenant_id,dispatch_id,actor_id)
      REFERENCES canteiro.work_quality_dispatches(tenant_id,id,recipient_id)
);
CREATE TABLE canteiro.work_quality_delivery_attempts (
    tenant_id UUID NOT NULL,
    dispatch_id UUID NOT NULL,
    attempt SMALLINT NOT NULL CHECK (attempt BETWEEN 0 AND 6),
    event TEXT NOT NULL CHECK (event IN ('started','provider_accepted','unconfirmed','timed_out','expired','cancelled')),
    provider_receipt TEXT CHECK (octet_length(provider_receipt) BETWEEN 1 AND 256 AND provider_receipt !~ '[^!-~]'),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,dispatch_id,attempt,event),
    FOREIGN KEY (tenant_id,dispatch_id) REFERENCES canteiro.work_quality_dispatches(tenant_id,id),
    CHECK ((event='provider_accepted')=(provider_receipt IS NOT NULL))
);
DO $$ DECLARE t TEXT; BEGIN
    FOREACH t IN ARRAY ARRAY['work_quality_versions','work_quality_operations','work_quality_dispatches','work_quality_answers','work_quality_delivery_attempts'] LOOP
        EXECUTE format('ALTER TABLE canteiro.%I ENABLE ROW LEVEL SECURITY',t);
        EXECUTE format('ALTER TABLE canteiro.%I FORCE ROW LEVEL SECURITY',t);
        EXECUTE format('CREATE POLICY tenant_access ON canteiro.%I USING (tenant_id=NULLIF(current_setting(''canteiro.tenant_id'',true),'''')::UUID) WITH CHECK (tenant_id=NULLIF(current_setting(''canteiro.tenant_id'',true),'''')::UUID)',t);
        EXECUTE format('REVOKE ALL ON canteiro.%I FROM PUBLIC',t);
        EXECUTE format('CREATE TRIGGER immutable_quality_history BEFORE UPDATE OR DELETE OR TRUNCATE ON canteiro.%I FOR EACH STATEMENT EXECUTE FUNCTION canteiro.reject_history_rewrite()',t);
    END LOOP;
    FOREACH t IN ARRAY ARRAY['work_quality_versions','work_quality_operations','work_quality_answers'] LOOP
        EXECUTE format('CREATE POLICY quality_actor ON canteiro.%I AS RESTRICTIVE FOR INSERT WITH CHECK (actor_id=NULLIF(current_setting(''canteiro.actor_id'',true),'''')::UUID)',t);
    END LOOP;
END $$;
CREATE POLICY quality_sender ON canteiro.work_quality_dispatches AS RESTRICTIVE FOR INSERT
  WITH CHECK (sender_id=NULLIF(current_setting('canteiro.actor_id',true),'')::UUID);

-- A fila não é acessível diretamente pelo papel de execução. A cobrança de
-- tentativas e a transição são atômicas e não criam outra ocorrência.
CREATE TABLE canteiro_meta.work_quality_mail_queue (
    tenant_id UUID NOT NULL,
    dispatch_id UUID NOT NULL,
    enqueued_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    ready_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    attempts SMALLINT NOT NULL DEFAULT 0 CHECK (attempts BETWEEN 0 AND 6),
    lease_id UUID,
    lease_until TIMESTAMPTZ,
    final BOOLEAN NOT NULL DEFAULT false,
    PRIMARY KEY (tenant_id,dispatch_id),
    FOREIGN KEY (tenant_id,dispatch_id) REFERENCES canteiro.work_quality_dispatches(tenant_id,id),
    CHECK ((lease_id IS NULL)=(lease_until IS NULL) AND (NOT final OR lease_id IS NULL))
);
CREATE INDEX work_quality_mail_claim ON canteiro_meta.work_quality_mail_queue(ready_at,dispatch_id) WHERE NOT final;
REVOKE ALL ON canteiro_meta.work_quality_mail_queue FROM PUBLIC;

CREATE FUNCTION canteiro_meta.enqueue_work_quality_mail() RETURNS TRIGGER
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,pg_temp SET row_security=on AS $$
BEGIN
    INSERT INTO canteiro_meta.work_quality_mail_queue (tenant_id, dispatch_id)
    VALUES (NEW.tenant_id, NEW.id);
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION canteiro_meta.enqueue_work_quality_mail() FROM PUBLIC;
CREATE TRIGGER enqueue_work_quality_mail AFTER INSERT ON canteiro.work_quality_dispatches
FOR EACH ROW EXECUTE FUNCTION canteiro_meta.enqueue_work_quality_mail();

CREATE FUNCTION canteiro_meta.claim_work_quality_mail()
RETURNS TABLE (job_tenant UUID, job_dispatch UUID, job_lease UUID)
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,pg_temp SET row_security=on AS $$
DECLARE
    q canteiro_meta.work_quality_mail_queue%ROWTYPE;
    prev TEXT := COALESCE(current_setting('canteiro.tenant_id',true),'');
    claim_time TIMESTAMPTZ := clock_timestamp();
    new_lease UUID := gen_random_uuid();
BEGIN
    SELECT * INTO q FROM canteiro_meta.work_quality_mail_queue task
    WHERE NOT task.final AND task.ready_at<=claim_time
        AND (task.lease_until IS NULL OR task.lease_until<=claim_time)
    ORDER BY task.ready_at,task.dispatch_id LIMIT 1 FOR UPDATE SKIP LOCKED;
    IF NOT FOUND THEN RETURN; END IF;
    PERFORM set_config('canteiro.tenant_id',q.tenant_id::TEXT,true);
    IF q.lease_id IS NOT NULL THEN
        INSERT INTO canteiro.work_quality_delivery_attempts (tenant_id,dispatch_id,attempt,event)
        VALUES (q.tenant_id,q.dispatch_id,q.attempts,'timed_out');
    END IF;
    -- O provedor deduplica a chave por 24 h. A fila não tenta depois da janela.
    IF q.attempts>=6 OR q.enqueued_at+interval '23 hours'<=claim_time THEN
        UPDATE canteiro_meta.work_quality_mail_queue SET final=true,lease_id=NULL,lease_until=NULL
        WHERE (tenant_id,dispatch_id)=(q.tenant_id,q.dispatch_id);
        INSERT INTO canteiro.work_quality_delivery_attempts (tenant_id,dispatch_id,attempt,event)
        VALUES (q.tenant_id,q.dispatch_id,q.attempts,'expired');
        PERFORM set_config('canteiro.tenant_id',prev,true);
        RETURN;
    END IF;
    UPDATE canteiro_meta.work_quality_mail_queue
    SET attempts=q.attempts+1,lease_id=new_lease,lease_until=claim_time+interval '40 seconds'
    WHERE (tenant_id,dispatch_id)=(q.tenant_id,q.dispatch_id);
    INSERT INTO canteiro.work_quality_delivery_attempts (tenant_id,dispatch_id,attempt,event)
    VALUES (q.tenant_id,q.dispatch_id,q.attempts+1,'started');
    PERFORM set_config('canteiro.tenant_id',prev,true);
    RETURN QUERY SELECT q.tenant_id,q.dispatch_id,new_lease;
END $$;

CREATE FUNCTION canteiro_meta.work_quality_mail_ready(p_tenant UUID,p_dispatch UUID,p_lease UUID)
RETURNS BOOLEAN LANGUAGE sql SECURITY DEFINER SET search_path=pg_catalog,pg_temp SET row_security=on AS $$
    SELECT EXISTS(SELECT 1 FROM canteiro_meta.work_quality_mail_queue q
    WHERE (q.tenant_id,q.dispatch_id,q.lease_id)=(p_tenant,p_dispatch,p_lease)
      AND NOT q.final AND q.lease_until>clock_timestamp()
      AND q.enqueued_at+interval '23 hours'>clock_timestamp())
$$;

CREATE FUNCTION canteiro_meta.finish_work_quality_mail(p_tenant UUID,p_dispatch UUID,p_lease UUID,p_event TEXT,p_receipt TEXT)
RETURNS BOOLEAN LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,pg_temp SET row_security=on AS $$
DECLARE
    q canteiro_meta.work_quality_mail_queue%ROWTYPE;
    prev TEXT := COALESCE(current_setting('canteiro.tenant_id',true),'');
BEGIN
    IF p_event IS NULL OR p_event NOT IN ('provider_accepted','unconfirmed','cancelled')
      OR (p_event='provider_accepted') IS DISTINCT FROM (p_receipt IS NOT NULL) THEN RETURN false; END IF;
    SELECT * INTO q FROM canteiro_meta.work_quality_mail_queue
    WHERE (tenant_id,dispatch_id,lease_id)=(p_tenant,p_dispatch,p_lease)
      AND NOT final AND lease_until>clock_timestamp() FOR UPDATE;
    IF NOT FOUND THEN RETURN false; END IF;
    PERFORM set_config('canteiro.tenant_id',p_tenant::TEXT,true);
    INSERT INTO canteiro.work_quality_delivery_attempts (tenant_id,dispatch_id,attempt,event,provider_receipt)
    VALUES (p_tenant,p_dispatch,q.attempts,p_event,p_receipt);
    UPDATE canteiro_meta.work_quality_mail_queue
    SET final=(p_event<>'unconfirmed'),lease_id=NULL,lease_until=NULL,
        ready_at=clock_timestamp()+q.attempts*interval '15 seconds'
    WHERE (tenant_id,dispatch_id)=(p_tenant,p_dispatch);
    PERFORM set_config('canteiro.tenant_id',prev,true);
    RETURN true;
END $$;
REVOKE ALL ON FUNCTION canteiro_meta.claim_work_quality_mail(), canteiro_meta.work_quality_mail_ready(UUID,UUID,UUID),
    canteiro_meta.finish_work_quality_mail(UUID,UUID,UUID,TEXT,TEXT) FROM PUBLIC;
