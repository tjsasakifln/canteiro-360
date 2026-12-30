-- MED08/14: a decisão da medição não reaproveita a autorização de um pagamento.
ALTER TABLE canteiro.access_grants DROP CONSTRAINT access_grants_actions_check;
ALTER TABLE canteiro.access_grants ADD CONSTRAINT access_grants_actions_check CHECK (
    cardinality(actions) BETWEEN 1 AND 19 AND actions <@ ARRAY[
        'view','edit_budget','review_budget','record_execution','review_measurement','propose_change',
        'approve_budget','approve_change','authorize_payment','record_payment','technical_accept',
        'edit_contract_record','manage_portfolio','edit_project','approve_project_scope',
        'manage_technical_obligations','approve_technical_exception','authorize_contract_start','approve_measurement'
    ]::TEXT[]
    AND (NOT ('edit_contract_record'=ANY(actions)) OR role='manager')
    AND (NOT ('manage_portfolio'=ANY(actions)) OR role='manager')
    AND (NOT ('edit_project'=ANY(actions)) OR role IN ('manager','technical_responsible'))
    AND (NOT ('manage_technical_obligations'=ANY(actions)) OR role IN ('manager','technical_responsible'))
    AND (NOT ('approve_project_scope'=ANY(actions)) OR role='approver')
    AND (NOT ('approve_technical_exception'=ANY(actions)) OR role='approver')
    AND (NOT ('authorize_contract_start'=ANY(actions)) OR role='approver')
    AND (NOT ('approve_measurement'=ANY(actions)) OR role='approver')
);
ALTER TABLE canteiro.access_policies DROP CONSTRAINT access_policies_action_check;
ALTER TABLE canteiro.access_policies ADD CONSTRAINT access_policies_action_check CHECK (
    action IN ('approve_budget','approve_change','authorize_payment','technical_accept',
               'approve_project_scope','approve_technical_exception','approve_measurement')
    AND (action<>'approve_measurement' OR segregate_proposer)
);

CREATE TABLE canteiro.measurement_finalizations (
    tenant_id UUID NOT NULL,
    contract_id UUID NOT NULL,
    work_id UUID NOT NULL,
    measurement_id UUID NOT NULL,
    definitive_version BIGINT NOT NULL,
    source_version BIGINT NOT NULL,
    review_version BIGINT NOT NULL,
    commission_version BIGINT NOT NULL,
    id UUID NOT NULL,
    actor_id UUID NOT NULL,
    policy_version BIGINT NOT NULL CHECK (policy_version>0),
    purpose TEXT NOT NULL CHECK (purpose IN ('partial','final')),
    base_amount NUMERIC(26,2) NOT NULL CHECK (base_amount>0 AND base_amount<'Infinity'::NUMERIC),
    total_amount NUMERIC(26,2) NOT NULL CHECK (total_amount>0 AND total_amount<'Infinity'::NUMERIC),
    payload JSONB NOT NULL CHECK (jsonb_typeof(payload)='object' AND octet_length(payload::TEXT)<=16000000),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,contract_id,work_id,measurement_id,definitive_version),
    UNIQUE (tenant_id,contract_id,work_id,measurement_id,definitive_version,id),
    UNIQUE (tenant_id,id),
    FOREIGN KEY (tenant_id,contract_id,work_id,measurement_id,definitive_version)
        REFERENCES canteiro.measurement_versions(tenant_id,contract_id,work_id,id,version),
    FOREIGN KEY (tenant_id,contract_id,work_id,measurement_id,source_version,review_version)
        REFERENCES canteiro.measurement_technical_positions(
            tenant_id,contract_id,work_id,measurement_id,measurement_version,review_version),
    FOREIGN KEY (tenant_id,contract_id,work_id,commission_version)
        REFERENCES canteiro.measurement_commission_versions(tenant_id,contract_id,work_id,version),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id),
    CHECK (source_version+1=definitive_version)
);

