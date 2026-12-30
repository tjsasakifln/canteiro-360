-- MF-03, SUP01 a SUP06, RJ-04 e OP26. Pedido imutável, decisão integral por
-- alçada independente e efeito gravado na mesma transação da aprovação.
CREATE TABLE canteiro.authorized_requests (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN (
        'suppression','suppression_annulment','suppression_restore','adjustment_correction',
        'commitment','advance','retention_release','credit')),
    action TEXT NOT NULL CHECK (action IN ('approve_measurement','authorize_payment')),
    scope_id UUID NOT NULL,
    contract_id UUID,
    work_id UUID,
    measurement_id UUID,
    measurement_version BIGINT,
    related_id UUID,
    amount NUMERIC(26,2) NOT NULL CHECK (amount>=0 AND amount<'Infinity'::NUMERIC),
    policy_version BIGINT NOT NULL CHECK (policy_version>0),
    threshold NUMERIC(26,2) NOT NULL CHECK (threshold>=0),
    approvals_required SMALLINT NOT NULL CHECK (approvals_required BETWEEN 1 AND 2),
    conflicted UUID[] NOT NULL,
    document_id UUID,
    document_version BIGINT,
    document_sha256 TEXT,
    actor_id UUID NOT NULL,
    operation_key UUID NOT NULL,
    fingerprint BYTEA NOT NULL CHECK (octet_length(fingerprint)=32),
    reason TEXT NOT NULL CHECK (char_length(btrim(reason)) BETWEEN 2 AND 500),
    payload JSONB NOT NULL CHECK (jsonb_typeof(payload)='object' AND octet_length(payload::TEXT)<=8000000),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,id),
    UNIQUE (tenant_id,operation_key),
    FOREIGN KEY (tenant_id,scope_id) REFERENCES canteiro.access_scopes(tenant_id,id),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id),
    FOREIGN KEY (tenant_id,related_id) REFERENCES canteiro.authorized_requests(tenant_id,id),
    FOREIGN KEY (tenant_id,contract_id,work_id,measurement_id,measurement_version)
        REFERENCES canteiro.measurement_versions(tenant_id,contract_id,work_id,id,version),
    FOREIGN KEY (tenant_id,document_id,document_version,document_sha256)
        REFERENCES canteiro.document_versions(tenant_id,document_id,version,sha256),
    CHECK ((document_id IS NULL)=(document_version IS NULL) AND (document_id IS NULL)=(document_sha256 IS NULL)),
    CHECK ((kind IN ('suppression','suppression_annulment','suppression_restore','adjustment_correction'))
        =(action='approve_measurement')),
    CHECK (action<>'approve_measurement'
        OR (scope_id=work_id AND contract_id IS NOT NULL AND measurement_id IS NOT NULL AND measurement_version IS NOT NULL)),
    CHECK ((kind IN ('suppression_annulment','suppression_restore'))=(related_id IS NOT NULL)),
    CHECK (kind='commitment' OR contract_id IS NOT NULL)
);
CREATE INDEX authorized_requests_scope ON canteiro.authorized_requests(tenant_id,scope_id,recorded_at DESC);
CREATE INDEX authorized_requests_measurement ON canteiro.authorized_requests(tenant_id,contract_id,work_id,measurement_id);

CREATE TABLE canteiro.authorized_decisions (
    tenant_id UUID NOT NULL,
    request_id UUID NOT NULL,
    actor_id UUID NOT NULL,
    grant_id UUID,
    grant_version BIGINT,
    approved BOOLEAN NOT NULL,
    outcome TEXT NOT NULL CHECK (outcome IN ('pending','approved','rejected','withdrawn')),
    valid_approvals SMALLINT NOT NULL CHECK (valid_approvals BETWEEN 0 AND 2),
    operation_key UUID NOT NULL,
    fingerprint BYTEA NOT NULL CHECK (octet_length(fingerprint)=32),
    reason TEXT NOT NULL CHECK (char_length(btrim(reason)) BETWEEN 2 AND 500),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,request_id,actor_id),
    UNIQUE (tenant_id,operation_key),
    FOREIGN KEY (tenant_id,request_id) REFERENCES canteiro.authorized_requests(tenant_id,id),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id),
    FOREIGN KEY (tenant_id,grant_id) REFERENCES canteiro.access_grants(tenant_id,id),
    CHECK ((outcome='withdrawn')=(grant_id IS NULL) AND (grant_id IS NULL)=(grant_version IS NULL)),
    CHECK (approved=(outcome IN ('pending','approved')))
);
CREATE UNIQUE INDEX authorized_decision_final ON canteiro.authorized_decisions(tenant_id,request_id)
    WHERE outcome<>'pending';

