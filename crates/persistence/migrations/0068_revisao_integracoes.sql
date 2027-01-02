-- Issue 61, revisão independente. Nada da 0066 é editado; as funções abaixo
-- substituem as anteriores com a mesma assinatura e mantêm os privilégios.
--
-- 1. Responsável por geração: quem trocou o segredo por último responde pela
--    conexão. A conexão só funciona enquanto essa pessoa administra a empresa.
-- 2. Avisos recebidos, operações e reconciliação conferem situação e papel.
-- 3. Espera crescente entre tentativas, gravada no banco.
-- 4. Revisão substituída antes do envio não é enviada para assinatura.
-- 5. SICOP e SGPe recusados por palavra inteira, não por trecho de palavra.
-- 6. Aviso por e-mail ao responsável quando uma operação termina sem sucesso.

-- 5. Palavra inteira: "Sicoplast" é nome privado legítimo; "sicop" isolado não.
ALTER TABLE canteiro.integration_connections
    DROP CONSTRAINT integration_connections_label_check,
    DROP CONSTRAINT integration_connections_account_ref_check,
    DROP CONSTRAINT integration_connections_destination_url_check,
    ADD CONSTRAINT integration_connections_label_check CHECK (char_length(btrim(label)) BETWEEN 2 AND 80
        AND label !~* '(^|[^a-z])(sicop|sgpe)([^a-z]|$)'),
    ADD CONSTRAINT integration_connections_account_ref_check CHECK (account_ref ~ '^[A-Za-z0-9._-]{1,120}$'
        AND account_ref !~* '(^|[^a-z])(sicop|sgpe)([^a-z]|$)'),
    ADD CONSTRAINT integration_connections_destination_url_check CHECK (
        destination_url ~ '^https://[a-z0-9.-]+(:[0-9]{1,5})?(/[A-Za-z0-9._~/-]*)?$'
        AND destination_url !~* '((^|[^a-z])(sicop|sgpe)([^a-z]|$)|\.gov\.br[:/]|\.gov\.br$)'
        AND char_length(destination_url)<=300);

-- 4. Desfecho próprio para revisão substituída antes do envio, e a espera
--    planejada registrada junto de cada tentativa.
ALTER TABLE canteiro.external_attempts
    DROP CONSTRAINT external_attempts_outcome_check,
    ADD CONSTRAINT external_attempts_outcome_check CHECK (outcome IN
        ('accepted','rejected','timeout','unavailable','found','not_found','blocked','superseded')),
    ADD CONSTRAINT external_attempts_superseded_submit CHECK (action='submit' OR outcome<>'superseded'),
    ADD COLUMN retry_after TIMESTAMPTZ;

-- 1. Responsável da geração atual do segredo.
CREATE FUNCTION canteiro.integration_responsible(tenant UUID, connection UUID) RETURNS UUID
LANGUAGE sql STABLE SET search_path=pg_catalog,pg_temp AS $$
    SELECT s.actor_id FROM canteiro.integration_secrets s
    WHERE (s.tenant_id,s.connection_id)=(tenant,connection) ORDER BY s.generation DESC LIMIT 1
$$;
REVOKE ALL ON FUNCTION canteiro.integration_responsible(UUID,UUID) FROM PUBLIC;

-- Conexão que pode agir agora: ativa e com responsável administrador vigente.
CREATE FUNCTION canteiro.integration_usable(tenant UUID, connection UUID) RETURNS BOOLEAN
LANGUAGE sql STABLE SET search_path=pg_catalog,pg_temp AS $$
    SELECT COALESCE(canteiro.integration_situation(tenant,connection)='active'
        AND canteiro.integration_administrator(tenant,canteiro.integration_responsible(tenant,connection)),false)
$$;
REVOKE ALL ON FUNCTION canteiro.integration_usable(UUID,UUID) FROM PUBLIC;

