-- Capa e cronologia das medições (issue 31; MED01, MED02, MED03 e MED06; PA-01 nas
-- medições; cálculos 4.1; decisão 0029, pendente de confirmação). Nenhuma migração anterior é
-- editada. A aplicação autoriza, confere e mostra; o banco repete, contra instrução direta do
-- papel de execução:
-- 1. a capa nasce antes de qualquer quantitativo, com contrato formalizado em execução
--    (ordem de início autorizada; Em andamento ou Paralisado) e obra do próprio contrato
--    (chave estrangeira para as obras do contrato); número sequencial único por contrato,
--    gravado pelo banco sob a trava do contrato; um rascunho aberto por contrato;
-- 2. período dentro de um mês civil (a competência), uma medição viva por competência e
--    contrato (por índice único: períodos de medições vivas do mesmo contrato nunca se
--    sobrepõem), cronologia contínua a partir do início da execução e da última medição
--    elegível, dentro da vigência e até o término formal; parcial termina no fim do mês ou
--    da vigência; medição financeira de período inteiro parado (contrato inteiro) é recusada;
-- 3. Sem avanço: valor zero, justificativa obrigatória, percentual físico igual ao anterior,
--    sem parcela faturável; Medição financeira: percentual físico não abaixo do anterior
--    (MED06) e, nesta versão, sem valor, sem consolidação e sem liberação (issue 32);
-- 4. evidências existentes da mesma obra e contrato (folha do diário confirmada no período,
--    documento ativo na versão vigente, não conformidade da obra), só no rascunho; mudar
--    contrato ou obra exige retirar as evidências antes (gatilho e chave estrangeira);
-- 5. consolidar (registrar o Sem avanço) é de quem confere medição na obra e não escreveu o
--    rascunho; reabrir só a última medição, sem sucessora viva, com motivo, sob a trava do
--    contrato na mesma instrução; registros consolidados, reabertos ou descartados ficam no
--    histórico e nada é apagado.

-- ---------------------------------------------------------------------------------------
-- 1. Tabelas.
CREATE TABLE canteiro.measurements (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    contract_id UUID NOT NULL,
    work_id UUID NOT NULL,
    number INTEGER NOT NULL CHECK (number BETWEEN 1 AND 999),
    state TEXT NOT NULL CHECK (state IN ('draft','consolidated','discarded')),
    kind TEXT NOT NULL CHECK (kind IN ('no_progress','financial')),
    stage TEXT NOT NULL CHECK (stage IN ('partial','final')),
    period_start DATE NOT NULL,
    period_end DATE NOT NULL,
    competence DATE NOT NULL,
    schedule_status TEXT NOT NULL CHECK (schedule_status IN ('on_time','delayed','ahead')),
    delay_reason TEXT CHECK (delay_reason IS NULL OR (char_length(btrim(delay_reason)) BETWEEN 20 AND 2000 AND delay_reason !~ '[\x01-\x09\x0b-\x1f\x7f]')),
    pace TEXT NOT NULL CHECK (pace IN ('normal','slow','fast')),
    physical_percent NUMERIC NOT NULL CHECK (physical_percent >= 0 AND physical_percent <= 100 AND scale(physical_percent) <= 2),
    justification TEXT CHECK (justification IS NULL OR (char_length(btrim(justification)) BETWEEN 20 AND 2000 AND justification !~ '[\x01-\x09\x0b-\x1f\x7f]')),
    -- Valor do período: zero no Sem avanço. Na medição financeira, vem do cálculo por
    -- diferença de acumulados (MED05, issue 32), que ainda não existe: nulo nesta versão.
    period_amount NUMERIC CHECK (period_amount IS NULL OR (period_amount >= 0 AND scale(period_amount) <= 2)),
    -- Parcela faturável: nunca no Sem avanço; nesta versão, nunca (liberação é da issue 36).
    billing_released BOOLEAN NOT NULL DEFAULT false,
    -- Última medição elegível quando a capa foi gravada, conferida pelo banco.
    previous_id UUID,
    -- Quem escreveu o rascunho, mantido pelo banco: base da segregação da consolidação.
    editors UUID[] NOT NULL,
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    updated_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    consolidated_by UUID REFERENCES canteiro_auth.users(id),
    consolidated_at TIMESTAMPTZ,
    first_consolidated_at TIMESTAMPTZ,
    reopen_count INTEGER NOT NULL DEFAULT 0 CHECK (reopen_count BETWEEN 0 AND 99),
    reopened_by UUID REFERENCES canteiro_auth.users(id),
    reopened_at TIMESTAMPTZ,
    reopen_reason TEXT CHECK (reopen_reason IS NULL OR (char_length(btrim(reopen_reason)) BETWEEN 10 AND 1000 AND reopen_reason !~ '[[:cntrl:]]')),
    discarded_by UUID REFERENCES canteiro_auth.users(id),
    discarded_at TIMESTAMPTZ,
    discard_reason TEXT CHECK (discard_reason IS NULL OR (char_length(btrim(discard_reason)) BETWEEN 10 AND 1000 AND discard_reason !~ '[[:cntrl:]]')),
    version BIGINT NOT NULL DEFAULT 1 CHECK (version > 0),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, contract_id) REFERENCES canteiro.contracts(tenant_id, id),
    -- A obra é uma das obras do contrato.
    FOREIGN KEY (tenant_id, contract_id, work_id) REFERENCES canteiro.contract_works(tenant_id, contract_id, work_id),
    FOREIGN KEY (tenant_id, previous_id) REFERENCES canteiro.measurements(tenant_id, id),
    CONSTRAINT measurements_number UNIQUE (tenant_id, contract_id, number),
    CONSTRAINT measurements_context UNIQUE (tenant_id, id, contract_id, work_id),
    CHECK (period_end >= period_start),
    CHECK (date_trunc('month', period_start) = date_trunc('month', period_end)),
    CHECK (competence = date_trunc('month', period_start)::date),
    CHECK ((schedule_status = 'delayed') = (delay_reason IS NOT NULL)),
    CHECK (kind = 'financial' OR (stage = 'partial' AND justification IS NOT NULL AND period_amount = 0)),
    CHECK (kind = 'no_progress' OR period_amount IS NULL),
    CHECK (NOT billing_released),
    CHECK (state <> 'consolidated' OR kind = 'no_progress'),
    CHECK ((state = 'consolidated') = (consolidated_by IS NOT NULL) AND (consolidated_by IS NULL) = (consolidated_at IS NULL)),
    CHECK (consolidated_by IS NULL OR NOT consolidated_by = ANY(editors)),
    CHECK (state <> 'consolidated' OR first_consolidated_at IS NOT NULL),
    CHECK ((state = 'discarded') = (discarded_by IS NOT NULL) AND (discarded_by IS NULL) = (discarded_at IS NULL)
           AND (discarded_by IS NULL) = (discard_reason IS NULL)),
    CHECK (state <> 'discarded' OR first_consolidated_at IS NULL),
    CHECK ((reopen_count = 0) = (reopened_by IS NULL) AND (reopened_by IS NULL) = (reopened_at IS NULL)
           AND (reopened_by IS NULL) = (reopen_reason IS NULL))
);
-- Um rascunho aberto por contrato: duas capas concorrentes não ficam abertas juntas.
CREATE UNIQUE INDEX measurements_open ON canteiro.measurements(tenant_id, contract_id) WHERE state = 'draft';
-- Uma medição viva por competência; com o período dentro do mês, períodos não se sobrepõem.
CREATE UNIQUE INDEX measurements_competence ON canteiro.measurements(tenant_id, contract_id, competence) WHERE state <> 'discarded';

