-- #60, MED04 e BR27. Correções da terceira revisão independente da implantação
-- assistida. Nada das migrações anteriores é editado; as funções abaixo
-- substituem as anteriores com a mesma assinatura e mantêm os privilégios.

-- A fila da obra é tomada com as colunas da própria linha, sem serializar a
-- linha inteira. As duas tabelas do gatilho têm tenant_id, contract_id,
-- work_id e action.
CREATE OR REPLACE FUNCTION canteiro.chain_lock_first() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    IF NEW.tenant_id IS DISTINCT FROM NULLIF(current_setting('canteiro.tenant_id',true),'')::UUID
       OR NEW.contract_id IS NULL OR NEW.work_id IS NULL
       OR (TG_TABLE_NAME='authorized_requests' AND NEW.action='authorize_payment') THEN
        RETURN NEW;
    END IF;
    PERFORM canteiro.measurement_chain_lock(NEW.tenant_id,NEW.contract_id,NEW.work_id);
    RETURN NEW;
END $$;

-- Sem uso desde a 0067: o congelamento da decomposição passou a usar
-- implantation_revertible e a consulta própria da aplicação.
DROP FUNCTION canteiro.implantation_plan_versions(UUID,UUID);

-- Cronograma aprovado com vigência futura que troca a decomposição: a mensagem
-- diz até quando a carga espera, o que fazer nessa data e que qualquer medição
-- registrada antes disso torna a implantação impossível. A regra é a mesma da
-- 0067 (opção restritiva, pendente de confirmação, decisão 0002).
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
            RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Este contrato tem cronograma aprovado que troca a decomposição em '||to_char(upcoming,'DD/MM/YYYY')||'. '
                ||CASE WHEN NEW.action='load'
                    THEN 'O saldo do sistema anterior seria conferido com etapas que deixam de valer nessa data, por isso a implantação não pode ser carregada antes dela. A partir de '||to_char(upcoming,'DD/MM/YYYY')||', carregue o arquivo conferido com as etapas novas.'
                    ELSE 'O saldo deste lote foi conferido com etapas que deixam de valer nessa data, por isso ele não pode ser aceito. Descarte o lote e, a partir de '||to_char(upcoming,'DD/MM/YYYY')||', carregue o arquivo conferido com as etapas novas.' END
                ||' Até lá, não registre medição nesta obra: qualquer medição registrada, mesmo um rascunho depois descartado, torna a implantação impossível.';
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
