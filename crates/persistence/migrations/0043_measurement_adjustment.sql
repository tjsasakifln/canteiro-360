-- RJ-01, RJ-03, RJ-05, MED07. Entradas e decisões conservam a origem exata.
CREATE TABLE canteiro.measurement_adjustment_events (
    tenant_id UUID NOT NULL,
    contract_id UUID NOT NULL,
    work_id UUID NOT NULL,
    revision BIGINT NOT NULL CHECK (revision BETWEEN 1 AND 2147483647),
    contract_version BIGINT NOT NULL,
    measurement_id UUID,
    measurement_version BIGINT,
    review_version BIGINT,
    related_revision BIGINT,
    event TEXT NOT NULL CHECK (event IN ('service_series','observation','allocation','propose','approve','complement')),
    actor_id UUID NOT NULL,
    operation_key UUID NOT NULL,
    fingerprint BYTEA NOT NULL CHECK (octet_length(fingerprint)=32),
    reason TEXT NOT NULL CHECK (char_length(btrim(reason)) BETWEEN 2 AND 500),
    document_id UUID NOT NULL,
    document_version BIGINT NOT NULL,
    document_sha256 TEXT NOT NULL,
    payload JSONB NOT NULL CHECK (jsonb_typeof(payload)='object' AND octet_length(payload::TEXT)<=100000),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,contract_id,work_id,revision),
    UNIQUE (tenant_id,operation_key),
    FOREIGN KEY (tenant_id,contract_id,work_id)
        REFERENCES canteiro.contract_start_order_works(tenant_id,contract_id,work_id),
    FOREIGN KEY (tenant_id,contract_id,work_id,measurement_id,measurement_version)
        REFERENCES canteiro.measurement_versions(tenant_id,contract_id,work_id,id,version),
    FOREIGN KEY (tenant_id,contract_id,work_id,measurement_id,measurement_version,review_version)
        REFERENCES canteiro.measurement_review_events(tenant_id,contract_id,work_id,measurement_id,measurement_version,version),
    FOREIGN KEY (tenant_id,contract_id,work_id,related_revision)
        REFERENCES canteiro.measurement_adjustment_events(tenant_id,contract_id,work_id,revision),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id),
    FOREIGN KEY (tenant_id,document_id,document_version,document_sha256)
        REFERENCES canteiro.document_versions(tenant_id,document_id,version,sha256),
    CHECK ((measurement_id IS NULL) = (measurement_version IS NULL)),
    CHECK ((measurement_id IS NOT NULL) = (event IN ('allocation','propose','approve','complement'))),
    CHECK ((review_version IS NOT NULL) = (event IN ('allocation','propose','approve'))),
    CHECK ((related_revision IS NOT NULL) = (event='approve')),
    CHECK (payload->>'event' IS NOT DISTINCT FROM event)
);
CREATE UNIQUE INDEX measurement_adjustment_single_approval
    ON canteiro.measurement_adjustment_events (tenant_id,contract_id,work_id,related_revision)
    WHERE event='approve';
CREATE UNIQUE INDEX measurement_adjustment_single_complement
    ON canteiro.measurement_adjustment_events (tenant_id,contract_id,work_id,measurement_id,measurement_version)
    WHERE event='complement';

ALTER TABLE canteiro.measurement_adjustment_events ENABLE ROW LEVEL SECURITY;
ALTER TABLE canteiro.measurement_adjustment_events FORCE ROW LEVEL SECURITY;
CREATE POLICY adjustment_tenant ON canteiro.measurement_adjustment_events
    USING (tenant_id=NULLIF(current_setting('canteiro.tenant_id',true),'')::UUID)
    WITH CHECK (tenant_id=NULLIF(current_setting('canteiro.tenant_id',true),'')::UUID);
CREATE POLICY adjustment_author ON canteiro.measurement_adjustment_events AS RESTRICTIVE FOR INSERT
    WITH CHECK (actor_id=NULLIF(current_setting('canteiro.actor_id',true),'')::UUID);
REVOKE ALL ON canteiro.measurement_adjustment_events FROM PUBLIC;
CREATE TRIGGER adjustment_immutable BEFORE UPDATE OR DELETE OR TRUNCATE ON canteiro.measurement_adjustment_events
    FOR EACH STATEMENT EXECUTE FUNCTION canteiro.reject_history_rewrite();