CREATE TABLE canteiro.measurement_evidence (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    measurement_id UUID NOT NULL,
    contract_id UUID NOT NULL,
    work_id UUID NOT NULL,
    position INTEGER NOT NULL CHECK (position BETWEEN 1 AND 50),
    kind TEXT NOT NULL CHECK (kind IN ('diary','document','nonconformity')),
    diary_id UUID,
    document_id UUID,
    document_version_id UUID,
    nonconformity_id UUID,
    -- Rótulo gravado pelo banco na seleção: data da folha, título e versão do documento ou
    -- número da não conformidade.
    label TEXT NOT NULL CHECK (char_length(btrim(label)) BETWEEN 3 AND 240 AND label !~ '[[:cntrl:]]'),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    -- A evidência acompanha o contexto da medição: mudar contrato ou obra com evidência é
    -- recusado pela chave.
    FOREIGN KEY (tenant_id, measurement_id, contract_id, work_id) REFERENCES canteiro.measurements(tenant_id, id, contract_id, work_id),
    FOREIGN KEY (tenant_id, diary_id) REFERENCES canteiro.field_diaries(tenant_id, id),
    FOREIGN KEY (tenant_id, document_id) REFERENCES canteiro.documents(tenant_id, id),
    FOREIGN KEY (tenant_id, document_version_id) REFERENCES canteiro.document_versions(tenant_id, id),
    FOREIGN KEY (tenant_id, nonconformity_id) REFERENCES canteiro.quality_nonconformities(tenant_id, id),
    CONSTRAINT measurement_evidence_position UNIQUE (tenant_id, measurement_id, position),
    CONSTRAINT measurement_evidence_once UNIQUE NULLS NOT DISTINCT (tenant_id, measurement_id, kind, diary_id, document_id, nonconformity_id),
    CHECK ((kind = 'diary') = (diary_id IS NOT NULL)),
    CHECK ((kind = 'document') = (document_id IS NOT NULL) AND (document_id IS NULL) = (document_version_id IS NULL)),
    CHECK ((kind = 'nonconformity') = (nonconformity_id IS NOT NULL))
);

-- ---------------------------------------------------------------------------------------
-- 2. Funções internas.

