-- OP25. A previsão muda por versões. A linha de base aprovada não acompanha.
CREATE TABLE canteiro.project_schedule_versions (
    tenant_id UUID NOT NULL,
    project_id UUID NOT NULL,
    version BIGINT NOT NULL CHECK (version>0),
    ends_on DATE NOT NULL,
    actor_id UUID NOT NULL,
    operation_key UUID NOT NULL,
    fingerprint BYTEA NOT NULL CHECK (octet_length(fingerprint)=32),
    reason TEXT NOT NULL CHECK (char_length(btrim(reason)) BETWEEN 2 AND 500),
    payload JSONB NOT NULL CHECK (jsonb_typeof(payload)='object' AND octet_length(payload::TEXT)<=4000000),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,project_id,version),
    UNIQUE (tenant_id,operation_key),
    FOREIGN KEY (tenant_id,project_id) REFERENCES canteiro.projects(tenant_id,id),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id)
);
CREATE TABLE canteiro.project_schedule_baselines (
    tenant_id UUID NOT NULL,
    project_id UUID NOT NULL,
    sequence BIGINT NOT NULL CHECK (sequence>0),
    schedule_version BIGINT NOT NULL,
    ends_on DATE NOT NULL,
    actor_id UUID NOT NULL,
    operation_key UUID NOT NULL,
    fingerprint BYTEA NOT NULL CHECK (octet_length(fingerprint)=32),
    reason TEXT NOT NULL CHECK (char_length(btrim(reason)) BETWEEN 2 AND 500),
    payload JSONB NOT NULL CHECK (jsonb_typeof(payload)='object' AND octet_length(payload::TEXT)<=4000000),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,project_id,sequence),
    UNIQUE (tenant_id,operation_key),
    UNIQUE (tenant_id,project_id,schedule_version),
    FOREIGN KEY (tenant_id,project_id,schedule_version)
        REFERENCES canteiro.project_schedule_versions(tenant_id,project_id,version),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id)
);
SELECT canteiro.protect_private_history(ARRAY['project_schedule_versions','project_schedule_baselines']);

CREATE FUNCTION canteiro.project_schedule_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    PERFORM canteiro.project_record_lock(NEW.tenant_id,NEW.project_id);
    IF NEW.version<>1+COALESCE((SELECT max(v.version) FROM canteiro.project_schedule_versions v
        WHERE (v.tenant_id,v.project_id)=(NEW.tenant_id,NEW.project_id)),0) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='O cronograma mudou. Atualize antes de salvar.';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER project_schedule_guard BEFORE INSERT ON canteiro.project_schedule_versions
    FOR EACH ROW EXECUTE FUNCTION canteiro.project_schedule_guard();
CREATE FUNCTION canteiro.project_baseline_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE current_one canteiro.project_schedule_versions%ROWTYPE;
BEGIN
    PERFORM canteiro.project_record_lock(NEW.tenant_id,NEW.project_id);
    SELECT * INTO current_one FROM canteiro.project_schedule_versions v
    WHERE (v.tenant_id,v.project_id)=(NEW.tenant_id,NEW.project_id) ORDER BY v.version DESC LIMIT 1;
    IF NEW.sequence<>1+COALESCE((SELECT max(b.sequence) FROM canteiro.project_schedule_baselines b
            WHERE (b.tenant_id,b.project_id)=(NEW.tenant_id,NEW.project_id)),0)
       OR (current_one.version,current_one.ends_on) IS DISTINCT FROM (NEW.schedule_version,NEW.ends_on) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='A linha de base precisa ser a versão atual do cronograma.';
    END IF;
    IF current_one.actor_id=NEW.actor_id THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Quem salvou esta versão do cronograma não a aprova como linha de base.';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER project_baseline_guard BEFORE INSERT ON canteiro.project_schedule_baselines
    FOR EACH ROW EXECUTE FUNCTION canteiro.project_baseline_guard();
REVOKE ALL ON FUNCTION canteiro.project_schedule_guard(), canteiro.project_baseline_guard() FROM PUBLIC;
