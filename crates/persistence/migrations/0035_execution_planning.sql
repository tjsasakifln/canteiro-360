-- As versões de planejamento não alteram o instrumento nem liberam execução.
CREATE TABLE canteiro.contract_global_plans (
    tenant_id UUID NOT NULL,
    contract_kind TEXT GENERATED ALWAYS AS ('contract'::TEXT) STORED,
    contract_id UUID NOT NULL,
    contract_scope_id UUID GENERATED ALWAYS AS (contract_id) STORED,
    version BIGINT NOT NULL CHECK (version BETWEEN 1 AND 2147483647),
    contract_version BIGINT NOT NULL,
    actor_id UUID NOT NULL,
    reason TEXT NOT NULL CHECK (char_length(btrim(reason)) BETWEEN 2 AND 500),
    payload JSONB NOT NULL CHECK (jsonb_typeof(payload)='object' AND octet_length(payload::TEXT)<=80000000),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,contract_id,version),
    FOREIGN KEY (tenant_id,contract_kind,contract_scope_id,contract_id,contract_version)
      REFERENCES canteiro.commercial_versions(tenant_id,kind,scope_id,id,version),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id)
);

CREATE TABLE canteiro.contract_execution_schedules (
    tenant_id UUID NOT NULL,
    contract_kind TEXT GENERATED ALWAYS AS ('contract'::TEXT) STORED,
    contract_id UUID NOT NULL,
    contract_scope_id UUID GENERATED ALWAYS AS (contract_id) STORED,
    version BIGINT NOT NULL CHECK (version BETWEEN 0 AND 2147483647),
    contract_version BIGINT NOT NULL,
    global_plan_version BIGINT,
    starts_on DATE NOT NULL,
    ends_on DATE NOT NULL,
    effective_on DATE NOT NULL,
    extension_document UUID,
    extension_version BIGINT,
    extension_sha256 TEXT,
    actor_id UUID NOT NULL,
    reason TEXT NOT NULL CHECK (char_length(btrim(reason)) BETWEEN 2 AND 500),
    payload JSONB NOT NULL CHECK (jsonb_typeof(payload)='object' AND octet_length(payload::TEXT)<=80000000),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,contract_id,version),
    FOREIGN KEY (tenant_id,contract_kind,contract_scope_id,contract_id,contract_version)
      REFERENCES canteiro.commercial_versions(tenant_id,kind,scope_id,id,version),
    FOREIGN KEY (tenant_id,contract_id,global_plan_version)
      REFERENCES canteiro.contract_global_plans(tenant_id,contract_id,version),
    FOREIGN KEY (tenant_id,extension_document,extension_version,extension_sha256)
      REFERENCES canteiro.document_versions(tenant_id,document_id,version,sha256),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id),
    CHECK (starts_on<ends_on AND effective_on<=ends_on AND (version<>0 OR effective_on=starts_on)),
    CHECK (
        (extension_document IS NULL AND extension_version IS NULL AND extension_sha256 IS NULL)
        OR (extension_document IS NOT NULL AND extension_version IS NOT NULL AND extension_sha256 IS NOT NULL AND version>0)
    )
);

CREATE TABLE canteiro.contract_execution_schedule_approvals (
    tenant_id UUID NOT NULL,
    contract_id UUID NOT NULL,
    version BIGINT NOT NULL,
    actor_id UUID NOT NULL,
    reason TEXT NOT NULL CHECK (char_length(btrim(reason)) BETWEEN 2 AND 500),
    approved_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,contract_id,version),
    FOREIGN KEY (tenant_id,contract_id,version)
      REFERENCES canteiro.contract_execution_schedules(tenant_id,contract_id,version),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id)
);