-- Recusa do período da capa, ou nulo quando cabe: cronologia, mês, vigência, prazo formal,
-- fim do mês, início não futuro e paralisação do contrato inteiro. `p_previous` é a última
-- medição elegível (nula na primeira).
CREATE FUNCTION canteiro.measurement_period_refusal(p_tenant UUID, p_contract UUID, p_previous UUID,
    p_kind TEXT, p_stage TEXT, p_start DATE, p_end DATE) RETURNS TEXT
    LANGUAGE plpgsql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE c canteiro.contracts; so canteiro.contract_start_orders; prev canteiro.measurements; expected DATE;
    formal DATE; close DATE; pause_no INTEGER; pause_on DATE;
BEGIN
    SELECT * INTO c FROM canteiro.contracts WHERE tenant_id = p_tenant AND id = p_contract;
    SELECT * INTO so FROM canteiro.contract_start_orders WHERE tenant_id = p_tenant AND contract_id = p_contract AND state = 'authorized';
    IF c.id IS NULL OR c.state <> 'formalized' OR so.id IS NULL OR coalesce(c.execution_status, '') NOT IN ('in_progress','paused') THEN
        RETURN 'A medição existe para contrato formalizado com a ordem de início autorizada, Em andamento ou Paralisado.';
    END IF;
    IF p_end < p_start THEN
        RETURN 'A data final do período não pode ser anterior à data inicial.';
    END IF;
    IF date_trunc('month', p_start) <> date_trunc('month', p_end) THEN
        RETURN 'O período fica dentro de um mês civil, que é a competência da medição.';
    END IF;
    IF p_previous IS NULL THEN
        expected := so.start_date;
        IF p_start <> expected THEN
            RETURN 'A primeira medição começa no início da execução, ' || to_char(expected, 'DD/MM/YYYY') || ', pela ordem de início autorizada.';
        END IF;
    ELSE
        SELECT * INTO prev FROM canteiro.measurements WHERE tenant_id = p_tenant AND id = p_previous;
        expected := prev.period_end + 1;
        IF p_start <= prev.period_end THEN
            RETURN 'O período pedido se sobrepõe à medição nº ' || prev.number || ' (' || to_char(prev.period_start, 'DD/MM/YYYY')
                || ' a ' || to_char(prev.period_end, 'DD/MM/YYYY') || '). A próxima medição começa em ' || to_char(expected, 'DD/MM/YYYY') || '.';
        END IF;
        IF p_start > expected THEN
            RETURN 'O período pedido deixa sem medição os dias de ' || to_char(expected, 'DD/MM/YYYY') || ' a '
                || to_char(p_start - 1, 'DD/MM/YYYY') || ', depois da medição nº ' || prev.number || '. A próxima medição começa em '
                || to_char(expected, 'DD/MM/YYYY') || '.';
        END IF;
    END IF;
    IF p_end > c.valid_to THEN
        RETURN 'O período termina até o fim da vigência do contrato, ' || to_char(c.valid_to, 'DD/MM/YYYY') || '.';
    END IF;
    formal := canteiro.contract_formal_end(p_tenant, p_contract, NULL);
    IF formal IS NULL OR p_start > formal THEN
        RETURN 'O período começa até o término formal da execução, ' || coalesce(to_char(formal, 'DD/MM/YYYY'), 'não definido') || '.';
    END IF;
    close := least((date_trunc('month', p_start) + interval '1 month' - interval '1 day')::date, c.valid_to);
    IF p_stage = 'partial' AND p_end <> close THEN
        RETURN 'O período desta medição termina em ' || to_char(close, 'DD/MM/YYYY') || ', último dia do mês ou fim da vigência, o que vier antes. Só a medição final termina antes.';
    END IF;
    IF p_start > canteiro.contract_today() THEN
        RETURN 'O período ainda não começou: a capa é preparada a partir do primeiro dia do período.';
    END IF;
    -- PA-01: medição financeira de período inteiro dentro de paralisação do contrato inteiro.
    IF p_kind = 'financial' THEN
        SELECT p.number, p.start_on INTO pause_no, pause_on FROM canteiro.contract_pauses p
            WHERE p.tenant_id = p_tenant AND p.contract_id = p_contract AND p.state IN ('paused','resumed') AND p.group_code IS NULL
              AND p.start_on <= p_start AND (p.resumed_on IS NULL OR p.resumed_on > p_end)
            ORDER BY p.number LIMIT 1;
        IF pause_no IS NOT NULL THEN
            RETURN 'O período inteiro está dentro da paralisação nº ' || pause_no || ' do contrato inteiro, desde '
                || to_char(pause_on, 'DD/MM/YYYY') || ': não houve execução a medir. Registre a competência como Sem avanço.';
        END IF;
    END IF;
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION canteiro.measurement_period_refusal(UUID, UUID, UUID, TEXT, TEXT, DATE, DATE) FROM PUBLIC;

-- Última medição viva (não descartada) do contrato, fora a informada, com número menor
-- quando informado.
CREATE FUNCTION canteiro.measurement_last_live(p_tenant UUID, p_contract UUID, p_except UUID, p_below INTEGER) RETURNS UUID
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT m.id FROM canteiro.measurements m
    WHERE m.tenant_id = p_tenant AND m.contract_id = p_contract AND m.state <> 'discarded'
      AND m.id IS DISTINCT FROM p_except AND (p_below IS NULL OR m.number < p_below)
    ORDER BY m.number DESC LIMIT 1