-- 3. Espera depois da tentativa n: 30 s, 2 min, 10 min, 30 min e 2 h.
CREATE FUNCTION canteiro.external_retry_delay(n INTEGER) RETURNS INTERVAL
LANGUAGE sql IMMUTABLE SET search_path=pg_catalog,pg_temp AS $$
    SELECT CASE WHEN n<=1 THEN interval '30 seconds' WHEN n=2 THEN interval '2 minutes'
        WHEN n=3 THEN interval '10 minutes' WHEN n=4 THEN interval '30 minutes' ELSE interval '2 hours' END
$$;
REVOKE ALL ON FUNCTION canteiro.external_retry_delay(INTEGER) FROM PUBLIC;

-- Troca de segredo só por quem administra, como a criação.
CREATE OR REPLACE FUNCTION canteiro.integration_secret_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE k TEXT;
BEGIN
    PERFORM pg_advisory_xact_lock(hashtextextended(NEW.tenant_id::TEXT||NEW.connection_id::TEXT,6101));
    IF NEW.generation<>1+COALESCE((SELECT max(s.generation) FROM canteiro.integration_secrets s
        WHERE (s.tenant_id,s.connection_id)=(NEW.tenant_id,NEW.connection_id)),0) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='A conexão mudou. Atualize a página.';
    END IF;
    IF NOT canteiro.integration_administrator(NEW.tenant_id,NEW.actor_id) THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Só quem administra a empresa troca o segredo de uma conexão.';
    END IF;
    IF canteiro.integration_situation(NEW.tenant_id,NEW.connection_id)='revoked' THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Esta conexão foi revogada. Crie uma nova conexão se ainda precisar dela.';
    END IF;
    SELECT c.kind INTO k FROM canteiro.integration_connections c WHERE (c.tenant_id,c.id)=(NEW.tenant_id,NEW.connection_id);
    IF (k='api_client')<>(NEW.secret_hash IS NOT NULL) THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='O segredo não corresponde ao tipo de conexão.';
    END IF;
    RETURN NEW;
END $$;

-- Novos pedidos e avisos só por conexão que pode agir agora.
CREATE OR REPLACE FUNCTION canteiro.external_operation_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE k TEXT;
BEGIN
    SELECT c.kind INTO k FROM canteiro.integration_connections c WHERE (c.tenant_id,c.id)=(NEW.tenant_id,NEW.connection_id);
    IF (NEW.kind='signature_request' AND k<>'signature_provider') OR (NEW.kind='webhook_delivery' AND k<>'outbound_webhook')
        OR NOT canteiro.integration_usable(NEW.tenant_id,NEW.connection_id) THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Escolha uma conexão ativa do tipo adequado.';
    END IF;
    RETURN NEW;
END $$;

-- Ordem das tentativas com o desfecho novo entre os finais.
CREATE OR REPLACE FUNCTION canteiro.external_attempt_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE
    op canteiro.external_operations%ROWTYPE;
    last canteiro.external_attempts%ROWTYPE;
    n INTEGER;
BEGIN
    PERFORM pg_advisory_xact_lock(hashtextextended(NEW.tenant_id::TEXT||NEW.operation_id::TEXT,6103));
    SELECT * INTO op FROM canteiro.external_operations o WHERE (o.tenant_id,o.id)=(NEW.tenant_id,NEW.operation_id);
    SELECT count(*) INTO n FROM canteiro.external_attempts a WHERE (a.tenant_id,a.operation_id)=(NEW.tenant_id,NEW.operation_id);
    SELECT * INTO last FROM canteiro.external_attempts a WHERE (a.tenant_id,a.operation_id)=(NEW.tenant_id,NEW.operation_id)
        ORDER BY a.attempt DESC LIMIT 1;
    IF NEW.attempt<>n+1 THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='A operação mudou. Consulte a situação antes de continuar.';
    END IF;
    IF n>0 AND last.outcome IN ('accepted','found','rejected','blocked','superseded') THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Esta operação externa já terminou.';
    END IF;
    IF op.kind='signature_request' THEN
        IF NEW.action='submit' AND n>0 AND NOT (last.action='lookup' AND last.outcome='not_found') THEN
            RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Consulte o resultado no provedor antes de enviar de novo.';
        END IF;
        IF NEW.action='lookup' AND n=0 THEN
            RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Não há envio a consultar.';
        END IF;
    ELSIF NEW.action='lookup' THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='O aviso para sistema externo não tem consulta de resultado.';
    END IF;
    RETURN NEW;
