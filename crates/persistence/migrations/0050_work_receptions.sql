-- MF-01, MF-02, RC-01 a RC-03, MED15 a MED19 e OP27. O aceite técnico não
-- quita títulos, e um encerramento sem cobrança não fabrica medição.
CREATE TABLE canteiro.work_technical_closures (
    tenant_id UUID NOT NULL,
    contract_id UUID NOT NULL,
    work_id UUID NOT NULL,
    id UUID NOT NULL,
    completed_on DATE NOT NULL,
    measurement_id UUID NOT NULL,
    measurement_version BIGINT NOT NULL,
    scope_balance NUMERIC(26,2) NOT NULL CHECK (scope_balance>=0),
    commission_version BIGINT NOT NULL,
    actor_id UUID NOT NULL,
    operation_key UUID NOT NULL,
    fingerprint BYTEA NOT NULL CHECK (octet_length(fingerprint)=32),
    reason TEXT NOT NULL CHECK (char_length(btrim(reason)) BETWEEN 2 AND 500),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,contract_id,work_id),
    UNIQUE (tenant_id,id),
    UNIQUE (tenant_id,operation_key),
    FOREIGN KEY (tenant_id,contract_id,work_id,measurement_id,measurement_version)
        REFERENCES canteiro.measurement_finalizations(tenant_id,contract_id,work_id,measurement_id,definitive_version),
    FOREIGN KEY (tenant_id,contract_id,work_id,commission_version)
        REFERENCES canteiro.measurement_commission_versions(tenant_id,contract_id,work_id,version),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id)
);

CREATE TABLE canteiro.work_receptions (
    tenant_id UUID NOT NULL,
    contract_id UUID NOT NULL,
    work_id UUID NOT NULL,
    version BIGINT NOT NULL CHECK (version>0),
    id UUID NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('provisional','cancel_provisional','definitive')),
    received_on DATE NOT NULL,
    finalization_id UUID,
    closure_id UUID,
    commission_version BIGINT,
    document_id UUID,
    document_version BIGINT,
    document_sha256 TEXT,
    actor_id UUID NOT NULL,
    operation_key UUID NOT NULL,
    fingerprint BYTEA NOT NULL CHECK (octet_length(fingerprint)=32),
    reason TEXT NOT NULL CHECK (char_length(btrim(reason)) BETWEEN 2 AND 500),
    payload JSONB NOT NULL CHECK (jsonb_typeof(payload)='object' AND octet_length(payload::TEXT)<=1000000),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,contract_id,work_id,version),
    UNIQUE (tenant_id,id),
    UNIQUE (tenant_id,operation_key),
    FOREIGN KEY (tenant_id,contract_id,work_id)
        REFERENCES canteiro.contract_start_order_works(tenant_id,contract_id,work_id),
    FOREIGN KEY (tenant_id,finalization_id) REFERENCES canteiro.measurement_finalizations(tenant_id,id),
    FOREIGN KEY (tenant_id,closure_id) REFERENCES canteiro.work_technical_closures(tenant_id,id),
    FOREIGN KEY (tenant_id,contract_id,work_id,commission_version)
        REFERENCES canteiro.measurement_commission_versions(tenant_id,contract_id,work_id,version),
    FOREIGN KEY (tenant_id,document_id,document_version,document_sha256)
        REFERENCES canteiro.document_versions(tenant_id,document_id,version,sha256),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id),
    CHECK ((kind='provisional')=((finalization_id IS NULL)<>(closure_id IS NULL))),
    CHECK ((kind='cancel_provisional')=(document_id IS NULL)),
    CHECK ((document_id IS NULL)=(document_version IS NULL) AND (document_id IS NULL)=(document_sha256 IS NULL)),
    CHECK (kind<>'provisional' OR commission_version IS NOT NULL)
);