DO $$ DECLARE t TEXT; BEGIN
    FOREACH t IN ARRAY ARRAY['authorized_requests','authorized_decisions'] LOOP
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

CREATE FUNCTION canteiro.request_outcome(tenant UUID, request UUID)
RETURNS TEXT LANGUAGE sql STABLE SET search_path=pg_catalog,pg_temp AS $$
    SELECT COALESCE((SELECT d.outcome FROM canteiro.authorized_decisions d
        WHERE d.tenant_id=tenant AND d.request_id=request AND d.outcome<>'pending'),'pending')
$$;
REVOKE ALL ON FUNCTION canteiro.request_outcome(UUID,UUID) FROM PUBLIC;

-- Lote aprovado e não anulado na mesma medição.
CREATE FUNCTION canteiro.suppression_active(tenant UUID, request UUID)
RETURNS BOOLEAN LANGUAGE sql STABLE SET search_path=pg_catalog,pg_temp AS $$
    SELECT EXISTS (SELECT 1 FROM canteiro.authorized_requests r
        WHERE r.tenant_id=tenant AND r.id=request AND r.kind IN ('suppression','suppression_restore')
          AND canteiro.request_outcome(r.tenant_id,r.id)='approved'
          AND NOT EXISTS (SELECT 1 FROM canteiro.authorized_requests a
              WHERE a.tenant_id=r.tenant_id AND a.related_id=r.id AND a.kind='suppression_annulment'
                AND canteiro.request_outcome(a.tenant_id,a.id)='approved'))
$$;
REVOKE ALL ON FUNCTION canteiro.suppression_active(UUID,UUID) FROM PUBLIC;

