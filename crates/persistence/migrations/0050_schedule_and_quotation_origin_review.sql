-- Correção das revisões da correção da issue 25 e da issue 26. Nenhuma migração anterior
-- é editada; as funções substituídas mantêm nome e assinatura.
-- 1. Cronograma (revisão 026, B-1): numa reprogramação, a célula do período livre reparte
--    só o que sobra do valor-base do grupo depois dos períodos encerrados (valor-base menos
--    os valores travados), na proporção do percentual dela sobre os pontos livres (100 menos
--    os percentuais travados). Sem período encerrado, a regra é a mesma da 0049.
-- 2. Cronograma (revisão 026, I-2): a cópia da versão vigente casa os períodos pela data de
--    início. Com a mesma âncora e o mesmo calendário, só o último período muda de fim
--    quando o término muda; o período residual da versão vigente deixa de virar período
--    vazio (e, se encerrado, travado em zero).
-- 3. Cotação (revisão 025-fix, m1): a hora de criação da cotação é do relógio do banco.
-- 4. Cotação (revisão 025-fix, I-1): a escolha não é aprovada quando a revisão de origem
--    voltou para conferência ou foi desaprovada depois da criação da cotação; duas
--    conferências expostas avisam a cotação e a conferência do orçamento.

-- ---------------------------------------------------------------------------------------
-- 1. Guarda da célula do cronograma.
CREATE OR REPLACE FUNCTION canteiro.guard_contract_schedule_cell() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE actor UUID := canteiro.contract_actor(); s canteiro.contract_schedules; base NUMERIC; ends DATE; exact NUMERIC;
    kept_points NUMERIC := 0; kept_value NUMERIC := 0; free_points NUMERIC; rest NUMERIC;
BEGIN
    IF TG_OP = 'INSERT' THEN
        IF pg_trigger_depth() >= 2 AND current_setting('canteiro.schedule_filling', true) = NEW.schedule_id::text THEN
            RETURN NEW;
        END IF;
        PERFORM canteiro.contract_refuse('As células do cronograma nascem com a versão; não são incluídas à parte.');
    END IF;
    IF TG_OP = 'DELETE' THEN
        PERFORM canteiro.contract_refuse('Célula de cronograma não é apagada.');
    END IF;
    IF (NEW.tenant_id, NEW.schedule_id, NEW.contract_id, NEW.group_id, NEW.period_id)
       IS DISTINCT FROM (OLD.tenant_id, OLD.schedule_id, OLD.contract_id, OLD.group_id, OLD.period_id) THEN
        PERFORM canteiro.contract_refuse('A célula fica no grupo e no período em que nasceu.');
    END IF;
    SELECT * INTO s FROM canteiro.contract_schedules WHERE tenant_id = NEW.tenant_id AND id = NEW.schedule_id;
    IF s.state IS DISTINCT FROM 'draft' THEN
        PERFORM canteiro.contract_refuse('Versão aprovada ou descartada é definitiva: percentuais, valores e datas não mudam. Abra nova reprogramação.');
    END IF;
    IF actor IS NULL OR NOT canteiro.contract_manager(s.contract_id) OR NOT (actor = ANY(s.editors)) THEN
        PERFORM canteiro.contract_refuse('Só gestor ativo que consta entre os editores da versão distribui os percentuais.');
    END IF;
    IF s.updated_by IS DISTINCT FROM actor OR s.updated_at < transaction_timestamp() THEN
        PERFORM canteiro.contract_refuse('A distribuição muda junto com a versão da proposta, na mesma operação. Atualize a página e grave de novo.');
    END IF;
    SELECT p.end_date INTO ends FROM canteiro.contract_schedule_periods p WHERE p.tenant_id = NEW.tenant_id AND p.id = NEW.period_id;
    IF s.number > 0 AND ends <= s.effective_from THEN
        IF (NEW.percent, NEW.amount) IS DISTINCT FROM (OLD.percent, OLD.amount) THEN
            PERFORM canteiro.contract_refuse('O período encerrado até a vigência da reprogramação fica como na versão anterior.');
        END IF;
        RETURN NEW;
    END IF;
    SELECT g.base_amount INTO base FROM canteiro.contract_schedule_groups g WHERE g.tenant_id = NEW.tenant_id AND g.id = NEW.group_id;
    IF s.number > 0 THEN
        -- Os encerrados não mudam (acima), então a soma lida aqui é estável na transação.
        SELECT coalesce(sum(x.percent), 0), coalesce(sum(x.amount), 0) INTO kept_points, kept_value
            FROM canteiro.contract_schedule_cells x
            JOIN canteiro.contract_schedule_periods p ON p.tenant_id = x.tenant_id AND p.id = x.period_id
            WHERE x.tenant_id = NEW.tenant_id AND x.group_id = NEW.group_id AND p.end_date <= s.effective_from;
    END IF;
    rest := base - kept_value;
    free_points := 100 - kept_points;
    IF rest < 0 OR free_points < 0 THEN
        PERFORM canteiro.contract_refuse('Os períodos encerrados já passam do valor-base do grupo ou de 100%; nada sobra para distribuir.');
    END IF;
    exact := CASE WHEN free_points = 0 THEN 0 ELSE trunc(rest * NEW.percent / free_points, 2) END;
    IF (NEW.percent = 0 AND NEW.amount <> 0) OR (free_points = 0 AND NEW.percent <> 0)
       OR NEW.amount < exact OR NEW.amount > exact + 0.01 THEN
        PERFORM canteiro.contract_refuse('O valor do período é a parte exata do que sobra do valor-base do grupo depois dos períodos encerrados, pelo percentual sobre os pontos livres, com no máximo um centavo de resíduo.');
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_contract_schedule_cell() FROM PUBLIC;

