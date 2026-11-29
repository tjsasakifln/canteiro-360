-- Autorizar início é um ato próprio. Não ampliar os vínculos existentes.
ALTER TABLE canteiro.access_grants DROP CONSTRAINT access_grants_actions_check;
ALTER TABLE canteiro.access_grants ADD CONSTRAINT access_grants_actions_check CHECK (
    cardinality(actions) BETWEEN 1 AND 18 AND actions <@ ARRAY[
        'view','edit_budget','review_budget','record_execution','review_measurement','propose_change',
        'approve_budget','approve_change','authorize_payment','record_payment','technical_accept',
        'edit_contract_record','manage_portfolio','edit_project','approve_project_scope',
        'manage_technical_obligations','approve_technical_exception','authorize_contract_start'
    ]::TEXT[]
    AND (NOT ('edit_contract_record'=ANY(actions)) OR role='manager')
    AND (NOT ('manage_portfolio'=ANY(actions)) OR role='manager')
    AND (NOT ('edit_project'=ANY(actions)) OR role IN ('manager','technical_responsible'))
    AND (NOT ('manage_technical_obligations'=ANY(actions)) OR role IN ('manager','technical_responsible'))
    AND (NOT ('approve_project_scope'=ANY(actions)) OR role='approver')
    AND (NOT ('approve_technical_exception'=ANY(actions)) OR role='approver')
    AND (NOT ('authorize_contract_start'=ANY(actions)) OR role='approver')
);

ALTER TABLE canteiro.user_notices DROP CONSTRAINT user_notices_kind_check;
ALTER TABLE canteiro.user_notices ADD CONSTRAINT user_notices_kind_check CHECK (
    kind IN ('technical_obligation','invitation','approval','deadline','assigned_task','contract_start')
);

CREATE TABLE canteiro.contract_start_orders (
    tenant_id UUID NOT NULL,
    contract_id UUID NOT NULL,
    contract_kind TEXT GENERATED ALWAYS AS ('contract'::TEXT) STORED,
    contract_scope_id UUID GENERATED ALWAYS AS (contract_id) STORED,
    contract_version BIGINT NOT NULL,
    schedule_version BIGINT NOT NULL,
    actor_id UUID NOT NULL,
    operation_key UUID NOT NULL,
    fingerprint BYTEA NOT NULL CHECK (octet_length(fingerprint)=32),
    order_number TEXT NOT NULL CHECK (char_length(btrim(order_number)) BETWEEN 1 AND 80),
    issued_on DATE NOT NULL,
    starts_on DATE NOT NULL,
    ends_on DATE NOT NULL,
    document_id UUID NOT NULL,
    document_version BIGINT NOT NULL,
    document_sha256 TEXT NOT NULL,
    payload JSONB NOT NULL CHECK (jsonb_typeof(payload)='object' AND octet_length(payload::TEXT)<=4000000),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,contract_id),
    UNIQUE (tenant_id,operation_key),
    FOREIGN KEY (tenant_id,contract_kind,contract_scope_id,contract_id,contract_version)
        REFERENCES canteiro.commercial_versions(tenant_id,kind,scope_id,id,version),
    FOREIGN KEY (tenant_id,contract_id,schedule_version)
        REFERENCES canteiro.contract_execution_schedule_approvals(tenant_id,contract_id,version),
    FOREIGN KEY (tenant_id,document_id,contract_scope_id)
        REFERENCES canteiro.documents(tenant_id,id,scope_id),
    FOREIGN KEY (tenant_id,document_id,document_version,document_sha256)
        REFERENCES canteiro.document_versions(tenant_id,document_id,version,sha256),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id),
    CHECK (issued_on<=starts_on AND starts_on<ends_on)
);
CREATE TABLE canteiro.contract_start_order_works (
    tenant_id UUID NOT NULL,
    contract_id UUID NOT NULL,
    work_id UUID NOT NULL,
    PRIMARY KEY (tenant_id,contract_id,work_id),
    FOREIGN KEY (tenant_id,contract_id) REFERENCES canteiro.contract_start_orders(tenant_id,contract_id),
    FOREIGN KEY (tenant_id,work_id,contract_id)
        REFERENCES canteiro.portfolio_contract_links(tenant_id,work_id,contract_id)
);
CREATE INDEX contract_start_order_works_by_work
    ON canteiro.contract_start_order_works(tenant_id,work_id,contract_id);

