-- #60, MED04 e BR27. Correções da revisão independente da implantação assistida.

-- O mesmo arquivo pode voltar depois de um lote descartado ou revertido. O que
-- impede dois lotes vivos na mesma obra é a guarda da carga, sob a trava das
-- medições da obra: só um lote carregado, conferido ou aceito por vez.
ALTER TABLE canteiro.implantation_batches
    DROP CONSTRAINT implantation_batches_tenant_id_contract_id_work_id_sha256_key;
CREATE INDEX implantation_batches_sha ON canteiro.implantation_batches(tenant_id,contract_id,work_id,sha256);

-- Lote que ainda prende a base do contrato: em conferência ou aceito.
CREATE FUNCTION canteiro.implantation_plan_versions(p_tenant UUID, p_contract UUID) RETURNS TABLE(plan BIGINT)
LANGUAGE sql STABLE SET search_path=pg_catalog,pg_temp AS $$
    SELECT b.global_plan_version FROM canteiro.implantation_batches b
    WHERE (b.tenant_id,b.contract_id)=(p_tenant,p_contract)
      AND canteiro.implantation_state(b.tenant_id,b.id) IN ('loaded','simulated','accepted')
$$;
REVOKE ALL ON FUNCTION canteiro.implantation_plan_versions(UUID,UUID) FROM PUBLIC;

-- Aceite e reversão esperam os atos do contrato em curso (pedidos, aditivos,
-- planos e títulos tomam a mesma trava compartilhada) e os atos novos esperam
-- por eles. Assim a reversão sempre enxerga o ato posterior já confirmado.
CREATE OR REPLACE FUNCTION canteiro.implantation_event_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE b canteiro.implantation_batches%ROWTYPE;
DECLARE prior canteiro.implantation_events%ROWTYPE;
DECLARE accepted_at TIMESTAMPTZ;
BEGIN
    SELECT * INTO b FROM canteiro.implantation_batches x WHERE (x.tenant_id,x.id)=(NEW.tenant_id,NEW.batch_id);
    -- Mesma fila das medições da obra: aceite, reversão e nova medição não se cruzam.
    PERFORM canteiro.measurement_chain_lock(b.tenant_id,b.contract_id,b.work_id);
    IF NEW.action IN ('accept','revert') THEN
        PERFORM canteiro.contract_closure_lock(b.tenant_id,b.contract_id,true);
    END IF;
    SELECT * INTO prior FROM canteiro.implantation_events e
    WHERE (e.tenant_id,e.batch_id)=(NEW.tenant_id,NEW.batch_id) ORDER BY e.version DESC LIMIT 1;
    IF NEW.version<>COALESCE(prior.version,0)+1
       OR (prior.version IS NULL)<>(NEW.action='load')
       OR (prior.version IS NOT NULL AND (prior.state,NEW.action) NOT IN (('loaded','simulate'),
            ('simulated','approve_difference'),('simulated','accept'),('loaded','discard'),
            ('simulated','discard'),('accepted','revert'))) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Confira a versão e a situação do lote de implantação.';
    END IF;
    IF NEW.action='load' THEN
        -- Um lote vivo por obra, inclusive para o mesmo arquivo enviado de novo.
        IF NEW.actor_id<>b.actor_id OR EXISTS (SELECT 1 FROM canteiro.implantation_batches o
            WHERE (o.tenant_id,o.contract_id,o.work_id)=(b.tenant_id,b.contract_id,b.work_id) AND o.id<>b.id
              AND canteiro.implantation_state(o.tenant_id,o.id) IN ('loaded','simulated','accepted')) THEN
            RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Esta obra já tem um lote de implantação em conferência ou aceito. Conclua ou reverta esse lote antes de carregar outro.';
        END IF;
        IF canteiro.contract_closed_on(b.tenant_id,b.contract_id) IS NOT NULL THEN
            RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Este contrato foi encerrado e não aceita implantação.';
        END IF;
    END IF;
    IF NEW.action IN ('load','accept') AND EXISTS (SELECT 1 FROM canteiro.measurement_records r
        WHERE (r.tenant_id,r.contract_id,r.work_id)=(b.tenant_id,b.contract_id,b.work_id)) THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Esta obra já tem medição registrada no Canteiro 360. A implantação só vale antes da primeira medição.';
    END IF;
    IF NEW.action='accept' THEN
        -- O lote inteiro vale ou nada vale.
        IF b.cutoff IS NULL OR EXISTS (SELECT 1 FROM canteiro.implantation_lines l
                WHERE (l.tenant_id,l.batch_id)=(b.tenant_id,b.id) AND l.error IS NOT NULL)
           OR EXISTS (SELECT 1 FROM canteiro.implantation_lines l
                LEFT JOIN canteiro.implantation_results r ON (r.tenant_id,r.batch_id,r.line_no)=(l.tenant_id,l.batch_id,l.line_no)
                WHERE (l.tenant_id,l.batch_id)=(b.tenant_id,b.id) AND (r.line_no IS NULL OR r.error IS NOT NULL)) THEN
            RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='O lote tem linha recusada. Nenhuma linha vale até todas estarem corretas. Descarte o lote e carregue o arquivo corrigido.';
        END IF;
        IF EXISTS (SELECT 1 FROM canteiro.implantation_results r
            LEFT JOIN canteiro.implantation_approvals a ON (a.tenant_id,a.batch_id,a.line_no)=(r.tenant_id,r.batch_id,r.line_no)
            WHERE (r.tenant_id,r.batch_id)=(b.tenant_id,b.id) AND r.difference<>0 AND a.line_no IS NULL) THEN
            RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Há diferença entre o valor informado e o cálculo atual sem aprovação.';
        END IF;
    END IF;
    IF NEW.action='revert' THEN
        -- Qualquer medição da obra, mesmo rascunho descartado, pode ter partido
        -- do saldo implantado. Na dúvida, a correção é por lançamento próprio.
        IF EXISTS (SELECT 1 FROM canteiro.measurement_records r
            WHERE (r.tenant_id,r.contract_id,r.work_id)=(b.tenant_id,b.contract_id,b.work_id)) THEN
            RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Esta obra já tem medição registrada no Canteiro 360, ainda que em rascunho ou descartada. A implantação não pode mais ser revertida. Corrija por lançamento próprio.';
        END IF;
        SELECT e.recorded_at INTO accepted_at FROM canteiro.implantation_events e
        WHERE (e.tenant_id,e.batch_id,e.state)=(b.tenant_id,b.id,'accepted');
        IF EXISTS (SELECT 1 FROM canteiro.financial_titles t WHERE (t.tenant_id,t.contract_id)=(b.tenant_id,b.contract_id) AND t.recorded_at>accepted_at)
           OR EXISTS (SELECT 1 FROM canteiro.authorized_requests q WHERE (q.tenant_id,q.contract_id)=(b.tenant_id,b.contract_id) AND q.recorded_at>accepted_at)
           OR EXISTS (SELECT 1 FROM canteiro.contract_amendments m WHERE (m.tenant_id,m.contract_id)=(b.tenant_id,b.contract_id) AND m.recorded_at>accepted_at) THEN
            RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Depois do aceite, o contrato recebeu título financeiro, pedido ou aditivo. A implantação não pode mais ser revertida. Corrija por lançamento próprio.';
        END IF;
    END IF;
    RETURN NEW;