END $$;

-- 1 e 2. Credencial de API: responsável da geração atual, administrador vigente.
CREATE OR REPLACE FUNCTION canteiro_meta.integration_credential(p_prefix TEXT, p_hash BYTEA)
RETURNS TABLE(tenant UUID, connection UUID, generation BIGINT, scopes TEXT[], scope_ids UUID[], responsible UUID)
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,pg_temp SET row_security=on AS $$
DECLARE
    k canteiro_meta.integration_keys%ROWTYPE;
    prev TEXT := COALESCE(current_setting('canteiro.tenant_id',true),'');
BEGIN
    SELECT * INTO k FROM canteiro_meta.integration_keys x WHERE x.key=p_prefix AND p_prefix ~ '^[a-z2-7]{12}$';
    IF NOT FOUND THEN RETURN; END IF;
    PERFORM set_config('canteiro.tenant_id',k.tenant_id::TEXT,true);
    RETURN QUERY SELECT c.tenant_id,c.id,s.generation,c.scopes,c.scope_ids,s.actor_id
        FROM canteiro.integration_secrets s
        JOIN canteiro.integration_connections c ON (c.tenant_id,c.id)=(s.tenant_id,s.connection_id)
        WHERE s.tenant_id=k.tenant_id AND s.prefix=p_prefix AND s.secret_hash=p_hash AND c.kind='api_client'
          AND s.generation=(SELECT max(x.generation) FROM canteiro.integration_secrets x
              WHERE (x.tenant_id,x.connection_id)=(s.tenant_id,s.connection_id))
          AND canteiro.integration_situation(c.tenant_id,c.id)='active'
          AND canteiro.integration_administrator(c.tenant_id,s.actor_id);
    PERFORM set_config('canteiro.tenant_id',prev,true);
END $$;

-- 1 e 2. Aviso recebido: mesmo critério. Responsável rebaixado não recebe nada.
CREATE OR REPLACE FUNCTION canteiro_meta.webhook_connection(p_public_id TEXT)
RETURNS TABLE(tenant UUID, connection UUID, generation BIGINT, sealed_secret BYTEA, responsible UUID)
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,pg_temp SET row_security=on AS $$
DECLARE
    k canteiro_meta.integration_keys%ROWTYPE;
    prev TEXT := COALESCE(current_setting('canteiro.tenant_id',true),'');
BEGIN
    SELECT * INTO k FROM canteiro_meta.integration_keys x WHERE x.key=p_public_id AND p_public_id ~ '^cx_[a-z2-7]{16}$';
    IF NOT FOUND THEN RETURN; END IF;
    PERFORM set_config('canteiro.tenant_id',k.tenant_id::TEXT,true);
    RETURN QUERY SELECT c.tenant_id,c.id,s.generation,s.sealed_secret,s.actor_id
        FROM canteiro.integration_connections c
        JOIN canteiro.integration_secrets s ON (s.tenant_id,s.connection_id)=(c.tenant_id,c.id)
        WHERE (c.tenant_id,c.id)=(k.tenant_id,k.connection_id) AND c.kind='signature_provider'
          AND s.generation=(SELECT max(x.generation) FROM canteiro.integration_secrets x
              WHERE (x.tenant_id,x.connection_id)=(c.tenant_id,c.id))
          AND canteiro.integration_situation(c.tenant_id,c.id)='active'
          AND canteiro.integration_administrator(c.tenant_id,s.actor_id);
    PERFORM set_config('canteiro.tenant_id',prev,true);
END $$;

-- 3. Próxima tentativa só depois da espera gravada.
ALTER TABLE canteiro_meta.external_queue ADD COLUMN available_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp();
DROP INDEX canteiro_meta.external_queue_claim;
CREATE INDEX external_queue_claim ON canteiro_meta.external_queue(available_at,enqueued_at,operation_id) WHERE NOT done;

