-- OP12 e OP13. A execução informada só vira consumo na confirmação técnica.
-- Medir e faturar referenciam esse consumo, sem novo débito no limite.
CREATE TABLE canteiro.maintenance_reports (
    tenant_id UUID NOT NULL,
    work_id UUID NOT NULL,
    contract_id UUID NOT NULL,
    order_id UUID NOT NULL,
    id UUID NOT NULL,
    content BIGINT NOT NULL,
    performed_on DATE NOT NULL,
    photos JSONB NOT NULL CHECK (jsonb_typeof(photos)='array' AND jsonb_array_length(photos) BETWEEN 1 AND 20),
    actor_id UUID NOT NULL,
    operation_key UUID NOT NULL,
    fingerprint BYTEA NOT NULL CHECK (octet_length(fingerprint)=32),
    reason TEXT NOT NULL CHECK (char_length(btrim(reason)) BETWEEN 2 AND 500),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,id),
    UNIQUE (tenant_id,order_id,id),
    UNIQUE (tenant_id,operation_key),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id)
);
CREATE INDEX maintenance_reports_order ON canteiro.maintenance_reports(tenant_id,order_id);
CREATE TABLE canteiro.maintenance_report_items (
    tenant_id UUID NOT NULL,
    report_id UUID NOT NULL,
    code TEXT NOT NULL,
    quantity NUMERIC(26,6) NOT NULL CHECK (quantity>0),
    actor_id UUID NOT NULL,
    PRIMARY KEY (tenant_id,report_id,code),
    FOREIGN KEY (tenant_id,report_id) REFERENCES canteiro.maintenance_reports(tenant_id,id) DEFERRABLE INITIALLY DEFERRED
);
CREATE TABLE canteiro.maintenance_report_decisions (
    tenant_id UUID NOT NULL,
    report_id UUID NOT NULL,
    version BIGINT NOT NULL CHECK (version>0),
    outcome TEXT NOT NULL CHECK (outcome IN ('divergent','confirmed','refused')),
    actor_id UUID NOT NULL,
    operation_key UUID NOT NULL,
    fingerprint BYTEA NOT NULL CHECK (octet_length(fingerprint)=32),
    reason TEXT NOT NULL CHECK (char_length(btrim(reason)) BETWEEN 2 AND 500),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,report_id,version),
    UNIQUE (tenant_id,operation_key),
    FOREIGN KEY (tenant_id,report_id) REFERENCES canteiro.maintenance_reports(tenant_id,id),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id)
);

CREATE TABLE canteiro.maintenance_measurement_versions (
    tenant_id UUID NOT NULL,
    contract_id UUID NOT NULL,
    lot_id UUID NOT NULL,
    work_id UUID NOT NULL,
    measurement_id UUID NOT NULL,
    version BIGINT NOT NULL CHECK (version>0),
    sequence BIGINT NOT NULL CHECK (sequence>0),
    state TEXT NOT NULL CHECK (state IN ('conference','divergent','validated','cancelled','billed')),
    amount NUMERIC(26,2) NOT NULL CHECK (amount>0),
    billing_id UUID,
    actor_id UUID NOT NULL,
    operation_key UUID NOT NULL,
    fingerprint BYTEA NOT NULL CHECK (octet_length(fingerprint)=32),
    reason TEXT NOT NULL CHECK (char_length(btrim(reason)) BETWEEN 2 AND 500),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,measurement_id,version),
    UNIQUE (tenant_id,contract_id,sequence,version),
    UNIQUE (tenant_id,operation_key),
    UNIQUE (tenant_id,billing_id),
    FOREIGN KEY (tenant_id,contract_id) REFERENCES canteiro.access_scopes(tenant_id,id),
    FOREIGN KEY (tenant_id,work_id) REFERENCES canteiro.portfolio_works(tenant_id,id),
    FOREIGN KEY (tenant_id,billing_id) REFERENCES canteiro.authorized_requests(tenant_id,id) DEFERRABLE INITIALLY DEFERRED,
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id),
    CHECK ((state='billed')=(billing_id IS NOT NULL))
);
CREATE TABLE canteiro.maintenance_measurement_reports (
    tenant_id UUID NOT NULL,
    measurement_id UUID NOT NULL,
    report_id UUID NOT NULL,
    actor_id UUID NOT NULL,
    PRIMARY KEY (tenant_id,measurement_id,report_id),
    FOREIGN KEY (tenant_id,report_id) REFERENCES canteiro.maintenance_reports(tenant_id,id)
);
CREATE INDEX maintenance_measurement_report ON canteiro.maintenance_measurement_reports(tenant_id,report_id);
SELECT canteiro.protect_private_history(ARRAY['maintenance_reports','maintenance_report_items',
    'maintenance_report_decisions','maintenance_measurement_versions','maintenance_measurement_reports']);
