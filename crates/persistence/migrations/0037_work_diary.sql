-- OP16: originais de campo são verificados antes do vínculo e jamais regravados.
ALTER TABLE canteiro.document_versions
    DROP CONSTRAINT document_versions_content_type_check,
    ADD CONSTRAINT document_versions_content_type_check CHECK (content_type IN (
        'application/pdf','image/png','image/jpeg','text/plain; charset=utf-8','text/csv; charset=utf-8'
    )),
    DROP CONSTRAINT document_versions_category_check,
    ADD CONSTRAINT document_versions_category_check CHECK (category IN (
        'technical','contractual','budget','evidence','other','field_photo'
    ));

CREATE FUNCTION canteiro.work_diary_original_guard() RETURNS trigger
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    IF NEW.category='field_photo' AND (
        NEW.version<>1 OR NEW.content_type NOT IN ('image/jpeg','image/png')
        OR NOT EXISTS (
            SELECT 1 FROM canteiro.documents d
            JOIN canteiro.portfolio_works w ON (w.tenant_id,w.id)=(d.tenant_id,d.scope_id)
            WHERE (d.tenant_id,d.id)=(NEW.tenant_id,NEW.document_id)
        )
    ) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Envie um original fotográfico válido para a própria obra.';
    END IF;
    IF NEW.version>1 AND EXISTS (
        SELECT 1 FROM canteiro.document_versions prior
        WHERE (prior.tenant_id,prior.document_id,prior.version)=(NEW.tenant_id,NEW.document_id,1)
          AND prior.category='field_photo'
    ) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='O original fotográfico não pode ser substituído.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.work_diary_original_guard() FROM PUBLIC;
CREATE TRIGGER work_diary_original_guard BEFORE INSERT ON canteiro.document_versions
    FOR EACH ROW EXECUTE FUNCTION canteiro.work_diary_original_guard();

-- A via de cotação privada tem uma função própria de entrega de arquivos.
-- Não permita usar seu fluxo para publicar originais reservados ao diário.
CREATE FUNCTION canteiro.work_diary_not_quote_attachment() RETURNS trigger
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    IF EXISTS (SELECT 1 FROM canteiro.document_versions v
        WHERE (v.tenant_id,v.document_id,v.version)=(NEW.tenant_id,NEW.document_id,NEW.registered_version)
          AND v.category='field_photo') THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Envie a cópia sem metadados para outro vínculo.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.work_diary_not_quote_attachment() FROM PUBLIC;
CREATE TRIGGER work_diary_not_quote_attachment BEFORE INSERT ON canteiro.quote_attachment_privacy
    FOR EACH ROW EXECUTE FUNCTION canteiro.work_diary_not_quote_attachment();

-- Há um diário por obra e data civil. A referência original da obra e do
-- contrato não pode ser trocada com o diário já criado.
CREATE TABLE canteiro.work_diaries (
    tenant_id UUID NOT NULL,
    work_id UUID NOT NULL,
    contract_id UUID NOT NULL,
    id UUID NOT NULL,
    record_day DATE NOT NULL,
    current_version BIGINT NOT NULL CHECK (current_version>0),
    PRIMARY KEY (tenant_id,id),
    UNIQUE (tenant_id,work_id,record_day),
    UNIQUE (tenant_id,work_id,contract_id,id,record_day),
    FOREIGN KEY (tenant_id,work_id,contract_id)
        REFERENCES canteiro.portfolio_contract_links(tenant_id,work_id,contract_id),
    FOREIGN KEY (tenant_id,contract_id,work_id)
        REFERENCES canteiro.contract_start_order_works(tenant_id,contract_id,work_id)
);
CREATE TABLE canteiro.work_diary_versions (
    tenant_id UUID NOT NULL,
    work_id UUID NOT NULL,
    contract_id UUID NOT NULL,
    diary_id UUID NOT NULL,
    record_day DATE NOT NULL,
    version BIGINT NOT NULL CHECK (version>0),
    state TEXT NOT NULL CHECK (state IN ('draft','confirmed')),
    action TEXT NOT NULL CHECK (action IN ('create','save','attach','detach','confirm','revise')),
    reason TEXT NOT NULL CHECK (char_length(btrim(reason)) BETWEEN 2 AND 500),
    actor_id UUID NOT NULL,
    operation_key UUID NOT NULL,
    fingerprint BYTEA NOT NULL CHECK (octet_length(fingerprint)=32),
    payload JSONB NOT NULL CHECK (jsonb_typeof(payload)='object' AND octet_length(payload::TEXT)<=180000),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,diary_id,version),
    UNIQUE (tenant_id,work_id,contract_id,diary_id,version),
    UNIQUE (tenant_id,operation_key),
    FOREIGN KEY (tenant_id,work_id,contract_id,diary_id,record_day)
        REFERENCES canteiro.work_diaries(tenant_id,work_id,contract_id,id,record_day),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id)
);
ALTER TABLE canteiro.work_diaries ADD CONSTRAINT work_diary_current_version
    FOREIGN KEY (tenant_id,id,current_version) REFERENCES canteiro.work_diary_versions(tenant_id,diary_id,version)
    DEFERRABLE INITIALLY DEFERRED;
