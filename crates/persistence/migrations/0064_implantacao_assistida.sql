-- #60, MED04 e BR27. Implantação assistida de obra e contrato com histórico.
-- O lote guarda o arquivo de origem, o formato, o mapeamento e o responsável.
-- A situação vem só dos eventos. Nada é apagado: reverter apenas desativa os
-- saldos, e a primeira medição nova parte do acumulado informado e aprovado.
CREATE TABLE canteiro.implantation_batches (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    contract_id UUID NOT NULL,
    work_id UUID NOT NULL,
    format TEXT NOT NULL CHECK (format='canteiro-implantacao/1'),
    sha256 TEXT NOT NULL CHECK (sha256 ~ '^[0-9a-f]{64}$'),
    source_system TEXT CHECK (char_length(btrim(source_system)) BETWEEN 2 AND 200),
    responsible TEXT CHECK (char_length(btrim(responsible)) BETWEEN 2 AND 200),
    cutoff DATE,
    contract_version BIGINT NOT NULL CHECK (contract_version>0),
    global_plan_version BIGINT CHECK (global_plan_version>0),
    mapping JSONB NOT NULL CHECK (jsonb_typeof(mapping)='object' AND octet_length(mapping::TEXT)<=20000),
    content TEXT NOT NULL CHECK (octet_length(content) BETWEEN 1 AND 1048576),
    actor_id UUID NOT NULL,
    operation_key UUID NOT NULL,
    fingerprint BYTEA NOT NULL CHECK (octet_length(fingerprint)=32),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,id),
    -- Reenviar a mesma carga para a mesma obra não cria outro lote.
    UNIQUE (tenant_id,contract_id,work_id,sha256),
    UNIQUE (tenant_id,operation_key),
    UNIQUE (tenant_id,id,actor_id),
    FOREIGN KEY (tenant_id,contract_id,work_id)
        REFERENCES canteiro.contract_start_order_works(tenant_id,contract_id,work_id),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id),
    CHECK ((source_system IS NULL)=(cutoff IS NULL) AND (source_system IS NULL)=(responsible IS NULL))
);
CREATE INDEX implantation_batches_scope ON canteiro.implantation_batches(tenant_id,contract_id,work_id,recorded_at);

CREATE TABLE canteiro.implantation_lines (
    tenant_id UUID NOT NULL,
    batch_id UUID NOT NULL,
    line_no INTEGER NOT NULL CHECK (line_no BETWEEN 3 AND 1000000),
    kind TEXT CHECK (kind IN ('origin','balance','measurement','index','title','document')),
    reference TEXT NOT NULL CHECK (char_length(reference)<=200),
    data JSONB CHECK (jsonb_typeof(data)='object' AND octet_length(data::TEXT)<=4000),
    error_field TEXT CHECK (char_length(error_field) BETWEEN 2 AND 20),
    error TEXT CHECK (char_length(error) BETWEEN 2 AND 400),
    actor_id UUID NOT NULL,
    PRIMARY KEY (tenant_id,batch_id,line_no),
    FOREIGN KEY (tenant_id,batch_id,actor_id) REFERENCES canteiro.implantation_batches(tenant_id,id,actor_id),
    CHECK ((error IS NULL)=(error_field IS NULL)),
    CHECK (error IS NOT NULL OR (data IS NOT NULL AND kind IS NOT NULL))
);

CREATE TABLE canteiro.implantation_results (
    tenant_id UUID NOT NULL,
    batch_id UUID NOT NULL,
    line_no INTEGER NOT NULL,
    calculated NUMERIC(20,2),
    difference NUMERIC(20,2),
    error_field TEXT CHECK (char_length(error_field) BETWEEN 2 AND 20),
    error TEXT CHECK (char_length(error) BETWEEN 2 AND 400),
    note TEXT CHECK (char_length(note) BETWEEN 2 AND 400),
    actor_id UUID NOT NULL,
    PRIMARY KEY (tenant_id,batch_id,line_no),
    FOREIGN KEY (tenant_id,batch_id,line_no) REFERENCES canteiro.implantation_lines(tenant_id,batch_id,line_no),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id),
    CHECK ((error IS NULL)=(error_field IS NULL)),
    CHECK ((calculated IS NULL)=(difference IS NULL))
);

CREATE TABLE canteiro.implantation_approvals (
    tenant_id UUID NOT NULL,
    batch_id UUID NOT NULL,
    line_no INTEGER NOT NULL,
    difference NUMERIC(20,2) NOT NULL CHECK (difference<>0),
    actor_id UUID NOT NULL,
    reason TEXT NOT NULL CHECK (char_length(btrim(reason)) BETWEEN 10 AND 500),
    operation_key UUID NOT NULL,
    fingerprint BYTEA NOT NULL CHECK (octet_length(fingerprint)=32),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,batch_id,line_no),
    UNIQUE (tenant_id,operation_key),
    FOREIGN KEY (tenant_id,batch_id,line_no) REFERENCES canteiro.implantation_results(tenant_id,batch_id,line_no),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id)
);