$$;
REVOKE ALL ON FUNCTION canteiro.measurement_last_live(UUID, UUID, UUID, INTEGER) FROM PUBLIC;

-- Evidências que a pessoa da transação pode escolher para o contexto: folhas do diário da
-- obra com revisão confirmada no período, documentos ativos da obra ou do contrato na versão
-- vigente e não conformidades da obra (do contrato ou sem contrato). Só para quem registra
-- execução na obra e consulta o contrato.
CREATE FUNCTION canteiro.measurement_evidence_options(p_tenant UUID, p_contract UUID, p_work UUID, p_start DATE, p_end DATE,
    OUT kind TEXT, OUT ref_id UUID, OUT version_id UUID, OUT label TEXT) RETURNS SETOF record
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT x.kind, x.ref_id, x.version_id, x.label FROM (
        SELECT 'diary'::text AS kind, d.id AS ref_id, NULL::uuid AS version_id,
            'Folha do diário de ' || to_char(d.diary_date, 'DD/MM/YYYY') AS label, 1 AS o, d.diary_date::text AS k
        FROM canteiro.field_diaries d
        WHERE d.tenant_id = p_tenant AND d.work_id = p_work AND d.diary_date BETWEEN p_start AND p_end
          AND EXISTS (SELECT 1 FROM canteiro.field_diary_revisions r WHERE r.tenant_id = d.tenant_id AND r.diary_id = d.id AND r.state = 'confirmed')
        UNION ALL
        SELECT 'document', d.id, d.current_version_id, left('Documento: ' || d.title || ' (versão ' || d.current_number || ')', 240), 2, d.title
        FROM canteiro.documents d
        WHERE d.tenant_id = p_tenant AND d.scope_id IN (p_work, p_contract) AND d.status = 'active'
        UNION ALL
        SELECT 'nonconformity', q.id, NULL, 'Não conformidade nº ' || q.number, 3, lpad(q.number::text, 6, '0')
        FROM canteiro.quality_nonconformities q
        WHERE q.tenant_id = p_tenant AND q.work_id = p_work AND (q.contract_id IS NULL OR q.contract_id = p_contract)
    ) x
    WHERE canteiro.contract_actor() IS NOT NULL
      AND p_tenant = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID
      AND canteiro.budget_grant(p_work, 'record_execution') AND canteiro.budget_grant(p_contract, 'view')
    ORDER BY x.o, x.k, x.ref_id
$$;
REVOKE ALL ON FUNCTION canteiro.measurement_evidence_options(UUID, UUID, UUID, DATE, DATE) FROM PUBLIC;

-- ---------------------------------------------------------------------------------------
-- 3. Guarda da medição.
CREATE FUNCTION canteiro.guard_measurement() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE actor UUID := canteiro.contract_actor(); why TEXT; prev canteiro.measurements; top INTEGER;
    moved BOOLEAN; succ canteiro.measurements; today DATE := canteiro.contract_today();