CREATE FUNCTION canteiro.authorized_request_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE original canteiro.authorized_requests%ROWTYPE;
DECLARE found_state TEXT;
BEGIN
    IF NOT EXISTS (SELECT 1 FROM canteiro.access_policies p
        WHERE (p.tenant_id,p.scope_id,p.action)=(NEW.tenant_id,NEW.scope_id,NEW.action)
          AND p.version=NEW.policy_version AND p.segregate_proposer AND p.threshold=NEW.threshold
          AND NEW.approvals_required=CASE WHEN NEW.amount>=p.threshold THEN p.approvals_above_threshold ELSE 1 END)
       OR NOT (NEW.actor_id=ANY(NEW.conflicted)) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='A regra de aprovação mudou ou não segrega quem propõe.';
    END IF;
    IF NEW.action='authorize_payment' THEN
        IF NEW.amount<=0 OR (NEW.contract_id IS NOT NULL AND NEW.scope_id<>NEW.contract_id) THEN
            RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Confira o valor e o contrato do pedido.';
        END IF;
        RETURN NEW;
    END IF;
    PERFORM canteiro.measurement_chain_lock(NEW.tenant_id,NEW.contract_id,NEW.work_id);
    SELECT v.state INTO found_state FROM canteiro.measurement_records r JOIN canteiro.measurement_versions v
      ON (v.tenant_id,v.contract_id,v.work_id,v.id,v.version)=
         (r.tenant_id,r.contract_id,r.work_id,r.id,r.current_version)
    WHERE (r.tenant_id,r.contract_id,r.work_id,r.id,r.current_version)=
          (NEW.tenant_id,NEW.contract_id,NEW.work_id,NEW.measurement_id,NEW.measurement_version);
    IF found_state IS DISTINCT FROM (CASE WHEN NEW.kind='adjustment_correction' THEN 'definitive' ELSE 'draft' END) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Use a revisão vigente da medição indicada.';
    END IF;
    IF EXISTS (SELECT 1 FROM canteiro.authorized_requests other
        WHERE (other.tenant_id,other.contract_id,other.work_id,other.measurement_id)=
              (NEW.tenant_id,NEW.contract_id,NEW.work_id,NEW.measurement_id)
          AND other.action='approve_measurement'
          AND canteiro.request_outcome(other.tenant_id,other.id)='pending') THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Há um pedido desta medição aguardando decisão.';
    END IF;
    IF NEW.kind IN ('suppression','suppression_restore') AND EXISTS (
        SELECT 1 FROM canteiro.authorized_requests lot
        WHERE (lot.tenant_id,lot.contract_id,lot.work_id,lot.measurement_id)=
              (NEW.tenant_id,NEW.contract_id,NEW.work_id,NEW.measurement_id)
          AND canteiro.suppression_active(lot.tenant_id,lot.id)) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Esta medição já tem uma correção aprovada. Anule-a antes de propor outra.';
    END IF;
    IF NEW.related_id IS NOT NULL THEN
        SELECT * INTO original FROM canteiro.authorized_requests o
        WHERE (o.tenant_id,o.id)=(NEW.tenant_id,NEW.related_id);
        IF NOT canteiro.suppression_active(original.tenant_id,original.id)
           OR (original.contract_id,original.work_id) IS DISTINCT FROM (NEW.contract_id,NEW.work_id)
           OR (NEW.kind='suppression_annulment' AND original.measurement_id<>NEW.measurement_id)
           OR (NEW.kind='suppression_restore' AND (original.kind<>'suppression'
               OR original.measurement_id=NEW.measurement_id
               OR EXISTS (SELECT 1 FROM canteiro.authorized_requests again
                   WHERE again.tenant_id=NEW.tenant_id AND again.related_id=NEW.related_id
                     AND again.kind='suppression_restore'
                     AND canteiro.suppression_active(again.tenant_id,again.id)))) THEN
            RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='A anulação precisa indicar uma supressão aprovada e ainda vigente.';
        END IF;
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.authorized_request_guard() FROM PUBLIC;
CREATE TRIGGER validate_authorized_request BEFORE INSERT ON canteiro.authorized_requests
    FOR EACH ROW EXECUTE FUNCTION canteiro.authorized_request_guard();