END $$;

-- Títulos do contrato entram na mesma trava compartilhada que pedidos e aditivos
-- já tomam, para não cruzar com o aceite ou a reversão da implantação.
CREATE FUNCTION canteiro.implantation_title_lock() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    IF NEW.contract_id IS NOT NULL THEN
        PERFORM canteiro.contract_closure_lock(NEW.tenant_id,NEW.contract_id,false);
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER implantation_title_lock BEFORE INSERT ON canteiro.financial_titles
    FOR EACH ROW EXECUTE FUNCTION canteiro.implantation_title_lock();

-- Enquanto houver lote em conferência ou aceito, a decomposição e o cronograma
-- aprovado ficam presos à base usada na carga. Depois da primeira medição, a
-- decomposição já fica congelada pela própria medição.
CREATE FUNCTION canteiro.implantation_plan_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE proposed BIGINT;
BEGIN
    PERFORM canteiro.contract_closure_lock(NEW.tenant_id,NEW.contract_id,false);
    IF TG_TABLE_NAME='contract_global_plans' THEN
        IF EXISTS (SELECT 1 FROM canteiro.implantation_plan_versions(NEW.tenant_id,NEW.contract_id)) THEN
            RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='A decomposição está presa a uma implantação de obra em conferência ou aceita. Para mudar as etapas, descarte ou reverta a implantação antes.';
        END IF;
    ELSE
        SELECT s.global_plan_version INTO proposed FROM canteiro.contract_execution_schedules s
        WHERE (s.tenant_id,s.contract_id,s.version)=(NEW.tenant_id,NEW.contract_id,NEW.version);
        IF EXISTS (SELECT 1 FROM canteiro.implantation_plan_versions(NEW.tenant_id,NEW.contract_id) v
            WHERE v.plan IS DISTINCT FROM proposed) THEN
            RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Este cronograma usa outra decomposição que a da implantação de obra em conferência ou aceita. Descarte ou reverta a implantação antes de aprovar.';
        END IF;
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.implantation_title_lock(), canteiro.implantation_plan_guard() FROM PUBLIC;
CREATE TRIGGER implantation_plan_guard BEFORE INSERT ON canteiro.contract_global_plans
    FOR EACH ROW EXECUTE FUNCTION canteiro.implantation_plan_guard();
CREATE TRIGGER implantation_plan_guard BEFORE INSERT ON canteiro.contract_execution_schedule_approvals
    FOR EACH ROW EXECUTE FUNCTION canteiro.implantation_plan_guard();