ALTER TABLE canteiro.maintenance_consumptions ADD FOREIGN KEY (tenant_id,report_id,code)
    REFERENCES canteiro.maintenance_report_items(tenant_id,report_id,code);

CREATE VIEW canteiro.maintenance_measurements WITH (security_invoker=true) AS
    SELECT DISTINCT ON (tenant_id,measurement_id) * FROM canteiro.maintenance_measurement_versions
    ORDER BY tenant_id,measurement_id,version DESC;
CREATE FUNCTION canteiro.maintenance_report_outcome(tenant UUID, report UUID) RETURNS TEXT
LANGUAGE sql STABLE SET search_path=pg_catalog,pg_temp AS $$
    SELECT COALESCE((SELECT d.outcome FROM canteiro.maintenance_report_decisions d
        WHERE (d.tenant_id,d.report_id)=(tenant,report) ORDER BY d.version DESC LIMIT 1),'pending')
$$;
REVOKE ALL ON canteiro.maintenance_measurements FROM PUBLIC;
REVOKE ALL ON FUNCTION canteiro.maintenance_report_outcome(UUID,UUID) FROM PUBLIC;

-- Os itens entram antes e o registro confere tudo de uma vez.
CREATE FUNCTION canteiro.maintenance_report_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE o canteiro.maintenance_order_versions%ROWTYPE;
DECLARE ended DATE;
BEGIN
    PERFORM canteiro.contract_closure_lock(NEW.tenant_id,NEW.contract_id,false);
    PERFORM canteiro.maintenance_lock(NEW.tenant_id,NEW.contract_id);
    SELECT * INTO o FROM canteiro.maintenance_orders v WHERE (v.tenant_id,v.order_id)=(NEW.tenant_id,NEW.order_id);
    ended := canteiro.contract_closed_on(NEW.tenant_id,NEW.contract_id);
    IF (o.work_id,o.contract_id,o.authorized) IS DISTINCT FROM (NEW.work_id,NEW.contract_id,NEW.content)
       OR o.authorized IS NULL OR o.state IN ('cancelled','concluded') THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='A execução exige uma ordem autorizada e ainda aberta.';
    END IF;
    IF NEW.performed_on>(clock_timestamp() AT TIME ZONE 'America/Sao_Paulo')::DATE OR NEW.performed_on>COALESCE(ended,'infinity')
       OR NEW.performed_on<(SELECT (min(v.recorded_at) AT TIME ZONE 'America/Sao_Paulo')::DATE FROM canteiro.maintenance_order_versions v
            WHERE (v.tenant_id,v.order_id,v.state)=(NEW.tenant_id,NEW.order_id,'issued')) THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='A data da execução precisa ficar entre a autorização da ordem e hoje, ou o encerramento do contrato.';
    END IF;
    IF NOT (canteiro.maintenance_role(NEW.tenant_id,NEW.work_id,NEW.actor_id,'executor')
        OR canteiro.maintenance_role(NEW.tenant_id,NEW.work_id,NEW.actor_id,'inspector')) THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='A execução é informada pela executora ou pela fiscalização vinculada a este ativo.';
    END IF;
    IF NOT EXISTS (SELECT 1 FROM canteiro.maintenance_report_items i WHERE (i.tenant_id,i.report_id)=(NEW.tenant_id,NEW.id))
       OR EXISTS (SELECT 1 FROM canteiro.maintenance_report_items i
        LEFT JOIN canteiro.maintenance_order_items s ON (s.tenant_id,s.order_id,s.content,s.code)=(i.tenant_id,NEW.order_id,NEW.content,i.code)
        WHERE (i.tenant_id,i.report_id)=(NEW.tenant_id,NEW.id) AND (s.code IS NULL OR s.quantity<i.quantity+COALESCE((
            SELECT SUM(x.quantity) FROM canteiro.maintenance_report_items x
            JOIN canteiro.maintenance_reports r ON (r.tenant_id,r.id)=(x.tenant_id,x.report_id)
            WHERE (r.tenant_id,r.order_id,x.code)=(NEW.tenant_id,NEW.order_id,i.code)
              AND canteiro.maintenance_report_outcome(r.tenant_id,r.id)<>'refused'),0))) THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='A quantidade informada ultrapassa o que a ordem autorizou, já contando as execuções anteriores.';
    END IF;
    IF EXISTS (SELECT 1 FROM jsonb_array_elements(NEW.photos) p WHERE NOT EXISTS (
        SELECT 1 FROM canteiro.documents d JOIN canteiro.document_versions f ON (f.tenant_id,f.document_id)=(d.tenant_id,d.id)
        WHERE (f.tenant_id,f.document_id,f.version)=(NEW.tenant_id,(p->>'id')::UUID,(p->>'version')::BIGINT)
          AND d.scope_id=NEW.work_id AND f.content_type IN ('image/jpeg','image/png','application/pdf'))) THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Selecione evidências guardadas neste ativo.';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER maintenance_report_guard BEFORE INSERT ON canteiro.maintenance_reports
    FOR EACH ROW EXECUTE FUNCTION canteiro.maintenance_report_guard();