CREATE TABLE canteiro.measurement_final_decisions (
    tenant_id UUID NOT NULL,
    contract_id UUID NOT NULL,
    work_id UUID NOT NULL,
    measurement_id UUID NOT NULL,
    definitive_version BIGINT NOT NULL,
    finalization_id UUID NOT NULL,
    id UUID NOT NULL,
    actor_id UUID NOT NULL,
    grant_id UUID NOT NULL,
    grant_version BIGINT NOT NULL CHECK (grant_version>0),
    approved BOOLEAN NOT NULL,
    outcome TEXT NOT NULL CHECK (outcome IN ('pending','approved','rejected')),
    valid_approvals SMALLINT NOT NULL CHECK (valid_approvals BETWEEN 0 AND 2),
    reason TEXT NOT NULL CHECK (char_length(btrim(reason)) BETWEEN 2 AND 500),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,contract_id,work_id,measurement_id,definitive_version,actor_id),
    UNIQUE (tenant_id,contract_id,work_id,measurement_id,definitive_version,finalization_id,id),
    FOREIGN KEY (tenant_id,contract_id,work_id,measurement_id,definitive_version,finalization_id)
        REFERENCES canteiro.measurement_finalizations(tenant_id,contract_id,work_id,measurement_id,definitive_version,id),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id),
    FOREIGN KEY (tenant_id,grant_id) REFERENCES canteiro.access_grants(tenant_id,id),
    CHECK ((outcome='rejected')=NOT approved)
);

CREATE TABLE canteiro.measurement_final_releases (
    tenant_id UUID NOT NULL,
    contract_id UUID NOT NULL,
    work_id UUID NOT NULL,
    measurement_id UUID NOT NULL,
    definitive_version BIGINT NOT NULL,
    finalization_id UUID NOT NULL,
    decision_id UUID NOT NULL,
    id UUID NOT NULL,
    actor_id UUID NOT NULL,
    amount NUMERIC(26,2) NOT NULL CHECK (amount>0 AND amount<'Infinity'::NUMERIC),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,contract_id,work_id,measurement_id,definitive_version),
    UNIQUE (tenant_id,id),
    FOREIGN KEY (tenant_id,contract_id,work_id,measurement_id,definitive_version,finalization_id,decision_id)
        REFERENCES canteiro.measurement_final_decisions(
            tenant_id,contract_id,work_id,measurement_id,definitive_version,finalization_id,id),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id)
);

CREATE TABLE canteiro.measurement_final_operations (
    tenant_id UUID NOT NULL,
    contract_id UUID NOT NULL,
    work_id UUID NOT NULL,
    measurement_id UUID NOT NULL,
    definitive_version BIGINT NOT NULL,
    finalization_id UUID NOT NULL,
    operation_key UUID NOT NULL,
    actor_id UUID NOT NULL,
    fingerprint BYTEA NOT NULL CHECK (octet_length(fingerprint)=32),
    result JSONB NOT NULL CHECK (jsonb_typeof(result)='object' AND octet_length(result::TEXT)<=1000),
    PRIMARY KEY (tenant_id,operation_key),
    FOREIGN KEY (tenant_id,contract_id,work_id,measurement_id,definitive_version,finalization_id)
        REFERENCES canteiro.measurement_finalizations(tenant_id,contract_id,work_id,measurement_id,definitive_version,id),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id)
);

