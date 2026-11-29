-- CT-10, RT-01/02, MED09/10/11 e OP18. A conferência não altera a medição.
CREATE TABLE canteiro.measurement_commission_versions (
    tenant_id UUID NOT NULL,
    contract_id UUID NOT NULL,
    work_id UUID NOT NULL,
    version BIGINT NOT NULL CHECK (version>0),
    actor_id UUID NOT NULL,
    operation_key UUID NOT NULL,
    fingerprint BYTEA NOT NULL CHECK (octet_length(fingerprint)=32),
    reason TEXT NOT NULL CHECK (char_length(btrim(reason)) BETWEEN 2 AND 500),
    payload JSONB NOT NULL CHECK (jsonb_typeof(payload)='object' AND octet_length(payload::TEXT)<=16000),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,contract_id,work_id,version),
    UNIQUE (tenant_id,operation_key),
    FOREIGN KEY (tenant_id,contract_id,work_id)
        REFERENCES canteiro.contract_start_order_works(tenant_id,contract_id,work_id),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id)
);

CREATE TABLE canteiro.measurement_review_events (
    tenant_id UUID NOT NULL,
    contract_id UUID NOT NULL,
    work_id UUID NOT NULL,
    measurement_id UUID NOT NULL,
    measurement_version BIGINT NOT NULL CHECK (measurement_version>0),
    version BIGINT NOT NULL CHECK (version>0),
    commission_version BIGINT NOT NULL,
    actor_id UUID NOT NULL,
    operation_key UUID NOT NULL,
    fingerprint BYTEA NOT NULL CHECK (octet_length(fingerprint)=32),
    action TEXT NOT NULL CHECK (action IN ('evaluate','attach_photo','propose_exception','approve_exception','return','validate')),
    state TEXT NOT NULL CHECK (state IN ('open','returned','validated')),
    diary_id UUID,
    diary_version BIGINT,
    document_id UUID,
    document_version BIGINT,
    document_sha256 TEXT,
    payload JSONB NOT NULL CHECK (jsonb_typeof(payload)='object' AND octet_length(payload::TEXT)<=16000),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,contract_id,work_id,measurement_id,measurement_version,version),
    UNIQUE (tenant_id,operation_key),
    FOREIGN KEY (tenant_id,contract_id,work_id,measurement_id,measurement_version)
        REFERENCES canteiro.measurement_versions(tenant_id,contract_id,work_id,id,version),
    FOREIGN KEY (tenant_id,contract_id,work_id,commission_version)
        REFERENCES canteiro.measurement_commission_versions(tenant_id,contract_id,work_id,version),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id),
    FOREIGN KEY (tenant_id,work_id,contract_id,diary_id,diary_version)
        REFERENCES canteiro.work_diary_versions(tenant_id,work_id,contract_id,diary_id,version),
    FOREIGN KEY (tenant_id,diary_id,diary_version,document_id)
        REFERENCES canteiro.work_diary_photo_links(tenant_id,diary_id,version,document_id),
    FOREIGN KEY (tenant_id,document_id,document_version,document_sha256)
        REFERENCES canteiro.document_versions(tenant_id,document_id,version,sha256),
    CHECK ((action='return')=(state='returned') AND (action='validate')=(state='validated')),
    CHECK ((action='attach_photo' AND diary_id IS NOT NULL AND diary_version>0 AND diary_version IS NOT NULL)
           OR (action<>'attach_photo' AND diary_id IS NULL AND diary_version IS NULL)),
    CHECK ((action IN ('attach_photo','propose_exception') AND document_id IS NOT NULL
             AND document_version IS NOT NULL AND document_version>0 AND document_sha256 IS NOT NULL)
           OR (action NOT IN ('attach_photo','propose_exception') AND document_id IS NULL
               AND document_version IS NULL AND document_sha256 IS NULL))
);