CREATE FUNCTION canteiro.maintenance_report_item_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    IF EXISTS (SELECT 1 FROM canteiro.maintenance_reports r WHERE (r.tenant_id,r.id)=(NEW.tenant_id,NEW.report_id)) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='A execução registrada conserva seus itens.';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER maintenance_report_item_guard BEFORE INSERT ON canteiro.maintenance_report_items
    FOR EACH ROW EXECUTE FUNCTION canteiro.maintenance_report_item_guard();

CREATE FUNCTION canteiro.maintenance_decision_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE r canteiro.maintenance_reports%ROWTYPE;
DECLARE o canteiro.maintenance_order_versions%ROWTYPE;
DECLARE before TEXT;
BEGIN
    SELECT * INTO r FROM canteiro.maintenance_reports x WHERE (x.tenant_id,x.id)=(NEW.tenant_id,NEW.report_id);
    PERFORM canteiro.maintenance_lock(NEW.tenant_id,r.contract_id);
    SELECT * INTO o FROM canteiro.maintenance_orders v WHERE (v.tenant_id,v.order_id)=(NEW.tenant_id,r.order_id);
    before := canteiro.maintenance_report_outcome(NEW.tenant_id,NEW.report_id);
    IF before NOT IN ('pending','divergent') OR o.state IN ('cancelled','concluded')
       OR NEW.version<>1+(SELECT count(*) FROM canteiro.maintenance_report_decisions d
            WHERE (d.tenant_id,d.report_id)=(NEW.tenant_id,NEW.report_id)) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Esta execução já foi decidida ou a ordem foi encerrada.';
    END IF;
    IF NOT canteiro.maintenance_role(NEW.tenant_id,r.work_id,NEW.actor_id,'inspector') THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='A confirmação técnica cabe à fiscalização vinculada a este ativo.';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER maintenance_decision_guard BEFORE INSERT ON canteiro.maintenance_report_decisions
    FOR EACH ROW EXECUTE FUNCTION canteiro.maintenance_decision_guard();

-- O valor é a diferença do acumulado truncado, para que as parcelas fechem com a ordem.
CREATE FUNCTION canteiro.maintenance_decision_effect() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    IF NEW.outcome='confirmed' THEN
        INSERT INTO canteiro.maintenance_consumptions
            (tenant_id,contract_id,lot_id,order_id,report_id,code,quantity,amount,actor_id)
        SELECT i.tenant_id,r.contract_id,s.lot_id,r.order_id,r.id,i.code,i.quantity,
            trunc((p.quantity+i.quantity)*s.unit_price,2)-p.amount,NEW.actor_id
        FROM canteiro.maintenance_reports r
        JOIN canteiro.maintenance_report_items i ON (i.tenant_id,i.report_id)=(r.tenant_id,r.id)
        JOIN canteiro.maintenance_orders o ON (o.tenant_id,o.order_id)=(r.tenant_id,r.order_id)
        JOIN canteiro.maintenance_order_items s ON (s.tenant_id,s.order_id,s.content,s.code)=(r.tenant_id,r.order_id,o.authorized,i.code)
        CROSS JOIN LATERAL (SELECT COALESCE(SUM(x.quantity),0) AS quantity,COALESCE(SUM(x.amount),0) AS amount
            FROM canteiro.maintenance_consumptions x WHERE (x.tenant_id,x.order_id,x.code)=(r.tenant_id,r.order_id,i.code)) p
        WHERE (r.tenant_id,r.id)=(NEW.tenant_id,NEW.report_id);
    END IF;
    RETURN NULL;