CREATE INDEX work_diary_last_confirmed ON canteiro.work_diary_versions(tenant_id,diary_id,version DESC)
    WHERE state='confirmed';

CREATE TABLE canteiro.work_diary_photo_links (
    tenant_id UUID NOT NULL,
    work_id UUID NOT NULL,
    contract_id UUID NOT NULL,
    diary_id UUID NOT NULL,
    version BIGINT NOT NULL,
    document_id UUID NOT NULL,
    document_version BIGINT NOT NULL,
    original_sha256 TEXT NOT NULL,
    PRIMARY KEY (tenant_id,diary_id,version,document_id),
    UNIQUE (tenant_id,diary_id,version,original_sha256),
    FOREIGN KEY (tenant_id,work_id,contract_id,diary_id,version)
        REFERENCES canteiro.work_diary_versions(tenant_id,work_id,contract_id,diary_id,version),
    FOREIGN KEY (tenant_id,document_id,work_id) REFERENCES canteiro.documents(tenant_id,id,scope_id),
    FOREIGN KEY (tenant_id,document_id,document_version,original_sha256)
        REFERENCES canteiro.document_versions(tenant_id,document_id,version,sha256)
);

DO $$ DECLARE table_name TEXT; BEGIN
    FOREACH table_name IN ARRAY ARRAY['work_diaries','work_diary_versions','work_diary_photo_links'] LOOP
        EXECUTE format('ALTER TABLE canteiro.%I ENABLE ROW LEVEL SECURITY',table_name);
        EXECUTE format('ALTER TABLE canteiro.%I FORCE ROW LEVEL SECURITY',table_name);
        EXECUTE format('CREATE POLICY tenant_isolation ON canteiro.%I USING
            (tenant_id=NULLIF(current_setting(''canteiro.tenant_id'',true),'''')::UUID) WITH CHECK
            (tenant_id=NULLIF(current_setting(''canteiro.tenant_id'',true),'''')::UUID)',table_name);
        EXECUTE format('REVOKE ALL ON canteiro.%I FROM PUBLIC',table_name);
    END LOOP;
    FOREACH table_name IN ARRAY ARRAY['work_diary_versions','work_diary_photo_links'] LOOP
        EXECUTE format('CREATE TRIGGER work_diary_immutable BEFORE UPDATE OR DELETE OR TRUNCATE
            ON canteiro.%I FOR EACH STATEMENT EXECUTE FUNCTION canteiro.reject_history_rewrite()',table_name);
    END LOOP;
END $$;
CREATE POLICY work_diary_author ON canteiro.work_diary_versions AS RESTRICTIVE FOR INSERT
    WITH CHECK (actor_id=NULLIF(current_setting('canteiro.actor_id',true),'')::UUID);

CREATE FUNCTION canteiro.work_diary_head_guard() RETURNS trigger
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    IF (TG_OP='INSERT' AND (
            NEW.current_version<>1 OR NOT EXISTS (
                SELECT 1 FROM canteiro.contract_start_orders o
                WHERE (o.tenant_id,o.contract_id)=(NEW.tenant_id,NEW.contract_id)
                  AND o.starts_on<=NEW.record_day
            )
        ))
        OR (TG_OP='UPDATE' AND (
            NEW.current_version<>OLD.current_version+1 OR
            (NEW.tenant_id,NEW.work_id,NEW.contract_id,NEW.id,NEW.record_day) IS DISTINCT FROM
            (OLD.tenant_id,OLD.work_id,OLD.contract_id,OLD.id,OLD.record_day)
        )) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Registre o diário na obra, data e revisão corretas.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.work_diary_head_guard() FROM PUBLIC;
CREATE TRIGGER work_diary_head_guard BEFORE INSERT OR UPDATE ON canteiro.work_diaries
    FOR EACH ROW EXECUTE FUNCTION canteiro.work_diary_head_guard();

CREATE FUNCTION canteiro.work_diary_version_guard() RETURNS trigger
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE prior_state TEXT;
DECLARE prior_payload JSONB;
BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM canteiro.work_diaries d
        WHERE (d.tenant_id,d.id,d.current_version)=(NEW.tenant_id,NEW.diary_id,NEW.version)
    ) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Confira a revisão vigente do diário.';
    END IF;
    IF NEW.version>1 THEN
        SELECT v.state,v.payload INTO prior_state,prior_payload FROM canteiro.work_diary_versions v
        WHERE (v.tenant_id,v.diary_id,v.version)=(NEW.tenant_id,NEW.diary_id,NEW.version-1);
    END IF;
    IF (NEW.version=1 AND (NEW.state,NEW.action)=('draft','create'))
        OR (prior_state='draft' AND NEW.state='draft' AND NEW.action IN ('save','attach','detach'))
        OR (prior_state='draft' AND (NEW.state,NEW.action)=('confirmed','confirm') AND NEW.payload=prior_payload)
        OR (prior_state='confirmed' AND (NEW.state,NEW.action)=('draft','revise') AND NEW.payload=prior_payload) THEN
        RETURN NEW;
    END IF;
    RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Abra uma revisão explícita para alterar um diário confirmado.';
END $$;
REVOKE ALL ON FUNCTION canteiro.work_diary_version_guard() FROM PUBLIC;
CREATE TRIGGER work_diary_version_guard BEFORE INSERT ON canteiro.work_diary_versions
    FOR EACH ROW EXECUTE FUNCTION canteiro.work_diary_version_guard();

CREATE FUNCTION canteiro.work_diary_link_guard() RETURNS trigger
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM canteiro.work_diaries d
        JOIN canteiro.work_diary_versions r
          ON (r.tenant_id,r.diary_id,r.version)=(d.tenant_id,d.id,d.current_version)
        JOIN canteiro.document_versions v
          ON (v.tenant_id,v.document_id,v.version,v.sha256)=
             (NEW.tenant_id,NEW.document_id,NEW.document_version,NEW.original_sha256)
        WHERE (d.tenant_id,d.work_id,d.contract_id,d.id,d.current_version)=
              (NEW.tenant_id,NEW.work_id,NEW.contract_id,NEW.diary_id,NEW.version)
          AND v.category='field_photo'
          AND r.payload->'photos' @> jsonb_build_array(jsonb_build_object(
              'document_id',NEW.document_id::TEXT, 'document_version',NEW.document_version::TEXT,
              'sha256',NEW.original_sha256
          ))
    ) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Vincule apenas originais desta revisão e da mesma obra.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.work_diary_link_guard() FROM PUBLIC;
CREATE TRIGGER work_diary_link_guard BEFORE INSERT ON canteiro.work_diary_photo_links
    FOR EACH ROW EXECUTE FUNCTION canteiro.work_diary_link_guard();