BEGIN
    IF TG_OP = 'DELETE' THEN
        PERFORM canteiro.contract_refuse('Medição não é apagada: o rascunho é descartado com motivo; a consolidada fica no histórico.');
    END IF;
    IF actor IS NULL OR NEW.tenant_id IS DISTINCT FROM NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID THEN
        PERFORM canteiro.contract_refuse('A medição muda só pela pessoa da transação, na empresa da sessão.');
    END IF;
    -- Trava os contratos envolvidos, em ordem, antes de ler as outras medições (a mesma
    -- trava da aplicação): checagem e bloqueio da cadeia na mesma instrução.
    IF TG_OP = 'UPDATE' AND OLD.contract_id IS DISTINCT FROM NEW.contract_id THEN
        PERFORM 1 FROM canteiro.contracts WHERE tenant_id = NEW.tenant_id AND id IN (OLD.contract_id, NEW.contract_id) ORDER BY id FOR UPDATE;
    ELSE
        PERFORM 1 FROM canteiro.contracts WHERE tenant_id = NEW.tenant_id AND id = NEW.contract_id FOR UPDATE;
    END IF;
    IF TG_OP = 'INSERT' THEN
        IF NEW.state <> 'draft' OR NEW.created_by IS DISTINCT FROM actor OR NEW.updated_by IS DISTINCT FROM actor
           OR NEW.consolidated_by IS NOT NULL OR NEW.discarded_by IS NOT NULL OR NEW.reopened_by IS NOT NULL OR NEW.billing_released THEN
            PERFORM canteiro.contract_refuse('A capa nasce em rascunho, em nome próprio, sem consolidação nem liberação.');
        END IF;
        IF NOT canteiro.budget_grant(NEW.contract_id, 'view') OR NOT canteiro.budget_grant(NEW.work_id, 'record_execution') THEN
            PERFORM canteiro.contract_refuse('Preparar a capa exige Registrar execução vigente na obra e Consultar no contrato.');
        END IF;
        IF EXISTS (SELECT 1 FROM canteiro.measurements m WHERE m.tenant_id = NEW.tenant_id AND m.contract_id = NEW.contract_id AND m.state = 'draft') THEN
            PERFORM canteiro.contract_refuse('O contrato já tem uma medição em rascunho, e tem uma capa aberta por vez.');
        END IF;
        SELECT max(number) INTO top FROM canteiro.measurements WHERE tenant_id = NEW.tenant_id AND contract_id = NEW.contract_id;
        NEW.number := coalesce(top, 0) + 1;
        IF NEW.number > 999 THEN
            PERFORM canteiro.contract_refuse('O contrato chegou ao limite de 999 medições.');
        END IF;
        NEW.editors := ARRAY[actor];
        NEW.version := 1;
        NEW.reopen_count := 0;
        NEW.first_consolidated_at := NULL;
        NEW.created_at := clock_timestamp();
        NEW.updated_at := NEW.created_at;
    ELSE
        IF NEW.id IS DISTINCT FROM OLD.id OR NEW.created_by IS DISTINCT FROM OLD.created_by OR NEW.created_at IS DISTINCT FROM OLD.created_at
           OR NEW.billing_released OR NEW.period_amount IS DISTINCT FROM OLD.period_amount THEN
            PERFORM canteiro.contract_refuse('Identidade, autoria, valor e liberação da medição não mudam por instrução.');
        END IF;
        IF NEW.updated_by IS DISTINCT FROM actor OR NEW.version <> OLD.version + 1 THEN
            PERFORM canteiro.contract_refuse('Cada mudança da medição é da pessoa da transação e avança a versão.');
        END IF;
        NEW.updated_at := clock_timestamp();
        moved := NEW.contract_id IS DISTINCT FROM OLD.contract_id OR NEW.work_id IS DISTINCT FROM OLD.work_id;
        IF OLD.state = 'draft' AND NEW.state = 'draft' THEN
            IF NEW.editors IS DISTINCT FROM OLD.editors OR NEW.number IS DISTINCT FROM OLD.number AND NOT moved
               OR NEW.first_consolidated_at IS DISTINCT FROM OLD.first_consolidated_at OR NEW.reopen_count <> OLD.reopen_count
               OR NEW.reopened_by IS DISTINCT FROM OLD.reopened_by OR NEW.reopen_reason IS DISTINCT FROM OLD.reopen_reason
               OR NEW.consolidated_by IS NOT NULL OR NEW.discarded_by IS NOT NULL THEN
                PERFORM canteiro.contract_refuse('No rascunho mudam só os dados da capa; número, autores e histórico são do banco.');
            END IF;
            IF OLD.first_consolidated_at IS NOT NULL AND NEW.kind = 'financial' THEN
                PERFORM canteiro.contract_refuse('A medição reaberta foi registrada como Sem avanço e continua desse tipo nesta versão.');
            END IF;
            IF NOT canteiro.budget_grant(NEW.contract_id, 'view') OR NOT canteiro.budget_grant(NEW.work_id, 'record_execution') THEN
                PERFORM canteiro.contract_refuse('Editar a capa exige Registrar execução vigente na obra e Consultar no contrato.');
            END IF;
            IF moved THEN
                IF NOT canteiro.budget_grant(OLD.contract_id, 'view') OR NOT canteiro.budget_grant(OLD.work_id, 'record_execution') THEN
                    PERFORM canteiro.contract_refuse('Mudar o contexto exige Registrar execução vigente também na obra anterior.');
                END IF;
                IF OLD.first_consolidated_at IS NOT NULL THEN
                    PERFORM canteiro.contract_refuse('Medição que já foi consolidada continua no seu contrato e obra: corrija o rascunho reaberto sem mudar o contexto.');
                END IF;
                IF EXISTS (SELECT 1 FROM canteiro.measurement_evidence e WHERE e.tenant_id = OLD.tenant_id AND e.measurement_id = OLD.id) THEN
                    PERFORM canteiro.contract_refuse('Mudar o contrato ou a obra do rascunho exige confirmar e retirar antes as evidências escolhidas no contexto anterior.');
                END IF;
                IF NEW.contract_id IS DISTINCT FROM OLD.contract_id THEN
                    IF EXISTS (SELECT 1 FROM canteiro.measurements m WHERE m.tenant_id = OLD.tenant_id AND m.contract_id = OLD.contract_id AND m.number > OLD.number) THEN
                        PERFORM canteiro.contract_refuse('Só o rascunho mais recente do contrato muda de contrato: descarte este e prepare outra capa no contrato novo.');
                    END IF;
                    IF EXISTS (SELECT 1 FROM canteiro.measurements m WHERE m.tenant_id = NEW.tenant_id AND m.contract_id = NEW.contract_id AND m.state = 'draft') THEN
                        PERFORM canteiro.contract_refuse('O contrato de destino já tem uma medição em rascunho.');
                    END IF;
                    SELECT max(number) INTO top FROM canteiro.measurements WHERE tenant_id = NEW.tenant_id AND contract_id = NEW.contract_id;
                    NEW.number := coalesce(top, 0) + 1;
                    IF NEW.number > 999 THEN
                        PERFORM canteiro.contract_refuse('O contrato de destino chegou ao limite de 999 medições.');
                    END IF;
                END IF;
            ELSIF EXISTS (SELECT 1 FROM canteiro.measurement_evidence e JOIN canteiro.field_diaries d ON d.tenant_id = e.tenant_id AND d.id = e.diary_id
                    WHERE e.tenant_id = NEW.tenant_id AND e.measurement_id = NEW.id AND d.diary_date NOT BETWEEN NEW.period_start AND NEW.period_end) THEN
                PERFORM canteiro.contract_refuse('Há folha do diário escolhida fora do novo período: retire-a antes de mudar as datas.');
            END IF;
            IF NOT actor = ANY(NEW.editors) THEN
                NEW.editors := NEW.editors || actor;
            END IF;
        ELSIF OLD.state = 'draft' AND NEW.state = 'consolidated' THEN
            IF moved OR (to_jsonb(NEW) - ARRAY['state','version','updated_by','updated_at','consolidated_by','consolidated_at','first_consolidated_at'])
               IS DISTINCT FROM (to_jsonb(OLD) - ARRAY['state','version','updated_by','updated_at','consolidated_by','consolidated_at','first_consolidated_at']) THEN
                PERFORM canteiro.contract_refuse('Consolidar não muda os dados da capa.');
            END IF;
            IF NEW.kind <> 'no_progress' THEN
                PERFORM canteiro.contract_refuse('Nesta versão só o registro Sem avanço é consolidado: a medição financeira depende dos quantitativos, que ainda não existem.');
            END IF;
            IF NEW.consolidated_by IS DISTINCT FROM actor OR NOT canteiro.budget_grant(NEW.work_id, 'review_measurement') THEN
                PERFORM canteiro.contract_refuse('Registrar o Sem avanço exige Conferir medição vigente na obra, em nome próprio.');
            END IF;
            IF actor = ANY(OLD.editors) THEN
                PERFORM canteiro.contract_refuse('Quem escreveu o rascunho não consolida a própria medição.');
            END IF;
            IF NEW.period_end > today THEN
                PERFORM canteiro.contract_refuse('O registro Sem avanço é feito a partir do último dia do período.');
            END IF;
            NEW.consolidated_at := clock_timestamp();
            NEW.first_consolidated_at := coalesce(OLD.first_consolidated_at, NEW.consolidated_at);
        ELSIF OLD.state = 'consolidated' AND NEW.state = 'draft' THEN
            IF moved OR (to_jsonb(NEW) - ARRAY['state','version','updated_by','updated_at','consolidated_by','consolidated_at','reopen_count','reopened_by','reopened_at','reopen_reason'])
               IS DISTINCT FROM (to_jsonb(OLD) - ARRAY['state','version','updated_by','updated_at','consolidated_by','consolidated_at','reopen_count','reopened_by','reopened_at','reopen_reason']) THEN
                PERFORM canteiro.contract_refuse('Reabrir não muda os dados da capa.');
            END IF;
            IF NEW.reopened_by IS DISTINCT FROM actor OR NOT canteiro.budget_grant(NEW.work_id, 'review_measurement') OR NEW.reopen_reason IS NULL THEN
                PERFORM canteiro.contract_refuse('Reabrir exige Conferir medição vigente na obra, em nome próprio, com motivo.');
            END IF;
            IF NOT EXISTS (SELECT 1 FROM canteiro.contracts c WHERE c.tenant_id = NEW.tenant_id AND c.id = NEW.contract_id
                           AND c.execution_status IN ('in_progress','paused')) THEN
                PERFORM canteiro.contract_refuse('Reabrir a medição exige o contrato Em andamento ou Paralisado.');
            END IF;
            -- A cadeia já está travada pelo contrato: nenhuma sucessora nasce ou se consolida
            -- entre esta checagem e o fim da transação.
            SELECT * INTO succ FROM canteiro.measurements m WHERE m.tenant_id = NEW.tenant_id AND m.contract_id = NEW.contract_id
                AND m.number > NEW.number AND m.state <> 'discarded' ORDER BY m.number LIMIT 1;
            IF FOUND AND succ.state = 'consolidated' THEN
                PERFORM canteiro.contract_refuse('A medição nº ' || succ.number || ', consolidada, sucede esta: medição com sucessora consolidada não é reaberta.');
            ELSIF FOUND THEN
                PERFORM canteiro.contract_refuse('A medição nº ' || succ.number || ', em rascunho, sucede esta: descarte esse rascunho antes de reabrir.');
            END IF;
            IF EXISTS (SELECT 1 FROM canteiro.measurements m WHERE m.tenant_id = NEW.tenant_id AND m.contract_id = NEW.contract_id AND m.state = 'draft') THEN
                PERFORM canteiro.contract_refuse('O contrato já tem uma medição em rascunho.');
            END IF;
            NEW.consolidated_by := NULL;
            NEW.consolidated_at := NULL;
            NEW.reopen_count := OLD.reopen_count + 1;
            NEW.reopened_at := clock_timestamp();
            RETURN NEW;
        ELSIF OLD.state = 'draft' AND NEW.state = 'discarded' THEN
            IF moved OR (to_jsonb(NEW) - ARRAY['state','version','updated_by','updated_at','discarded_by','discarded_at','discard_reason'])
               IS DISTINCT FROM (to_jsonb(OLD) - ARRAY['state','version','updated_by','updated_at','discarded_by','discarded_at','discard_reason']) THEN
                PERFORM canteiro.contract_refuse('Descartar não muda os dados da capa.');
            END IF;
            IF NEW.discarded_by IS DISTINCT FROM actor OR NOT canteiro.budget_grant(NEW.work_id, 'record_execution') THEN
                PERFORM canteiro.contract_refuse('Descartar o rascunho exige Registrar execução vigente na obra, em nome próprio, com motivo.');
            END IF;
            IF OLD.first_consolidated_at IS NOT NULL THEN
                PERFORM canteiro.contract_refuse('Medição que já foi consolidada não é descartada: corrija o rascunho reaberto e consolide de novo.');
            END IF;
            NEW.discarded_at := clock_timestamp();
            RETURN NEW;
        ELSE
            PERFORM canteiro.contract_refuse('Medição consolidada só é reaberta; descartada é definitiva.');
        END IF;
    END IF;
    -- Cronologia, período e percentual, na gravação do rascunho e na consolidação.
    NEW.previous_id := canteiro.measurement_last_live(NEW.tenant_id, NEW.contract_id, NEW.id,
        CASE WHEN TG_OP = 'UPDATE' AND NOT moved THEN NEW.number END);
    IF NEW.previous_id IS NOT NULL THEN
        SELECT * INTO prev FROM canteiro.measurements WHERE tenant_id = NEW.tenant_id AND id = NEW.previous_id;
        IF prev.state <> 'consolidated' THEN
            PERFORM canteiro.contract_refuse('A medição nº ' || prev.number || ' ainda está em rascunho: a cadeia segue da última medição consolidada.');
        END IF;
    END IF;
    why := canteiro.measurement_period_refusal(NEW.tenant_id, NEW.contract_id, NEW.previous_id, NEW.kind, NEW.stage, NEW.period_start, NEW.period_end);
    IF why IS NOT NULL THEN
        PERFORM canteiro.contract_refuse(why);
    END IF;
    NEW.competence := date_trunc('month', NEW.period_start)::date;
    IF NEW.kind = 'no_progress' THEN
        IF NEW.stage <> 'partial' OR NEW.justification IS NULL THEN
            PERFORM canteiro.contract_refuse('O registro Sem avanço é parcial e tem justificativa.');
        END IF;
        -- Preserva o acumulado: o percentual físico é o da última medição elegível.
        NEW.physical_percent := coalesce(prev.physical_percent, 0);
        NEW.period_amount := 0;
    ELSE
        IF prev.id IS NOT NULL AND NEW.physical_percent < prev.physical_percent THEN
            PERFORM canteiro.contract_refuse('O percentual físico acumulado não fica abaixo do anterior, ' || replace(prev.physical_percent::text, '.', ',')
                || '%, sem nova base de escopo formalmente aprovada por aditivo, que ainda não existe nesta versão.');
        END IF;
        NEW.period_amount := NULL;
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_measurement() FROM PUBLIC;
CREATE TRIGGER guard_measurement BEFORE INSERT OR UPDATE OR DELETE ON canteiro.measurements
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_measurement();

