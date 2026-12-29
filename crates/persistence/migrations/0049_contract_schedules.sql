-- Cronograma contratual e versões de planejamento (issue 26; CR-01 adaptada, CR-02;
-- cálculos 9 e 10; decisão 0024). Nenhuma migração anterior é editada. A aplicação
-- autoriza, calcula e mostra; o banco repete, contra instrução direta do papel de execução:
-- 1. versão numerada por contrato formalizado: zero é a proposta original (datas, calendário
--    e valor do contrato, gravados pelo banco); reprogramação tem número maior, motivo,
--    vigência e, se o término muda, instrumento assinado e memória; uma proposta aberta por
--    vez; o término nunca passa do fim da vigência;
-- 2. períodos gerados pelo banco a partir da âncora original (mensal civil ou 30 dias) e
--    grupos fotografados dos serviços contratados, com valor-base exato;
-- 3. distribuição só na versão em preparação, por gestor ativo que passa a constar entre os
--    editores, junto com o avanço da versão na mesma transação; valor do período dentro da
--    repartição exata do valor-base; período encerrado até a vigência da reprogramação fica
--    como na versão anterior;
-- 4. aprovação por quem tem Aprovar alteração no contrato, sem ter editado a versão, sem
--    gerir o contrato (indicação ou Gerir contrato) e sem ligação por delegação, com todo grupo
--    fechando 100% e o valor-base, e a soma dos grupos igual ao valor do contrato;
-- 5. versão aprovada ou descartada é definitiva: nada muda nem é apagado.

-- ---------------------------------------------------------------------------------------
-- 1. Tabelas.
CREATE TABLE canteiro.contract_schedules (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    contract_id UUID NOT NULL,
    number INTEGER NOT NULL CHECK (number BETWEEN 0 AND 999),
    state TEXT NOT NULL CHECK (state IN ('draft','approved','discarded')),
    calendar_policy TEXT NOT NULL CHECK (calendar_policy IN ('DIAS_FIXOS_SICOP','CALENDARIO_CIVIL')),
    start_date DATE NOT NULL,
    end_date DATE NOT NULL,
    effective_from DATE NOT NULL,
    reason TEXT CHECK (reason IS NULL OR (char_length(btrim(reason)) BETWEEN 20 AND 1000 AND reason !~ '[[:cntrl:]]')),
    memory TEXT CHECK (memory IS NULL OR (char_length(btrim(memory)) BETWEEN 20 AND 2000 AND memory !~ '[[:cntrl:]]')),
    document_id UUID,
    document_version_id UUID,
    document_sha256 BYTEA,
    contract_code TEXT NOT NULL,
    contract_version BIGINT NOT NULL,
    base_total NUMERIC NOT NULL CHECK (base_total >= 0 AND base_total < 1000000000000000000 AND scale(base_total) <= 2),
    editors UUID[] NOT NULL,
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    updated_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    approved_by UUID REFERENCES canteiro_auth.users(id),
    approved_at TIMESTAMPTZ,
    approval_grant_id UUID,
    approval_grant_version BIGINT,
    discarded_by UUID REFERENCES canteiro_auth.users(id),
    discarded_at TIMESTAMPTZ,
    discard_reason TEXT CHECK (discard_reason IS NULL OR (char_length(btrim(discard_reason)) BETWEEN 10 AND 1000 AND discard_reason !~ '[[:cntrl:]]')),
    version BIGINT NOT NULL DEFAULT 1 CHECK (version > 0),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, contract_id) REFERENCES canteiro.contracts(tenant_id, id),
    FOREIGN KEY (tenant_id, document_id) REFERENCES canteiro.documents(tenant_id, id),
    FOREIGN KEY (tenant_id, approval_grant_id) REFERENCES canteiro.access_grants(tenant_id, id),
    CHECK (end_date > start_date),
    CHECK (effective_from >= start_date AND effective_from < end_date),
    -- O cronograma zero é a proposta: sem motivo, sem memória, vigente desde o início.
    CHECK ((number = 0) = (reason IS NULL)),
    CHECK (number > 0 OR (memory IS NULL AND document_id IS NULL AND effective_from = start_date)),
    CHECK ((document_id IS NULL) = (document_version_id IS NULL) AND (document_id IS NULL) = (document_sha256 IS NULL)),
    CHECK ((memory IS NULL) = (document_id IS NULL)),
    CHECK ((state = 'approved') = (approved_by IS NOT NULL) AND (approved_by IS NULL) = (approved_at IS NULL)
           AND (approved_by IS NULL) = (approval_grant_id IS NULL) AND (approval_grant_id IS NULL) = (approval_grant_version IS NULL)),
    CHECK ((state = 'discarded') = (discarded_by IS NOT NULL) AND (discarded_by IS NULL) = (discarded_at IS NULL)
           AND (discarded_by IS NULL) = (discard_reason IS NULL))
);
-- Número único entre as versões não descartadas; uma proposta aberta por contrato.
CREATE UNIQUE INDEX contract_schedules_number ON canteiro.contract_schedules(tenant_id, contract_id, number) WHERE state <> 'discarded';
CREATE UNIQUE INDEX contract_schedules_open ON canteiro.contract_schedules(tenant_id, contract_id) WHERE state = 'draft';