CREATE OR REPLACE FUNCTION canteiro_meta.record_external_attempt(q canteiro_meta.external_queue, p_action TEXT, p_outcome TEXT, p_ref TEXT)
RETURNS VOID LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,pg_temp SET row_security=on AS $$
DECLARE
    prev_tenant TEXT := COALESCE(current_setting('canteiro.tenant_id',true),'');
    prev_actor TEXT := COALESCE(current_setting('canteiro.actor_id',true),'');
    n INTEGER;
    finished BOOLEAN;
    next_at TIMESTAMPTZ;
BEGIN
    PERFORM set_config('canteiro.tenant_id',q.tenant_id::TEXT,true), set_config('canteiro.actor_id',q.actor_id::TEXT,true);
    SELECT count(*) INTO n FROM canteiro.external_attempts a WHERE (a.tenant_id,a.operation_id)=(q.tenant_id,q.operation_id);
    finished := p_outcome IN ('accepted','found','rejected','blocked','superseded') OR n+1>=6;
    next_at := CASE WHEN finished THEN NULL ELSE clock_timestamp()+canteiro.external_retry_delay(n+1) END;
    INSERT INTO canteiro.external_attempts(tenant_id,operation_id,attempt,action,outcome,provider_ref,actor_id,retry_after)
        VALUES (q.tenant_id,q.operation_id,n+1,p_action,p_outcome,p_ref,q.actor_id,next_at);
    UPDATE canteiro_meta.external_queue SET in_flight=NULL,lease=NULL,leased_until=NULL,done=finished,
        available_at=COALESCE(next_at,available_at)
        WHERE (tenant_id,operation_id)=(q.tenant_id,q.operation_id);
    PERFORM set_config('canteiro.tenant_id',prev_tenant,true), set_config('canteiro.actor_id',prev_actor,true);
END $$;

-- A reserva dura 2 minutos. A aplicação limita cada chamada externa a 30
-- segundos, bem abaixo da reserva, para que outra reserva não comece com a
-- chamada anterior ainda em curso.
CREATE OR REPLACE FUNCTION canteiro_meta.claim_external_operation(p_kinds TEXT[])
RETURNS TABLE(task_tenant UUID,task_id UUID,task_actor UUID,task_lease UUID)
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,pg_temp SET row_security=on AS $$
DECLARE
    q canteiro_meta.external_queue%ROWTYPE;
    new_lease UUID := gen_random_uuid();
BEGIN
    SELECT * INTO q FROM canteiro_meta.external_queue s
        WHERE NOT s.done AND s.kind=ANY(p_kinds) AND (s.leased_until IS NULL OR s.leased_until<=clock_timestamp())
          AND (s.in_flight IS NOT NULL OR s.available_at<=clock_timestamp())
        ORDER BY s.available_at,s.enqueued_at,s.operation_id LIMIT 1 FOR UPDATE SKIP LOCKED;
    IF NOT FOUND THEN RETURN; END IF;
    IF q.in_flight IS NOT NULL THEN
        -- A chamada anterior pode ter produzido efeito sem resposta. A próxima
        -- ação espera o intervalo registrado com esta tentativa.
        PERFORM canteiro_meta.record_external_attempt(q,q.in_flight,'timeout',NULL);
        RETURN;
    END IF;
    UPDATE canteiro_meta.external_queue SET lease=new_lease,leased_until=clock_timestamp()+interval '2 minutes',in_flight=NULL
        WHERE (tenant_id,operation_id)=(q.tenant_id,q.operation_id);
    RETURN QUERY SELECT q.tenant_id,q.operation_id,q.actor_id,new_lease;
END $$;

-- 2 e 4. Antes da chamada: conexão ativa com responsável administrador, e o
-- pedido de assinatura só sai se a revisão pedida ainda é a ativa.
CREATE OR REPLACE FUNCTION canteiro_meta.start_external_attempt(p_tenant UUID, p_id UUID, p_lease UUID, p_action TEXT)
RETURNS BOOLEAN LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,pg_temp SET row_security=on AS $$
DECLARE
    q canteiro_meta.external_queue%ROWTYPE;
    prev TEXT := COALESCE(current_setting('canteiro.tenant_id',true),'');
    allowed BOOLEAN;
    superseded BOOLEAN := false;
    last canteiro.external_attempts%ROWTYPE;