-- Pendências, chamados e respostas depois da entrega.
CREATE TABLE canteiro.work_delivery_events (
    tenant_id UUID NOT NULL,
    contract_id UUID NOT NULL,
    work_id UUID NOT NULL,
    id UUID NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('pending_done','call_open','call_done')),
    subject_id UUID NOT NULL,
    happened_on DATE NOT NULL,
    due_on DATE,
    responsible TEXT CHECK (char_length(btrim(responsible)) BETWEEN 2 AND 160),
    description TEXT NOT NULL CHECK (char_length(btrim(description)) BETWEEN 2 AND 500),
    actor_id UUID NOT NULL,
    operation_key UUID NOT NULL,
    fingerprint BYTEA NOT NULL CHECK (octet_length(fingerprint)=32),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,id),
    UNIQUE (tenant_id,operation_key),
    UNIQUE (tenant_id,kind,subject_id),
    FOREIGN KEY (tenant_id,contract_id,work_id)
        REFERENCES canteiro.contract_start_order_works(tenant_id,contract_id,work_id),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id),
    CHECK ((kind='call_open')=(due_on IS NOT NULL AND responsible IS NOT NULL)),
    CHECK (kind<>'call_open' OR (subject_id=id AND due_on>=happened_on))
);

DO $$ DECLARE t TEXT; BEGIN
    FOREACH t IN ARRAY ARRAY['work_technical_closures','work_receptions','work_delivery_events'] LOOP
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

-- Situação vigente: provisório, definitivo ou nenhum.
CREATE FUNCTION canteiro.reception_current(tenant UUID, contract UUID, work UUID) RETURNS TEXT
LANGUAGE sql STABLE SET search_path=pg_catalog,pg_temp AS $$
    SELECT NULLIF((SELECT w.kind FROM canteiro.work_receptions w
        WHERE w.tenant_id=tenant AND w.contract_id=contract AND w.work_id=work
        ORDER BY w.version DESC LIMIT 1),'cancel_provisional')
$$;
CREATE FUNCTION canteiro.provisional_reception_covers(tenant UUID, contract UUID, work UUID, finalization UUID) RETURNS BOOLEAN
LANGUAGE sql STABLE SET search_path=pg_catalog,pg_temp AS $$
    SELECT canteiro.reception_current(tenant,contract,work) IS NOT NULL AND COALESCE((
        SELECT w.finalization_id=finalization FROM canteiro.work_receptions w
        WHERE w.tenant_id=tenant AND w.contract_id=contract AND w.work_id=work AND w.kind='provisional'
        ORDER BY w.version DESC LIMIT 1),false)
$$;
REVOKE ALL ON FUNCTION canteiro.reception_current(UUID,UUID,UUID),
    canteiro.provisional_reception_covers(UUID,UUID,UUID,UUID) FROM PUBLIC;

CREATE FUNCTION canteiro.work_technical_closure_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE last_one RECORD;
BEGIN
    PERFORM canteiro.measurement_chain_lock(NEW.tenant_id,NEW.contract_id,NEW.work_id);
    SELECT v.id,v.version,v.state,v.purpose,v.ends_on INTO last_one
    FROM canteiro.measurement_records r JOIN canteiro.measurement_versions v
      ON (v.tenant_id,v.contract_id,v.work_id,v.id,v.version)=(r.tenant_id,r.contract_id,r.work_id,r.id,r.current_version)
    WHERE (r.tenant_id,r.contract_id,r.work_id)=(NEW.tenant_id,NEW.contract_id,NEW.work_id)
      AND v.kind='financial' AND v.state<>'superseded' ORDER BY r.sequence DESC LIMIT 1;
    IF last_one.state IS DISTINCT FROM 'definitive' OR last_one.purpose<>'partial'
       OR (last_one.id,last_one.version) IS DISTINCT FROM (NEW.measurement_id,NEW.measurement_version)
       OR NEW.completed_on<last_one.ends_on
       OR NEW.completed_on>(clock_timestamp() AT TIME ZONE 'America/Sao_Paulo')::DATE THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='O encerramento técnico exige a última medição parcial definitiva, sem rascunho aberto, e data posterior a ela.';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER work_technical_closure_guard BEFORE INSERT ON canteiro.work_technical_closures
    FOR EACH ROW EXECUTE FUNCTION canteiro.work_technical_closure_guard();

