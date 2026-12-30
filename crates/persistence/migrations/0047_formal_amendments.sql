-- AD-05 a AD-07 e BR19. O instrumento formal incorpora uma proposta liberada uma
-- única vez. A versão assinada do contrato e as medições anteriores não mudam.
CREATE TABLE canteiro.contract_amendments (
    tenant_id UUID NOT NULL,
    contract_id UUID NOT NULL,
    sequence BIGINT NOT NULL CHECK (sequence BETWEEN 1 AND 500),
    id UUID NOT NULL,
    contract_version BIGINT NOT NULL,
    proposal_id UUID NOT NULL,
    proposal_version BIGINT NOT NULL,
    effective_on DATE NOT NULL,
    valid_until DATE NOT NULL,
    document_id UUID NOT NULL,
    document_version BIGINT NOT NULL,
    document_sha256 TEXT NOT NULL,
    actor_id UUID NOT NULL,
    operation_key UUID NOT NULL,
    fingerprint BYTEA NOT NULL CHECK (octet_length(fingerprint)=32),
    reason TEXT NOT NULL CHECK (char_length(btrim(reason)) BETWEEN 2 AND 500),
    payload JSONB NOT NULL CHECK (jsonb_typeof(payload)='object' AND octet_length(payload::TEXT)<=16000000),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,contract_id,sequence),
    UNIQUE (tenant_id,contract_id,id),
    UNIQUE (tenant_id,operation_key),
    UNIQUE (tenant_id,contract_id,proposal_id),
    UNIQUE (tenant_id,contract_id,document_id,document_version),
    FOREIGN KEY (tenant_id,contract_id) REFERENCES canteiro.contract_start_orders(tenant_id,contract_id),
    FOREIGN KEY (tenant_id,contract_id,proposal_id,proposal_version)
        REFERENCES canteiro.pre_amendment_versions(tenant_id,contract_id,id,version),
    FOREIGN KEY (tenant_id,document_id,document_version,document_sha256)
        REFERENCES canteiro.document_versions(tenant_id,document_id,version,sha256),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id)
);

-- Memória de prazo por obra. A vigência fica no próprio instrumento.
CREATE TABLE canteiro.contract_amendment_deadlines (
    tenant_id UUID NOT NULL,
    contract_id UUID NOT NULL,
    amendment_id UUID NOT NULL,
    work_id UUID NOT NULL,
    previous_end DATE NOT NULL,
    new_end DATE NOT NULL,
    actor_id UUID NOT NULL,
    PRIMARY KEY (tenant_id,contract_id,amendment_id,work_id),
    FOREIGN KEY (tenant_id,contract_id,amendment_id)
        REFERENCES canteiro.contract_amendments(tenant_id,contract_id,id),
    FOREIGN KEY (tenant_id,contract_id,work_id)
        REFERENCES canteiro.contract_start_order_works(tenant_id,contract_id,work_id),
    CHECK (new_end>previous_end)
);

DO $$ DECLARE t TEXT; BEGIN
    FOREACH t IN ARRAY ARRAY['contract_amendments','contract_amendment_deadlines'] LOOP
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

