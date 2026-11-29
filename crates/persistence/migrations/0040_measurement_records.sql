-- MED01/02/03/06: sequência por obra e contrato, com revisões append-only.
-- Uma revisão definitiva reserva a referência de #36, sem criar título financeiro.
CREATE TABLE canteiro.measurement_records (
    tenant_id UUID NOT NULL,
    contract_id UUID NOT NULL,
    work_id UUID NOT NULL,
    id UUID NOT NULL,
    sequence BIGINT NOT NULL CHECK (sequence BETWEEN 1 AND 2147483647),
    current_version BIGINT NOT NULL CHECK (current_version BETWEEN 1 AND 2147483647),
    PRIMARY KEY (tenant_id,contract_id,work_id,id),
    UNIQUE (tenant_id,id),
    UNIQUE (tenant_id,contract_id,work_id,sequence),
    FOREIGN KEY (tenant_id,contract_id,work_id)
      REFERENCES canteiro.contract_start_order_works(tenant_id,contract_id,work_id)
);

CREATE TABLE canteiro.measurement_versions (
    tenant_id UUID NOT NULL,
    contract_id UUID NOT NULL,
    work_id UUID NOT NULL,
    id UUID NOT NULL,
    version BIGINT NOT NULL CHECK (version BETWEEN 1 AND 2147483647),
    contract_kind TEXT GENERATED ALWAYS AS ('contract'::TEXT) STORED,
    contract_scope_id UUID GENERATED ALWAYS AS (contract_id) STORED,
    contract_version BIGINT NOT NULL,
    schedule_version BIGINT NOT NULL,
    starts_on DATE NOT NULL,
    ends_on DATE NOT NULL,
    competence DATE NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('financial','no_progress')),
    purpose TEXT NOT NULL CHECK (purpose IN ('partial','final')),
    state TEXT NOT NULL CHECK (state IN ('draft','no_progress','definitive','superseded')),
    action TEXT NOT NULL CHECK (action IN ('create','edit','transfer_out','transfer_in','discard','calculate','definitive','reopen')),
    actor_id UUID NOT NULL,
    reason TEXT NOT NULL CHECK (char_length(btrim(reason)) BETWEEN 2 AND 500),
    previous_id UUID,
    previous_version BIGINT,
    payload JSONB NOT NULL CHECK (jsonb_typeof(payload)='object' AND octet_length(payload::TEXT)<=100000),
    calculation JSONB CHECK (calculation IS NULL OR (jsonb_typeof(calculation)='object' AND octet_length(calculation::TEXT)<=8000000)),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,contract_id,work_id,id,version),
    FOREIGN KEY (tenant_id,contract_id,work_id,id)
      REFERENCES canteiro.measurement_records(tenant_id,contract_id,work_id,id),
    FOREIGN KEY (tenant_id,contract_kind,contract_scope_id,contract_id,contract_version)
      REFERENCES canteiro.commercial_versions(tenant_id,kind,scope_id,id,version),
    FOREIGN KEY (tenant_id,contract_id,schedule_version)
      REFERENCES canteiro.contract_execution_schedule_approvals(tenant_id,contract_id,version),
    FOREIGN KEY (tenant_id,contract_id,work_id,previous_id,previous_version)
      REFERENCES canteiro.measurement_versions(tenant_id,contract_id,work_id,id,version),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id),
    CHECK ((previous_id IS NULL)=(previous_version IS NULL)),
    CHECK (starts_on<=ends_on AND competence=date_trunc('month',ends_on::TIMESTAMP)::DATE),
    CHECK (
        (kind='no_progress' AND state='no_progress' AND purpose='partial'
         AND starts_on>=competence AND calculation IS NULL)
        OR (kind='financial' AND state<>'no_progress')
    )
);

ALTER TABLE canteiro.measurement_records ADD CONSTRAINT measurement_current_version
    FOREIGN KEY (tenant_id,contract_id,work_id,id,current_version)
    REFERENCES canteiro.measurement_versions(tenant_id,contract_id,work_id,id,version)
    DEFERRABLE INITIALLY DEFERRED;