DO $$ DECLARE relation TEXT; BEGIN
    FOREACH relation IN ARRAY ARRAY[
        'measurement_finalizations','measurement_final_decisions','measurement_final_releases','measurement_final_operations'
    ] LOOP
        EXECUTE format('ALTER TABLE canteiro.%I ENABLE ROW LEVEL SECURITY',relation);
        EXECUTE format('ALTER TABLE canteiro.%I FORCE ROW LEVEL SECURITY',relation);
        EXECUTE format('CREATE POLICY finalization_tenant ON canteiro.%I USING
            (tenant_id=NULLIF(current_setting(''canteiro.tenant_id'',true),'''')::UUID) WITH CHECK
            (tenant_id=NULLIF(current_setting(''canteiro.tenant_id'',true),'''')::UUID)',relation);
        EXECUTE format('CREATE POLICY finalization_actor ON canteiro.%I AS RESTRICTIVE FOR INSERT WITH CHECK
            (actor_id=NULLIF(current_setting(''canteiro.actor_id'',true),'''')::UUID)',relation);
        EXECUTE format('REVOKE ALL ON canteiro.%I FROM PUBLIC',relation);
        EXECUTE format('CREATE TRIGGER finalization_immutable BEFORE UPDATE OR DELETE OR TRUNCATE ON canteiro.%I
            FOR EACH STATEMENT EXECUTE FUNCTION canteiro.reject_history_rewrite()',relation);
    END LOOP;
END $$;
CREATE POLICY own_finalization_operation ON canteiro.measurement_final_operations AS RESTRICTIVE FOR SELECT
    USING (actor_id=NULLIF(current_setting('canteiro.actor_id',true),'')::UUID);

CREATE FUNCTION canteiro.measurement_final_snapshot_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    PERFORM canteiro.measurement_chain_lock(NEW.tenant_id,NEW.contract_id,NEW.work_id);
    IF NOT EXISTS (
        SELECT 1 FROM canteiro.measurement_technical_positions t
        JOIN canteiro.measurement_review_events e ON
            (e.tenant_id,e.contract_id,e.work_id,e.measurement_id,e.measurement_version,e.version)=
            (t.tenant_id,t.contract_id,t.work_id,t.measurement_id,t.measurement_version,t.review_version)
        JOIN canteiro.measurement_records h ON
            (h.tenant_id,h.contract_id,h.work_id,h.id)=(t.tenant_id,t.contract_id,t.work_id,t.measurement_id)
        JOIN canteiro.measurement_versions d ON
            (d.tenant_id,d.contract_id,d.work_id,d.id,d.version)=(h.tenant_id,h.contract_id,h.work_id,h.id,h.current_version)
        JOIN canteiro.measurement_commission_versions c ON
            (c.tenant_id,c.contract_id,c.work_id,c.version)=(e.tenant_id,e.contract_id,e.work_id,e.commission_version)
        JOIN canteiro.access_policies p ON (p.tenant_id,p.scope_id,p.action)=(t.tenant_id,t.work_id,'approve_measurement')
        WHERE (t.tenant_id,t.contract_id,t.work_id,t.measurement_id,t.measurement_version,t.review_version)=
            (NEW.tenant_id,NEW.contract_id,NEW.work_id,NEW.measurement_id,NEW.source_version,NEW.review_version)
        AND (d.version,d.actor_id,d.purpose,d.state,d.action)=
            (NEW.definitive_version,NEW.actor_id,NEW.purpose,'definitive','definitive')
        AND e.action='validate' AND e.state='validated' AND e.commission_version=NEW.commission_version
        AND e.commission_version=(SELECT max(c.version) FROM canteiro.measurement_commission_versions c
            WHERE (c.tenant_id,c.contract_id,c.work_id)=(NEW.tenant_id,NEW.contract_id,NEW.work_id))
        AND NEW.payload->'position'=t.payload
        AND NEW.payload->'commission'=c.payload AND NEW.payload->'header'=d.payload
        AND (NEW.payload->>'position_as_of')::TIMESTAMPTZ=e.recorded_at
        AND (NEW.payload->>'recorded_at')::TIMESTAMPTZ=NEW.recorded_at
        AND jsonb_typeof(NEW.payload->'review_events')='array'
        AND (SELECT count(*) FROM canteiro.measurement_review_events item
            WHERE (item.tenant_id,item.contract_id,item.work_id,item.measurement_id,item.measurement_version)=
                (NEW.tenant_id,NEW.contract_id,NEW.work_id,NEW.measurement_id,NEW.source_version)
              AND EXISTS (SELECT 1 FROM jsonb_array_elements(NEW.payload->'review_events') source
                WHERE source->>'version'=item.version::TEXT
                  AND source->>'actor_id'=item.actor_id::TEXT
                  AND (source->>'recorded_at')::TIMESTAMPTZ=item.recorded_at
                  AND source->'event'=item.payload
              ))=NEW.review_version
        AND jsonb_array_length(NEW.payload->'review_events')=NEW.review_version
        AND (t.payload->>'total')::NUMERIC=NEW.base_amount
        AND (NEW.payload#>>'{totals,base}')::NUMERIC=NEW.base_amount
        AND (NEW.payload#>>'{totals,period}')::NUMERIC=NEW.total_amount
        AND NEW.base_amount+(NEW.payload#>>'{adjustment,amount}')::NUMERIC=NEW.total_amount
        AND (NEW.payload#>>'{totals,adjustment}')::NUMERIC=(NEW.payload#>>'{adjustment,amount}')::NUMERIC
        AND p.version=NEW.policy_version AND p.segregate_proposer
        AND (NEW.payload#>>'{authority,threshold}')::NUMERIC=p.threshold
        AND (NEW.payload#>>'{authority,approvals_above_threshold}')::SMALLINT=p.approvals_above_threshold
        AND NEW.payload->>'id'=NEW.id::TEXT
        AND NEW.payload#>>'{target,work}'=NEW.work_id::TEXT
        AND NEW.payload#>>'{target,contract}'=NEW.contract_id::TEXT
        AND NEW.payload#>>'{target,measurement}'=NEW.measurement_id::TEXT
        AND NEW.payload->>'source_version'=NEW.source_version::TEXT
        AND NEW.payload->>'definitive_version'=NEW.definitive_version::TEXT
        AND NEW.payload->>'review_version'=NEW.review_version::TEXT
        AND NEW.payload->>'commission_version'=NEW.commission_version::TEXT
        AND NEW.payload#>>'{authority,version}'=NEW.policy_version::TEXT
        AND NEW.payload->>'consolidator'=NEW.actor_id::TEXT
    ) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='A versão definitiva deve preservar a conferência, o reajuste e os valores exatos.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.measurement_final_snapshot_guard() FROM PUBLIC;
CREATE TRIGGER measurement_final_snapshot_guard BEFORE INSERT ON canteiro.measurement_finalizations
    FOR EACH ROW EXECUTE FUNCTION canteiro.measurement_final_snapshot_guard();

CREATE FUNCTION canteiro.measurement_exact_snapshot_required() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM canteiro.measurement_finalizations f
        WHERE (f.tenant_id,f.contract_id,f.work_id,f.measurement_id,f.definitive_version)=
            (NEW.tenant_id,NEW.contract_id,NEW.work_id,NEW.id,NEW.version)
    ) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='O cálculo financeiro não pode ser reconhecido sem sua posição técnica exata.';
    END IF;
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION canteiro.measurement_exact_snapshot_required() FROM PUBLIC;
CREATE CONSTRAINT TRIGGER measurement_exact_snapshot_required AFTER INSERT ON canteiro.measurement_versions
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW WHEN (NEW.state='definitive')
    EXECUTE FUNCTION canteiro.measurement_exact_snapshot_required();

CREATE FUNCTION canteiro.measurement_final_decision_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    PERFORM canteiro.measurement_chain_lock(NEW.tenant_id,NEW.contract_id,NEW.work_id);
    IF NOT EXISTS (
        SELECT 1 FROM canteiro.measurement_finalizations f
        JOIN canteiro.measurement_records h ON
            (h.tenant_id,h.contract_id,h.work_id,h.id,h.current_version)=
            (f.tenant_id,f.contract_id,f.work_id,f.measurement_id,f.definitive_version)
        JOIN canteiro.access_policies p ON (p.tenant_id,p.scope_id,p.action)=(f.tenant_id,f.work_id,'approve_measurement')
        JOIN canteiro.access_grants g ON (g.tenant_id,g.id,g.user_id,g.scope_id,g.version)=
            (f.tenant_id,NEW.grant_id,NEW.actor_id,f.work_id,NEW.grant_version)
        LEFT JOIN canteiro.access_grants original ON
            (original.tenant_id,original.id)=(g.tenant_id,g.source_grant_id)
        WHERE (f.tenant_id,f.contract_id,f.work_id,f.measurement_id,f.definitive_version,f.id)=
            (NEW.tenant_id,NEW.contract_id,NEW.work_id,NEW.measurement_id,NEW.definitive_version,NEW.finalization_id)
          AND p.version=f.policy_version AND p.segregate_proposer
          AND 'approve_measurement'=ANY(g.actions) AND g.max_amount>=f.total_amount
          AND g.revoked_at IS NULL AND g.valid_from<=clock_timestamp()
          AND (g.valid_until IS NULL OR g.valid_until>clock_timestamp())
          AND NEW.actor_id<>f.actor_id AND COALESCE(original.user_id,g.user_id)<>f.actor_id
          AND NOT (f.payload->'conflicted' ? NEW.actor_id::TEXT)
          AND NOT (f.payload->'conflicted' ? COALESCE(original.user_id,g.user_id)::TEXT)
          AND (NEW.outcome<>'approved' OR NEW.valid_approvals>=CASE
                 WHEN f.total_amount>p.threshold THEN p.approvals_above_threshold ELSE 1 END)
          AND (NEW.valid_approvals<2 OR EXISTS (
              SELECT 1 FROM canteiro.measurement_final_decisions previous
              JOIN canteiro.access_grants old_grant ON (old_grant.tenant_id,old_grant.id,old_grant.version)=
                  (previous.tenant_id,previous.grant_id,previous.grant_version)
              LEFT JOIN canteiro.access_grants old_original ON
                  (old_original.tenant_id,old_original.id)=(old_grant.tenant_id,old_grant.source_grant_id)
              WHERE (previous.tenant_id,previous.contract_id,previous.work_id,previous.measurement_id,previous.definitive_version)=
                  (f.tenant_id,f.contract_id,f.work_id,f.measurement_id,f.definitive_version)
              AND previous.approved AND previous.outcome='pending'
              AND previous.actor_id NOT IN (NEW.actor_id,COALESCE(original.user_id,g.user_id))
              AND COALESCE(old_original.user_id,old_grant.user_id) NOT IN (NEW.actor_id,COALESCE(original.user_id,g.user_id))
          ))
    ) OR EXISTS (
        SELECT 1 FROM canteiro.measurement_final_decisions d
        WHERE (d.tenant_id,d.contract_id,d.work_id,d.measurement_id,d.definitive_version)=
            (NEW.tenant_id,NEW.contract_id,NEW.work_id,NEW.measurement_id,NEW.definitive_version)
        AND d.outcome<>'pending'
    ) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='A alçada precisa ser independente e corresponder à versão e ao valor autorizados.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.measurement_final_decision_guard() FROM PUBLIC;
CREATE TRIGGER measurement_final_decision_guard BEFORE INSERT ON canteiro.measurement_final_decisions
    FOR EACH ROW EXECUTE FUNCTION canteiro.measurement_final_decision_guard();

CREATE FUNCTION canteiro.measurement_final_release_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    PERFORM canteiro.measurement_chain_lock(NEW.tenant_id,NEW.contract_id,NEW.work_id);
    IF NOT EXISTS (
        SELECT 1 FROM canteiro.measurement_finalizations f
        JOIN canteiro.measurement_final_decisions d USING
            (tenant_id,contract_id,work_id,measurement_id,definitive_version)
        JOIN canteiro.measurement_records h ON
            (h.tenant_id,h.contract_id,h.work_id,h.id,h.current_version)=
            (f.tenant_id,f.contract_id,f.work_id,f.measurement_id,f.definitive_version)
        WHERE (f.tenant_id,f.contract_id,f.work_id,f.measurement_id,f.definitive_version,f.id)=
            (NEW.tenant_id,NEW.contract_id,NEW.work_id,NEW.measurement_id,NEW.definitive_version,NEW.finalization_id)
          AND d.id=NEW.decision_id AND d.actor_id=NEW.actor_id AND d.outcome='approved'
          AND f.purpose='partial' AND NEW.amount=f.total_amount
    ) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Apenas a medição parcial aprovada nesta revisão pode liberar esta parcela.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.measurement_final_release_guard() FROM PUBLIC;
CREATE TRIGGER measurement_final_release_guard BEFORE INSERT ON canteiro.measurement_final_releases
    FOR EACH ROW EXECUTE FUNCTION canteiro.measurement_final_release_guard();

CREATE FUNCTION canteiro.measurement_approved_partial_requires_release() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    IF EXISTS (
        SELECT 1 FROM canteiro.measurement_finalizations f
        WHERE (f.tenant_id,f.contract_id,f.work_id,f.measurement_id,f.definitive_version,f.id)=
            (NEW.tenant_id,NEW.contract_id,NEW.work_id,NEW.measurement_id,NEW.definitive_version,NEW.finalization_id)
          AND f.purpose='partial'
    ) AND NOT EXISTS (
        SELECT 1 FROM canteiro.measurement_final_releases r
        WHERE (r.tenant_id,r.contract_id,r.work_id,r.measurement_id,r.definitive_version,r.decision_id)=
            (NEW.tenant_id,NEW.contract_id,NEW.work_id,NEW.measurement_id,NEW.definitive_version,NEW.id)
    ) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='A aprovação da medição parcial deve registrar sua parcela na mesma operação.';
    END IF;
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION canteiro.measurement_approved_partial_requires_release() FROM PUBLIC;
CREATE CONSTRAINT TRIGGER measurement_approved_partial_requires_release AFTER INSERT ON canteiro.measurement_final_decisions
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW WHEN (NEW.outcome='approved')
    EXECUTE FUNCTION canteiro.measurement_approved_partial_requires_release();

CREATE FUNCTION canteiro.measurement_reopen_without_release() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    PERFORM canteiro.measurement_chain_lock(NEW.tenant_id,NEW.contract_id,NEW.work_id);
    IF EXISTS (
        SELECT 1 FROM canteiro.measurement_final_releases r
        WHERE (r.tenant_id,r.contract_id,r.work_id,r.measurement_id)=(NEW.tenant_id,NEW.contract_id,NEW.work_id,NEW.id)
    ) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Há parcela liberada. A correção precisa preservar esta versão definitiva.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.measurement_reopen_without_release() FROM PUBLIC;
CREATE TRIGGER measurement_reopen_without_release BEFORE INSERT ON canteiro.measurement_versions
    FOR EACH ROW WHEN (NEW.action='reopen') EXECUTE FUNCTION canteiro.measurement_reopen_without_release();