CREATE FUNCTION canteiro.work_reception_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE prior canteiro.work_receptions%ROWTYPE;
DECLARE completed DATE;
BEGIN
    PERFORM canteiro.measurement_chain_lock(NEW.tenant_id,NEW.contract_id,NEW.work_id);
    SELECT * INTO prior FROM canteiro.work_receptions w
    WHERE (w.tenant_id,w.contract_id,w.work_id)=(NEW.tenant_id,NEW.contract_id,NEW.work_id)
    ORDER BY w.version DESC LIMIT 1;
    IF NEW.version<>COALESCE(prior.version,0)+1
       OR NEW.received_on>(clock_timestamp() AT TIME ZONE 'America/Sao_Paulo')::DATE
       OR (NEW.kind<>'cancel_provisional' AND NEW.payload->'signed' IS DISTINCT FROM 'true'::JSONB) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Confira a versão, a data e a assinatura do termo.';
    END IF;
    IF NEW.kind='provisional' THEN
        SELECT v.ends_on INTO completed FROM canteiro.measurement_finalizations f
        JOIN canteiro.measurement_records r ON (r.tenant_id,r.contract_id,r.work_id,r.id,r.current_version)=
            (f.tenant_id,f.contract_id,f.work_id,f.measurement_id,f.definitive_version)
        JOIN canteiro.measurement_versions v ON (v.tenant_id,v.contract_id,v.work_id,v.id,v.version)=
            (r.tenant_id,r.contract_id,r.work_id,r.id,r.current_version)
        WHERE (f.tenant_id,f.contract_id,f.work_id,f.id)=(NEW.tenant_id,NEW.contract_id,NEW.work_id,NEW.finalization_id)
          AND f.purpose='final';
        IF NEW.closure_id IS NOT NULL THEN
            SELECT c.completed_on INTO completed FROM canteiro.work_technical_closures c
            WHERE (c.tenant_id,c.contract_id,c.work_id,c.id)=(NEW.tenant_id,NEW.contract_id,NEW.work_id,NEW.closure_id);
        END IF;
        IF completed IS NULL OR NEW.received_on<completed OR prior.kind IN ('provisional','definitive') THEN
            RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='O termo provisório exige a versão final vigente e data igual ou posterior à conclusão.';
        END IF;
    ELSIF NEW.kind='definitive' THEN
        IF prior.kind IS DISTINCT FROM 'provisional' OR NEW.received_on<prior.received_on THEN
            RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='O recebimento definitivo exige o provisório vigente e data igual ou posterior.';
        END IF;
    ELSIF prior.kind IS DISTINCT FROM 'provisional' OR EXISTS (
        SELECT 1 FROM canteiro.measurement_final_releases r JOIN canteiro.measurement_finalizations f
          ON (f.tenant_id,f.id)=(r.tenant_id,r.finalization_id)
        WHERE (f.tenant_id,f.id)=(prior.tenant_id,prior.finalization_id)) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='O termo provisório sustenta o recebimento definitivo ou uma parcela liberada e não pode ser cancelado.';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER work_reception_guard BEFORE INSERT ON canteiro.work_receptions
    FOR EACH ROW EXECUTE FUNCTION canteiro.work_reception_guard();

CREATE FUNCTION canteiro.work_delivery_event_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    IF NEW.happened_on>(clock_timestamp() AT TIME ZONE 'America/Sao_Paulo')::DATE
       OR canteiro.reception_current(NEW.tenant_id,NEW.contract_id,NEW.work_id) IS NULL
       OR (NEW.kind='call_done' AND NOT EXISTS (SELECT 1 FROM canteiro.work_delivery_events e
            WHERE (e.tenant_id,e.contract_id,e.work_id,e.id,e.kind)=
                  (NEW.tenant_id,NEW.contract_id,NEW.work_id,NEW.subject_id,'call_open') AND e.happened_on<=NEW.happened_on))
       OR (NEW.kind='pending_done' AND NOT EXISTS (SELECT 1 FROM canteiro.work_receptions w,
            jsonb_array_elements(COALESCE(w.payload->'pending','[]'::JSONB)) p
            WHERE (w.tenant_id,w.contract_id,w.work_id)=(NEW.tenant_id,NEW.contract_id,NEW.work_id)
              AND p->>'id'=NEW.subject_id::TEXT)) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='A pendência ou o chamado precisa pertencer à entrega desta obra.';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER work_delivery_event_guard BEFORE INSERT ON canteiro.work_delivery_events
    FOR EACH ROW EXECUTE FUNCTION canteiro.work_delivery_event_guard();