CREATE TABLE canteiro.measurement_diary_refs (
    tenant_id UUID NOT NULL,
    contract_id UUID NOT NULL,
    work_id UUID NOT NULL,
    id UUID NOT NULL,
    version BIGINT NOT NULL,
    diary_id UUID NOT NULL,
    diary_version BIGINT NOT NULL,
    PRIMARY KEY (tenant_id,contract_id,work_id,id,version,diary_id),
    FOREIGN KEY (tenant_id,contract_id,work_id,id,version)
      REFERENCES canteiro.measurement_versions(tenant_id,contract_id,work_id,id,version),
    FOREIGN KEY (tenant_id,work_id,contract_id,diary_id,diary_version)
      REFERENCES canteiro.work_diary_versions(tenant_id,work_id,contract_id,diary_id,version)
);

CREATE TABLE canteiro.measurement_operations (
    tenant_id UUID NOT NULL,
    operation_key UUID NOT NULL,
    actor_id UUID NOT NULL,
    fingerprint BYTEA NOT NULL CHECK (octet_length(fingerprint)=32),
    contract_id UUID NOT NULL,
    work_id UUID NOT NULL,
    id UUID NOT NULL,
    version BIGINT NOT NULL,
    PRIMARY KEY (tenant_id,operation_key),
    FOREIGN KEY (tenant_id,contract_id,work_id,id,version)
      REFERENCES canteiro.measurement_versions(tenant_id,contract_id,work_id,id,version),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id)
);

-- Integrações #36/#41/#44/#46 podem proteger uma versão à medida que
-- produzirem efeitos. Sem privilégios de escrita para o serviço nesta etapa.
CREATE TABLE canteiro.measurement_dependents (
    tenant_id UUID NOT NULL,
    contract_id UUID NOT NULL,
    work_id UUID NOT NULL,
    id UUID NOT NULL,
    version BIGINT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('release','invoice','payment','correction')),
    dependent_id UUID NOT NULL,
    PRIMARY KEY (tenant_id,contract_id,work_id,id,version,kind,dependent_id),
    FOREIGN KEY (tenant_id,contract_id,work_id,id,version)
      REFERENCES canteiro.measurement_versions(tenant_id,contract_id,work_id,id,version)
);