CREATE TABLE canteiro.implantation_events (
    tenant_id UUID NOT NULL,
    batch_id UUID NOT NULL,
    version INTEGER NOT NULL CHECK (version BETWEEN 1 AND 10000),
    state TEXT NOT NULL CHECK (state IN ('loaded','simulated','accepted','reverted','discarded')),
    action TEXT NOT NULL CHECK (action IN ('load','simulate','approve_difference','accept','revert','discard')),
    actor_id UUID NOT NULL,
    reason TEXT NOT NULL CHECK (char_length(btrim(reason)) BETWEEN 2 AND 500),
    operation_key UUID NOT NULL,
    fingerprint BYTEA NOT NULL CHECK (octet_length(fingerprint)=32),
    payload JSONB NOT NULL CHECK (jsonb_typeof(payload)='object' AND octet_length(payload::TEXT)<=20000),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,batch_id,version),
    UNIQUE (tenant_id,operation_key),
    FOREIGN KEY (tenant_id,batch_id) REFERENCES canteiro.implantation_batches(tenant_id,id),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id),
    CHECK ((action,state) IN (('load','loaded'),('simulate','simulated'),('approve_difference','simulated'),
        ('accept','accepted'),('revert','reverted'),('discard','discarded')))
);
SELECT canteiro.protect_private_history(ARRAY['implantation_batches','implantation_lines',
    'implantation_results','implantation_approvals','implantation_events']);

-- Situação vigente de um lote: o último evento.
CREATE FUNCTION canteiro.implantation_state(p_tenant UUID, p_batch UUID) RETURNS TEXT
LANGUAGE sql STABLE SET search_path=pg_catalog,pg_temp AS $$
    SELECT e.state FROM canteiro.implantation_events e
    WHERE (e.tenant_id,e.batch_id)=(p_tenant,p_batch) ORDER BY e.version DESC LIMIT 1
$$;
-- Lote que mantém a obra em implantação: carregado ou conferido, sem decisão.
CREATE FUNCTION canteiro.implantation_open(p_tenant UUID, p_contract UUID, p_work UUID) RETURNS BOOLEAN
LANGUAGE sql STABLE SET search_path=pg_catalog,pg_temp AS $$
    SELECT EXISTS (SELECT 1 FROM canteiro.implantation_batches b
        WHERE (b.tenant_id,b.contract_id)=(p_tenant,p_contract) AND (p_work IS NULL OR b.work_id=p_work)
          AND canteiro.implantation_state(b.tenant_id,b.id) IN ('loaded','simulated'))
$$;
-- Data de corte da implantação aceita e ainda vigente da obra.
CREATE FUNCTION canteiro.implantation_cutoff(p_tenant UUID, p_contract UUID, p_work UUID) RETURNS DATE
LANGUAGE sql STABLE SET search_path=pg_catalog,pg_temp AS $$
    SELECT b.cutoff FROM canteiro.implantation_batches b
    WHERE (b.tenant_id,b.contract_id,b.work_id)=(p_tenant,p_contract,p_work)
      AND canteiro.implantation_state(b.tenant_id,b.id)='accepted'
    ORDER BY b.recorded_at DESC LIMIT 1
$$;
REVOKE ALL ON FUNCTION canteiro.implantation_state(UUID,UUID), canteiro.implantation_open(UUID,UUID,UUID),
    canteiro.implantation_cutoff(UUID,UUID,UUID) FROM PUBLIC;