CREATE TABLE canteiro.contract_schedule_periods (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    schedule_id UUID NOT NULL,
    contract_id UUID NOT NULL,
    position INTEGER NOT NULL CHECK (position BETWEEN 1 AND 130),
    start_date DATE NOT NULL,
    end_date DATE NOT NULL,
    days INTEGER NOT NULL CHECK (days > 0),
    residual BOOLEAN NOT NULL,
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, schedule_id) REFERENCES canteiro.contract_schedules(tenant_id, id),
    FOREIGN KEY (tenant_id, contract_id) REFERENCES canteiro.contracts(tenant_id, id),
    CONSTRAINT contract_schedule_periods_position UNIQUE (tenant_id, schedule_id, position),
    CHECK (end_date > start_date AND days = end_date - start_date)
);

CREATE TABLE canteiro.contract_schedule_groups (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    schedule_id UUID NOT NULL,
    contract_id UUID NOT NULL,
    position INTEGER NOT NULL CHECK (position BETWEEN 1 AND 200),
    group_code TEXT NOT NULL CHECK (char_length(btrim(group_code)) BETWEEN 1 AND 20 AND group_code !~ '[[:cntrl:]]'),
    title TEXT NOT NULL CHECK (char_length(btrim(title)) BETWEEN 1 AND 200 AND title !~ '[[:cntrl:]]'),
    base_amount NUMERIC NOT NULL CHECK (base_amount >= 0 AND base_amount < 1000000000000000000 AND scale(base_amount) <= 2),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, schedule_id) REFERENCES canteiro.contract_schedules(tenant_id, id),
    FOREIGN KEY (tenant_id, contract_id) REFERENCES canteiro.contracts(tenant_id, id),
    CONSTRAINT contract_schedule_groups_code UNIQUE (tenant_id, schedule_id, group_code),
    CONSTRAINT contract_schedule_groups_position UNIQUE (tenant_id, schedule_id, position)
);

CREATE TABLE canteiro.contract_schedule_cells (
    tenant_id UUID NOT NULL,
    schedule_id UUID NOT NULL,
    contract_id UUID NOT NULL,
    group_id UUID NOT NULL,
    period_id UUID NOT NULL,
    percent NUMERIC NOT NULL CHECK (percent >= 0 AND percent <= 100 AND scale(percent) <= 2),
    amount NUMERIC NOT NULL CHECK (amount >= 0 AND amount < 1000000000000000000 AND scale(amount) <= 2),
    PRIMARY KEY (tenant_id, group_id, period_id),
    FOREIGN KEY (tenant_id, schedule_id) REFERENCES canteiro.contract_schedules(tenant_id, id),
    FOREIGN KEY (tenant_id, contract_id) REFERENCES canteiro.contracts(tenant_id, id),
    FOREIGN KEY (tenant_id, group_id) REFERENCES canteiro.contract_schedule_groups(tenant_id, id),
    FOREIGN KEY (tenant_id, period_id) REFERENCES canteiro.contract_schedule_periods(tenant_id, id)
);
CREATE INDEX contract_schedule_cells_schedule ON canteiro.contract_schedule_cells(tenant_id, schedule_id);

