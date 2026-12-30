-- EN-01 e RC-04. Encerrar interrompe novas obrigações. Medições, aditivos,
-- títulos, retenções e documentos permanecem, e nenhum acerto é calculado.

-- Proteções comuns das tabelas privadas de histórico.
CREATE FUNCTION canteiro.protect_private_history(tables TEXT[]) RETURNS VOID
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE t TEXT;
BEGIN
    FOREACH t IN ARRAY tables LOOP
        EXECUTE format('ALTER TABLE canteiro.%I ENABLE ROW LEVEL SECURITY',t);
        EXECUTE format('ALTER TABLE canteiro.%I FORCE ROW LEVEL SECURITY',t);
        EXECUTE format('REVOKE ALL ON canteiro.%I FROM PUBLIC',t);
        EXECUTE format('CREATE POLICY tenant_read ON canteiro.%I FOR SELECT
            USING(tenant_id=NULLIF(current_setting(''canteiro.tenant_id'',true),'''')::UUID)',t);
        EXECUTE format('CREATE POLICY tenant_write ON canteiro.%I FOR INSERT
            WITH CHECK(tenant_id=NULLIF(current_setting(''canteiro.tenant_id'',true),'''')::UUID
             AND actor_id=NULLIF(current_setting(''canteiro.actor_id'',true),'''')::UUID)',t);
        EXECUTE format('CREATE TRIGGER protect_history BEFORE UPDATE OR DELETE OR TRUNCATE ON canteiro.%I
            FOR EACH STATEMENT EXECUTE FUNCTION canteiro.reject_history_rewrite()',t);
    END LOOP;
END $$;
REVOKE ALL ON FUNCTION canteiro.protect_private_history(TEXT[]) FROM PUBLIC;

CREATE TABLE canteiro.contract_closures (
    tenant_id UUID NOT NULL,
    contract_id UUID NOT NULL,
    version BIGINT NOT NULL CHECK (version BETWEEN 1 AND 200),
    id UUID NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('termination','expiry','cancellation','reinstatement')),
    form TEXT CHECK (form IN ('mutual','unilateral','judicial')),
    effective_on DATE NOT NULL,
    document_id UUID,
    document_version BIGINT,
    document_sha256 TEXT,
    actor_id UUID NOT NULL,
    operation_key UUID NOT NULL,
    fingerprint BYTEA NOT NULL CHECK (octet_length(fingerprint)=32),
    reason TEXT NOT NULL CHECK (char_length(btrim(reason)) BETWEEN 2 AND 500),
    payload JSONB NOT NULL CHECK (jsonb_typeof(payload)='object' AND octet_length(payload::TEXT)<=200000),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,contract_id,version),
    UNIQUE (tenant_id,id),
    UNIQUE (tenant_id,operation_key),
    FOREIGN KEY (tenant_id,contract_id) REFERENCES canteiro.access_scopes(tenant_id,id),
    FOREIGN KEY (tenant_id,document_id,document_version,document_sha256)
        REFERENCES canteiro.document_versions(tenant_id,document_id,version,sha256),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id),
    CHECK ((kind='termination')=(form IS NOT NULL)),
    CHECK (kind='cancellation' OR document_id IS NOT NULL),
    CHECK ((document_id IS NULL)=(document_version IS NULL) AND (document_id IS NULL)=(document_sha256 IS NULL))
);
SELECT canteiro.protect_private_history(ARRAY['contract_closures']);

-- Data do encerramento vigente, ou nulo enquanto o contrato aceita novos atos.
CREATE FUNCTION canteiro.contract_closed_on(tenant UUID, contract UUID) RETURNS DATE
LANGUAGE sql STABLE SET search_path=pg_catalog,pg_temp AS $$
    SELECT CASE WHEN c.kind<>'reinstatement' THEN c.effective_on END
    FROM canteiro.contract_closures c WHERE c.tenant_id=tenant AND c.contract_id=contract
    ORDER BY c.version DESC LIMIT 1
$$;
-- O encerramento espera os atos em curso, e os atos novos esperam por ele.
CREATE FUNCTION canteiro.contract_closure_lock(p_tenant UUID, p_contract UUID, p_exclusive BOOLEAN) RETURNS VOID
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE k BIGINT := hashtextextended(p_tenant::TEXT||p_contract::TEXT,54);
BEGIN
    IF p_exclusive AND p_tenant IS DISTINCT FROM NULLIF(current_setting('canteiro.tenant_id',true),'')::UUID THEN
        RAISE EXCEPTION USING ERRCODE='42501',MESSAGE='Selecione a empresa antes de continuar.';
    END IF;
    IF p_exclusive THEN
        PERFORM pg_advisory_xact_lock(k);
    ELSE
        PERFORM pg_advisory_xact_lock_shared(k);
    END IF;
END $$;
REVOKE ALL ON FUNCTION canteiro.contract_closed_on(UUID,UUID),
    canteiro.contract_closure_lock(UUID,UUID,BOOLEAN) FROM PUBLIC;

CREATE FUNCTION canteiro.contract_closure_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE prior canteiro.contract_closures%ROWTYPE;
DECLARE formalized BOOLEAN;
DECLARE started canteiro.contract_start_orders%ROWTYPE;
DECLARE revision BIGINT;
DECLARE closed BOOLEAN;
BEGIN
    PERFORM canteiro.contract_closure_lock(NEW.tenant_id,NEW.contract_id,true);
    SELECT * INTO prior FROM canteiro.contract_closures c
    WHERE (c.tenant_id,c.contract_id)=(NEW.tenant_id,NEW.contract_id) ORDER BY c.version DESC LIMIT 1;
    closed := prior.kind IS NOT NULL AND prior.kind<>'reinstatement';
    SELECT v.version,jsonb_typeof(v.payload#>'{contract,formalization}')='object' INTO revision,formalized
    FROM canteiro.commercial_records r JOIN canteiro.commercial_versions v
      ON (v.tenant_id,v.kind,v.scope_id,v.id,v.version)=(r.tenant_id,r.kind,r.scope_id,r.id,r.current_version)
    WHERE (r.tenant_id,r.kind,r.id)=(NEW.tenant_id,'contract',NEW.contract_id);
    SELECT * INTO started FROM canteiro.contract_start_orders o
    WHERE (o.tenant_id,o.contract_id)=(NEW.tenant_id,NEW.contract_id);
    IF formalized IS NULL OR NEW.version<>COALESCE(prior.version,0)+1
       OR NEW.effective_on>(clock_timestamp() AT TIME ZONE 'America/Sao_Paulo')::DATE
       OR (NEW.kind='reinstatement')<>closed THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Confira a situação do contrato, a versão e a data do ato.';
    END IF;
    IF NEW.document_id IS NOT NULL AND NOT EXISTS (
        SELECT 1 FROM canteiro.documents d JOIN canteiro.document_versions f
          ON (f.tenant_id,f.document_id)=(d.tenant_id,d.id)
        WHERE (f.tenant_id,f.document_id,f.version,f.sha256)=
              (NEW.tenant_id,NEW.document_id,NEW.document_version,NEW.document_sha256)
          AND d.scope_id=NEW.contract_id AND f.category IN ('contractual','evidence')
          AND f.content_type='application/pdf') THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='O ato precisa de um PDF guardado neste contrato.';
    END IF;
    IF NEW.kind='reinstatement' THEN
        IF NEW.effective_on<prior.effective_on THEN
            RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='O restabelecimento não pode anteceder o encerramento.';
        END IF;
        RETURN NEW;
    END IF;
    IF (NEW.kind='cancellation')=formalized
       OR (started.contract_id IS NOT NULL AND NEW.effective_on<started.starts_on)
       OR (NEW.kind='expiry' AND (NEW.effective_on IS DISTINCT FROM canteiro.contract_valid_until(NEW.tenant_id,NEW.contract_id,revision)
            OR NEW.effective_on>=(clock_timestamp() AT TIME ZONE 'America/Sao_Paulo')::DATE)) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='O tipo de encerramento não corresponde à situação e aos prazos do contrato.';
    END IF;
    IF EXISTS (SELECT 1 FROM canteiro.measurement_records r JOIN canteiro.measurement_versions v
          ON (v.tenant_id,v.contract_id,v.work_id,v.id,v.version)=(r.tenant_id,r.contract_id,r.work_id,r.id,r.current_version)
        WHERE (r.tenant_id,r.contract_id)=(NEW.tenant_id,NEW.contract_id)
          AND v.state<>'superseded' AND v.ends_on>NEW.effective_on)
       OR EXISTS (SELECT 1 FROM canteiro.work_diaries d
        WHERE (d.tenant_id,d.contract_id)=(NEW.tenant_id,NEW.contract_id) AND d.record_day>NEW.effective_on) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Há medição ou diário depois desta data. O encerramento não pode anteceder a execução registrada.';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER contract_closure_guard BEFORE INSERT ON canteiro.contract_closures
    FOR EACH ROW EXECUTE FUNCTION canteiro.contract_closure_guard();

-- Novos serviços, prazos e compromissos param. Regularização do que já foi
-- executado, créditos, retenções e baixas continuam.
CREATE FUNCTION canteiro.closed_contract_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE r JSONB := to_jsonb(NEW);
DECLARE contract UUID := COALESCE((r->>'contract_id')::UUID,(r->>'scope_id')::UUID);
DECLARE ended DATE;
DECLARE blocked BOOLEAN;
BEGIN
    IF contract IS NULL OR (TG_TABLE_NAME='commercial_versions' AND r->>'kind'<>'contract') THEN
        RETURN NEW;
    END IF;
    PERFORM canteiro.contract_closure_lock(NEW.tenant_id,contract,false);
    ended := canteiro.contract_closed_on(NEW.tenant_id,contract);
    IF ended IS NULL THEN
        RETURN NEW;
    END IF;
    blocked := CASE TG_TABLE_NAME
        WHEN 'measurement_versions' THEN r->>'state'<>'superseded' AND (r->>'ends_on')::DATE>ended
        WHEN 'work_diary_versions' THEN (r->>'record_day')::DATE>ended
        WHEN 'pre_amendment_versions' THEN r->>'state' NOT IN ('rejected','inactive')
        WHEN 'execution_pause_events' THEN r->>'action'<>'resume'
        WHEN 'authorized_requests' THEN r->>'kind' IN ('commitment','advance')
        WHEN 'portfolio_contract_links' THEN NOT EXISTS (SELECT 1 FROM canteiro.portfolio_contract_links l
            WHERE (l.tenant_id,l.contract_id,l.work_id)=(NEW.tenant_id,contract,(r->>'work_id')::UUID))
        ELSE true END;
    IF blocked THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Este contrato foi encerrado e não aceita novos serviços, prazos ou compromissos.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.contract_closure_guard(), canteiro.closed_contract_guard() FROM PUBLIC;
DO $$ DECLARE t TEXT; BEGIN
    FOREACH t IN ARRAY ARRAY['commercial_versions','contract_start_orders','contract_global_plans',
        'contract_execution_schedules','contract_amendments','pre_amendment_versions','execution_pause_events',
        'measurement_versions','work_diary_versions','authorized_requests','portfolio_contract_links'] LOOP
        EXECUTE format('CREATE TRIGGER closed_contract_guard BEFORE INSERT ON canteiro.%I
            FOR EACH ROW EXECUTE FUNCTION canteiro.closed_contract_guard()',t);
    END LOOP;
END $$;