-- ---------------------------------------------------------------------------------------
-- 2. Cópia da versão vigente pela data de início do período.
CREATE OR REPLACE FUNCTION canteiro.contract_schedule_fill() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE cur UUID;
BEGIN
    PERFORM set_config('canteiro.schedule_filling', NEW.id::text, true);
    INSERT INTO canteiro.contract_schedule_periods(tenant_id, id, schedule_id, contract_id, position, start_date, end_date, days, residual)
    SELECT NEW.tenant_id, gen_random_uuid(), NEW.id, NEW.contract_id, b.i, b.s, least(b.e, NEW.end_date),
        least(b.e, NEW.end_date) - b.s, b.e > NEW.end_date
    FROM (SELECT i,
            CASE WHEN NEW.calendar_policy = 'CALENDARIO_CIVIL' THEN (NEW.start_date + make_interval(months => i - 1))::date
                 ELSE NEW.start_date + 30 * (i - 1) END AS s,
            CASE WHEN NEW.calendar_policy = 'CALENDARIO_CIVIL' THEN (NEW.start_date + make_interval(months => i))::date
                 ELSE NEW.start_date + 30 * i END AS e
          FROM generate_series(1, 130) AS i) b
    WHERE b.s < NEW.end_date;
    IF NOT EXISTS (SELECT 1 FROM canteiro.contract_schedule_periods p WHERE p.tenant_id = NEW.tenant_id
                   AND p.schedule_id = NEW.id AND p.end_date = NEW.end_date) THEN
        PERFORM canteiro.contract_refuse('O cronograma passa de 130 períodos. Confira o término.');
    END IF;
    INSERT INTO canteiro.contract_schedule_groups(tenant_id, id, schedule_id, contract_id, position, group_code, title, base_amount)
    SELECT NEW.tenant_id, gen_random_uuid(), NEW.id, NEW.contract_id, (row_number() OVER (ORDER BY s.group_code))::INTEGER,
        s.group_code, (array_agg(s.group_title ORDER BY s.position, s.id))[1], sum(s.line_total)
    FROM canteiro.contract_services s WHERE s.tenant_id = NEW.tenant_id AND s.contract_id = NEW.contract_id
    GROUP BY s.group_code;
    SELECT id INTO cur FROM canteiro.contract_schedules
        WHERE tenant_id = NEW.tenant_id AND contract_id = NEW.contract_id AND state = 'approved' AND id <> NEW.id
        ORDER BY number DESC LIMIT 1;
    -- Mesma âncora e mesmo calendário: o período que começa na mesma data é o mesmo trecho
    -- do contrato, e só o último muda de fim quando o término muda (revisão 026, I-2).
    INSERT INTO canteiro.contract_schedule_cells(tenant_id, schedule_id, contract_id, group_id, period_id, percent, amount)
    SELECT NEW.tenant_id, NEW.id, NEW.contract_id, g.id, p.id, coalesce(o.percent, 0), coalesce(o.amount, 0)
    FROM canteiro.contract_schedule_groups g
    JOIN canteiro.contract_schedule_periods p ON p.tenant_id = g.tenant_id AND p.schedule_id = g.schedule_id
    LEFT JOIN LATERAL (
        SELECT oc.percent, oc.amount FROM canteiro.contract_schedule_cells oc
        JOIN canteiro.contract_schedule_groups og ON og.tenant_id = oc.tenant_id AND og.id = oc.group_id
        JOIN canteiro.contract_schedule_periods op ON op.tenant_id = oc.tenant_id AND op.id = oc.period_id
        WHERE oc.tenant_id = NEW.tenant_id AND oc.schedule_id = cur AND og.group_code = g.group_code
          AND og.base_amount = g.base_amount AND op.start_date = p.start_date) o ON true
    WHERE g.tenant_id = NEW.tenant_id AND g.schedule_id = NEW.id;
    PERFORM set_config('canteiro.schedule_filling', '', true);
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION canteiro.contract_schedule_fill() FROM PUBLIC;