DO $$ DECLARE relation TEXT; BEGIN
    FOREACH relation IN ARRAY ARRAY['measurement_commission_versions','measurement_review_events'] LOOP
        EXECUTE format('ALTER TABLE canteiro.%I ENABLE ROW LEVEL SECURITY',relation);
        EXECUTE format('ALTER TABLE canteiro.%I FORCE ROW LEVEL SECURITY',relation);
        EXECUTE format('CREATE POLICY tenant_isolation ON canteiro.%I USING
            (tenant_id=NULLIF(current_setting(''canteiro.tenant_id'',true),'''')::UUID) WITH CHECK
            (tenant_id=NULLIF(current_setting(''canteiro.tenant_id'',true),'''')::UUID)',relation);
        EXECUTE format('CREATE POLICY review_author ON canteiro.%I AS RESTRICTIVE FOR INSERT
            WITH CHECK (actor_id=NULLIF(current_setting(''canteiro.actor_id'',true),'''')::UUID)',relation);
        EXECUTE format('REVOKE ALL ON canteiro.%I FROM PUBLIC',relation);
        EXECUTE format('CREATE TRIGGER review_immutable BEFORE UPDATE OR DELETE OR TRUNCATE ON canteiro.%I
            FOR EACH STATEMENT EXECUTE FUNCTION canteiro.reject_history_rewrite()',relation);
    END LOOP;
END $$;

CREATE FUNCTION canteiro.measurement_review_event_guard() RETURNS trigger
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE
    preceding BIGINT;
    state_before TEXT;
BEGIN
    SELECT version,state INTO preceding,state_before
    FROM canteiro.measurement_review_events
    WHERE (tenant_id,contract_id,work_id,measurement_id,measurement_version)=
          (NEW.tenant_id,NEW.contract_id,NEW.work_id,NEW.measurement_id,NEW.measurement_version)
    ORDER BY version DESC LIMIT 1;
    IF NEW.version<>COALESCE(preceding,0)+1 OR COALESCE(state_before,'open')<>'open' OR NOT EXISTS (
        SELECT 1 FROM canteiro.measurement_records h
        JOIN canteiro.measurement_versions v ON
            (v.tenant_id,v.contract_id,v.work_id,v.id,v.version)=(h.tenant_id,h.contract_id,h.work_id,h.id,h.current_version)
        WHERE (v.tenant_id,v.contract_id,v.work_id,v.id,v.version)=
              (NEW.tenant_id,NEW.contract_id,NEW.work_id,NEW.measurement_id,NEW.measurement_version)
          AND v.state='draft' AND v.calculation IS NOT NULL
    ) OR NEW.commission_version IS DISTINCT FROM (
        SELECT max(c.version) FROM canteiro.measurement_commission_versions c
        WHERE (c.tenant_id,c.contract_id,c.work_id)=(NEW.tenant_id,NEW.contract_id,NEW.work_id)
    ) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Confira a revisão atual da medição e da comissão.';
    END IF;
    IF NEW.action='attach_photo' AND NOT EXISTS (
        SELECT 1 FROM canteiro.work_diary_photo_links p
        JOIN canteiro.work_diary_versions d USING(tenant_id,work_id,contract_id,diary_id,version)
        WHERE (p.tenant_id,p.contract_id,p.work_id,p.diary_id,p.version,p.document_id,p.document_version,p.original_sha256)=
            (NEW.tenant_id,NEW.contract_id,NEW.work_id,NEW.diary_id,NEW.diary_version,NEW.document_id,NEW.document_version,NEW.document_sha256)
          AND d.state='confirmed'
    ) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='A foto deve pertencer à revisão confirmada do diário da obra.';
    END IF;
    IF NEW.action='propose_exception' AND NOT EXISTS (
        SELECT 1 FROM canteiro.documents d
        JOIN canteiro.document_versions v ON (v.tenant_id,v.document_id)=(d.tenant_id,d.id)
        WHERE (v.tenant_id,v.document_id,v.version,v.sha256)=(NEW.tenant_id,NEW.document_id,NEW.document_version,NEW.document_sha256)
          AND d.scope_id IN (NEW.work_id,NEW.contract_id)
          AND v.content_type='application/pdf' AND v.category IN ('technical','contractual','evidence')
          AND canteiro.quote_attachment_visible(d.tenant_id,d.id)
    ) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Anexe um documento técnico na obra ou no próprio contrato.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.measurement_review_event_guard() FROM PUBLIC;
CREATE TRIGGER measurement_review_event_guard BEFORE INSERT ON canteiro.measurement_review_events
    FOR EACH ROW EXECUTE FUNCTION canteiro.measurement_review_event_guard();

CREATE FUNCTION canteiro.measurement_commission_version_guard() RETURNS trigger
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    IF NEW.version<>COALESCE((SELECT max(c.version) FROM canteiro.measurement_commission_versions c
        WHERE (c.tenant_id,c.contract_id,c.work_id)=(NEW.tenant_id,NEW.contract_id,NEW.work_id)),0)+1 THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Confira a versão mais recente da comissão.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.measurement_commission_version_guard() FROM PUBLIC;
CREATE TRIGGER measurement_commission_version_guard BEFORE INSERT ON canteiro.measurement_commission_versions
    FOR EACH ROW EXECUTE FUNCTION canteiro.measurement_commission_version_guard();