-- ---------------------------------------------------------------------------------------
-- 2. Versão: abertura com datas, calendário e valor gravados pelo banco.
CREATE FUNCTION canteiro.guard_contract_schedule() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE actor UUID := canteiro.contract_actor(); c canteiro.contracts; cur canteiro.contract_schedules;
    top INTEGER; holder UUID; involved UUID[]; frozen_cols jsonb; total NUMERIC;
BEGIN
    IF TG_OP = 'DELETE' THEN
        PERFORM canteiro.contract_refuse('Versão de cronograma não é apagada: a proposta é descartada com motivo e a aprovada fica no histórico.');
    END IF;
    IF actor IS NULL OR NEW.tenant_id IS DISTINCT FROM NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID THEN
        PERFORM canteiro.contract_refuse('O cronograma muda só pela pessoa da transação, na empresa da sessão.');
    END IF;
    -- Trava o contrato antes de ler o estado (mesma ordem da aplicação: contrato, depois versão).
    SELECT * INTO c FROM canteiro.contracts WHERE tenant_id = NEW.tenant_id AND id = NEW.contract_id FOR UPDATE;
    IF NOT FOUND OR c.state <> 'formalized' THEN
        PERFORM canteiro.contract_refuse('Só o contrato formalizado tem cronograma contratual.');
    END IF;
    SELECT * INTO cur FROM canteiro.contract_schedules
        WHERE tenant_id = NEW.tenant_id AND contract_id = NEW.contract_id AND state = 'approved'
        ORDER BY number DESC LIMIT 1;
    IF TG_OP = 'INSERT' THEN
        IF NOT canteiro.contract_manager(NEW.contract_id) OR NEW.created_by IS DISTINCT FROM actor OR NEW.updated_by IS DISTINCT FROM actor THEN
            PERFORM canteiro.contract_refuse('Só gestor ativo do contrato, em nome próprio, abre versão de cronograma.');
        END IF;
        IF NEW.state <> 'draft' OR NEW.approved_by IS NOT NULL OR NEW.discarded_by IS NOT NULL THEN
            PERFORM canteiro.contract_refuse('A versão de cronograma nasce em preparação.');
        END IF;
        total := canteiro.contract_services_total(NEW.tenant_id, NEW.contract_id);
        IF total IS NULL OR total IS DISTINCT FROM c.declared_value THEN
            PERFORM canteiro.contract_refuse('O valor do contrato não confere com os serviços contratados; o cronograma não pode ser aberto.');
        END IF;
        NEW.calendar_policy := c.calendar_policy;
        NEW.start_date := c.execution_start;
        NEW.contract_code := c.code;
        NEW.contract_version := c.version;
        NEW.base_total := total;
        NEW.editors := ARRAY[actor];
        NEW.version := 1;
        NEW.created_at := clock_timestamp();
        NEW.updated_at := NEW.created_at;
        IF cur.id IS NULL THEN
            -- Cronograma zero: a proposta original, com as datas do contrato e sem aditivos.
            IF NEW.reason IS NOT NULL OR NEW.memory IS NOT NULL OR NEW.document_id IS NOT NULL THEN
                PERFORM canteiro.contract_refuse('O cronograma zero é a proposta original: sem motivo, sem memória e sem instrumento de prorrogação.');
            END IF;
            NEW.number := 0;
            NEW.end_date := c.execution_end;
            NEW.effective_from := c.execution_start;
        ELSE
            SELECT max(number) INTO top FROM canteiro.contract_schedules WHERE tenant_id = NEW.tenant_id AND contract_id = NEW.contract_id;
            NEW.number := top + 1;
            IF NEW.reason IS NULL THEN
                PERFORM canteiro.contract_refuse('A reprogramação precisa de motivo.');
            END IF;
            IF NEW.end_date IS NULL OR NEW.end_date <= NEW.start_date OR NEW.end_date > c.valid_to THEN
                PERFORM canteiro.contract_refuse('O término da reprogramação fica depois do início e dentro da vigência do contrato; a reprogramação não estende a vigência.');
            END IF;
            IF NEW.effective_from IS NULL OR NEW.effective_from < cur.effective_from OR NEW.effective_from < canteiro.contract_today()
               OR NEW.effective_from >= NEW.end_date THEN
                PERFORM canteiro.contract_refuse('A vigência da reprogramação não antecede a versão vigente nem a data de hoje e fica antes do término.');
            END IF;
            IF NEW.end_date <> cur.end_date THEN
                IF NEW.document_id IS NULL OR NEW.memory IS NULL OR NEW.document_id IS NOT DISTINCT FROM c.document_id
                   OR NOT canteiro.contract_document_signed(NEW.tenant_id, NEW.contract_id, NEW.document_id, NEW.document_version_id, NEW.document_sha256) THEN
                    PERFORM canteiro.contract_refuse('Término diferente exige instrumento assinado próprio da referência, diferente do contrato original, e memória do novo prazo.');
                END IF;
            ELSIF NEW.document_id IS NOT NULL OR NEW.memory IS NOT NULL THEN
                PERFORM canteiro.contract_refuse('Sem mudança de término, a reprogramação não leva instrumento de prorrogação nem memória de prazo.');
            END IF;
        END IF;
        RETURN NEW;
    END IF;
    -- Atualização: só a situação, a versão e a autoria dos atos mudam.
    frozen_cols := to_jsonb(NEW) - ARRAY['state','version','updated_by','updated_at','editors','approved_by','approved_at',
        'approval_grant_id','approval_grant_version','discarded_by','discarded_at','discard_reason'];
    IF frozen_cols IS DISTINCT FROM (to_jsonb(OLD) - ARRAY['state','version','updated_by','updated_at','editors','approved_by','approved_at',
        'approval_grant_id','approval_grant_version','discarded_by','discarded_at','discard_reason']) THEN
        PERFORM canteiro.contract_refuse('Número, datas, calendário, motivo, instrumento e valor da versão são gravados na abertura e não mudam; para mudar, abra nova versão.');
    END IF;
    IF OLD.state <> 'draft' THEN
        PERFORM canteiro.contract_refuse('Versão de cronograma aprovada ou descartada é definitiva: nada muda. A mudança segue por nova reprogramação.');
    END IF;
    IF NEW.updated_by IS DISTINCT FROM actor OR NEW.version <> OLD.version + 1 THEN
        PERFORM canteiro.contract_refuse('Cada mudança da versão é da pessoa da transação e avança a versão.');
    END IF;
    NEW.updated_at := clock_timestamp();
    IF NEW.state = 'draft' OR NEW.state = 'discarded' THEN
        IF NOT canteiro.contract_manager(NEW.contract_id) THEN
            PERFORM canteiro.contract_refuse('Só gestor ativo do contrato distribui ou descarta a versão em preparação.');
        END IF;
        IF NEW.approved_by IS NOT NULL THEN
            PERFORM canteiro.contract_refuse('A aprovação é ato próprio.');
        END IF;
        -- Quem mexe na versão passa a constar entre os editores, que não aprovam.
        NEW.editors := CASE WHEN actor = ANY(OLD.editors) THEN OLD.editors ELSE OLD.editors || actor END;
        IF NEW.state = 'discarded' THEN
            IF NEW.discarded_by IS DISTINCT FROM actor THEN
                PERFORM canteiro.contract_refuse('O descarte é da pessoa da transação, com motivo.');
            END IF;
            NEW.discarded_at := clock_timestamp();
        ELSIF NEW.discarded_by IS NOT NULL THEN
            PERFORM canteiro.contract_refuse('O descarte é ato próprio.');
        END IF;
        RETURN NEW;
    END IF;
    -- Aprovação.
    NEW.editors := OLD.editors;
    holder := canteiro.decision_grant_holder(NEW.tenant_id, NEW.approval_grant_id, NEW.approval_grant_version,
        actor, NEW.contract_id, 'approve_change');
    involved := OLD.editors || ARRAY(SELECT g.user_id FROM canteiro.contract_managers g
        WHERE g.tenant_id = NEW.tenant_id AND g.contract_id = NEW.contract_id);
    -- Quem tem Gerir contrato vigente na referência, mesmo sem a indicação de gestor,
    -- também não aprova (decisão 0024, opção mais restritiva).
    IF holder IS NULL OR NEW.approved_by IS DISTINCT FROM actor OR actor = ANY(involved) OR holder = ANY(involved)
       OR canteiro.budget_grant(NEW.contract_id, 'manage_contract')
       OR actor = ANY(canteiro.delegation_peers(NEW.tenant_id, NEW.contract_id, involved, ARRAY['manage_contract','approve_change'])) THEN
        PERFORM canteiro.contract_refuse('Aprovar o cronograma exige Aprovar alteração vigente no contrato, por pessoa que não preparou nem distribuiu a versão, não gere o contrato e não tem ligação por delegação com essas pessoas.');
    END IF;
    IF cur.id IS NOT NULL AND cur.number >= NEW.number THEN
        PERFORM canteiro.contract_refuse('Já há versão aprovada mais recente. Descarte esta proposta e abra outra.');
    END IF;
    IF NEW.number > 0 AND NEW.effective_from < canteiro.contract_today() THEN
        PERFORM canteiro.contract_refuse('A vigência desta proposta já passou. Descarte e abra nova reprogramação com vigência a partir de hoje.');
    END IF;
    IF NOT canteiro.contract_schedule_ready(NEW.tenant_id, NEW.id) THEN
        PERFORM canteiro.contract_refuse('A versão ainda não fecha: todo grupo soma 100% e o valor-base, e a soma dos grupos é o valor do contrato.');
    END IF;
    NEW.approved_at := clock_timestamp();
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_contract_schedule() FROM PUBLIC;

