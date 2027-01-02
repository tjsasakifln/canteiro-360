-- #60, MED04 e BR27. Correções da segunda revisão independente da implantação assistida.

-- Ordem única das travas: primeiro a fila das medições da obra, depois a trava
-- do contrato. Pedidos de medição e versões de medição tomavam a trava
-- compartilhada do contrato (closed_contract_guard) antes da fila da obra, o
-- contrário do aceite e da reversão da implantação. Este gatilho dispara antes
-- dos demais (ordem alfabética) e toma a fila da obra primeiro. Só age quando a
-- sessão já está na empresa da linha; sem isso, as guardas seguintes recusam.
CREATE FUNCTION canteiro.chain_lock_first() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE r JSONB := to_jsonb(NEW);
BEGIN
    IF NEW.tenant_id IS DISTINCT FROM NULLIF(current_setting('canteiro.tenant_id',true),'')::UUID
       OR r->>'contract_id' IS NULL OR r->>'work_id' IS NULL
       OR (TG_TABLE_NAME='authorized_requests' AND COALESCE(r->>'action','authorize_payment')='authorize_payment') THEN
        RETURN NEW;
    END IF;
    PERFORM canteiro.measurement_chain_lock(NEW.tenant_id,(r->>'contract_id')::UUID,(r->>'work_id')::UUID);
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.chain_lock_first() FROM PUBLIC;
CREATE TRIGGER chain_lock_first BEFORE INSERT ON canteiro.authorized_requests
    FOR EACH ROW EXECUTE FUNCTION canteiro.chain_lock_first();
CREATE TRIGGER chain_lock_first BEFORE INSERT ON canteiro.measurement_versions
    FOR EACH ROW EXECUTE FUNCTION canteiro.chain_lock_first();

-- Lote aceito que ainda pode ser revertido: nenhuma medição na obra e nenhum
-- título, pedido ou aditivo do contrato depois do aceite.
CREATE FUNCTION canteiro.implantation_revertible(p_tenant UUID, p_batch UUID) RETURNS BOOLEAN
LANGUAGE sql STABLE SET search_path=pg_catalog,pg_temp AS $$
    WITH a AS (SELECT b.tenant_id,b.contract_id,b.work_id,e.recorded_at FROM canteiro.implantation_batches b
        JOIN canteiro.implantation_events e ON (e.tenant_id,e.batch_id,e.state)=(b.tenant_id,b.id,'accepted')
        WHERE (b.tenant_id,b.id)=(p_tenant,p_batch) AND canteiro.implantation_state(b.tenant_id,b.id)='accepted')
    SELECT EXISTS (SELECT 1 FROM a)
       AND NOT EXISTS (SELECT 1 FROM canteiro.measurement_records r, a
            WHERE (r.tenant_id,r.contract_id,r.work_id)=(a.tenant_id,a.contract_id,a.work_id))
       AND NOT EXISTS (SELECT 1 FROM canteiro.financial_titles t, a
            WHERE (t.tenant_id,t.contract_id)=(a.tenant_id,a.contract_id) AND t.recorded_at>a.recorded_at)
       AND NOT EXISTS (SELECT 1 FROM canteiro.authorized_requests q, a
            WHERE (q.tenant_id,q.contract_id)=(a.tenant_id,a.contract_id) AND q.recorded_at>a.recorded_at)
       AND NOT EXISTS (SELECT 1 FROM canteiro.contract_amendments m, a
            WHERE (m.tenant_id,m.contract_id)=(a.tenant_id,a.contract_id) AND m.recorded_at>a.recorded_at)
$$;
REVOKE ALL ON FUNCTION canteiro.implantation_revertible(UUID,UUID) FROM PUBLIC;