BEGIN
    SELECT * INTO q FROM canteiro_meta.external_queue
        WHERE (tenant_id,operation_id,lease)=(p_tenant,p_id,p_lease) AND NOT done AND in_flight IS NULL
          AND leased_until>clock_timestamp() FOR UPDATE;
    IF NOT FOUND OR p_action NOT IN ('submit','lookup') THEN RETURN false; END IF;
    PERFORM set_config('canteiro.tenant_id',q.tenant_id::TEXT,true);
    SELECT * INTO last FROM canteiro.external_attempts a WHERE (a.tenant_id,a.operation_id)=(q.tenant_id,q.operation_id)
        ORDER BY a.attempt DESC LIMIT 1;
    IF q.kind='signature_request' THEN
        IF p_action='submit' AND FOUND AND NOT (last.action='lookup' AND last.outcome='not_found') THEN
            RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Consulte o resultado no provedor antes de enviar de novo.';
        END IF;
        IF p_action='lookup' AND NOT FOUND THEN
            RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Não há envio a consultar.';
        END IF;
        IF p_action='submit' THEN
            SELECT d.active_version<>r.document_version INTO superseded
                FROM canteiro.signature_requests r
                JOIN canteiro.documents d ON (d.tenant_id,d.id)=(r.tenant_id,r.document_id)
                WHERE (r.tenant_id,r.operation_id)=(q.tenant_id,q.operation_id);
        END IF;
    ELSIF p_action='lookup' THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='O aviso para sistema externo não tem consulta de resultado.';
    END IF;
    SELECT canteiro.integration_usable(o.tenant_id,o.connection_id) INTO allowed
        FROM canteiro.external_operations o WHERE (o.tenant_id,o.id)=(q.tenant_id,q.operation_id);
    PERFORM set_config('canteiro.tenant_id',prev,true);
    IF NOT COALESCE(allowed,false) THEN
        PERFORM canteiro_meta.record_external_attempt(q,p_action,'blocked',NULL);
        RETURN false;
    END IF;
    IF COALESCE(superseded,false) THEN
        PERFORM canteiro_meta.record_external_attempt(q,p_action,'superseded',NULL);
        RETURN false;
    END IF;
    UPDATE canteiro_meta.external_queue SET in_flight=p_action WHERE (tenant_id,operation_id)=(q.tenant_id,q.operation_id);
    RETURN true;
END $$;

-- 2 e 3. Reconciliação só consulta pedidos já recebidos pelo provedor, de
-- conexão ativa com responsável administrador. Conexão revogada ou vencida e
-- operação encerrada sem envio deixam de ser consultadas.
CREATE OR REPLACE FUNCTION canteiro_meta.claim_signature_check(p_minutes INTEGER)
RETURNS TABLE(task_tenant UUID,task_id UUID,task_actor UUID)
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,pg_temp SET row_security=on AS $$
DECLARE
    w canteiro_meta.signature_watch%ROWTYPE;
    prev TEXT := COALESCE(current_setting('canteiro.tenant_id',true),'');
    r canteiro.signature_requests%ROWTYPE;
    sit TEXT;
    responsible UUID;
    sent BOOLEAN;
    administrator BOOLEAN;