-- Prontidão da versão para aprovar (critério 2 da issue).
CREATE FUNCTION canteiro.contract_schedule_ready(p_tenant UUID, p_schedule UUID) RETURNS boolean
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    WITH s AS (SELECT * FROM canteiro.contract_schedules WHERE tenant_id = p_tenant AND id = p_schedule),
    g AS (SELECT * FROM canteiro.contract_schedule_groups WHERE tenant_id = p_tenant AND schedule_id = p_schedule),
    x AS (SELECT * FROM canteiro.contract_schedule_cells WHERE tenant_id = p_tenant AND schedule_id = p_schedule),
    n AS (SELECT count(*) AS periods FROM canteiro.contract_schedule_periods WHERE tenant_id = p_tenant AND schedule_id = p_schedule)
    SELECT EXISTS (SELECT 1 FROM s) AND EXISTS (SELECT 1 FROM g)
       AND NOT EXISTS (SELECT 1 FROM g WHERE
            (SELECT coalesce(sum(x.percent), 0) FROM x WHERE x.group_id = g.id) <> 100
         OR (SELECT coalesce(sum(x.amount), 0) FROM x WHERE x.group_id = g.id) <> g.base_amount
         OR (SELECT count(*) FROM x WHERE x.group_id = g.id) <> (SELECT periods FROM n))
       AND (SELECT sum(g.base_amount) FROM g) = (SELECT base_total FROM s)
       AND (SELECT base_total FROM s) = canteiro.contract_services_total(p_tenant, (SELECT contract_id FROM s))
       AND EXISTS (SELECT 1 FROM s JOIN canteiro.contracts c ON c.tenant_id = s.tenant_id AND c.id = s.contract_id
                   WHERE c.state = 'formalized' AND c.declared_value = s.base_total)