-- ---------------------------------------------------------------------------------------
-- 4. Guarda das evidências: só no rascunho, da mesma obra e contrato, existentes e vigentes.
CREATE FUNCTION canteiro.guard_measurement_evidence() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE actor UUID := canteiro.contract_actor(); m canteiro.measurements; row_tenant UUID; mid UUID; top INTEGER;
    d canteiro.field_diaries; doc canteiro.documents; q canteiro.quality_nonconformities;
BEGIN
    IF TG_OP = 'UPDATE' THEN
        PERFORM canteiro.contract_refuse('A evidência escolhida não é alterada: retire e escolha de novo no rascunho.');
    END IF;
    IF TG_OP = 'DELETE' THEN
        row_tenant := OLD.tenant_id; mid := OLD.measurement_id;
    ELSE
        row_tenant := NEW.tenant_id; mid := NEW.measurement_id;
    END IF;
    IF actor IS NULL OR row_tenant IS DISTINCT FROM NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID THEN
        PERFORM canteiro.contract_refuse('As evidências mudam só pela pessoa da transação, na empresa da sessão.');
    END IF;
    SELECT * INTO m FROM canteiro.measurements WHERE tenant_id = row_tenant AND id = mid FOR UPDATE;
    IF m.state IS DISTINCT FROM 'draft' THEN
        PERFORM canteiro.contract_refuse('As evidências mudam só no rascunho: medição consolidada ou descartada conserva as escolhidas.');
    END IF;
    IF NOT canteiro.budget_grant(m.work_id, 'record_execution') OR NOT canteiro.budget_grant(m.contract_id, 'view') THEN
        PERFORM canteiro.contract_refuse('Escolher evidências exige Registrar execução vigente na obra e Consultar no contrato.');
    END IF;
    IF TG_OP = 'DELETE' THEN
        RETURN OLD;
    END IF;
    IF NEW.created_by IS DISTINCT FROM actor THEN
        PERFORM canteiro.contract_refuse('A evidência é escolhida em nome próprio.');
    END IF;
    NEW.contract_id := m.contract_id;
    NEW.work_id := m.work_id;
    IF NEW.kind = 'diary' THEN
        SELECT * INTO d FROM canteiro.field_diaries WHERE tenant_id = row_tenant AND id = NEW.diary_id;
        IF d.work_id IS DISTINCT FROM m.work_id OR d.diary_date NOT BETWEEN m.period_start AND m.period_end
           OR NOT EXISTS (SELECT 1 FROM canteiro.field_diary_revisions r WHERE r.tenant_id = d.tenant_id AND r.diary_id = d.id AND r.state = 'confirmed') THEN
            PERFORM canteiro.contract_refuse('A folha do diário é da obra da medição, com data no período e revisão confirmada.');
        END IF;
        NEW.label := 'Folha do diário de ' || to_char(d.diary_date, 'DD/MM/YYYY');
    ELSIF NEW.kind = 'document' THEN
        SELECT * INTO doc FROM canteiro.documents WHERE tenant_id = row_tenant AND id = NEW.document_id;
        IF doc.scope_id NOT IN (m.work_id, m.contract_id) OR doc.status IS DISTINCT FROM 'active'
           OR doc.current_version_id IS DISTINCT FROM NEW.document_version_id THEN
            PERFORM canteiro.contract_refuse('O documento é ativo, da obra ou do contrato da medição, na versão vigente.');
        END IF;
        NEW.label := left('Documento: ' || doc.title || ' (versão ' || doc.current_number || ')', 240);
    ELSE
        SELECT * INTO q FROM canteiro.quality_nonconformities WHERE tenant_id = row_tenant AND id = NEW.nonconformity_id;
        IF q.work_id IS DISTINCT FROM m.work_id OR (q.contract_id IS NOT NULL AND q.contract_id <> m.contract_id) THEN
            PERFORM canteiro.contract_refuse('A não conformidade é da obra da medição, deste contrato ou sem contrato.');
        END IF;
        NEW.label := 'Não conformidade nº ' || q.number;
    END IF;
    SELECT max(position) INTO top FROM canteiro.measurement_evidence WHERE tenant_id = row_tenant AND measurement_id = mid;
    NEW.position := coalesce(top, 0) + 1;
    IF NEW.position > 50 THEN
        PERFORM canteiro.contract_refuse('A medição chegou ao limite de 50 evidências.');
    END IF;
    NEW.created_at := clock_timestamp();
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_measurement_evidence() FROM PUBLIC;
CREATE TRIGGER guard_measurement_evidence BEFORE INSERT OR UPDATE OR DELETE ON canteiro.measurement_evidence
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_measurement_evidence();