DO $$ DECLARE item TEXT; BEGIN
    FOREACH item IN ARRAY ARRAY['contract_start_orders','contract_start_order_works'] LOOP
        EXECUTE format('ALTER TABLE canteiro.%I ENABLE ROW LEVEL SECURITY',item);
        EXECUTE format('ALTER TABLE canteiro.%I FORCE ROW LEVEL SECURITY',item);
        EXECUTE format('CREATE POLICY tenant_read ON canteiro.%I FOR SELECT USING
            (tenant_id=NULLIF(current_setting(''canteiro.tenant_id'',true),'''')::UUID)',item);
        EXECUTE format('REVOKE ALL ON canteiro.%I FROM PUBLIC',item);
        EXECUTE format('CREATE TRIGGER immutable_order BEFORE UPDATE OR DELETE OR TRUNCATE ON canteiro.%I
            FOR EACH STATEMENT EXECUTE FUNCTION canteiro.reject_history_rewrite()',item);
    END LOOP;
END $$;
CREATE POLICY scoped_order_insert ON canteiro.contract_start_orders FOR INSERT
    WITH CHECK (
        tenant_id=NULLIF(current_setting('canteiro.tenant_id',true),'')::UUID
        AND actor_id=NULLIF(current_setting('canteiro.actor_id',true),'')::UUID
    );
CREATE POLICY scoped_order_work_insert ON canteiro.contract_start_order_works FOR INSERT
    WITH CHECK (
        tenant_id=NULLIF(current_setting('canteiro.tenant_id',true),'')::UUID
        AND EXISTS (SELECT 1 FROM canteiro.contract_start_orders o
            WHERE (o.tenant_id,o.contract_id)=(contract_start_order_works.tenant_id,contract_start_order_works.contract_id)
              AND o.actor_id=NULLIF(current_setting('canteiro.actor_id',true),'')::UUID
              AND o.payload->'works' @> jsonb_build_array(jsonb_build_object('work',jsonb_build_object('id',contract_start_order_works.work_id)))
        )
    );
CREATE FUNCTION canteiro.contract_start_order_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM canteiro.commercial_records r
        JOIN canteiro.commercial_versions v
          ON (v.tenant_id,v.kind,v.scope_id,v.id,v.version)=(r.tenant_id,r.kind,r.scope_id,r.id,r.current_version)
        JOIN canteiro.contract_execution_schedules s
          ON (s.tenant_id,s.contract_id,s.version)=(r.tenant_id,r.id,NEW.schedule_version)
        JOIN canteiro.document_versions d
          ON (d.tenant_id,d.document_id,d.version,d.sha256)=
             (NEW.tenant_id,NEW.document_id,NEW.document_version,NEW.document_sha256)
        WHERE (r.tenant_id,r.kind,r.scope_id,r.id,r.current_version)=
              (NEW.tenant_id,'contract',NEW.contract_id,NEW.contract_id,NEW.contract_version)
          AND v.payload#>'{contract,formalization}' IS NOT NULL
          AND jsonb_typeof(v.payload#>'{contract,formalization}')='object'
          AND NEW.issued_on>=(v.payload#>>'{contract,draft,dates,valid_from}')::DATE
          AND NEW.ends_on<=(v.payload#>>'{contract,draft,dates,valid_to}')::DATE
          AND NEW.issued_on>=(v.payload#>>'{contract,draft,dates,signed_on}')::DATE
          AND (NEW.starts_on,NEW.ends_on)=(s.starts_on,s.ends_on)
          AND s.effective_on<=NEW.starts_on
          AND NOT EXISTS (
              SELECT 1 FROM canteiro.contract_execution_schedules candidate
              JOIN canteiro.contract_execution_schedule_approvals approval USING(tenant_id,contract_id,version)
              WHERE (candidate.tenant_id,candidate.contract_id)=(s.tenant_id,s.contract_id)
                AND candidate.effective_on<=NEW.starts_on
                AND candidate.version>s.version
          )
          AND d.category IN ('contractual','evidence') AND d.content_type='application/pdf'
          AND NOT EXISTS (
              SELECT 1 FROM jsonb_array_elements(v.payload#>'{contract,draft,documents}') AS links(j)
              LEFT JOIN canteiro.document_versions original
                 ON (original.tenant_id,original.document_id,original.version)=
                    (NEW.tenant_id,(links.j#>>'{document,id}')::UUID,(links.j->>'version')::BIGINT)
              WHERE links.j->>'kind'='instrument'
                AND ((links.j#>>'{document,id}')::UUID=NEW.document_id OR original.sha256=NEW.document_sha256)
          )
    ) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='A ordem exige instrumento, cronograma e documento compatíveis.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.contract_start_order_guard() FROM PUBLIC;
CREATE TRIGGER contract_start_order_guard BEFORE INSERT ON canteiro.contract_start_orders
    FOR EACH ROW EXECUTE FUNCTION canteiro.contract_start_order_guard();

-- Uma publicação pode avisar outras contas, sem conceder ao autor leitura da
-- caixa alheia. O evento precisa pertencer à ordem recém-autorizada pelo ator.
CREATE POLICY contract_start_notice_evidence ON canteiro.user_notices AS RESTRICTIVE FOR INSERT
    WITH CHECK (kind<>'contract_start' OR (
        essential AND state='pending' AND attempts=0 AND scope_id=target_id
        AND EXISTS (SELECT 1 FROM canteiro.contract_start_orders o
            WHERE (o.tenant_id,o.contract_id,o.operation_key,o.starts_on)=
                  (user_notices.tenant_id,user_notices.scope_id,user_notices.event_id,user_notices.due_on)
              AND o.actor_id=NULLIF(current_setting('canteiro.actor_id',true),'')::UUID)
    ));