BEGIN
    FOR w IN SELECT * FROM canteiro_meta.signature_watch s
        WHERE NOT s.done AND s.checked_at<=clock_timestamp()-make_interval(mins=>GREATEST(p_minutes,0))
        ORDER BY s.checked_at,s.request_id LIMIT 20 FOR UPDATE SKIP LOCKED
    LOOP
        PERFORM set_config('canteiro.tenant_id',w.tenant_id::TEXT,true);
        SELECT * INTO r FROM canteiro.signature_requests x WHERE (x.tenant_id,x.id)=(w.tenant_id,w.request_id);
        sit := canteiro.integration_situation(r.tenant_id,r.connection_id);
        responsible := canteiro.integration_responsible(r.tenant_id,r.connection_id);
        sent := EXISTS (SELECT 1 FROM canteiro.external_attempts a
            WHERE (a.tenant_id,a.operation_id)=(r.tenant_id,r.operation_id) AND a.outcome IN ('accepted','found'));
        administrator := COALESCE(canteiro.integration_administrator(r.tenant_id,responsible),false);
        PERFORM set_config('canteiro.tenant_id',prev,true);
        IF sit IN ('revoked','expired') THEN
            UPDATE canteiro_meta.signature_watch SET done=true WHERE (tenant_id,request_id)=(w.tenant_id,w.request_id);
        ELSIF sit='active' AND sent AND administrator THEN
            UPDATE canteiro_meta.signature_watch SET checked_at=clock_timestamp()
                WHERE (tenant_id,request_id)=(w.tenant_id,w.request_id);
            RETURN QUERY SELECT w.tenant_id,w.request_id,responsible;
            RETURN;
        ELSE
            -- Suspensa, sem responsável administrador ou ainda não enviada:
            -- nada é consultado agora; volta na próxima rodada.
            UPDATE canteiro_meta.signature_watch SET checked_at=clock_timestamp()
                WHERE (tenant_id,request_id)=(w.tenant_id,w.request_id);
        END IF;
    END LOOP;
END $$;

-- 6. Histórico do aviso por e-mail ao responsável.
CREATE TABLE canteiro.integration_mail_attempts (
    tenant_id UUID NOT NULL,
    operation_id UUID NOT NULL,
    attempt SMALLINT NOT NULL CHECK (attempt BETWEEN 0 AND 6),
    event TEXT NOT NULL CHECK (event IN ('started','provider_accepted','unconfirmed','timed_out','expired','cancelled')),
    provider_receipt TEXT CHECK (octet_length(provider_receipt) BETWEEN 1 AND 256 AND provider_receipt !~ '[^!-~]'),
    actor_id UUID NOT NULL,
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,operation_id,attempt,event),
    FOREIGN KEY (tenant_id,operation_id) REFERENCES canteiro.external_operations(tenant_id,id),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id),
    CHECK ((event='provider_accepted')=(provider_receipt IS NOT NULL))
);
SELECT canteiro.protect_private_history(ARRAY['integration_mail_attempts']);

CREATE TABLE canteiro_meta.integration_mail_queue (
    tenant_id UUID NOT NULL,
    operation_id UUID NOT NULL,
    enqueued_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    ready_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    attempts SMALLINT NOT NULL DEFAULT 0 CHECK (attempts BETWEEN 0 AND 6),
    recipient UUID,
    lease_id UUID,
    lease_until TIMESTAMPTZ,
    final BOOLEAN NOT NULL DEFAULT false,
    PRIMARY KEY (tenant_id,operation_id),
    CHECK ((lease_id IS NULL)=(lease_until IS NULL) AND (NOT final OR lease_id IS NULL))
);
CREATE INDEX integration_mail_claim ON canteiro_meta.integration_mail_queue(ready_at,operation_id) WHERE NOT final;
REVOKE ALL ON canteiro_meta.integration_mail_queue FROM PUBLIC;

-- Depois de cada tentativa: encerra o vigia de assinatura de operação que
-- terminou sem envio e põe na fila o aviso por e-mail ao responsável.
CREATE FUNCTION canteiro_meta.after_external_attempt() RETURNS TRIGGER
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,pg_temp SET row_security=on AS $$
BEGIN
    IF NEW.outcome IN ('rejected','blocked','superseded')
        OR (NEW.attempt>=6 AND NEW.outcome NOT IN ('accepted','found')) THEN
        UPDATE canteiro_meta.signature_watch w SET done=true FROM canteiro.signature_requests r
            WHERE (r.tenant_id,r.operation_id)=(NEW.tenant_id,NEW.operation_id)
              AND (w.tenant_id,w.request_id)=(r.tenant_id,r.id);
        INSERT INTO canteiro_meta.integration_mail_queue(tenant_id,operation_id)
            VALUES (NEW.tenant_id,NEW.operation_id) ON CONFLICT DO NOTHING;
    END IF;
    RETURN NULL;
