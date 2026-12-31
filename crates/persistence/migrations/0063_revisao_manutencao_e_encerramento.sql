-- Correções da revisão independente das etapas #50 a #59.

-- A executora representa uma fornecedora. Sem ela, o vínculo não vê nem valida
-- nada. Vínculos antigos de executora precisam ser refeitos com a fornecedora.
ALTER TABLE canteiro.maintenance_links ADD COLUMN supplier_id UUID;
ALTER TABLE canteiro.maintenance_links ADD FOREIGN KEY (tenant_id,supplier_id) REFERENCES canteiro.parties(tenant_id,id);
ALTER TABLE canteiro.maintenance_links ADD CONSTRAINT maintenance_links_supplier
    CHECK ((role='executor')=(supplier_id IS NOT NULL)) NOT VALID;
CREATE FUNCTION canteiro.maintenance_executes(tenant UUID, work UUID, person UUID, supplier UUID) RETURNS BOOLEAN
LANGUAGE sql STABLE SET search_path=pg_catalog,pg_temp AS $$
    SELECT EXISTS (SELECT 1 FROM canteiro.maintenance_links l
        LEFT JOIN canteiro.maintenance_link_ends e ON (e.tenant_id,e.link_id)=(l.tenant_id,l.id)
        CROSS JOIN (SELECT (clock_timestamp() AT TIME ZONE 'America/Sao_Paulo')::DATE AS today) d
        WHERE (l.tenant_id,l.work_id,l.user_id,l.role,l.supplier_id)=(tenant,work,person,'executor',supplier)
          AND d.today>=l.starts_on AND (l.ends_on IS NULL OR d.today<=l.ends_on)
          AND (e.ended_on IS NULL OR d.today<e.ended_on))
$$;
REVOKE ALL ON FUNCTION canteiro.maintenance_executes(UUID,UUID,UUID,UUID) FROM PUBLIC;

-- Os nomes começam por "a" para conferir antes das demais regras da tabela.
CREATE FUNCTION canteiro.maintenance_report_supplier() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    IF NOT canteiro.maintenance_role(NEW.tenant_id,NEW.work_id,NEW.actor_id,'inspector')
       AND NOT EXISTS (SELECT 1 FROM canteiro.maintenance_orders o
        JOIN canteiro.maintenance_lots l ON (l.tenant_id,l.lot_id)=(o.tenant_id,o.lot_id)
        WHERE (o.tenant_id,o.order_id)=(NEW.tenant_id,NEW.order_id)
          AND canteiro.maintenance_executes(NEW.tenant_id,NEW.work_id,NEW.actor_id,l.supplier_id)) THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='A execução cabe à fornecedora deste lote ou à fiscalização do ativo.';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER a_maintenance_report_supplier BEFORE INSERT ON canteiro.maintenance_reports
    FOR EACH ROW EXECUTE FUNCTION canteiro.maintenance_report_supplier();

CREATE FUNCTION canteiro.maintenance_measurement_supplier() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE before TEXT := (SELECT v.state FROM canteiro.maintenance_measurement_versions v
    WHERE (v.tenant_id,v.measurement_id)=(NEW.tenant_id,NEW.measurement_id) ORDER BY v.version DESC LIMIT 1);
BEGIN
    IF NEW.state='divergent' OR (NEW.state='validated' AND before IS DISTINCT FROM 'billed') THEN
        IF NOT EXISTS (SELECT 1 FROM canteiro.maintenance_lots l WHERE (l.tenant_id,l.lot_id)=(NEW.tenant_id,NEW.lot_id)
            AND canteiro.maintenance_executes(NEW.tenant_id,NEW.work_id,NEW.actor_id,l.supplier_id)) THEN
            RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='A validação cabe à fornecedora deste lote.';
        END IF;
        IF EXISTS (SELECT 1 FROM canteiro.maintenance_measurement_versions v
            WHERE (v.tenant_id,v.measurement_id,v.state,v.actor_id)=(NEW.tenant_id,NEW.measurement_id,'conference',NEW.actor_id)) THEN
            RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Quem preparou a medição não a valida. Peça a outra pessoa da fornecedora.';
        END IF;
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER a_maintenance_measurement_supplier BEFORE INSERT ON canteiro.maintenance_measurement_versions
    FOR EACH ROW EXECUTE FUNCTION canteiro.maintenance_measurement_supplier();

CREATE FUNCTION canteiro.maintenance_request_segregation() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    IF NEW.state='approved' AND NEW.actor_id=NEW.author_id THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Quem fez o pedido não o aprova. Peça a análise a outra pessoa da coordenação.';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER a_maintenance_request_segregation BEFORE INSERT ON canteiro.maintenance_request_versions
    FOR EACH ROW EXECUTE FUNCTION canteiro.maintenance_request_segregation();