DO $$ DECLARE t TEXT; BEGIN
    FOREACH t IN ARRAY ARRAY[
        'measurement_records','measurement_versions','measurement_diary_refs','measurement_operations','measurement_dependents'
    ] LOOP
        EXECUTE format('ALTER TABLE canteiro.%I ENABLE ROW LEVEL SECURITY',t);
        EXECUTE format('ALTER TABLE canteiro.%I FORCE ROW LEVEL SECURITY',t);
        EXECUTE format('CREATE POLICY measurement_tenant ON canteiro.%I USING
            (tenant_id=NULLIF(current_setting(''canteiro.tenant_id'',true),'''')::UUID)
            WITH CHECK (tenant_id=NULLIF(current_setting(''canteiro.tenant_id'',true),'''')::UUID)',t);
        EXECUTE format('REVOKE ALL ON canteiro.%I FROM PUBLIC',t);
    END LOOP;
    FOREACH t IN ARRAY ARRAY['measurement_versions','measurement_diary_refs','measurement_operations','measurement_dependents'] LOOP
        EXECUTE format('CREATE TRIGGER measurement_history_immutable BEFORE UPDATE OR DELETE OR TRUNCATE ON canteiro.%I
            FOR EACH STATEMENT EXECUTE FUNCTION canteiro.reject_history_rewrite()',t);
    END LOOP;
END $$;

CREATE POLICY measurement_actor ON canteiro.measurement_versions AS RESTRICTIVE FOR INSERT
    WITH CHECK (actor_id=NULLIF(current_setting('canteiro.actor_id',true),'')::UUID);
CREATE POLICY measurement_operation_actor ON canteiro.measurement_operations AS RESTRICTIVE
    USING (actor_id=NULLIF(current_setting('canteiro.actor_id',true),'')::UUID)
    WITH CHECK (actor_id=NULLIF(current_setting('canteiro.actor_id',true),'')::UUID);

CREATE FUNCTION canteiro.measurement_chain_lock(p_tenant UUID,p_contract UUID,p_work UUID) RETURNS VOID
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    IF p_tenant IS DISTINCT FROM NULLIF(current_setting('canteiro.tenant_id',true),'')::UUID THEN
        RAISE EXCEPTION USING ERRCODE='42501',MESSAGE='Selecione a empresa da sequência antes de continuar.';
    END IF;
    PERFORM pg_advisory_xact_lock(hashtextextended(p_tenant::TEXT || p_contract::TEXT || p_work::TEXT,31961372));
END $$;
REVOKE ALL ON FUNCTION canteiro.measurement_chain_lock(UUID,UUID,UUID) FROM PUBLIC;

CREATE FUNCTION canteiro.measurement_record_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE tail BIGINT;
BEGIN
    PERFORM canteiro.measurement_chain_lock(NEW.tenant_id,NEW.contract_id,NEW.work_id);
    IF TG_OP='INSERT' THEN
        SELECT COALESCE(MAX(sequence),0) INTO tail FROM canteiro.measurement_records
        WHERE (tenant_id,contract_id,work_id)=(NEW.tenant_id,NEW.contract_id,NEW.work_id);
        IF NEW.current_version<>1 OR NEW.sequence<>tail+1 THEN
            RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Abra a próxima medição da sequência.';
        END IF;
    ELSIF (NEW.tenant_id,NEW.contract_id,NEW.work_id,NEW.id,NEW.sequence) IS DISTINCT FROM
           (OLD.tenant_id,OLD.contract_id,OLD.work_id,OLD.id,OLD.sequence)
          OR NEW.current_version<>OLD.current_version+1 THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='O vínculo e o número da medição não podem mudar. Crie uma revisão sucessora.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.measurement_record_guard() FROM PUBLIC;
CREATE TRIGGER measurement_record_guard BEFORE INSERT OR UPDATE ON canteiro.measurement_records
    FOR EACH ROW EXECUTE FUNCTION canteiro.measurement_record_guard();

CREATE FUNCTION canteiro.measurement_version_guard() RETURNS TRIGGER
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

    SELECT (v.payload#>>'{contract,draft,dates,valid_to}')::DATE INTO current_valid_to
    FROM canteiro.commercial_versions v WHERE (v.tenant_id,v.kind,v.scope_id,v.id,v.version)=
        (NEW.tenant_id,'contract',NEW.contract_id,NEW.contract_id,NEW.contract_version);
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
REVOKE ALL ON FUNCTION canteiro.measurement_version_guard() FROM PUBLIC;
CREATE TRIGGER measurement_version_guard BEFORE INSERT ON canteiro.measurement_versions
    FOR EACH ROW EXECUTE FUNCTION canteiro.measurement_version_guard();

CREATE FUNCTION canteiro.measurement_diary_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM canteiro.work_diary_versions d INNER JOIN canteiro.measurement_versions v
          ON (d.tenant_id,d.contract_id,d.work_id)=(v.tenant_id,v.contract_id,v.work_id)
        WHERE (v.tenant_id,v.contract_id,v.work_id,v.id,v.version)=(NEW.tenant_id,NEW.contract_id,NEW.work_id,NEW.id,NEW.version)
          AND v.actor_id=NULLIF(current_setting('canteiro.actor_id',true),'')::UUID
          AND (d.diary_id,d.version)=(NEW.diary_id,NEW.diary_version)
          AND d.state='confirmed' AND d.record_day BETWEEN v.starts_on AND v.ends_on
          AND v.payload->'evidence' @> jsonb_build_array(jsonb_build_object('diary_id',NEW.diary_id,'version',NEW.diary_version))
    ) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Selecione uma versão confirmada do diário da obra e do período.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.measurement_diary_guard() FROM PUBLIC;
CREATE TRIGGER measurement_diary_guard BEFORE INSERT ON canteiro.measurement_diary_refs
    FOR EACH ROW EXECUTE FUNCTION canteiro.measurement_diary_guard();