CREATE FUNCTION canteiro.contract_valid_until(tenant UUID, contract UUID, revision BIGINT)
RETURNS date LANGUAGE sql STABLE SET search_path=pg_catalog,pg_temp AS $$
    SELECT GREATEST((v.payload#>>'{contract,draft,dates,valid_to}')::DATE,
        (SELECT max(a.valid_until) FROM canteiro.contract_amendments a
         WHERE a.tenant_id=tenant AND a.contract_id=contract))
    FROM canteiro.commercial_versions v
    WHERE v.tenant_id=tenant AND v.kind='contract' AND v.scope_id=contract AND v.id=contract AND v.version=revision
$$;
REVOKE ALL ON FUNCTION canteiro.contract_valid_until(UUID,UUID,BIGINT) FROM PUBLIC;

-- Dias de aditivo e de pausa são somados uma vez cada, a partir da ordem de início.
CREATE OR REPLACE FUNCTION canteiro.execution_window_end(tenant UUID, contract UUID, work UUID)
RETURNS date LANGUAGE sql STABLE SET search_path=pg_catalog,pg_temp AS $$
    SELECT o.ends_on
      +COALESCE((SELECT SUM(p.restarts_on-p.starts_on)
        FROM canteiro.execution_pause_events p
        WHERE p.tenant_id=tenant AND p.contract_id=contract AND (p.work_id IS NULL OR p.work_id=work)
        AND p.action='apply'),0)::INTEGER
      +COALESCE((SELECT SUM(d.new_end-d.previous_end)
        FROM canteiro.contract_amendment_deadlines d
        WHERE d.tenant_id=tenant AND d.contract_id=contract AND d.work_id=work),0)::INTEGER
    FROM canteiro.contract_start_orders o
    JOIN canteiro.contract_start_order_works w USING(tenant_id,contract_id)
    WHERE w.tenant_id=tenant AND w.contract_id=contract AND w.work_id=work
$$;

CREATE FUNCTION canteiro.contract_amendment_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE proposal canteiro.pre_amendment_versions%ROWTYPE;
DECLARE prior canteiro.contract_amendments%ROWTYPE;
DECLARE prior_validity DATE;
BEGIN
    PERFORM 1 FROM canteiro.commercial_records r
    WHERE (r.tenant_id,r.kind,r.id)=(NEW.tenant_id,'contract',NEW.contract_id) FOR UPDATE;
    SELECT * INTO prior FROM canteiro.contract_amendments a
    WHERE (a.tenant_id,a.contract_id)=(NEW.tenant_id,NEW.contract_id) ORDER BY a.sequence DESC LIMIT 1;
    SELECT * INTO proposal FROM canteiro.pre_amendment_versions v
    WHERE (v.tenant_id,v.contract_id,v.id)=(NEW.tenant_id,NEW.contract_id,NEW.proposal_id)
    ORDER BY v.version DESC LIMIT 1;
    prior_validity := canteiro.contract_valid_until(NEW.tenant_id,NEW.contract_id,NEW.contract_version);
    IF NEW.sequence<>COALESCE(prior.sequence,0)+1
       OR proposal.version IS DISTINCT FROM NEW.proposal_version OR proposal.state IS DISTINCT FROM 'released' THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='O aditivo exige a versão liberada da proposta e a sequência vigente.';
    END IF;
    IF NEW.contract_version IS DISTINCT FROM (SELECT o.contract_version FROM canteiro.contract_start_orders o
            WHERE (o.tenant_id,o.contract_id)=(NEW.tenant_id,NEW.contract_id))
       OR prior_validity IS NULL
       OR NEW.effective_on>LEAST(prior_validity,(clock_timestamp() AT TIME ZONE 'America/Sao_Paulo')::DATE)
       OR NEW.effective_on<prior.effective_on
       OR NEW.valid_until<prior_validity
       OR EXISTS (
            SELECT 1 FROM canteiro.measurement_records r JOIN canteiro.measurement_versions v
              ON (v.tenant_id,v.contract_id,v.work_id,v.id,v.version)=
                 (r.tenant_id,r.contract_id,r.work_id,r.id,r.current_version)
            WHERE (r.tenant_id,r.contract_id)=(NEW.tenant_id,NEW.contract_id)
              AND v.state='definitive' AND v.ends_on>=NEW.effective_on) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='A data do aditivo deve ser posterior à última medição definitiva e caber na vigência e no dia do registro.';
    END IF;
    IF NEW.payload#>'{calculation,proposed_total}' IS DISTINCT FROM proposal.payload#>'{calculation,proposed_total}'
       OR NEW.payload#>'{calculation,net_change}' IS DISTINCT FROM proposal.payload#>'{calculation,net_change}'
       OR NEW.payload#>'{calculation,deadlines}' IS DISTINCT FROM proposal.payload#>'{calculation,deadlines}'
       OR NEW.payload#>>'{calculation,proposed_valid_until}' IS DISTINCT FROM NEW.valid_until::TEXT
       OR proposal.payload#>>'{calculation,proposed_valid_until}' IS DISTINCT FROM NEW.valid_until::TEXT
       OR NEW.payload#>>'{instrument,id}' IS DISTINCT FROM NEW.id::TEXT
       OR NEW.payload#>>'{instrument,effective_on}' IS DISTINCT FROM NEW.effective_on::TEXT
       OR NOT EXISTS (SELECT 1 FROM canteiro.documents d JOIN canteiro.document_versions f
            ON (f.tenant_id,f.document_id)=(d.tenant_id,d.id)
            WHERE (f.tenant_id,f.document_id,f.version,f.sha256)=
                  (NEW.tenant_id,NEW.document_id,NEW.document_version,NEW.document_sha256)
              AND d.scope_id=NEW.contract_id AND f.category IN ('contractual','evidence')
              AND f.content_type='application/pdf') THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='O instrumento precisa corresponder aos efeitos aprovados e a um PDF deste contrato.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.contract_amendment_guard() FROM PUBLIC;
CREATE TRIGGER validate_formal_amendment BEFORE INSERT ON canteiro.contract_amendments
    FOR EACH ROW EXECUTE FUNCTION canteiro.contract_amendment_guard();

CREATE FUNCTION canteiro.contract_amendment_deadline_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE act canteiro.contract_amendments%ROWTYPE;
BEGIN
    SELECT * INTO act FROM canteiro.contract_amendments a
    WHERE (a.tenant_id,a.contract_id,a.id)=(NEW.tenant_id,NEW.contract_id,NEW.amendment_id);
    IF NEW.previous_end IS DISTINCT FROM canteiro.execution_window_end(NEW.tenant_id,NEW.contract_id,NEW.work_id)
       OR NEW.new_end>act.valid_until
       OR act.sequence IS DISTINCT FROM (SELECT max(a.sequence) FROM canteiro.contract_amendments a
            WHERE (a.tenant_id,a.contract_id)=(NEW.tenant_id,NEW.contract_id))
       OR NOT EXISTS (SELECT 1 FROM jsonb_array_elements(act.payload#>'{calculation,deadlines}') item
            WHERE item->>'work'=NEW.work_id::TEXT AND item->>'previous_end'=NEW.previous_end::TEXT
              AND item->>'proposed_end'=NEW.new_end::TEXT) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='O prazo aplicado precisa partir do término formal vigente e caber na vigência.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.contract_amendment_deadline_guard() FROM PUBLIC;
CREATE TRIGGER validate_amendment_deadline BEFORE INSERT ON canteiro.contract_amendment_deadlines
    FOR EACH ROW EXECUTE FUNCTION canteiro.contract_amendment_deadline_guard();

CREATE FUNCTION canteiro.contract_amendment_complete() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    IF jsonb_array_length(NEW.payload#>'{calculation,deadlines}')<>(
        SELECT count(*) FROM canteiro.contract_amendment_deadlines d
        WHERE (d.tenant_id,d.contract_id,d.amendment_id)=(NEW.tenant_id,NEW.contract_id,NEW.id)) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Todos os prazos do instrumento devem ser aplicados na mesma operação.';
    END IF;
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION canteiro.contract_amendment_complete() FROM PUBLIC;
CREATE CONSTRAINT TRIGGER complete_formal_amendment AFTER INSERT ON canteiro.contract_amendments
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION canteiro.contract_amendment_complete();

-- As funções abaixo repetem as regras anteriores e passam a ler a vigência aditada.
CREATE OR REPLACE FUNCTION canteiro.execution_pause_event_guard() RETURNS trigger
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE prior canteiro.execution_pause_events%ROWTYPE;
BEGIN
    PERFORM pg_advisory_xact_lock(hashtextextended(NEW.tenant_id::text||'/'||NEW.contract_id::text||'/pause',0));
    SELECT e.* INTO prior FROM canteiro.execution_pause_events e
      WHERE (e.tenant_id,e.contract_id,e.pause_id)=(NEW.tenant_id,NEW.contract_id,NEW.pause_id)
      ORDER BY version DESC LIMIT 1;
    IF NOT FOUND THEN
        IF NEW.version<>1 OR NEW.action<>'pause' THEN
            RAISE EXCEPTION USING ERRCODE='23514', MESSAGE='A primeira revisão precisa registrar a ordem de paralisação.';
        END IF;
        IF EXISTS (
            SELECT 1 FROM (
                SELECT DISTINCT ON (e.pause_id) e.work_id,e.starts_on,e.restarts_on
                FROM canteiro.execution_pause_events e
                WHERE (e.tenant_id,e.contract_id)=(NEW.tenant_id,NEW.contract_id)
                ORDER BY e.pause_id,e.version DESC
            ) active
            WHERE (NEW.work_id IS NULL OR active.work_id IS NULL OR active.work_id=NEW.work_id)
              AND daterange(active.starts_on,active.restarts_on,'[)') && daterange(NEW.starts_on,NULL,'[)')
        ) THEN
            RAISE EXCEPTION USING ERRCODE='23514', MESSAGE='A paralisação coincide com outra ordem da mesma frente.';
        END IF;
    ELSIF NEW.version<>prior.version+1
        OR NEW.work_id IS DISTINCT FROM prior.work_id OR NEW.starts_on<>prior.starts_on
        OR NEW.payload->'pause' IS DISTINCT FROM prior.payload->'pause'
        OR (NEW.action<>'resume' AND (
            NEW.restarts_on IS DISTINCT FROM prior.restarts_on
            OR NEW.payload->'resume' IS DISTINCT FROM prior.payload->'resume'
        ))
        OR NOT (
            (NEW.action='resume' AND prior.action='pause') OR
            (NEW.action='propose' AND prior.action IN ('resume','propose','approve')) OR
            (NEW.action='approve' AND prior.action='propose' AND NEW.actor_id<>prior.actor_id
                AND (NEW.payload->'adjustment') - 'approved_by' - 'approval_reason'
                    = (prior.payload->'adjustment') - 'approved_by' - 'approval_reason'
                AND NEW.payload#>>'{adjustment,approved_by}'=NEW.actor_id::TEXT) OR
            (NEW.action='apply' AND prior.action='approve' AND NEW.actor_id<>prior.actor_id
                AND (NEW.payload->'adjustment') - 'applied_by' = (prior.payload->'adjustment') - 'applied_by'
                AND NEW.payload#>>'{adjustment,applied_by}'=NEW.actor_id::TEXT)
        )
    THEN
        RAISE EXCEPTION USING ERRCODE='23514', MESSAGE='Confira a versão e a etapa atual da ordem.';
    END IF;
    IF NEW.action='apply' AND NOT EXISTS (
           SELECT 1 FROM canteiro.contract_start_orders o
           JOIN canteiro.commercial_versions v
             ON (v.tenant_id,v.kind,v.scope_id,v.id,v.version)=
                (o.tenant_id,'contract',o.contract_id,o.contract_id,o.contract_version)
           WHERE (o.tenant_id,o.contract_id)=(NEW.tenant_id,NEW.contract_id)
             AND NEW.restarts_on>NEW.starts_on
             AND (NEW.payload#>>'{adjustment,memory,after}')::date <=
                 canteiro.contract_valid_until(o.tenant_id,o.contract_id,o.contract_version)
        ) THEN
            RAISE EXCEPTION USING ERRCODE='23514', MESSAGE='O ajuste exige memória válida e não pode estender a vigência.';
    END IF;
    RETURN NEW;
END $$;

CREATE OR REPLACE FUNCTION canteiro.measurement_version_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE head canteiro.measurement_records;
DECLARE prior_revision canteiro.measurement_versions;
DECLARE prev canteiro.measurement_versions;
DECLARE financial_prev canteiro.measurement_versions;
DECLARE original canteiro.contract_start_orders;
DECLARE formal_end DATE;
DECLARE current_valid_to DATE;
BEGIN
    PERFORM canteiro.measurement_chain_lock(NEW.tenant_id,NEW.contract_id,NEW.work_id);
    SELECT * INTO head FROM canteiro.measurement_records
    WHERE (tenant_id,contract_id,work_id,id)=(NEW.tenant_id,NEW.contract_id,NEW.work_id,NEW.id);
    IF head.current_version IS DISTINCT FROM NEW.version THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Use a revisão mais recente da medição.';
    END IF;

    SELECT * INTO original FROM canteiro.contract_start_orders
    WHERE (tenant_id,contract_id)=(NEW.tenant_id,NEW.contract_id);
    IF original.contract_version IS DISTINCT FROM NEW.contract_version OR NEW.starts_on<original.starts_on THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='O período deve seguir a ordem de início desta obra e contrato.';
    END IF;

    IF NEW.version=1 THEN
        IF NEW.action NOT IN ('create','transfer_in') OR NEW.state NOT IN ('draft','no_progress') OR
            NEW.calculation IS NOT NULL OR (NEW.action='transfer_in' AND NEW.state<>'draft') THEN
            RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Abra a capa antes de calcular os serviços.';
        END IF;
    ELSE
        SELECT * INTO prior_revision FROM canteiro.measurement_versions
        WHERE (tenant_id,contract_id,work_id,id,version)=(NEW.tenant_id,NEW.contract_id,NEW.work_id,NEW.id,NEW.version-1);
        IF prior_revision.state IS NULL OR prior_revision.kind<>NEW.kind THEN
            RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Preserve o tipo e a revisão anterior da medição.';
        END IF;
        IF NEW.action IN ('transfer_out','discard') THEN
            IF prior_revision.state<>'draft' OR NEW.state<>'superseded' OR NEW.calculation IS DISTINCT FROM prior_revision.calculation OR
               NEW.payload<>prior_revision.payload OR NEW.schedule_version<>prior_revision.schedule_version OR
               (NEW.starts_on,NEW.ends_on,NEW.competence,NEW.purpose) IS DISTINCT FROM
                    (prior_revision.starts_on,prior_revision.ends_on,prior_revision.competence,prior_revision.purpose) OR
               (NEW.previous_id,NEW.previous_version) IS DISTINCT FROM (prior_revision.previous_id,prior_revision.previous_version) THEN
               RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='A retirada do rascunho deve preservar a versão e seus valores.';
            END IF;
            RETURN NEW;
        ELSIF NEW.action='reopen' THEN
            IF prior_revision.state<>'definitive' OR NEW.state<>'draft' OR NEW.calculation IS NOT NULL OR NEW.payload<>prior_revision.payload
              OR NEW.schedule_version<>prior_revision.schedule_version
              OR EXISTS (
                  SELECT 1 FROM canteiro.measurement_records r INNER JOIN canteiro.measurement_versions v
                    ON (r.tenant_id,r.contract_id,r.work_id,r.id,r.current_version)=
                       (v.tenant_id,v.contract_id,v.work_id,v.id,v.version)
                  WHERE (r.tenant_id,r.contract_id,r.work_id)=(NEW.tenant_id,NEW.contract_id,NEW.work_id)
                    AND r.sequence>head.sequence AND v.state<>'superseded'
              ) OR EXISTS (
                  SELECT 1 FROM canteiro.measurement_dependents d WHERE (d.tenant_id,d.contract_id,d.work_id,d.id)=
                     (NEW.tenant_id,NEW.contract_id,NEW.work_id,NEW.id)
              ) THEN
                RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Somente a última medição, sem sucessora ou efeito vinculado, pode voltar à conferência.';
            END IF;
        ELSIF NEW.action='definitive' THEN
            IF prior_revision.state<>'draft' OR NEW.state<>'definitive' OR NEW.payload<>prior_revision.payload
               OR NEW.schedule_version<>prior_revision.schedule_version
               OR NEW.calculation IS DISTINCT FROM prior_revision.calculation
               OR COALESCE(NEW.calculation#>>'{result,total}','0')::NUMERIC<=0 THEN
                RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='A medição definitiva exige um cálculo financeiro positivo conferido.';
            END IF;
        ELSIF NEW.action='calculate' THEN
            IF prior_revision.state<>'draft' OR NEW.state<>'draft' OR NEW.calculation IS NULL OR NEW.payload<>prior_revision.payload
               OR NEW.schedule_version<>prior_revision.schedule_version THEN
                RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Calcule os serviços na capa financeira escolhida, sem modificar o período.';
            END IF;
        ELSIF NEW.action='edit' THEN
            IF prior_revision.state<>'draft' OR NEW.state<>'draft' OR NEW.calculation IS NOT NULL THEN
                RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Edite a capa do rascunho e recalcule seus dados quando necessário.';
            END IF;
        ELSE
            RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Transição de medição não permitida.';
        END IF;
        IF NEW.action<>'edit' AND (NEW.starts_on,NEW.ends_on,NEW.competence,NEW.purpose)
            IS DISTINCT FROM (prior_revision.starts_on,prior_revision.ends_on,prior_revision.competence,prior_revision.purpose) THEN
             RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Preserve as datas e a finalidade desta revisão.';
        END IF;
    END IF;

    current_valid_to := canteiro.contract_valid_until(NEW.tenant_id,NEW.contract_id,NEW.contract_version);
    formal_end := COALESCE(canteiro.execution_window_end(NEW.tenant_id,NEW.contract_id,NEW.work_id),original.ends_on);
    IF current_valid_to IS NULL OR NEW.ends_on>current_valid_to
       OR NEW.ends_on>(clock_timestamp() AT TIME ZONE 'America/Sao_Paulo')::DATE
       OR (NEW.ends_on>formal_end AND NOT (NEW.kind='no_progress' AND canteiro.execution_period_blocked(
             NEW.tenant_id,NEW.contract_id,NEW.work_id,NEW.ends_on,NEW.ends_on
       )))
       OR (NEW.kind='financial' AND canteiro.execution_period_blocked(
             NEW.tenant_id,NEW.contract_id,NEW.work_id,NEW.starts_on,NEW.ends_on
       )) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Use uma data de execução válida e separe as datas de paralisação da medição financeira.';
    END IF;
    IF NEW.schedule_version IS DISTINCT FROM (
        SELECT s.version FROM canteiro.contract_execution_schedules s
        JOIN canteiro.contract_execution_schedule_approvals a USING (tenant_id,contract_id,version)
        WHERE (s.tenant_id,s.contract_id)=(NEW.tenant_id,NEW.contract_id)
          AND s.effective_on<=NEW.ends_on
        ORDER BY s.version DESC LIMIT 1
    ) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Confirme o cronograma aprovado aplicável ao fim do período.';
    END IF;

    IF COALESCE(NEW.payload->>'kind','')<>NEW.kind
       OR COALESCE(NEW.payload->>'purpose','')<>NEW.purpose
       OR COALESCE(NEW.payload->>'starts_on','')<>to_char(NEW.starts_on,'YYYY-MM-DD')
       OR COALESCE(NEW.payload->>'ends_on','')<>to_char(NEW.ends_on,'YYYY-MM-DD')
       OR COALESCE(NEW.payload->>'competence','')<>to_char(NEW.competence,'YYYY-MM') THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='O conteúdo precisa coincidir com a capa da medição.';
    END IF;
    IF NEW.kind='no_progress' AND char_length(btrim(COALESCE(NEW.payload->>'explanation','')))<2 THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Informe o motivo da ausência de avanço.';
    END IF;

    SELECT v.* INTO prev
    FROM canteiro.measurement_records r INNER JOIN canteiro.measurement_versions v
      ON (r.tenant_id,r.contract_id,r.work_id,r.id,r.current_version)=
         (v.tenant_id,v.contract_id,v.work_id,v.id,v.version)
    WHERE (r.tenant_id,r.contract_id,r.work_id)=(NEW.tenant_id,NEW.contract_id,NEW.work_id)
      AND r.sequence<head.sequence AND v.state<>'superseded'
    ORDER BY r.sequence DESC LIMIT 1;
    IF prev.state='draft' OR (prev.state='definitive' AND prev.purpose='final')
      OR NEW.starts_on<=prev.ends_on THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Conclua o período anterior e não sobreponha datas na sequência.';
    END IF;
    IF NEW.kind='no_progress' AND EXISTS (
        SELECT 1 FROM canteiro.measurement_records r INNER JOIN canteiro.measurement_versions v
          ON (r.tenant_id,r.contract_id,r.work_id,r.id,r.current_version)=
             (v.tenant_id,v.contract_id,v.work_id,v.id,v.version)
        WHERE (r.tenant_id,r.contract_id,r.work_id)=(NEW.tenant_id,NEW.contract_id,NEW.work_id)
          AND v.state='no_progress' AND v.competence=NEW.competence
    ) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='A competência já tem um registro sem avanço.';
    END IF;
    SELECT v.* INTO financial_prev
    FROM canteiro.measurement_records r INNER JOIN canteiro.measurement_versions v
      ON (r.tenant_id,r.contract_id,r.work_id,r.id,r.current_version)=
         (v.tenant_id,v.contract_id,v.work_id,v.id,v.version)
    WHERE (r.tenant_id,r.contract_id,r.work_id)=(NEW.tenant_id,NEW.contract_id,NEW.work_id)
      AND r.sequence<head.sequence AND v.state='definitive'
    ORDER BY r.sequence DESC LIMIT 1;
    IF (NEW.previous_id,NEW.previous_version) IS DISTINCT FROM (financial_prev.id,financial_prev.version) THEN
         RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Use a última revisão definitiva como referência do acumulado.';
    END IF;
    RETURN NEW;
END $$;