-- ---------------------------------------------------------------------------------------
-- 3. Hora de criação da cotação pelo relógio do banco (a mudança depois já era recusada).
CREATE FUNCTION canteiro.quotation_request_clock() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    NEW.created_at := clock_timestamp();
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.quotation_request_clock() FROM PUBLIC;
CREATE TRIGGER quotation_request_clock BEFORE INSERT ON canteiro.quotation_requests
    FOR EACH ROW EXECUTE FUNCTION canteiro.quotation_request_clock();

-- ---------------------------------------------------------------------------------------
-- 4. Origem da cotação: aprovação recusada e conferências expostas.
CREATE FUNCTION canteiro.guard_quotation_decision_origin() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
BEGIN
    IF OLD.state = 'pending' AND NEW.state = 'approved' AND NOT canteiro.quotation_origin_intact(NEW.tenant_id, NEW.id) THEN
        PERFORM canteiro.quotation_refuse('A revisão do orçamento cotada voltou para conferência ou foi desaprovada depois da cotação: a escolha não é aprovada. Recuse a escolha e faça nova cotação a partir da revisão atual.');
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_quotation_decision_origin() FROM PUBLIC;
CREATE TRIGGER guard_quotation_decision_origin BEFORE UPDATE ON canteiro.quotation_decisions
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_quotation_decision_origin();

-- A cotação avisa que a origem mudou: só a quem conduz ou aprova a cotação do orçamento, na
-- empresa da sessão, em nome da pessoa da transação. Devolve só um booleano.
CREATE FUNCTION canteiro.quotation_request_origin_intact(p_tenant UUID, p_request UUID) RETURNS boolean
    LANGUAGE plpgsql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE prev TEXT := current_setting('canteiro.owner_reads_budget', true); ok BOOLEAN;
BEGIN
    IF canteiro.contract_actor() IS NULL OR p_tenant IS DISTINCT FROM NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID
       OR NOT EXISTS (SELECT 1 FROM canteiro.quotation_requests q WHERE q.tenant_id = p_tenant AND q.id = p_request
                      AND canteiro.quotation_reader(q.budget_id)) THEN
        RETURN false;
    END IF;
    PERFORM set_config('canteiro.owner_reads_budget', 'on', true);
    SELECT NOT EXISTS (SELECT 1 FROM canteiro.budget_review_acts a
               WHERE a.tenant_id = q.tenant_id AND a.revision_id = q.revision_id
                 AND a.action IN ('return','unapprove') AND a.created_at >= q.created_at)
        INTO ok
        FROM canteiro.quotation_requests q WHERE q.tenant_id = p_tenant AND q.id = p_request;
    PERFORM set_config('canteiro.owner_reads_budget', coalesce(prev, ''), true);
    RETURN coalesce(ok, false);
END $$;
REVOKE ALL ON FUNCTION canteiro.quotation_request_origin_intact(UUID, UUID) FROM PUBLIC;

-- A conferência do orçamento avisa, antes de devolver, que a revisão é origem de cotação
-- em andamento ou de escolha pendente ou aprovada: só a quem confere ou aprova o orçamento,
-- na empresa da sessão, em nome da pessoa da transação. Devolve só um booleano.
CREATE FUNCTION canteiro.budget_revision_quoted(p_tenant UUID, p_budget UUID, p_revision UUID) RETURNS boolean
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT canteiro.contract_actor() IS NOT NULL
       AND p_tenant = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID
       AND (canteiro.budget_grant(p_budget, 'review_budget') OR canteiro.budget_grant(p_budget, 'approve_budget'))
       AND EXISTS (SELECT 1 FROM canteiro.quotation_requests q
                   WHERE q.tenant_id = p_tenant AND q.budget_id = p_budget AND q.revision_id = p_revision
                     AND (q.state IN ('draft','open','closed')
                          OR EXISTS (SELECT 1 FROM canteiro.quotation_decisions d WHERE d.tenant_id = q.tenant_id
                                     AND d.request_id = q.id AND d.state IN ('pending','approved'))))
$$;
REVOKE ALL ON FUNCTION canteiro.budget_revision_quoted(UUID, UUID, UUID) FROM PUBLIC;

COMMENT ON FUNCTION canteiro.quotation_request_origin_intact(UUID, UUID) IS 'Revisão de origem da cotação sem devolução nem desaprovação depois da criação (0050).';
COMMENT ON FUNCTION canteiro.budget_revision_quoted(UUID, UUID, UUID) IS 'Revisão é origem de cotação em andamento ou de escolha pendente ou aprovada (0050).';