$$;
REVOKE ALL ON FUNCTION canteiro.contract_schedule_ready(UUID, UUID) FROM PUBLIC;

CREATE TRIGGER guard_contract_schedule BEFORE INSERT OR UPDATE OR DELETE ON canteiro.contract_schedules
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_contract_schedule();

-- Períodos, grupos e células da versão aberta, gravados pelo banco. Os períodos seguem a
-- âncora original: no calendário civil, início + n meses (31/01 vira 28/02 e depois
-- 31/03); em 30 dias, início + 30n; o último termina no término e pode ser residual. Na
-- reprogramação, a distribuição da versão vigente é copiada para os períodos de mesmas
-- datas e grupos de mesmo código.
CREATE FUNCTION canteiro.contract_schedule_fill() RETURNS trigger LANGUAGE plpgsql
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
    INSERT INTO canteiro.contract_schedule_cells(tenant_id, schedule_id, contract_id, group_id, period_id, percent, amount)
    SELECT NEW.tenant_id, NEW.id, NEW.contract_id, g.id, p.id, coalesce(o.percent, 0), coalesce(o.amount, 0)
    FROM canteiro.contract_schedule_groups g
    JOIN canteiro.contract_schedule_periods p ON p.tenant_id = g.tenant_id AND p.schedule_id = g.schedule_id
    LEFT JOIN LATERAL (
        SELECT oc.percent, oc.amount FROM canteiro.contract_schedule_cells oc
        JOIN canteiro.contract_schedule_groups og ON og.tenant_id = oc.tenant_id AND og.id = oc.group_id
        JOIN canteiro.contract_schedule_periods op ON op.tenant_id = oc.tenant_id AND op.id = oc.period_id
        WHERE oc.tenant_id = NEW.tenant_id AND oc.schedule_id = cur AND og.group_code = g.group_code
          AND og.base_amount = g.base_amount AND op.start_date = p.start_date AND op.end_date = p.end_date) o ON true
    WHERE g.tenant_id = NEW.tenant_id AND g.schedule_id = NEW.id;
    PERFORM set_config('canteiro.schedule_filling', '', true);
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION canteiro.contract_schedule_fill() FROM PUBLIC;
CREATE TRIGGER contract_schedule_fill AFTER INSERT ON canteiro.contract_schedules
    FOR EACH ROW EXECUTE FUNCTION canteiro.contract_schedule_fill();