END $$;
CREATE TRIGGER maintenance_decision_effect AFTER INSERT ON canteiro.maintenance_report_decisions
    FOR EACH ROW EXECUTE FUNCTION canteiro.maintenance_decision_effect();
CREATE FUNCTION canteiro.maintenance_consumption_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    IF canteiro.maintenance_report_outcome(NEW.tenant_id,NEW.report_id)<>'confirmed'
       OR (SELECT SUM(i.quantity) FROM canteiro.maintenance_order_items i JOIN canteiro.maintenance_orders o
             ON (o.tenant_id,o.order_id,o.authorized)=(i.tenant_id,i.order_id,i.content)
           WHERE (i.tenant_id,i.order_id,i.code)=(NEW.tenant_id,NEW.order_id,NEW.code))
          <NEW.quantity+COALESCE((SELECT SUM(x.quantity) FROM canteiro.maintenance_consumptions x
             WHERE (x.tenant_id,x.order_id,x.code)=(NEW.tenant_id,NEW.order_id,NEW.code)),0)
       OR NOT EXISTS (SELECT 1 FROM canteiro.maintenance_report_items i
            WHERE (i.tenant_id,i.report_id,i.code,i.quantity)=(NEW.tenant_id,NEW.report_id,NEW.code,NEW.quantity)) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='O consumo só nasce da confirmação técnica, dentro da quantidade autorizada.';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER maintenance_consumption_guard BEFORE INSERT ON canteiro.maintenance_consumptions
    FOR EACH ROW EXECUTE FUNCTION canteiro.maintenance_consumption_guard();

-- Execução sem decisão mantém a reserva: a ordem não encerra por cima dela.
CREATE FUNCTION canteiro.maintenance_order_with_report() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    IF NEW.state IN ('cancelled','concluded') AND EXISTS (SELECT 1 FROM canteiro.maintenance_reports r
        WHERE (r.tenant_id,r.order_id)=(NEW.tenant_id,NEW.order_id)
          AND canteiro.maintenance_report_outcome(r.tenant_id,r.id) IN ('pending','divergent')) THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Há execução em conferência ou em divergência. Decida cada uma antes de encerrar ou cancelar o restante.';
    END IF;
    IF NEW.state='concluded' AND NOT EXISTS (SELECT 1 FROM canteiro.maintenance_consumptions x
        WHERE (x.tenant_id,x.order_id)=(NEW.tenant_id,NEW.order_id)) THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Uma ordem sem execução confirmada é cancelada, não concluída.';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER maintenance_order_with_report BEFORE INSERT ON canteiro.maintenance_order_versions
    FOR EACH ROW EXECUTE FUNCTION canteiro.maintenance_order_with_report();