-- ---------------------------------------------------------------------------------------
-- 5. Isolamento por empresa, leitura com Consultar no contrato e nada de esvaziamento.
DO $$
DECLARE t TEXT;
BEGIN
    FOREACH t IN ARRAY ARRAY['measurements','measurement_evidence'] LOOP
        EXECUTE format('ALTER TABLE canteiro.%I ENABLE ROW LEVEL SECURITY', t);
        EXECUTE format('ALTER TABLE canteiro.%I FORCE ROW LEVEL SECURITY', t);
        EXECUTE format('CREATE POLICY tenant_isolation ON canteiro.%I USING (tenant_id = NULLIF(current_setting(''canteiro.tenant_id'', true), '''')::UUID) WITH CHECK (tenant_id = NULLIF(current_setting(''canteiro.tenant_id'', true), '''')::UUID)', t);
        EXECUTE format('CREATE POLICY contract_reader ON canteiro.%I AS RESTRICTIVE FOR SELECT USING (canteiro.owner_context() OR canteiro.budget_grant(contract_id, ''view''))', t);
        EXECUTE format('REVOKE ALL ON canteiro.%I FROM PUBLIC', t);
        EXECUTE format('CREATE TRIGGER %I BEFORE TRUNCATE ON canteiro.%I FOR EACH STATEMENT EXECUTE FUNCTION canteiro.reject_history_change()', t || '_no_truncate', t);
    END LOOP;
END $$;

COMMENT ON TABLE canteiro.measurements IS 'Capa e cronologia das medições: número por contrato, competência mensal, Sem avanço ou Medição financeira, rascunho e consolidação (issue 31).';
COMMENT ON TABLE canteiro.measurement_evidence IS 'Evidências existentes escolhidas no rascunho da medição: folha do diário, documento ou não conformidade da mesma obra e contrato (issue 31).';
