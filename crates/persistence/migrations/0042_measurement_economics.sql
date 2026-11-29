-- EPG03: preserva o plano vinculado ao primeiro cálculo global salvo. Alterações
-- formais de preço e alcance serão adotadas pelo fluxo de suplementos, não por edição.
CREATE FUNCTION canteiro.frozen_global_measurement_plan(p_tenant UUID,p_contract UUID) RETURNS BIGINT
LANGUAGE SQL STABLE SET search_path=pg_catalog,pg_temp AS $$
    SELECT (v.calculation#>>'{result,reference,global_plan_version}')::BIGINT
    FROM canteiro.measurement_versions v
    WHERE (v.tenant_id,v.contract_id)=(p_tenant,p_contract)
      AND v.action='calculate'
      AND v.calculation#>>'{result,reference,global_plan_version}' IS NOT NULL
    ORDER BY v.recorded_at,v.id,v.version LIMIT 1
$$;
REVOKE ALL ON FUNCTION canteiro.frozen_global_measurement_plan(UUID,UUID) FROM PUBLIC;

CREATE FUNCTION canteiro.freeze_measured_global_plan() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE fixed BIGINT;
DECLARE proposed BIGINT;
BEGIN
    fixed := canteiro.frozen_global_measurement_plan(NEW.tenant_id,NEW.contract_id);
    IF fixed IS NULL THEN RETURN NEW; END IF;
    IF TG_TABLE_NAME='contract_execution_schedule_approvals' THEN
        SELECT s.global_plan_version INTO proposed FROM canteiro.contract_execution_schedules s
        WHERE (s.tenant_id,s.contract_id,s.version)=(NEW.tenant_id,NEW.contract_id,NEW.version);
        IF proposed=fixed THEN RETURN NEW; END IF;
    END IF;
    RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='A decomposição vinculada à primeira medição está congelada.';
END $$;
REVOKE ALL ON FUNCTION canteiro.freeze_measured_global_plan() FROM PUBLIC;
CREATE TRIGGER freeze_measured_global_plan BEFORE INSERT ON canteiro.contract_global_plans
    FOR EACH ROW EXECUTE FUNCTION canteiro.freeze_measured_global_plan();
CREATE TRIGGER preserve_measured_global_plan BEFORE INSERT ON canteiro.contract_execution_schedule_approvals
    FOR EACH ROW EXECUTE FUNCTION canteiro.freeze_measured_global_plan();

-- A posição conferida é uma evidência técnica integral, NÃO consolidada nesta
-- etapa. Só será fonte de reconhecimento se uma versão financeira definitiva
-- posterior referenciar esta revisão e passar pelas condições da futura #36.
CREATE TABLE canteiro.measurement_technical_positions (
    tenant_id UUID NOT NULL,
    contract_id UUID NOT NULL,
    work_id UUID NOT NULL,
    measurement_id UUID NOT NULL,
    measurement_version BIGINT NOT NULL,
    review_version BIGINT NOT NULL,
    payload JSONB NOT NULL CHECK (jsonb_typeof(payload)='object' AND octet_length(payload::TEXT)<=8000000),
    PRIMARY KEY (tenant_id,contract_id,work_id,measurement_id,measurement_version,review_version),
    FOREIGN KEY (tenant_id,contract_id,work_id,measurement_id,measurement_version,review_version)
        REFERENCES canteiro.measurement_review_events(tenant_id,contract_id,work_id,measurement_id,measurement_version,version)
);
ALTER TABLE canteiro.measurement_technical_positions ENABLE ROW LEVEL SECURITY;
ALTER TABLE canteiro.measurement_technical_positions FORCE ROW LEVEL SECURITY;
REVOKE ALL ON canteiro.measurement_technical_positions FROM PUBLIC;

CREATE POLICY technical_position_tenant ON canteiro.measurement_technical_positions
    USING (tenant_id=NULLIF(current_setting('canteiro.tenant_id',true),'')::UUID)
    WITH CHECK (tenant_id=NULLIF(current_setting('canteiro.tenant_id',true),'')::UUID);
CREATE POLICY technical_position_matches_validation ON canteiro.measurement_technical_positions AS RESTRICTIVE FOR INSERT
    WITH CHECK (
        payload#>>'{reference,tenant_id}'=tenant_id::TEXT
        AND payload#>>'{reference,contract_id}'=contract_id::TEXT
        AND payload#>>'{reference,work_id}'=work_id::TEXT
        AND jsonb_typeof(payload->'lines')='array'
        AND EXISTS (
            SELECT 1 FROM canteiro.measurement_review_events e
            WHERE (e.tenant_id,e.contract_id,e.work_id,e.measurement_id,e.measurement_version,e.version)=
                  (measurement_technical_positions.tenant_id,measurement_technical_positions.contract_id,
                   measurement_technical_positions.work_id,measurement_technical_positions.measurement_id,
                   measurement_technical_positions.measurement_version,measurement_technical_positions.review_version)
              AND e.action='validate' AND e.state='validated'
              AND e.actor_id=NULLIF(current_setting('canteiro.actor_id',true),'')::UUID
              AND e.payload->>'base_after_glosas'=measurement_technical_positions.payload->>'total'
        )
    );
CREATE TRIGGER measurement_technical_position_immutable BEFORE UPDATE OR DELETE OR TRUNCATE
    ON canteiro.measurement_technical_positions FOR EACH STATEMENT EXECUTE FUNCTION canteiro.reject_history_rewrite();