-- A revisão da ordem conserva também o que foi informado e ainda não decidido.
CREATE FUNCTION canteiro.maintenance_order_keeps_reports() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    IF NEW.state NOT IN ('cancelled','concluded') AND EXISTS (
        SELECT 1 FROM canteiro.maintenance_reports r
        JOIN canteiro.maintenance_report_items i ON (i.tenant_id,i.report_id)=(r.tenant_id,r.id)
        LEFT JOIN canteiro.maintenance_order_items s ON (s.tenant_id,s.order_id,s.content,s.code)=(r.tenant_id,r.order_id,NEW.content,i.code)
        WHERE (r.tenant_id,r.order_id)=(NEW.tenant_id,NEW.order_id)
          AND canteiro.maintenance_report_outcome(r.tenant_id,r.id)<>'refused'
        GROUP BY i.code,s.quantity HAVING s.quantity IS NULL OR SUM(i.quantity)>s.quantity) THEN
        RAISE EXCEPTION USING ERRCODE='CT360',
            MESSAGE='A revisão precisa conservar os serviços e as quantidades já informados, inclusive os que aguardam conferência.';
    END IF;
    RETURN NULL;
END $$;
CREATE TRIGGER maintenance_order_keeps_reports AFTER INSERT ON canteiro.maintenance_order_versions
    FOR EACH ROW EXECUTE FUNCTION canteiro.maintenance_order_keeps_reports();
CREATE FUNCTION canteiro.maintenance_decision_complete() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    IF NEW.outcome='confirmed' AND EXISTS (SELECT 1 FROM canteiro.maintenance_report_items i
        WHERE (i.tenant_id,i.report_id)=(NEW.tenant_id,NEW.report_id) AND NOT EXISTS (
            SELECT 1 FROM canteiro.maintenance_consumptions x
            WHERE (x.tenant_id,x.report_id,x.code,x.quantity)=(i.tenant_id,i.report_id,i.code,i.quantity))) THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='A ordem autorizada não contém todos os serviços desta execução. Revise a ordem antes de confirmar.';
    END IF;
    RETURN NULL;
END $$;
-- Depois de maintenance_decision_effect, na ordem alfabética.
CREATE TRIGGER z_maintenance_decision_complete AFTER INSERT ON canteiro.maintenance_report_decisions
    FOR EACH ROW EXECUTE FUNCTION canteiro.maintenance_decision_complete();

-- Cobrança recusada ou retirada devolve a medição. Medição validada e ainda não
-- cobrada pode ser cancelada pela fiscalização para medir de novo.
CREATE OR REPLACE FUNCTION canteiro.maintenance_measurement_guard() RETURNS TRIGGER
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
                ('divergent','conference'),('divergent','cancelled'),('validated','billed'),('validated','cancelled'),('billed','validated'))
            OR (prior.state='billed' AND canteiro.request_outcome(prior.tenant_id,prior.billing_id) NOT IN ('rejected','withdrawn')))) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Confira a versão e a situação da medição.';
    END IF;
    IF NEW.state IN ('conference','cancelled') AND NOT canteiro.maintenance_role(NEW.tenant_id,NEW.work_id,NEW.actor_id,'inspector') THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='A medição é preparada pela fiscalização vinculada a este ativo.';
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

-- Teto da manutenção: valor vigente menos o já medido em definitivo pelos serviços do contrato.
CREATE FUNCTION canteiro.maintenance_ceiling(tenant UUID, contract UUID) RETURNS NUMERIC
LANGUAGE sql STABLE SET search_path=pg_catalog,pg_temp AS $$
    SELECT COALESCE(canteiro.contract_current_value(tenant,contract),0)-COALESCE((
        SELECT SUM(f.base_amount) FROM canteiro.measurement_records r JOIN canteiro.measurement_finalizations f
          ON (f.tenant_id,f.contract_id,f.work_id,f.measurement_id,f.definitive_version)=
             (r.tenant_id,r.contract_id,r.work_id,r.id,r.current_version)
        WHERE (r.tenant_id,r.contract_id)=(tenant,contract)),0)