-- ---------------------------------------------------------------------------------------
-- 3. Guardas das partes da versão.
CREATE FUNCTION canteiro.guard_contract_schedule_part() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
BEGIN
    IF TG_OP = 'INSERT' AND pg_trigger_depth() >= 2
       AND current_setting('canteiro.schedule_filling', true) = NEW.schedule_id::text THEN
        RETURN NEW;
    END IF;
    PERFORM canteiro.contract_refuse('Períodos e grupos do cronograma são gerados pelo banco na abertura da versão e não mudam nem são apagados.');
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_contract_schedule_part() FROM PUBLIC;
CREATE TRIGGER guard_contract_schedule_period BEFORE INSERT OR UPDATE OR DELETE ON canteiro.contract_schedule_periods
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_contract_schedule_part();
CREATE TRIGGER guard_contract_schedule_group BEFORE INSERT OR UPDATE OR DELETE ON canteiro.contract_schedule_groups
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_contract_schedule_part();

CREATE FUNCTION canteiro.guard_contract_schedule_cell() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE actor UUID := canteiro.contract_actor(); s canteiro.contract_schedules; base NUMERIC; ends DATE; exact NUMERIC;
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
    -- A distribuição muda junto com a versão da proposta, na mesma transação e pela mesma
    -- pessoa: quem aprova decide sobre a versão que leu, e quem distribui vira editor.
    IF s.updated_by IS DISTINCT FROM actor OR s.updated_at < transaction_timestamp() THEN
        PERFORM canteiro.contract_refuse('A distribuição muda junto com a versão da proposta, na mesma operação. Atualize a página e grave de novo.');
    END IF;
    SELECT p.end_date INTO ends FROM canteiro.contract_schedule_periods p WHERE p.tenant_id = NEW.tenant_id AND p.id = NEW.period_id;
    IF s.number > 0 AND ends <= s.effective_from AND (NEW.percent, NEW.amount) IS DISTINCT FROM (OLD.percent, OLD.amount) THEN
        PERFORM canteiro.contract_refuse('O período encerrado até a vigência da reprogramação fica como na versão anterior.');
    END IF;
    SELECT g.base_amount INTO base FROM canteiro.contract_schedule_groups g WHERE g.tenant_id = NEW.tenant_id AND g.id = NEW.group_id;
    exact := trunc(base * NEW.percent / 100, 2);
    IF (NEW.percent = 0 AND NEW.amount <> 0) OR NEW.amount < exact OR NEW.amount > exact + 0.01 THEN
        PERFORM canteiro.contract_refuse('O valor do período é a parte exata do valor-base do grupo pelo percentual, com no máximo um centavo de resíduo.');
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_contract_schedule_cell() FROM PUBLIC;
CREATE TRIGGER guard_contract_schedule_cell BEFORE INSERT OR UPDATE OR DELETE ON canteiro.contract_schedule_cells
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_contract_schedule_cell();