CREATE TABLE canteiro.contract_planning_operations (
    tenant_id UUID NOT NULL,
    contract_id UUID NOT NULL,
    operation_key UUID NOT NULL,
    actor_id UUID NOT NULL,
    fingerprint BYTEA NOT NULL CHECK (octet_length(fingerprint)=32),
    version BIGINT NOT NULL CHECK (version>=0),
    PRIMARY KEY (tenant_id,contract_id,operation_key),
    FOREIGN KEY (tenant_id,contract_id) REFERENCES canteiro.access_scopes(tenant_id,id),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id)
);

DO $$ DECLARE table_name TEXT; BEGIN
    FOREACH table_name IN ARRAY ARRAY[
      'contract_global_plans','contract_execution_schedules',
      'contract_execution_schedule_approvals','contract_planning_operations'
    ] LOOP
        EXECUTE format('ALTER TABLE canteiro.%I ENABLE ROW LEVEL SECURITY',table_name);
        EXECUTE format('ALTER TABLE canteiro.%I FORCE ROW LEVEL SECURITY',table_name);
        EXECUTE format('CREATE POLICY tenant_read ON canteiro.%I FOR SELECT USING
           (tenant_id=NULLIF(current_setting(''canteiro.tenant_id'',true),'''')::UUID)',table_name);
        EXECUTE format('CREATE POLICY actor_insert ON canteiro.%I FOR INSERT WITH CHECK
           (tenant_id=NULLIF(current_setting(''canteiro.tenant_id'',true),'''')::UUID
           AND actor_id=NULLIF(current_setting(''canteiro.actor_id'',true),'''')::UUID)',table_name);
        EXECUTE format('REVOKE ALL ON canteiro.%I FROM PUBLIC',table_name);
        EXECUTE format('CREATE TRIGGER immutable_planning_history BEFORE UPDATE OR DELETE OR TRUNCATE ON canteiro.%I
            FOR EACH STATEMENT EXECUTE FUNCTION canteiro.reject_history_rewrite()',table_name);
    END LOOP;
END $$;

CREATE FUNCTION canteiro.contract_planning_version_guard() RETURNS trigger
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE current_contract BIGINT;
DECLARE contract_payload JSONB;
DECLARE previous_version BIGINT;
DECLARE preceding_approval DATE;
DECLARE preceding_approval_version BIGINT;
BEGIN
    SELECT r.current_version,v.payload INTO current_contract,contract_payload
    FROM canteiro.commercial_records r JOIN canteiro.commercial_versions v
      ON (r.tenant_id,r.kind,r.scope_id,r.id,r.current_version)=(v.tenant_id,v.kind,v.scope_id,v.id,v.version)
    WHERE (r.tenant_id,r.kind,r.scope_id,r.id)=(NEW.tenant_id,'contract',NEW.contract_id,NEW.contract_id)
    FOR UPDATE OF r;
    IF current_contract IS DISTINCT FROM NEW.contract_version
        OR COALESCE(contract_payload#>'{contract,formalization}', 'null'::JSONB)='null'::JSONB THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Use a revisão vigente de um contrato formalizado.';
    END IF;
    IF TG_TABLE_NAME='contract_global_plans' THEN
        SELECT max(p.version) INTO previous_version FROM canteiro.contract_global_plans p
        WHERE (p.tenant_id,p.contract_id)=(NEW.tenant_id,NEW.contract_id);
        IF NEW.version<>COALESCE(previous_version,0)+1
            OR contract_payload#>>'{contract,draft,regime}' IS DISTINCT FROM 'global_price' THEN
            RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Confira o regime global e a versão proposta.';
        END IF;
    ELSE
        SELECT max(s.version) INTO previous_version FROM canteiro.contract_execution_schedules s
        WHERE (s.tenant_id,s.contract_id)=(NEW.tenant_id,NEW.contract_id);
        SELECT s.effective_on,s.version INTO preceding_approval,preceding_approval_version
        FROM canteiro.contract_execution_schedules s
        JOIN canteiro.contract_execution_schedule_approvals a USING(tenant_id,contract_id,version)
        WHERE (s.tenant_id,s.contract_id)=(NEW.tenant_id,NEW.contract_id)
        ORDER BY s.version DESC LIMIT 1;
        IF NEW.version<>COALESCE(previous_version,-1)+1
            OR (NEW.version>0 AND (preceding_approval IS NULL
                OR (preceding_approval_version>0 AND NEW.effective_on<preceding_approval)))
            OR (NEW.global_plan_version IS NOT NULL) IS DISTINCT FROM
                (contract_payload#>>'{contract,draft,regime}'='global_price')
            OR NEW.payload->>'starts_on' IS DISTINCT FROM to_char(NEW.starts_on,'YYYY-MM-DD')
            OR NEW.payload->>'ends_on' IS DISTINCT FROM to_char(NEW.ends_on,'YYYY-MM-DD')
            OR NEW.payload->>'effective_on' IS DISTINCT FROM to_char(NEW.effective_on,'YYYY-MM-DD')
            OR NEW.payload#>>'{extension,document_id}' IS DISTINCT FROM NEW.extension_document::TEXT
            OR NEW.payload#>>'{extension,document_version}' IS DISTINCT FROM NEW.extension_version::TEXT
            OR NEW.payload#>>'{extension,sha256}' IS DISTINCT FROM NEW.extension_sha256
            OR (NEW.extension_document IS NOT NULL AND NOT EXISTS (
                SELECT 1 FROM canteiro.document_versions v
                JOIN canteiro.documents d ON (d.tenant_id,d.id)=(v.tenant_id,v.document_id)
                WHERE (v.tenant_id,d.scope_id,v.document_id,v.version,v.sha256) =
                    (NEW.tenant_id,NEW.contract_id,NEW.extension_document,NEW.extension_version,NEW.extension_sha256)
                  AND v.content_type='application/pdf' AND v.category IN ('contractual','evidence')
            )) THEN
            RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Confira a vigência, a decomposição e a versão do cronograma.';
        END IF;
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.contract_planning_version_guard() FROM PUBLIC;
CREATE TRIGGER sequence_global_plan BEFORE INSERT ON canteiro.contract_global_plans
    FOR EACH ROW EXECUTE FUNCTION canteiro.contract_planning_version_guard();
CREATE TRIGGER sequence_execution_schedule BEFORE INSERT ON canteiro.contract_execution_schedules
    FOR EACH ROW EXECUTE FUNCTION canteiro.contract_planning_version_guard();

CREATE FUNCTION canteiro.contract_schedule_approval_guard() RETURNS trigger
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE proposer UUID;
DECLARE revision BIGINT;
DECLARE plan_version BIGINT;
BEGIN
    PERFORM 1 FROM canteiro.commercial_records r
    WHERE (r.tenant_id,r.kind,r.id)=(NEW.tenant_id,'contract',NEW.contract_id) FOR UPDATE;
    SELECT s.version,s.actor_id,s.global_plan_version INTO revision,proposer,plan_version
    FROM canteiro.contract_execution_schedules s
    WHERE (s.tenant_id,s.contract_id)=(NEW.tenant_id,NEW.contract_id)
    ORDER BY s.version DESC LIMIT 1;
    IF revision IS DISTINCT FROM NEW.version OR proposer IS NOT DISTINCT FROM NEW.actor_id
        OR (NEW.version>0 AND plan_version IS NOT NULL AND plan_version IS DISTINCT FROM (
            SELECT max(p.version) FROM canteiro.contract_global_plans p
            WHERE (p.tenant_id,p.contract_id)=(NEW.tenant_id,NEW.contract_id)
        )) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Outra pessoa autorizada deve aprovar a versão vigente e sua decomposição.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.contract_schedule_approval_guard() FROM PUBLIC;
CREATE TRIGGER current_schedule_approval BEFORE INSERT ON canteiro.contract_execution_schedule_approvals
    FOR EACH ROW EXECUTE FUNCTION canteiro.contract_schedule_approval_guard();