END $$;
CREATE TRIGGER after_external_attempt AFTER INSERT ON canteiro.external_attempts
    FOR EACH ROW EXECUTE FUNCTION canteiro_meta.after_external_attempt();

-- Vigias de pedidos que já terminaram sem envio antes desta migração.
DO $$ DECLARE t UUID; BEGIN
    FOR t IN SELECT DISTINCT tenant_id FROM canteiro_meta.signature_watch WHERE NOT done LOOP
        PERFORM set_config('canteiro.tenant_id',t::TEXT,true);
        UPDATE canteiro_meta.signature_watch w SET done=true FROM canteiro.signature_requests r
            WHERE w.tenant_id=t AND (w.tenant_id,w.request_id)=(r.tenant_id,r.id) AND NOT w.done AND EXISTS (
                SELECT 1 FROM canteiro.external_attempts a WHERE (a.tenant_id,a.operation_id)=(r.tenant_id,r.operation_id)
                  AND (a.outcome IN ('rejected','blocked') OR (a.attempt>=6 AND a.outcome NOT IN ('accepted','found'))));
    END LOOP;
    PERFORM set_config('canteiro.tenant_id','',true);
END $$;

-- O destinatário é o responsável atual, se ainda administra a empresa.
CREATE FUNCTION canteiro_meta.claim_integration_mail()
RETURNS TABLE (job_tenant UUID, job_operation UUID, job_lease UUID, job_recipient UUID)
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,pg_temp SET row_security=on AS $$
DECLARE
    q canteiro_meta.integration_mail_queue%ROWTYPE;
    prev_tenant TEXT := COALESCE(current_setting('canteiro.tenant_id',true),'');
    prev_actor TEXT := COALESCE(current_setting('canteiro.actor_id',true),'');
    claim_time TIMESTAMPTZ := clock_timestamp();
    new_lease UUID := gen_random_uuid();
    who UUID;
BEGIN
    SELECT * INTO q FROM canteiro_meta.integration_mail_queue task
    WHERE NOT task.final AND task.ready_at<=claim_time AND (task.lease_until IS NULL OR task.lease_until<=claim_time)
    ORDER BY task.ready_at,task.operation_id LIMIT 1 FOR UPDATE SKIP LOCKED;
    IF NOT FOUND THEN RETURN; END IF;
    PERFORM set_config('canteiro.tenant_id',q.tenant_id::TEXT,true);
    SELECT canteiro.integration_responsible(o.tenant_id,o.connection_id) INTO who
        FROM canteiro.external_operations o WHERE (o.tenant_id,o.id)=(q.tenant_id,q.operation_id);
    who := COALESCE(q.recipient,who);
    PERFORM set_config('canteiro.actor_id',who::TEXT,true);
    IF q.lease_id IS NOT NULL THEN
        INSERT INTO canteiro.integration_mail_attempts(tenant_id,operation_id,attempt,event,actor_id)
            VALUES (q.tenant_id,q.operation_id,q.attempts,'timed_out',who);
    END IF;
    IF who IS NULL OR NOT canteiro.integration_administrator(q.tenant_id,who) THEN
        UPDATE canteiro_meta.integration_mail_queue SET final=true,lease_id=NULL,lease_until=NULL
            WHERE (tenant_id,operation_id)=(q.tenant_id,q.operation_id);
        IF who IS NOT NULL AND EXISTS (SELECT 1 FROM canteiro.organization_members m
            WHERE (m.tenant_id,m.user_id)=(q.tenant_id,who)) THEN
            INSERT INTO canteiro.integration_mail_attempts(tenant_id,operation_id,attempt,event,actor_id)
                VALUES (q.tenant_id,q.operation_id,q.attempts,'cancelled',who);
        END IF;
        PERFORM set_config('canteiro.tenant_id',prev_tenant,true), set_config('canteiro.actor_id',prev_actor,true);
        RETURN;
    END IF;
    -- O provedor deduplica a chave por 24 h. A fila não tenta depois da janela.
    IF q.attempts>=6 OR q.enqueued_at+interval '23 hours'<=claim_time THEN
        UPDATE canteiro_meta.integration_mail_queue SET final=true,lease_id=NULL,lease_until=NULL
            WHERE (tenant_id,operation_id)=(q.tenant_id,q.operation_id);
        INSERT INTO canteiro.integration_mail_attempts(tenant_id,operation_id,attempt,event,actor_id)
            VALUES (q.tenant_id,q.operation_id,q.attempts,'expired',who);
        PERFORM set_config('canteiro.tenant_id',prev_tenant,true), set_config('canteiro.actor_id',prev_actor,true);
        RETURN;
    END IF;
    UPDATE canteiro_meta.integration_mail_queue
        SET attempts=q.attempts+1,recipient=who,lease_id=new_lease,lease_until=claim_time+interval '40 seconds'
        WHERE (tenant_id,operation_id)=(q.tenant_id,q.operation_id);
    INSERT INTO canteiro.integration_mail_attempts(tenant_id,operation_id,attempt,event,actor_id)
        VALUES (q.tenant_id,q.operation_id,q.attempts+1,'started',who);
    PERFORM set_config('canteiro.tenant_id',prev_tenant,true), set_config('canteiro.actor_id',prev_actor,true);
    RETURN QUERY SELECT q.tenant_id,q.operation_id,new_lease,who;