CREATE FUNCTION canteiro.measurement_adjustment_event_guard() RETURNS trigger
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE
    last_revision BIGINT;
    prior canteiro.measurement_adjustment_events;
BEGIN
    PERFORM canteiro.measurement_chain_lock(NEW.tenant_id,NEW.contract_id,NEW.work_id);
    SELECT max(revision) INTO last_revision FROM canteiro.measurement_adjustment_events
      WHERE (tenant_id,contract_id,work_id)=(NEW.tenant_id,NEW.contract_id,NEW.work_id);
    IF NEW.revision<>COALESCE(last_revision,0)+1 OR NEW.contract_version IS DISTINCT FROM (
        SELECT contract_version FROM canteiro.contract_start_orders
        WHERE (tenant_id,contract_id)=(NEW.tenant_id,NEW.contract_id)
    ) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Confira a referência assinada e a versão mais recente do reajuste.';
    END IF;

    IF NOT EXISTS (
        SELECT 1 FROM canteiro.documents d JOIN canteiro.document_versions v ON
           (v.tenant_id,v.document_id)=(d.tenant_id,d.id)
        WHERE (v.tenant_id,v.document_id,v.version,v.sha256)=
              (NEW.tenant_id,NEW.document_id,NEW.document_version,NEW.document_sha256)
          AND d.scope_id IN (NEW.work_id,NEW.contract_id)
          AND v.category IN ('technical','contractual','evidence') AND v.content_type='application/pdf'
          AND canteiro.quote_attachment_visible(d.tenant_id,d.id)
    ) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Use a revisão comprovada de um PDF da obra ou do contrato.';
    END IF;

    IF NEW.event='service_series' AND EXISTS (
        SELECT 1 FROM canteiro.measurement_versions v
        WHERE (v.tenant_id,v.contract_id,v.work_id)=(NEW.tenant_id,NEW.contract_id,NEW.work_id)
          AND v.kind='financial'
    ) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Os parâmetros estão congelados desde a primeira capa financeira.';
    END IF;

    IF NEW.measurement_id IS NOT NULL AND NOT EXISTS (
        SELECT 1 FROM canteiro.measurement_records h
        JOIN canteiro.measurement_versions v ON
           (v.tenant_id,v.contract_id,v.work_id,v.id,v.version)=(h.tenant_id,h.contract_id,h.work_id,h.id,h.current_version)
        WHERE (v.tenant_id,v.contract_id,v.work_id,v.id,v.version)=
             (NEW.tenant_id,NEW.contract_id,NEW.work_id,NEW.measurement_id,NEW.measurement_version)
          AND v.kind='financial' AND v.calculation IS NOT NULL
          AND v.state=CASE WHEN NEW.event='complement' THEN 'definitive' ELSE 'draft' END
    ) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='O reajuste deve usar a revisão vigente e elegível da medição.';
    END IF;

    IF NEW.review_version IS NOT NULL AND NOT EXISTS (
        SELECT 1 FROM canteiro.measurement_technical_positions
        WHERE (tenant_id,contract_id,work_id,measurement_id,measurement_version,review_version)=
           (NEW.tenant_id,NEW.contract_id,NEW.work_id,NEW.measurement_id,NEW.measurement_version,NEW.review_version)
    ) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Confirme a revisão técnica exata antes desta operação.';
    END IF;

    IF NEW.event='approve' THEN
        SELECT * INTO prior FROM canteiro.measurement_adjustment_events
         WHERE (tenant_id,contract_id,work_id,revision)=
               (NEW.tenant_id,NEW.contract_id,NEW.work_id,NEW.related_revision);
        IF prior.event IS DISTINCT FROM 'propose' OR prior.actor_id=NEW.actor_id OR
           (prior.measurement_id,prior.measurement_version,prior.review_version,
               prior.document_id,prior.document_version,prior.document_sha256) IS DISTINCT FROM
           (NEW.measurement_id,NEW.measurement_version,NEW.review_version,
               NEW.document_id,NEW.document_version,NEW.document_sha256) THEN
            RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Uma pessoa diferente deve aprovar a proposta exata.';
        END IF;
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.measurement_adjustment_event_guard() FROM PUBLIC;
CREATE TRIGGER adjustment_event_guard BEFORE INSERT ON canteiro.measurement_adjustment_events
    FOR EACH ROW EXECUTE FUNCTION canteiro.measurement_adjustment_event_guard();