$$;
REVOKE ALL ON FUNCTION canteiro.maintenance_ceiling(UUID,UUID) FROM PUBLIC;
CREATE FUNCTION canteiro.maintenance_ceiling_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE ceiling NUMERIC;
BEGIN
    PERFORM canteiro.maintenance_lock(NEW.tenant_id,NEW.contract_id);
    ceiling := canteiro.maintenance_ceiling(NEW.tenant_id,NEW.contract_id);
    IF TG_TABLE_NAME='maintenance_order_versions' THEN
        IF (SELECT COALESCE(SUM(b.consumed+b.reserved),0) FROM canteiro.maintenance_lots l
            CROSS JOIN LATERAL canteiro.maintenance_lot_balance(l.tenant_id,l.lot_id) b
            WHERE (l.tenant_id,l.contract_id)=(NEW.tenant_id,NEW.contract_id))>ceiling THEN
            RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='O saldo do contrato, já sem os serviços medidos, não cobre esta ordem.';
        END IF;
    ELSIF EXISTS (SELECT 1 FROM canteiro.maintenance_lots l WHERE (l.tenant_id,l.contract_id)=(NEW.tenant_id,NEW.contract_id))
        AND (SELECT SUM(l.credit_limit) FROM canteiro.maintenance_lots l
             WHERE (l.tenant_id,l.contract_id)=(NEW.tenant_id,NEW.contract_id))>ceiling THEN
        RAISE EXCEPTION USING ERRCODE='CT360',
            MESSAGE='A soma dos limites dos lotes de manutenção ultrapassa o saldo do contrato. Ajuste os lotes antes de continuar.';
    END IF;
    RETURN NULL;
END $$;
CREATE TRIGGER maintenance_ceiling_guard AFTER INSERT ON canteiro.maintenance_order_versions
    FOR EACH ROW WHEN (NEW.state IN ('submitted','issued')) EXECUTE FUNCTION canteiro.maintenance_ceiling_guard();
CREATE TRIGGER maintenance_ceiling_guard AFTER INSERT ON canteiro.maintenance_lot_versions
    FOR EACH ROW EXECUTE FUNCTION canteiro.maintenance_ceiling_guard();
CREATE TRIGGER maintenance_ceiling_guard AFTER INSERT ON canteiro.contract_amendments
    FOR EACH ROW EXECUTE FUNCTION canteiro.maintenance_ceiling_guard();

-- O encerramento não antecede a manutenção executada, mesmo sem conferência.
CREATE FUNCTION canteiro.closure_after_maintenance() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    IF NEW.kind<>'reinstatement' AND EXISTS (SELECT 1 FROM canteiro.maintenance_reports r
        WHERE (r.tenant_id,r.contract_id)=(NEW.tenant_id,NEW.contract_id) AND r.performed_on>NEW.effective_on
          AND canteiro.maintenance_report_outcome(r.tenant_id,r.id)<>'refused') THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Há manutenção executada depois desta data. O encerramento não pode anteceder a execução registrada.';
    END IF;
    RETURN NEW;
END $$;
-- Depois de contract_closure_guard, que já bloqueou o contrato.
CREATE TRIGGER z_closure_after_maintenance BEFORE INSERT ON canteiro.contract_closures
    FOR EACH ROW EXECUTE FUNCTION canteiro.closure_after_maintenance();

-- Pedido feito antes do encerramento não vira compromisso depois dele.
CREATE FUNCTION canteiro.closed_contract_decision() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE r canteiro.authorized_requests%ROWTYPE;
BEGIN
    SELECT * INTO r FROM canteiro.authorized_requests x WHERE (x.tenant_id,x.id)=(NEW.tenant_id,NEW.request_id);
    IF NEW.approved AND r.contract_id IS NOT NULL AND r.kind IN ('commitment','advance') THEN
        PERFORM canteiro.contract_closure_lock(NEW.tenant_id,r.contract_id,false);
        IF canteiro.contract_closed_on(NEW.tenant_id,r.contract_id) IS NOT NULL
           AND NOT EXISTS (SELECT 1 FROM canteiro.maintenance_measurements m
                WHERE (m.tenant_id,m.contract_id,m.billing_id,m.amount)=(r.tenant_id,r.contract_id,r.id,r.amount)) THEN
            RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Este contrato foi encerrado e não aceita novos compromissos. Recuse ou retire o pedido.';
        END IF;
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER closed_contract_decision BEFORE INSERT ON canteiro.authorized_decisions
    FOR EACH ROW EXECUTE FUNCTION canteiro.closed_contract_decision();
REVOKE ALL ON FUNCTION canteiro.maintenance_report_supplier(), canteiro.maintenance_measurement_supplier(),
    canteiro.maintenance_request_segregation(), canteiro.maintenance_order_keeps_reports(),
    canteiro.maintenance_decision_complete(), canteiro.maintenance_ceiling_guard(),
    canteiro.closure_after_maintenance(), canteiro.closed_contract_decision() FROM PUBLIC;