END $$;

CREATE FUNCTION canteiro_meta.integration_mail_ready(p_tenant UUID,p_operation UUID,p_lease UUID)
RETURNS BOOLEAN LANGUAGE sql SECURITY DEFINER SET search_path=pg_catalog,pg_temp SET row_security=on AS $$
    SELECT EXISTS(SELECT 1 FROM canteiro_meta.integration_mail_queue q
    WHERE (q.tenant_id,q.operation_id,q.lease_id)=(p_tenant,p_operation,p_lease)
      AND NOT q.final AND q.lease_until>clock_timestamp()
      AND q.enqueued_at+interval '23 hours'>clock_timestamp())
$$;

CREATE FUNCTION canteiro_meta.finish_integration_mail(p_tenant UUID,p_operation UUID,p_lease UUID,p_event TEXT,p_receipt TEXT)
RETURNS BOOLEAN LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,pg_temp SET row_security=on AS $$
DECLARE
    q canteiro_meta.integration_mail_queue%ROWTYPE;
    prev_tenant TEXT := COALESCE(current_setting('canteiro.tenant_id',true),'');
    prev_actor TEXT := COALESCE(current_setting('canteiro.actor_id',true),'');
BEGIN
    IF p_event IS NULL OR p_event NOT IN ('provider_accepted','unconfirmed')
      OR (p_event='provider_accepted') IS DISTINCT FROM (p_receipt IS NOT NULL) THEN RETURN false; END IF;
    SELECT * INTO q FROM canteiro_meta.integration_mail_queue
    WHERE (tenant_id,operation_id,lease_id)=(p_tenant,p_operation,p_lease)
      AND NOT final AND lease_until>clock_timestamp() FOR UPDATE;
    IF NOT FOUND THEN RETURN false; END IF;
    PERFORM set_config('canteiro.tenant_id',p_tenant::TEXT,true), set_config('canteiro.actor_id',q.recipient::TEXT,true);
    INSERT INTO canteiro.integration_mail_attempts(tenant_id,operation_id,attempt,event,provider_receipt,actor_id)
        VALUES (p_tenant,p_operation,q.attempts,p_event,p_receipt,q.recipient);
    UPDATE canteiro_meta.integration_mail_queue
        SET final=(p_event<>'unconfirmed'),lease_id=NULL,lease_until=NULL,
            ready_at=clock_timestamp()+q.attempts*interval '30 seconds'
        WHERE (tenant_id,operation_id)=(p_tenant,p_operation);
    PERFORM set_config('canteiro.tenant_id',prev_tenant,true), set_config('canteiro.actor_id',prev_actor,true);
    RETURN true;
END $$;
REVOKE ALL ON FUNCTION canteiro_meta.after_external_attempt(), canteiro_meta.claim_integration_mail(),
    canteiro_meta.integration_mail_ready(UUID,UUID,UUID),
    canteiro_meta.finish_integration_mail(UUID,UUID,UUID,TEXT,TEXT) FROM PUBLIC;