-- A decomposição presa pela implantação continua presa depois da primeira
-- medição, somada ao congelamento próprio das medições (opção restritiva,
-- pendente de confirmação). A mensagem oferece só a saída que existe: descartar
-- o lote em conferência, reverter o lote aceito ainda não usado, ou, quando a
-- reversão já não é possível, o caminho formal do contrato.
CREATE OR REPLACE FUNCTION canteiro.implantation_plan_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE proposed BIGINT;
DECLARE conferring BOOLEAN;
DECLARE revertible BOOLEAN;
DECLARE used BOOLEAN;
DECLARE subject TEXT;
DECLARE way TEXT;
BEGIN
    PERFORM canteiro.contract_closure_lock(NEW.tenant_id,NEW.contract_id,false);
    IF TG_TABLE_NAME='contract_execution_schedule_approvals' THEN
        SELECT s.global_plan_version INTO proposed FROM canteiro.contract_execution_schedules s
        WHERE (s.tenant_id,s.contract_id,s.version)=(NEW.tenant_id,NEW.contract_id,NEW.version);
    END IF;
    SELECT COALESCE(bool_or(x.state IN ('loaded','simulated')),false),
           COALESCE(bool_or(x.state='accepted' AND canteiro.implantation_revertible(x.tenant_id,x.id)),false),
           COALESCE(bool_or(x.state='accepted' AND NOT canteiro.implantation_revertible(x.tenant_id,x.id)),false)
      INTO conferring,revertible,used
      FROM (SELECT b.tenant_id,b.id,canteiro.implantation_state(b.tenant_id,b.id) AS state
              FROM canteiro.implantation_batches b
             WHERE (b.tenant_id,b.contract_id)=(NEW.tenant_id,NEW.contract_id)
               AND (TG_TABLE_NAME='contract_global_plans' OR b.global_plan_version IS DISTINCT FROM proposed)) x
     WHERE x.state IN ('loaded','simulated','accepted');
    IF NOT (conferring OR revertible OR used) THEN
        RETURN NEW;
    END IF;
    subject := CASE WHEN TG_TABLE_NAME='contract_global_plans'
        THEN 'A decomposição está presa a uma implantação de obra: os saldos do sistema anterior foram conferidos com estas etapas.'
        ELSE 'Este cronograma usa outra decomposição que a da implantação de obra: os saldos do sistema anterior foram conferidos com as etapas atuais.' END;
    IF used THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE=subject||' A implantação aceita já foi usada por medição, título financeiro, pedido ou aditivo e não pode mais ser revertida. Preserve a referência e use um suplemento formal para futuras alterações.';
    END IF;
    way := CASE WHEN conferring AND revertible THEN 'descarte o lote em conferência ou reverta a implantação aceita'
        WHEN conferring THEN 'descarte o lote em conferência'
        ELSE 'reverta a implantação aceita' END;
    RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE=subject||' Para mudar as etapas, '||way||' em Implantação de obra existente e carregue o arquivo de novo.';
END $$;

-- A carga e o aceite recusam quando há cronograma aprovado, com vigência futura,
-- que troca a decomposição: o saldo conferido deixaria de servir quando ele
-- entrasse em vigor, e as telas que usam o saldo passariam a recusar. Quem
-- grava outro autor na carga recebe motivo próprio.
CREATE OR REPLACE FUNCTION canteiro.implantation_event_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE b canteiro.implantation_batches%ROWTYPE;
DECLARE prior canteiro.implantation_events%ROWTYPE;
DECLARE accepted_at TIMESTAMPTZ;
DECLARE upcoming DATE;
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
        IF NEW.actor_id<>b.actor_id THEN
            RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='A carga do lote precisa ser registrada por quem enviou o arquivo.';
        END IF;
        -- Um lote vivo por obra, inclusive para o mesmo arquivo enviado de novo.
        IF EXISTS (SELECT 1 FROM canteiro.implantation_batches o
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
    IF NEW.action IN ('load','accept') THEN
        SELECT min(s.effective_on) INTO upcoming FROM canteiro.contract_execution_schedules s
          JOIN canteiro.contract_execution_schedule_approvals ap ON (ap.tenant_id,ap.contract_id,ap.version)=(s.tenant_id,s.contract_id,s.version)
         WHERE (s.tenant_id,s.contract_id)=(b.tenant_id,b.contract_id)
           AND s.effective_on>(clock_timestamp() AT TIME ZONE 'America/Sao_Paulo')::DATE
           AND s.global_plan_version IS DISTINCT FROM b.global_plan_version;
        IF upcoming IS NOT NULL THEN
            RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Este contrato tem cronograma aprovado que troca a decomposição em '||to_char(upcoming,'DD/MM/YYYY')||'. O saldo do sistema anterior seria conferido com etapas que deixam de valer nessa data. Carregue a implantação a partir dessa data, com a decomposição nova.';
        END IF;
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