CREATE FUNCTION canteiro.implantation_event_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE b canteiro.implantation_batches%ROWTYPE;
DECLARE prior canteiro.implantation_events%ROWTYPE;
DECLARE accepted_at TIMESTAMPTZ;
BEGIN
    SELECT * INTO b FROM canteiro.implantation_batches x WHERE (x.tenant_id,x.id)=(NEW.tenant_id,NEW.batch_id);
    -- Mesma fila das medições da obra: aceite, reversão e nova medição não se cruzam.
    PERFORM canteiro.measurement_chain_lock(b.tenant_id,b.contract_id,b.work_id);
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
        IF NEW.actor_id<>b.actor_id OR EXISTS (SELECT 1 FROM canteiro.implantation_batches o
            WHERE (o.tenant_id,o.contract_id,o.work_id)=(b.tenant_id,b.contract_id,b.work_id) AND o.id<>b.id
              AND canteiro.implantation_state(o.tenant_id,o.id) IN ('loaded','simulated','accepted')) THEN
            RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Esta obra já tem um lote de implantação em conferência ou aceito. Conclua ou reverta esse lote antes de carregar outro.';
        END IF;
        IF canteiro.contract_closed_on(b.tenant_id,b.contract_id) IS NOT NULL THEN
            RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Este contrato foi encerrado e não aceita implantação.';
        END IF;
    END IF;
    IF NEW.action IN ('load','accept','revert') AND EXISTS (SELECT 1 FROM canteiro.measurement_records r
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
        SELECT e.recorded_at INTO accepted_at FROM canteiro.implantation_events e
        WHERE (e.tenant_id,e.batch_id,e.state)=(b.tenant_id,b.id,'accepted');
        IF EXISTS (SELECT 1 FROM canteiro.financial_titles t WHERE (t.tenant_id,t.contract_id)=(b.tenant_id,b.contract_id) AND t.recorded_at>accepted_at)
           OR EXISTS (SELECT 1 FROM canteiro.authorized_requests q WHERE (q.tenant_id,q.contract_id)=(b.tenant_id,b.contract_id) AND q.recorded_at>accepted_at)
           OR EXISTS (SELECT 1 FROM canteiro.contract_amendments m WHERE (m.tenant_id,m.contract_id)=(b.tenant_id,b.contract_id) AND m.recorded_at>accepted_at) THEN
            RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Os saldos implantados já foram usados por ato posterior. Corrija por lançamento próprio, sem reverter a implantação.';
        END IF;
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER implantation_event_guard BEFORE INSERT ON canteiro.implantation_events
    FOR EACH ROW EXECUTE FUNCTION canteiro.implantation_event_guard();

-- Resultados só na conferência, uma vez, por quem conduz o lote.
CREATE FUNCTION canteiro.implantation_result_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    IF canteiro.implantation_state(NEW.tenant_id,NEW.batch_id) IS DISTINCT FROM 'loaded' THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='A conferência do lote já foi registrada.';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER implantation_result_guard BEFORE INSERT ON canteiro.implantation_results
    FOR EACH ROW EXECUTE FUNCTION canteiro.implantation_result_guard();

-- A diferença é aprovada por pessoa distinta de quem carregou, linha a linha.
CREATE FUNCTION canteiro.implantation_approval_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE loader UUID;
BEGIN
    SELECT b.actor_id INTO loader FROM canteiro.implantation_batches b WHERE (b.tenant_id,b.id)=(NEW.tenant_id,NEW.batch_id);
    IF canteiro.implantation_state(NEW.tenant_id,NEW.batch_id) IS DISTINCT FROM 'simulated'
       OR NOT EXISTS (SELECT 1 FROM canteiro.implantation_results r
            WHERE (r.tenant_id,r.batch_id,r.line_no,r.difference)=(NEW.tenant_id,NEW.batch_id,NEW.line_no,NEW.difference)
              AND r.error IS NULL) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Selecione uma linha conferida com diferença ainda não aprovada.';
    END IF;
    IF NEW.actor_id=loader THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Quem carregou o lote não aprova as diferenças. Peça a aprovação a outra pessoa.';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER implantation_approval_guard BEFORE INSERT ON canteiro.implantation_approvals
    FOR EACH ROW EXECUTE FUNCTION canteiro.implantation_approval_guard();

-- Obra em implantação não recebe medição, pedido, aditivo ou pré-aditivo.
-- Depois do aceite, a medição nova começa depois da data de corte.
CREATE FUNCTION canteiro.implantation_act_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE r JSONB := to_jsonb(NEW);
DECLARE contract UUID := (r->>'contract_id')::UUID;
DECLARE work UUID := (r->>'work_id')::UUID;
DECLARE cut DATE;
BEGIN
    IF contract IS NULL THEN
        RETURN NEW;
    END IF;
    IF canteiro.implantation_open(NEW.tenant_id,contract,work) THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Esta obra está em implantação. Aceite ou descarte o lote de implantação antes de registrar novos atos.';
    END IF;
    IF TG_TABLE_NAME='measurement_versions' THEN
        cut := canteiro.implantation_cutoff(NEW.tenant_id,contract,work);
        IF cut IS NOT NULL AND (r->>'starts_on')::DATE<=cut THEN
            RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE=format('A medição nova precisa começar depois da data de corte da implantação, em %s.',to_char(cut,'DD/MM/YYYY'));
        END IF;
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.implantation_event_guard(), canteiro.implantation_result_guard(),
    canteiro.implantation_approval_guard(), canteiro.implantation_act_guard() FROM PUBLIC;
DO $$ DECLARE t TEXT; BEGIN
    FOREACH t IN ARRAY ARRAY['measurement_versions','authorized_requests','contract_amendments','pre_amendment_versions'] LOOP
        EXECUTE format('CREATE TRIGGER implantation_act_guard BEFORE INSERT ON canteiro.%I
            FOR EACH ROW EXECUTE FUNCTION canteiro.implantation_act_guard()',t);
    END LOOP;
END $$;