CREATE FUNCTION canteiro.authorized_decision_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE request canteiro.authorized_requests%ROWTYPE;
BEGIN
    PERFORM pg_advisory_xact_lock(hashtextextended(NEW.tenant_id::TEXT||NEW.request_id::TEXT,48));
    SELECT * INTO request FROM canteiro.authorized_requests r
    WHERE (r.tenant_id,r.id)=(NEW.tenant_id,NEW.request_id);
    IF canteiro.request_outcome(NEW.tenant_id,NEW.request_id)<>'pending' THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Este pedido já foi decidido.';
    END IF;
    IF NEW.outcome='withdrawn' THEN
        IF NEW.actor_id<>request.actor_id THEN
            RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Somente quem propôs pode retirar o pedido.';
        END IF;
        RETURN NEW;
    END IF;
    IF NOT EXISTS (
        SELECT 1 FROM canteiro.access_grants g
        JOIN canteiro.access_policies p ON (p.tenant_id,p.scope_id,p.action)=(g.tenant_id,g.scope_id,request.action)
        LEFT JOIN canteiro.access_grants o ON (o.tenant_id,o.id)=(g.tenant_id,g.source_grant_id)
        WHERE (g.tenant_id,g.id,g.user_id,g.scope_id,g.version)=
              (NEW.tenant_id,NEW.grant_id,NEW.actor_id,request.scope_id,NEW.grant_version)
          AND p.version=request.policy_version AND p.segregate_proposer
          AND request.action=ANY(g.actions) AND g.max_amount>=request.amount
          AND g.revoked_at IS NULL AND g.valid_from<=clock_timestamp()
          AND (g.valid_until IS NULL OR g.valid_until>clock_timestamp())
          AND NOT (NEW.actor_id=ANY(request.conflicted))
          AND NOT (COALESCE(o.user_id,g.user_id)=ANY(request.conflicted))
          AND (NEW.outcome<>'approved' OR NEW.valid_approvals>=request.approvals_required)
          AND (NEW.valid_approvals<2 OR EXISTS (
              SELECT 1 FROM canteiro.authorized_decisions d
              JOIN canteiro.access_grants og ON (og.tenant_id,og.id,og.version)=(d.tenant_id,d.grant_id,d.grant_version)
              LEFT JOIN canteiro.access_grants oo ON (oo.tenant_id,oo.id)=(og.tenant_id,og.source_grant_id)
              WHERE (d.tenant_id,d.request_id)=(NEW.tenant_id,NEW.request_id) AND d.outcome='pending'
                AND d.actor_id NOT IN (NEW.actor_id,COALESCE(o.user_id,g.user_id))
                AND COALESCE(oo.user_id,og.user_id) NOT IN (NEW.actor_id,COALESCE(o.user_id,g.user_id))))
    ) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='A alçada precisa ser independente, vigente e suficiente para o pedido.';
    END IF;
    IF NEW.outcome='approved' AND request.action='approve_measurement' THEN
        PERFORM canteiro.measurement_chain_lock(request.tenant_id,request.contract_id,request.work_id);
        IF NOT EXISTS (SELECT 1 FROM canteiro.measurement_records r JOIN canteiro.measurement_versions v
            ON (v.tenant_id,v.contract_id,v.work_id,v.id,v.version)=
               (r.tenant_id,r.contract_id,r.work_id,r.id,r.current_version)
            WHERE (r.tenant_id,r.contract_id,r.work_id,r.id)=
                  (request.tenant_id,request.contract_id,request.work_id,request.measurement_id)
              AND v.state=(CASE WHEN request.kind='adjustment_correction' THEN 'definitive' ELSE 'draft' END)) THEN
            RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='A medição mudou de situação. Retire o pedido e proponha outro.';
        END IF;
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.authorized_decision_guard() FROM PUBLIC;
CREATE TRIGGER validate_authorized_decision BEFORE INSERT ON canteiro.authorized_decisions
    FOR EACH ROW EXECUTE FUNCTION canteiro.authorized_decision_guard();

-- Consolidar com pedido pendente deixaria a decisão sem objeto.
CREATE FUNCTION canteiro.measurement_without_pending_request() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    IF EXISTS (SELECT 1 FROM canteiro.authorized_requests r
        WHERE (r.tenant_id,r.contract_id,r.work_id,r.measurement_id)=
              (NEW.tenant_id,NEW.contract_id,NEW.work_id,NEW.id)
          AND r.action='approve_measurement'
          AND (canteiro.request_outcome(r.tenant_id,r.id)='pending'
            OR (NEW.action IN ('discard','transfer_out') AND canteiro.suppression_active(r.tenant_id,r.id)))) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Decida ou anule a correção de execução vinculada antes de continuar.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.measurement_without_pending_request() FROM PUBLIC;
CREATE TRIGGER measurement_without_pending_request BEFORE INSERT ON canteiro.measurement_versions
    FOR EACH ROW WHEN (NEW.action IN ('definitive','reopen','discard','transfer_out'))
    EXECUTE FUNCTION canteiro.measurement_without_pending_request();

-- Uma publicação corrigida vale para cálculos futuros. Os reconhecimentos
-- anteriores continuam ligados à observação que usaram.
ALTER TABLE canteiro.measurement_adjustment_events DROP CONSTRAINT measurement_adjustment_events_event_check;
ALTER TABLE canteiro.measurement_adjustment_events ADD CONSTRAINT measurement_adjustment_events_event_check
    CHECK (event IN ('service_series','observation','revision','allocation','propose','approve','complement'));
