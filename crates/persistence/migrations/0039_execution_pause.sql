-- PA-01 e PA-02. Ordens, conferência e aplicação ficam em um histórico separado
-- do instrumento comercial. Nenhuma alteração financeira ou de vigência ocorre aqui.
CREATE TABLE canteiro.execution_pause_events (
    tenant_id UUID NOT NULL,
    contract_id UUID NOT NULL,
    pause_id UUID NOT NULL,
    version BIGINT NOT NULL CHECK (version>0),
    work_id UUID,
    action TEXT NOT NULL CHECK (action IN ('pause','resume','propose','approve','apply')),
    starts_on DATE NOT NULL,
    restarts_on DATE,
    actor_id UUID NOT NULL,
    operation_key UUID NOT NULL,
    fingerprint BYTEA NOT NULL CHECK (octet_length(fingerprint)=32),
    payload JSONB NOT NULL CHECK (jsonb_typeof(payload)='object' AND octet_length(payload::TEXT)<=180000),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, contract_id, pause_id, version),
    UNIQUE (tenant_id, operation_key),
    FOREIGN KEY (tenant_id, contract_id) REFERENCES canteiro.contract_start_orders(tenant_id,contract_id),
    FOREIGN KEY (tenant_id, contract_id, work_id) REFERENCES canteiro.contract_start_order_works(tenant_id,contract_id,work_id),
    FOREIGN KEY (tenant_id, actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id),
    CHECK (restarts_on IS NULL OR restarts_on>=starts_on),
    CHECK ((action='pause')=(restarts_on IS NULL)),
    CHECK (COALESCE((payload#>>'{pause,physical_percent}')::NUMERIC BETWEEN 0 AND 100,FALSE))
);
CREATE INDEX execution_pause_applied ON canteiro.execution_pause_events(tenant_id,contract_id,work_id)
    WHERE action='apply';

CREATE TABLE canteiro.execution_pause_facts (
    tenant_id UUID NOT NULL,
    contract_id UUID NOT NULL,
    work_id UUID NOT NULL,
    pause_id UUID NOT NULL,
    pause_version BIGINT NOT NULL,
    happened_on DATE NOT NULL,
    actor_id UUID NOT NULL,
    operation_key UUID NOT NULL,
    fingerprint BYTEA NOT NULL CHECK (octet_length(fingerprint)=32),
    description TEXT NOT NULL CHECK (char_length(btrim(description)) BETWEEN 2 AND 1500),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, operation_key),
    FOREIGN KEY (tenant_id, contract_id, pause_id, pause_version)
        REFERENCES canteiro.execution_pause_events(tenant_id,contract_id,pause_id,version),
    FOREIGN KEY (tenant_id, contract_id, work_id) REFERENCES canteiro.contract_start_order_works(tenant_id,contract_id,work_id),
    FOREIGN KEY (tenant_id, actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id)
);
CREATE INDEX execution_pause_facts_scope ON canteiro.execution_pause_facts(tenant_id,contract_id,work_id,happened_on DESC);

DO $$ DECLARE t TEXT; BEGIN
    FOREACH t IN ARRAY ARRAY['execution_pause_events','execution_pause_facts'] LOOP
        EXECUTE format('ALTER TABLE canteiro.%I ENABLE ROW LEVEL SECURITY',t);
        EXECUTE format('ALTER TABLE canteiro.%I FORCE ROW LEVEL SECURITY',t);
        EXECUTE format('CREATE POLICY pause_read ON canteiro.%I FOR SELECT USING
            (tenant_id=NULLIF(current_setting(''canteiro.tenant_id'',true),'''')::UUID)',t);
        EXECUTE format('CREATE POLICY pause_write ON canteiro.%I FOR INSERT WITH CHECK
            (tenant_id=NULLIF(current_setting(''canteiro.tenant_id'',true),'''')::UUID
            AND actor_id=NULLIF(current_setting(''canteiro.actor_id'',true),'''')::UUID)',t);
        EXECUTE format('REVOKE ALL ON canteiro.%I FROM PUBLIC',t);
        EXECUTE format('CREATE TRIGGER pause_append_only BEFORE UPDATE OR DELETE OR TRUNCATE
            ON canteiro.%I FOR EACH STATEMENT EXECUTE FUNCTION canteiro.reject_history_rewrite()',t);
    END LOOP;
END $$;

CREATE FUNCTION canteiro.execution_pause_event_guard() RETURNS trigger
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE prior canteiro.execution_pause_events%ROWTYPE;
BEGIN
    PERFORM pg_advisory_xact_lock(hashtextextended(NEW.tenant_id::text||'/'||NEW.contract_id::text||'/pause',0));
    SELECT e.* INTO prior FROM canteiro.execution_pause_events e
      WHERE (e.tenant_id,e.contract_id,e.pause_id)=(NEW.tenant_id,NEW.contract_id,NEW.pause_id)
      ORDER BY version DESC LIMIT 1;
    IF NOT FOUND THEN
        IF NEW.version<>1 OR NEW.action<>'pause' THEN
            RAISE EXCEPTION USING ERRCODE='23514', MESSAGE='A primeira revisão precisa registrar a ordem de paralisação.';
        END IF;
        IF EXISTS (
            SELECT 1 FROM (
                SELECT DISTINCT ON (e.pause_id) e.work_id,e.starts_on,e.restarts_on
                FROM canteiro.execution_pause_events e
                WHERE (e.tenant_id,e.contract_id)=(NEW.tenant_id,NEW.contract_id)
                ORDER BY e.pause_id,e.version DESC
            ) active
            WHERE (NEW.work_id IS NULL OR active.work_id IS NULL OR active.work_id=NEW.work_id)
              AND daterange(active.starts_on,active.restarts_on,'[)') && daterange(NEW.starts_on,NULL,'[)')
        ) THEN
            RAISE EXCEPTION USING ERRCODE='23514', MESSAGE='A paralisação coincide com outra ordem da mesma frente.';
        END IF;
    ELSIF NEW.version<>prior.version+1
        OR NEW.work_id IS DISTINCT FROM prior.work_id OR NEW.starts_on<>prior.starts_on
        OR NEW.payload->'pause' IS DISTINCT FROM prior.payload->'pause'
        OR (NEW.action<>'resume' AND (
            NEW.restarts_on IS DISTINCT FROM prior.restarts_on
            OR NEW.payload->'resume' IS DISTINCT FROM prior.payload->'resume'
        ))
        OR NOT (
            (NEW.action='resume' AND prior.action='pause') OR
            (NEW.action='propose' AND prior.action IN ('resume','propose','approve')) OR
            (NEW.action='approve' AND prior.action='propose' AND NEW.actor_id<>prior.actor_id
                AND (NEW.payload->'adjustment') - 'approved_by' - 'approval_reason'
                    = (prior.payload->'adjustment') - 'approved_by' - 'approval_reason'
                AND NEW.payload#>>'{adjustment,approved_by}'=NEW.actor_id::TEXT) OR
            (NEW.action='apply' AND prior.action='approve' AND NEW.actor_id<>prior.actor_id
                AND (NEW.payload->'adjustment') - 'applied_by' = (prior.payload->'adjustment') - 'applied_by'
                AND NEW.payload#>>'{adjustment,applied_by}'=NEW.actor_id::TEXT)
        )
    THEN
        RAISE EXCEPTION USING ERRCODE='23514', MESSAGE='Confira a versão e a etapa atual da ordem.';
    END IF;
    IF NEW.action='apply' AND NOT EXISTS (
           SELECT 1 FROM canteiro.contract_start_orders o
           JOIN canteiro.commercial_versions v
             ON (v.tenant_id,v.kind,v.scope_id,v.id,v.version)=
                (o.tenant_id,'contract',o.contract_id,o.contract_id,o.contract_version)
           WHERE (o.tenant_id,o.contract_id)=(NEW.tenant_id,NEW.contract_id)
             AND NEW.restarts_on>NEW.starts_on
             AND (NEW.payload#>>'{adjustment,memory,after}')::date <=
                 (v.payload#>>'{contract,draft,dates,valid_to}')::date
        ) THEN
            RAISE EXCEPTION USING ERRCODE='23514', MESSAGE='O ajuste exige memória válida e não pode estender a vigência.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.execution_pause_event_guard() FROM PUBLIC;
CREATE TRIGGER execution_pause_event_guard BEFORE INSERT ON canteiro.execution_pause_events
    FOR EACH ROW EXECUTE FUNCTION canteiro.execution_pause_event_guard();

CREATE FUNCTION canteiro.execution_pause_fact_guard() RETURNS trigger
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM canteiro.execution_pause_events e
        WHERE (e.tenant_id,e.contract_id,e.pause_id,e.version)
              =(NEW.tenant_id,NEW.contract_id,NEW.pause_id,NEW.pause_version)
          AND (e.work_id IS NULL OR e.work_id=NEW.work_id)
          AND daterange(e.starts_on,e.restarts_on,'[)') @> NEW.happened_on
          AND e.version=(SELECT max(x.version) FROM canteiro.execution_pause_events x
              WHERE (x.tenant_id,x.contract_id,x.pause_id)=(e.tenant_id,e.contract_id,e.pause_id))
    ) THEN
        RAISE EXCEPTION USING ERRCODE='23514', MESSAGE='Registre a ocorrência na frente e no intervalo suspenso corretos.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.execution_pause_fact_guard() FROM PUBLIC;
CREATE TRIGGER execution_pause_fact_guard BEFORE INSERT ON canteiro.execution_pause_facts
    FOR EACH ROW EXECUTE FUNCTION canteiro.execution_pause_fact_guard();

-- A mesma janela rege Diário e Medições. As funções são do invocador,
-- sem exceção ao isolamento da empresa.
CREATE FUNCTION canteiro.execution_period_blocked(tenant UUID, contract UUID, work UUID, starts DATE, ends DATE)
RETURNS boolean LANGUAGE sql STABLE SET search_path=pg_catalog,pg_temp AS $$
    SELECT starts<=ends AND EXISTS (
        SELECT 1 FROM (
            SELECT DISTINCT ON (p.pause_id) p.starts_on,p.restarts_on
            FROM canteiro.execution_pause_events p
            WHERE p.tenant_id=tenant AND p.contract_id=contract AND (p.work_id IS NULL OR p.work_id=work)
            ORDER BY p.pause_id,p.version DESC
        ) p WHERE p.starts_on<=ends
            AND (p.restarts_on IS NULL OR (p.restarts_on>p.starts_on AND p.restarts_on>starts))
    )
$$;
CREATE FUNCTION canteiro.execution_window_end(tenant UUID, contract UUID, work UUID)
RETURNS date LANGUAGE sql STABLE SET search_path=pg_catalog,pg_temp AS $$
    SELECT o.ends_on+COALESCE((SELECT SUM(p.restarts_on-p.starts_on)
        FROM canteiro.execution_pause_events p
        WHERE p.tenant_id=tenant AND p.contract_id=contract AND (p.work_id IS NULL OR p.work_id=work)
        AND p.action='apply'),0)::INTEGER
    FROM canteiro.contract_start_orders o
    JOIN canteiro.contract_start_order_works w USING(tenant_id,contract_id)
    WHERE w.tenant_id=tenant AND w.contract_id=contract AND w.work_id=work
$$;
REVOKE ALL ON FUNCTION canteiro.execution_period_blocked(UUID,UUID,UUID,DATE,DATE) FROM PUBLIC;
REVOKE ALL ON FUNCTION canteiro.execution_window_end(UUID,UUID,UUID) FROM PUBLIC;