CREATE FUNCTION canteiro.maintenance_measurement_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE prior canteiro.maintenance_measurement_versions%ROWTYPE;
BEGIN
    PERFORM canteiro.maintenance_lock(NEW.tenant_id,NEW.contract_id);
    SELECT * INTO prior FROM canteiro.maintenance_measurement_versions v
    WHERE (v.tenant_id,v.measurement_id)=(NEW.tenant_id,NEW.measurement_id) ORDER BY v.version DESC LIMIT 1;
    IF NEW.version<>COALESCE(prior.version,0)+1
       OR (prior.version IS NULL AND (NEW.state<>'conference' OR NEW.sequence<>1+COALESCE((
            SELECT max(v.sequence) FROM canteiro.maintenance_measurement_versions v
            WHERE (v.tenant_id,v.contract_id)=(NEW.tenant_id,NEW.contract_id)),0)))
       OR (prior.version IS NOT NULL AND ((prior.contract_id,prior.lot_id,prior.work_id,prior.sequence,prior.amount)
            IS DISTINCT FROM (NEW.contract_id,NEW.lot_id,NEW.work_id,NEW.sequence,NEW.amount)
            OR (prior.state,NEW.state) NOT IN (('conference','divergent'),('conference','validated'),('conference','cancelled'),
                ('divergent','conference'),('divergent','cancelled'),('validated','billed'),('billed','validated'))
            -- Só uma cobrança recusada devolve a medição para novo envio.
            OR (prior.state='billed' AND canteiro.request_outcome(prior.tenant_id,prior.billing_id)<>'rejected'))) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Confira a versão e a situação da medição.';
    END IF;
    IF NEW.state IN ('conference','cancelled') AND NOT canteiro.maintenance_role(NEW.tenant_id,NEW.work_id,NEW.actor_id,'inspector') THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='A medição é preparada pela fiscalização vinculada a este ativo.';
    END IF;
    IF (NEW.state='divergent' OR (NEW.state='validated' AND prior.state<>'billed')) AND NOT canteiro.maintenance_role(NEW.tenant_id,NEW.work_id,NEW.actor_id,'executor') THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='A validação cabe à executora vinculada a este ativo.';
    END IF;
    IF prior.version IS NULL AND (NEW.amount IS DISTINCT FROM (
            SELECT SUM(x.amount) FROM canteiro.maintenance_measurement_reports m
            JOIN canteiro.maintenance_consumptions x ON (x.tenant_id,x.report_id)=(m.tenant_id,m.report_id)
            WHERE (m.tenant_id,m.measurement_id,x.lot_id)=(NEW.tenant_id,NEW.measurement_id,NEW.lot_id))
        OR EXISTS (SELECT 1 FROM canteiro.maintenance_measurement_reports m
            LEFT JOIN canteiro.maintenance_reports r ON (r.tenant_id,r.id)=(m.tenant_id,m.report_id)
            LEFT JOIN canteiro.maintenance_orders o ON (o.tenant_id,o.order_id)=(r.tenant_id,r.order_id)
            WHERE (m.tenant_id,m.measurement_id)=(NEW.tenant_id,NEW.measurement_id)
              AND ((o.lot_id,o.work_id) IS DISTINCT FROM (NEW.lot_id,NEW.work_id)
                OR canteiro.maintenance_report_outcome(r.tenant_id,r.id)<>'confirmed'))
        OR EXISTS (SELECT 1 FROM canteiro.maintenance_measurement_reports m
            JOIN canteiro.maintenance_measurement_reports other ON (other.tenant_id,other.report_id)=(m.tenant_id,m.report_id)
             AND other.measurement_id<>m.measurement_id
            JOIN canteiro.maintenance_measurements v ON (v.tenant_id,v.measurement_id)=(other.tenant_id,other.measurement_id)
            WHERE (m.tenant_id,m.measurement_id)=(NEW.tenant_id,NEW.measurement_id) AND v.state<>'cancelled')) THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Selecione execuções confirmadas deste lote que ainda não entraram em outra medição.';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER maintenance_measurement_guard BEFORE INSERT ON canteiro.maintenance_measurement_versions
    FOR EACH ROW EXECUTE FUNCTION canteiro.maintenance_measurement_guard();
CREATE FUNCTION canteiro.maintenance_measurement_report_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    IF EXISTS (SELECT 1 FROM canteiro.maintenance_measurement_versions v
        WHERE (v.tenant_id,v.measurement_id)=(NEW.tenant_id,NEW.measurement_id)) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='A medição conserva as execuções selecionadas. Cancele-a para corrigir.';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER maintenance_measurement_report_guard BEFORE INSERT ON canteiro.maintenance_measurement_reports
    FOR EACH ROW EXECUTE FUNCTION canteiro.maintenance_measurement_report_guard();
REVOKE ALL ON FUNCTION canteiro.maintenance_report_guard(), canteiro.maintenance_report_item_guard(),
    canteiro.maintenance_decision_guard(), canteiro.maintenance_decision_effect(), canteiro.maintenance_consumption_guard(),
    canteiro.maintenance_order_with_report(), canteiro.maintenance_measurement_guard(),
    canteiro.maintenance_measurement_report_guard() FROM PUBLIC;

-- O encerramento não impede cobrar manutenção já executada e validada.
CREATE OR REPLACE FUNCTION canteiro.closed_contract_guard() RETURNS TRIGGER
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
        WHEN 'authorized_requests' THEN r->>'kind' IN ('commitment','advance') AND NOT EXISTS (
            SELECT 1 FROM canteiro.maintenance_measurements m
            WHERE (m.tenant_id,m.contract_id,m.billing_id,m.amount)=
                  (NEW.tenant_id,contract,(r->>'id')::UUID,(r->>'amount')::NUMERIC))
        WHEN 'portfolio_contract_links' THEN NOT EXISTS (SELECT 1 FROM canteiro.portfolio_contract_links l
            WHERE (l.tenant_id,l.contract_id,l.work_id)=(NEW.tenant_id,contract,(r->>'work_id')::UUID))
        ELSE true END;
    IF blocked THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Este contrato foi encerrado e não aceita novos serviços, prazos ou compromissos.';
    END IF;
    RETURN NEW;
END $$;