-- Obra encerrada não recebe outra capa de medição.
CREATE FUNCTION canteiro.measurement_after_closure() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    IF EXISTS (SELECT 1 FROM canteiro.work_technical_closures c
        WHERE (c.tenant_id,c.contract_id,c.work_id)=(NEW.tenant_id,NEW.contract_id,NEW.work_id)) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='A execução desta obra foi encerrada tecnicamente.';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER measurement_after_closure BEFORE INSERT ON canteiro.measurement_records
    FOR EACH ROW EXECUTE FUNCTION canteiro.measurement_after_closure();
REVOKE ALL ON FUNCTION canteiro.work_technical_closure_guard(), canteiro.work_reception_guard(),
    canteiro.work_delivery_event_guard(), canteiro.measurement_after_closure() FROM PUBLIC;

CREATE OR REPLACE FUNCTION canteiro.measurement_final_release_guard() RETURNS TRIGGER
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
          AND d.id=NEW.decision_id AND d.outcome='approved' AND NEW.amount=f.total_amount
          AND ((f.purpose='partial' AND d.actor_id=NEW.actor_id)
            OR (f.purpose='final' AND canteiro.provisional_reception_covers(
                f.tenant_id,f.contract_id,f.work_id,f.id)))
    ) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='A parcela exige aprovação desta revisão e, na medição final, o termo provisório assinado e vigente.';
    END IF;
    RETURN NEW;
END $$;

CREATE OR REPLACE FUNCTION canteiro.measurement_reopen_without_release() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    PERFORM canteiro.measurement_chain_lock(NEW.tenant_id,NEW.contract_id,NEW.work_id);
    IF EXISTS (
        SELECT 1 FROM canteiro.measurement_final_releases r
        WHERE (r.tenant_id,r.contract_id,r.work_id,r.measurement_id)=(NEW.tenant_id,NEW.contract_id,NEW.work_id,NEW.id)
    ) OR EXISTS (
        SELECT 1 FROM canteiro.work_technical_closures c
        WHERE (c.tenant_id,c.contract_id,c.work_id)=(NEW.tenant_id,NEW.contract_id,NEW.work_id)
    ) OR canteiro.reception_current(NEW.tenant_id,NEW.contract_id,NEW.work_id) IS NOT NULL THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Há parcela liberada ou recebimento vinculado. A correção precisa preservar esta versão definitiva.';
    END IF;
    RETURN NEW;
END $$;

-- O caderno da medição final liberada mostra a liberação vigente no corte.
DROP POLICY book_request_actor ON canteiro.measurement_book_jobs;
CREATE POLICY book_request_actor ON canteiro.measurement_book_jobs AS RESTRICTIVE FOR INSERT
    WITH CHECK (
        requested_by=NULLIF(current_setting('canteiro.actor_id',true),'')::UUID
        AND EXISTS (
            SELECT 1 FROM canteiro.measurement_finalizations f
            LEFT JOIN canteiro.measurement_final_releases p USING (tenant_id,contract_id,work_id,measurement_id,definitive_version)
            WHERE (f.tenant_id,f.contract_id,f.work_id,f.measurement_id,f.definitive_version)=
                (measurement_book_jobs.tenant_id,measurement_book_jobs.contract_id,measurement_book_jobs.work_id,measurement_book_jobs.measurement_id,measurement_book_jobs.definitive_version)
            AND f.recorded_at<=measurement_book_jobs.requested_at
            AND CASE WHEN p.id IS NULL OR p.recorded_at>measurement_book_jobs.requested_at
                THEN measurement_book_jobs.release_state=CASE WHEN f.purpose='final' THEN 'awaiting_final_receipt' ELSE 'pending' END
                ELSE measurement_book_jobs.release_state='released' AND measurement_book_jobs.release_id=p.id END
        )
    );