DO $$
DECLARE t TEXT;
BEGIN
    FOREACH t IN ARRAY ARRAY['contract_schedules','contract_schedule_periods','contract_schedule_groups','contract_schedule_cells'] LOOP
        EXECUTE format('ALTER TABLE canteiro.%I ENABLE ROW LEVEL SECURITY', t);
        EXECUTE format('ALTER TABLE canteiro.%I FORCE ROW LEVEL SECURITY', t);
        EXECUTE format('CREATE POLICY tenant_isolation ON canteiro.%I USING (tenant_id = NULLIF(current_setting(''canteiro.tenant_id'', true), '''')::UUID) WITH CHECK (tenant_id = NULLIF(current_setting(''canteiro.tenant_id'', true), '''')::UUID)', t);
        -- Leitura só com Consultar na referência do contrato (o dono lê pelas funções internas).
        EXECUTE format('CREATE POLICY contract_reader ON canteiro.%I AS RESTRICTIVE FOR SELECT USING (canteiro.owner_context() OR canteiro.budget_grant(contract_id, ''view''))', t);
        EXECUTE format('REVOKE ALL ON canteiro.%I FROM PUBLIC', t);
        EXECUTE format('CREATE TRIGGER %I BEFORE TRUNCATE ON canteiro.%I FOR EACH STATEMENT EXECUTE FUNCTION canteiro.reject_history_change()', t || '_no_truncate', t);
    END LOOP;
END $$;

-- Conferência lida pela ficha: só a quem tem vínculo no contrato, na empresa da sessão.
CREATE FUNCTION canteiro.contract_schedule_checks(p_tenant UUID, p_schedule UUID) RETURNS boolean
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT EXISTS (SELECT 1 FROM canteiro.contract_schedules s WHERE s.tenant_id = p_tenant AND s.id = p_schedule
                   AND canteiro.contract_caller(p_tenant, s.contract_id))
       AND canteiro.contract_schedule_ready(p_tenant, p_schedule)
$$;
REVOKE ALL ON FUNCTION canteiro.contract_schedule_checks(UUID, UUID) FROM PUBLIC;

COMMENT ON TABLE canteiro.contract_schedules IS 'Versões do cronograma contratual: zero é a proposta original; reprogramações não apagam a anterior (issue 26).';
COMMENT ON TABLE canteiro.contract_schedule_cells IS 'Percentual e valor de cada grupo por período; definitivos com a versão aprovada (issue 26).';
