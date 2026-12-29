-- Contratos privados: partes, regime, vigência e situação (issue 23; CT-01, CT-02, CT-03,
-- CT-06, BR14; decisão 0021). A aplicação autoriza, calcula e confere a prévia; o banco
-- repete, contra instrução direta do papel de execução:
-- 1. novos atos Gerir contrato (gestor) e Formalizar contrato (aprovador), só na
--    referência de contrato;
-- 2. o contrato é a referência de contrato; código CT-00001/2026 atribuído pelo banco, em
--    sequência por empresa e ano, único na empresa;
-- 3. leitura só com Consultar na referência exata do contrato (fiscal, cliente e demais
--    veem só o que lhes foi concedido); administrador sem vínculo não lê;
-- 4. criar e alterar o rascunho só por gestor ativo com Gerir contrato; quem cria vira o
--    primeiro gestor; sempre resta um gestor (trava do contrato contra remoção concorrente);
-- 5. capa só muda no rascunho; enviado ou formalizado, só a situação de execução muda, e
--    só por evento anexado (CT-06, CT-03);
-- 6. formalizar exige o rascunho enviado e pronto (vigência contendo a execução, políticas,
--    alçadas da referência, documento assinado na versão vigente, valor informado igual ao
--    calculado sem tolerância, bases ainda válidas), alçada para o valor e segregação de
--    quem editou, de gestores, de quem propôs ou aprovou a escolha ligada e de quem está
--    ligado a eles por delegação;
-- 7. só o contrato formalizado autoriza execução ou faturamento (`contract_operable`);
-- 8. eventos de situação: pendência administrativa repetível com justificativa, encerrar a
--    pendência volta à situação anterior, data eficaz na vigência; correção justificada
--    preserva o evento original; nada é apagado.

-- 1. Atos novos e onde valem.
ALTER TABLE canteiro.access_grants DROP CONSTRAINT access_grants_actions_check;
ALTER TABLE canteiro.access_grants ADD CONSTRAINT access_grants_actions_check CHECK (
    cardinality(actions) BETWEEN 1 AND 20
    AND actions <@ ARRAY['view','edit_budget','review_budget','record_execution','review_measurement',
        'propose_change','approve_budget','approve_change','authorize_payment','record_payment',
        'technical_accept','attach_document','edit_work','manage_project',
        'manage_technical','approve_technical_exception',
        'manage_quotation','approve_supplier_selection',
        'manage_contract','formalize_contract']::TEXT[]);

CREATE FUNCTION canteiro.check_contract_grant() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE scope_kind TEXT;
BEGIN
    IF NEW.actions && ARRAY['manage_contract','formalize_contract']::TEXT[] THEN
        SELECT kind INTO scope_kind FROM canteiro.access_scopes WHERE tenant_id = NEW.tenant_id AND id = NEW.scope_id;
        IF scope_kind IS DISTINCT FROM 'contract' THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Gerir contrato e Formalizar contrato só valem numa referência de contrato.';
        END IF;
    END IF;
    IF 'manage_contract' = ANY(NEW.actions) AND NEW.role <> 'manager' THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Gerir contrato só pode ser concedido ao gestor.';
    END IF;
    IF 'formalize_contract' = ANY(NEW.actions) AND NEW.role <> 'approver' THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Formalizar contrato só pode ser concedido ao aprovador.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.check_contract_grant() FROM PUBLIC;
CREATE TRIGGER check_contract_grant BEFORE INSERT OR UPDATE ON canteiro.access_grants
    FOR EACH ROW EXECUTE FUNCTION canteiro.check_contract_grant();

CREATE FUNCTION canteiro.contract_refuse(p_message TEXT) RETURNS void LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = p_message;
END $$;
REVOKE ALL ON FUNCTION canteiro.contract_refuse(TEXT) FROM PUBLIC;

CREATE FUNCTION canteiro.contract_today() RETURNS date LANGUAGE sql STABLE
    SET search_path = pg_catalog AS $$
    SELECT (clock_timestamp() AT TIME ZONE 'America/Sao_Paulo')::date
$$;
REVOKE ALL ON FUNCTION canteiro.contract_today() FROM PUBLIC;

-- 2. Sequência por empresa e ano.
CREATE TABLE canteiro.contract_sequences (
    tenant_id UUID NOT NULL REFERENCES canteiro.organizations(tenant_id),
    year INTEGER NOT NULL CHECK (year BETWEEN 2000 AND 9999),
    last INTEGER NOT NULL CHECK (last BETWEEN 1 AND 99999),
    PRIMARY KEY (tenant_id, year)
);

CREATE TABLE canteiro.contracts (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    code TEXT NOT NULL CHECK (code ~ '^CT-[0-9]{5}/[0-9]{4}$'),
    year INTEGER NOT NULL,
    sequence INTEGER NOT NULL CHECK (sequence BETWEEN 1 AND 99999),
    state TEXT NOT NULL DEFAULT 'draft' CHECK (state IN ('draft','submitted','formalized','discarded')),
    perspective TEXT NOT NULL CHECK (perspective IN ('revenue','expense')),
    kind TEXT NOT NULL CHECK (kind IN ('construction','renovation','design','supervision','consulting','maintenance')),
    regime TEXT NOT NULL CHECK (regime IN ('unit_price','global_price')),
    object TEXT NOT NULL CHECK (char_length(btrim(object)) BETWEEN 3 AND 4000 AND object !~ '[\x01-\x09\x0b-\x1f\x7f]'),
    external_reference TEXT CHECK (external_reference IS NULL OR (char_length(btrim(external_reference)) BETWEEN 1 AND 80 AND external_reference !~ '[[:cntrl:]]')),
    counterparty_id UUID,
    proposal_date DATE,
    signature_date DATE,
    valid_from DATE,
    valid_to DATE,
    execution_start DATE,
    term_quantity INTEGER,
    term_unit TEXT CHECK (term_unit IS NULL OR term_unit IN ('days','months')),
    execution_end DATE,
    term_days INTEGER,
    declared_value NUMERIC CHECK (declared_value IS NULL OR (declared_value > 0 AND declared_value < 1000000000000000000 AND scale(declared_value) <= 2)),
    readjust_kind TEXT CHECK (readjust_kind IS NULL OR readjust_kind IN ('none','index')),
    readjust_index TEXT CHECK (readjust_index IS NULL OR (char_length(btrim(readjust_index)) BETWEEN 2 AND 80 AND readjust_index !~ '[[:cntrl:]]')),
    readjust_base_date DATE,
    readjust_months INTEGER CHECK (readjust_months IS NULL OR readjust_months BETWEEN 1 AND 120),
    calendar_policy TEXT CHECK (calendar_policy IS NULL OR calendar_policy IN ('DIAS_FIXOS_SICOP','CALENDARIO_CIVIL')),
    retention_percent NUMERIC CHECK (retention_percent IS NULL OR (retention_percent >= 0 AND retention_percent <= 100 AND scale(retention_percent) <= 2)),
    retention_basis TEXT CHECK (retention_basis IS NULL OR (char_length(btrim(retention_basis)) BETWEEN 2 AND 500 AND retention_basis !~ '[[:cntrl:]]')),
    maintenance_limit NUMERIC CHECK (maintenance_limit IS NULL OR (maintenance_limit > 0 AND maintenance_limit < 1000000000000000000 AND scale(maintenance_limit) <= 2)),
    deliverables TEXT CHECK (deliverables IS NULL OR (char_length(btrim(deliverables)) BETWEEN 3 AND 4000 AND deliverables !~ '[\x01-\x09\x0b-\x1f\x7f]')),
    fee_percent NUMERIC CHECK (fee_percent IS NULL OR (fee_percent > 0 AND fee_percent <= 100 AND scale(fee_percent) <= 2)),
    fee_base_contract_id UUID,
    document_id UUID,
    document_version_id UUID,
    document_sha256 BYTEA CHECK (document_sha256 IS NULL OR octet_length(document_sha256) = 32),
    execution_status TEXT CHECK (execution_status IS NULL OR execution_status IN ('not_started','in_progress','paused','completed','administrative_pending','closed')),
    submitted_by UUID REFERENCES canteiro_auth.users(id),
    submitted_at TIMESTAMPTZ,
    return_reason TEXT CHECK (return_reason IS NULL OR (char_length(btrim(return_reason)) BETWEEN 10 AND 500 AND return_reason !~ '[[:cntrl:]]')),
    discard_reason TEXT CHECK (discard_reason IS NULL OR (char_length(btrim(discard_reason)) BETWEEN 10 AND 500 AND discard_reason !~ '[[:cntrl:]]')),
    formalized_by UUID REFERENCES canteiro_auth.users(id),
    formalized_at TIMESTAMPTZ,
    formalization_grant_id UUID,
    formalization_grant_version BIGINT,
    version BIGINT NOT NULL DEFAULT 1 CHECK (version > 0),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    updated_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, id) REFERENCES canteiro.access_scopes(tenant_id, id),
    FOREIGN KEY (tenant_id, counterparty_id) REFERENCES canteiro.parties(tenant_id, id),
    FOREIGN KEY (tenant_id, fee_base_contract_id) REFERENCES canteiro.contracts(tenant_id, id),
    FOREIGN KEY (tenant_id, document_id) REFERENCES canteiro.documents(tenant_id, id),
    FOREIGN KEY (tenant_id, document_version_id) REFERENCES canteiro.document_versions(tenant_id, id),
    FOREIGN KEY (tenant_id, formalization_grant_id) REFERENCES canteiro.access_grants(tenant_id, id),
    CONSTRAINT contracts_code UNIQUE (tenant_id, code),
    CONSTRAINT contracts_sequence UNIQUE (tenant_id, year, sequence),
    CHECK (fee_base_contract_id IS NULL OR fee_base_contract_id <> id),
    CHECK ((fee_percent IS NULL) = (fee_base_contract_id IS NULL)),
    CHECK ((document_id IS NULL) = (document_version_id IS NULL) AND (document_id IS NULL) = (document_sha256 IS NULL)),
    CHECK ((term_quantity IS NULL) = (term_unit IS NULL) AND (term_quantity IS NULL) = (execution_end IS NULL)
           AND (term_quantity IS NULL) = (term_days IS NULL) AND (term_quantity IS NULL OR execution_start IS NOT NULL)),
    CHECK (term_quantity IS NULL OR (term_unit = 'days' AND term_quantity BETWEEN 1 AND 3660)
           OR (term_unit = 'months' AND term_quantity BETWEEN 1 AND 120)),
    -- Término D+n em dias; em meses, a data civil da âncora (o PostgreSQL leva 31/01 + 1
    -- mês a 28/02, como o domínio); dias equivalentes contados entre as datas.
    CHECK (term_quantity IS NULL OR (execution_end = CASE term_unit WHEN 'days' THEN execution_start + term_quantity
           ELSE (execution_start + make_interval(months => term_quantity))::date END
           AND term_days = execution_end - execution_start)),
    CHECK (valid_to IS NULL OR valid_from IS NULL OR valid_to >= valid_from),
    CHECK (readjust_kind IS DISTINCT FROM 'index' OR (readjust_index IS NOT NULL AND readjust_base_date IS NOT NULL AND readjust_months IS NOT NULL)),
    CHECK (readjust_kind = 'index' OR (readjust_index IS NULL AND readjust_base_date IS NULL AND readjust_months IS NULL)),
    CHECK (kind = 'maintenance' OR maintenance_limit IS NULL),
    CHECK (kind = 'design' OR deliverables IS NULL),
    CHECK (kind = 'consulting' OR fee_percent IS NULL),
    CHECK ((state = 'formalized') = (execution_status IS NOT NULL)),
    CHECK ((state = 'formalized') = (formalized_at IS NOT NULL) AND (formalized_at IS NULL) = (formalized_by IS NULL)
           AND (formalized_at IS NULL) = (formalization_grant_id IS NULL) AND (formalization_grant_id IS NULL) = (formalization_grant_version IS NULL)),
    CHECK ((state = 'discarded') = (discard_reason IS NOT NULL))
);

CREATE TABLE canteiro.contract_managers (
    tenant_id UUID NOT NULL,
    contract_id UUID NOT NULL,
    user_id UUID NOT NULL,
    added_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    added_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    inactivated_by UUID REFERENCES canteiro_auth.users(id),
    inactivated_at TIMESTAMPTZ,
    reason TEXT CHECK (reason IS NULL OR (char_length(btrim(reason)) BETWEEN 3 AND 200 AND reason !~ '[[:cntrl:]]')),
    PRIMARY KEY (tenant_id, contract_id, user_id, added_at),
    FOREIGN KEY (tenant_id, contract_id) REFERENCES canteiro.contracts(tenant_id, id),
    FOREIGN KEY (tenant_id, user_id) REFERENCES canteiro.organization_members(tenant_id, user_id),
    CHECK ((inactivated_at IS NULL) = (inactivated_by IS NULL) AND (inactivated_at IS NULL) = (reason IS NULL))
);
CREATE UNIQUE INDEX contract_managers_active ON canteiro.contract_managers(tenant_id, contract_id, user_id)
    WHERE inactivated_at IS NULL;

CREATE TABLE canteiro.contract_works (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    contract_id UUID NOT NULL,
    work_id UUID NOT NULL,
    budget_id UUID NOT NULL,
    base_kind TEXT NOT NULL CHECK (base_kind IN ('budget_revision','supplier_choice')),
    base_id UUID NOT NULL,
    base_amount NUMERIC NOT NULL CHECK (base_amount >= 0 AND base_amount < 1000000000000000000 AND scale(base_amount) <= 2),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, contract_id) REFERENCES canteiro.contracts(tenant_id, id),
    FOREIGN KEY (tenant_id, work_id) REFERENCES canteiro.access_scopes(tenant_id, id),
    FOREIGN KEY (tenant_id, budget_id) REFERENCES canteiro.access_scopes(tenant_id, id),
    CONSTRAINT contract_works_work UNIQUE (tenant_id, contract_id, work_id),
    CONSTRAINT contract_works_budget UNIQUE (tenant_id, contract_id, budget_id)
);

-- Quem alterou o rascunho, mantida pelo banco: base da segregação da formalização.
CREATE TABLE canteiro.contract_editors (
    tenant_id UUID NOT NULL,
    contract_id UUID NOT NULL,
    user_id UUID NOT NULL REFERENCES canteiro_auth.users(id),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, contract_id, user_id),
    FOREIGN KEY (tenant_id, contract_id) REFERENCES canteiro.contracts(tenant_id, id)
);

CREATE TABLE canteiro.contract_status_events (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    contract_id UUID NOT NULL,
    sequence INTEGER NOT NULL CHECK (sequence > 0),
    kind TEXT NOT NULL CHECK (kind IN ('normal','correction')),
    from_state TEXT NOT NULL CHECK (from_state IN ('not_started','in_progress','paused','completed','administrative_pending','closed')),
    to_state TEXT NOT NULL CHECK (to_state IN ('not_started','in_progress','paused','completed','administrative_pending','closed')),
    -- Situação a que a pendência administrativa volta ao ser encerrada.
    resume_to TEXT CHECK (resume_to IS NULL OR resume_to IN ('not_started','in_progress','paused','completed')),
    effective_on DATE NOT NULL,
    justification TEXT NOT NULL CHECK (char_length(btrim(justification)) BETWEEN 10 AND 1000 AND justification !~ '[\x01-\x09\x0b-\x1f\x7f]'),
    corrects_id UUID,
    actor_id UUID NOT NULL REFERENCES canteiro_auth.users(id),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, contract_id) REFERENCES canteiro.contracts(tenant_id, id),
    FOREIGN KEY (tenant_id, corrects_id) REFERENCES canteiro.contract_status_events(tenant_id, id),
    CONSTRAINT contract_status_events_sequence UNIQUE (tenant_id, contract_id, sequence),
    CHECK ((kind = 'correction') = (corrects_id IS NOT NULL)),
    CHECK ((to_state = 'administrative_pending' AND kind = 'normal') = (resume_to IS NOT NULL) OR kind = 'correction')
);

-- Pessoa da transação.
CREATE FUNCTION canteiro.contract_actor() RETURNS UUID LANGUAGE sql STABLE
    SET search_path = pg_catalog AS $$
    SELECT NULLIF(current_setting('canteiro.actor_id', true), '')::UUID
$$;
REVOKE ALL ON FUNCTION canteiro.contract_actor() FROM PUBLIC;

-- Gestor ativo, com Gerir contrato vigente, sendo a pessoa da transação.
CREATE FUNCTION canteiro.contract_manager(p_contract UUID) RETURNS boolean LANGUAGE sql STABLE
    SET search_path = pg_catalog AS $$
    SELECT canteiro.budget_grant(p_contract, 'manage_contract') AND EXISTS (
        SELECT 1 FROM canteiro.contract_managers g
        WHERE g.tenant_id = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID
          AND g.contract_id = p_contract AND g.user_id = canteiro.contract_actor() AND g.inactivated_at IS NULL)
$$;
REVOKE ALL ON FUNCTION canteiro.contract_manager(UUID) FROM PUBLIC;

-- Só o contrato formalizado autoriza executar, medir ou faturar (consultada pelos módulos
-- seguintes; rascunho, envio e descarte nunca autorizam).
CREATE FUNCTION canteiro.contract_operable(p_tenant UUID, p_contract UUID) RETURNS boolean LANGUAGE sql STABLE
    SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT EXISTS (SELECT 1 FROM canteiro.contracts c WHERE c.tenant_id = p_tenant AND c.id = p_contract AND c.state = 'formalized')
$$;
REVOKE ALL ON FUNCTION canteiro.contract_operable(UUID, UUID) FROM PUBLIC;

-- Base do valor calculado de uma obra do contrato: total aprovado da revisão (orçamento do
-- contrato, variação da obra) ou total da escolha de fornecedor aprovada com o escopo atual
-- (cotação do orçamento, variação da obra). Nulo quando a base não serve. Lida com os
-- direitos do dono: quem gere o contrato não precisa ler a planilha nem o quadro.
CREATE FUNCTION canteiro.contract_base_amount(p_tenant UUID, p_kind TEXT, p_base UUID, p_budget UUID, p_work UUID)
    RETURNS NUMERIC LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT CASE p_kind
        WHEN 'budget_revision' THEN (
            SELECT a.total FROM canteiro.budget_revisions r
            JOIN canteiro.budget_variations v ON v.tenant_id = r.tenant_id AND v.id = r.variation_id
            JOIN canteiro.budget_review_acts a ON a.tenant_id = r.tenant_id AND a.revision_id = r.id AND a.action = 'approve'
            WHERE r.tenant_id = p_tenant AND r.id = p_base AND r.budget_id = p_budget AND r.state = 'approved'
              AND v.work_id = p_work AND a.total IS NOT NULL
            ORDER BY a.created_at DESC, a.id DESC LIMIT 1)
        WHEN 'supplier_choice' THEN (
            SELECT d.amount FROM canteiro.quotation_decisions d
            JOIN canteiro.quotation_requests q ON q.tenant_id = d.tenant_id AND q.id = d.request_id
            JOIN canteiro.budget_variations v ON v.tenant_id = q.tenant_id AND v.id = q.variation_id
            WHERE d.tenant_id = p_tenant AND d.id = p_base AND d.budget_id = p_budget AND d.state = 'approved'
              AND q.state = 'closed' AND v.work_id = p_work AND NOT canteiro.quotation_stale(q.tenant_id, q.id))
    END
$$;
REVOKE ALL ON FUNCTION canteiro.contract_base_amount(UUID, TEXT, UUID, UUID, UUID) FROM PUBLIC;

-- As conferências do contrato (bases ainda aprovadas, com o mesmo valor) leem o orçamento
-- com os direitos do dono, sem depender de quem formaliza consultar o orçamento. Nenhuma
-- função anterior com os direitos do dono lê estas tabelas; a leitura de cada pessoa
-- continua a mesma.
DROP POLICY budget_reader ON canteiro.budgets;
CREATE POLICY budget_reader ON canteiro.budgets AS RESTRICTIVE FOR SELECT
    USING (canteiro.owner_context() OR canteiro.actor_is_admin() OR canteiro.budget_grant(id, 'view')
           OR canteiro.budget_grant(id, 'edit_budget') OR canteiro.budget_grant(id, 'review_budget')
           OR canteiro.budget_grant(id, 'approve_budget'));
DROP POLICY budget_reader ON canteiro.budget_revisions;
CREATE POLICY budget_reader ON canteiro.budget_revisions AS RESTRICTIVE FOR SELECT
    USING (canteiro.owner_context() OR canteiro.actor_is_admin() OR canteiro.budget_grant(budget_id, 'view')
           OR canteiro.budget_grant(budget_id, 'edit_budget') OR canteiro.budget_grant(budget_id, 'review_budget')
           OR canteiro.budget_grant(budget_id, 'approve_budget'));

-- Bases disponíveis para as obras do contrato: revisões aprovadas e escolhas aprovadas dos
-- orçamentos do contrato, na obra mãe ou vinculada. A aplicação mostra só as que a pessoa
-- pode usar (consulta do orçamento ou condução/aprovação da cotação).
CREATE FUNCTION canteiro.contract_base_options(p_tenant UUID, p_contract UUID)
    RETURNS TABLE(budget_id UUID, work_id UUID, base_kind TEXT, base_id UUID, amount NUMERIC, ordinal INTEGER)
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    WITH works AS (
        SELECT s.parent_id AS work_id FROM canteiro.access_scopes s WHERE s.tenant_id = p_tenant AND s.id = p_contract
        UNION
        SELECT l.work_id FROM canteiro.work_links l WHERE l.tenant_id = p_tenant AND l.kind = 'contract'
            AND l.target_id = p_contract AND l.ended_at IS NULL),
    budgets AS (
        SELECT s.id FROM canteiro.access_scopes s WHERE s.tenant_id = p_tenant AND s.kind = 'budget' AND s.parent_id = p_contract),
    options AS (
        SELECT r.budget_id, v.work_id, 'budget_revision'::TEXT AS base_kind, r.id AS base_id, r.sequence AS ordinal
            FROM canteiro.budget_revisions r JOIN canteiro.budget_variations v ON v.tenant_id = r.tenant_id AND v.id = r.variation_id
            WHERE r.tenant_id = p_tenant AND r.state = 'approved' AND r.budget_id IN (SELECT id FROM budgets)
              AND v.work_id IN (SELECT work_id FROM works)
        UNION ALL
        SELECT d.budget_id, v.work_id, 'supplier_choice', d.id, q.round
            FROM canteiro.quotation_decisions d
            JOIN canteiro.quotation_requests q ON q.tenant_id = d.tenant_id AND q.id = d.request_id
            JOIN canteiro.budget_variations v ON v.tenant_id = q.tenant_id AND v.id = q.variation_id
            WHERE d.tenant_id = p_tenant AND d.state = 'approved' AND d.budget_id IN (SELECT id FROM budgets)
              AND v.work_id IN (SELECT work_id FROM works))
    SELECT o.budget_id, o.work_id, o.base_kind, o.base_id,
        canteiro.contract_base_amount(p_tenant, o.base_kind, o.base_id, o.budget_id, o.work_id), o.ordinal
    FROM options o
    WHERE canteiro.contract_base_amount(p_tenant, o.base_kind, o.base_id, o.budget_id, o.work_id) IS NOT NULL
    ORDER BY o.budget_id, o.work_id, o.base_kind, o.ordinal, o.base_id
    LIMIT 200
$$;
REVOKE ALL ON FUNCTION canteiro.contract_base_options(UUID, UUID) FROM PUBLIC;

-- Fornecedor da proposta escolhida e pessoas que propuseram ou aprovaram a escolha.
CREATE FUNCTION canteiro.contract_choice_party(p_tenant UUID, p_decision UUID) RETURNS UUID LANGUAGE sql STABLE
    SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT i.supplier_party_id FROM canteiro.quotation_decisions d
    JOIN canteiro.quotation_proposals p ON p.tenant_id = d.tenant_id AND p.id = d.proposal_id
    JOIN canteiro.quotation_invitations i ON i.tenant_id = p.tenant_id AND i.id = p.invitation_id
    WHERE d.tenant_id = p_tenant AND d.id = p_decision
$$;
REVOKE ALL ON FUNCTION canteiro.contract_choice_party(UUID, UUID) FROM PUBLIC;

CREATE FUNCTION canteiro.contract_choice_people(p_tenant UUID, p_contract UUID) RETURNS UUID[] LANGUAGE sql STABLE
    SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT coalesce(array_agg(DISTINCT u) FILTER (WHERE u IS NOT NULL), '{}'::UUID[]) FROM (
        SELECT d.proposed_by AS u FROM canteiro.contract_works w
            JOIN canteiro.quotation_decisions d ON d.tenant_id = w.tenant_id AND d.id = w.base_id
            WHERE w.tenant_id = p_tenant AND w.contract_id = p_contract AND w.base_kind = 'supplier_choice'
        UNION ALL
        SELECT d.decided_by FROM canteiro.contract_works w
            JOIN canteiro.quotation_decisions d ON d.tenant_id = w.tenant_id AND d.id = w.base_id
            WHERE w.tenant_id = p_tenant AND w.contract_id = p_contract AND w.base_kind = 'supplier_choice') x
$$;
REVOKE ALL ON FUNCTION canteiro.contract_choice_people(UUID, UUID) FROM PUBLIC;

-- Instrumento assinado: documento ativo da categoria Contrato na referência do contrato,
-- na versão vigente e com o resumo gravado, com assinatura externa registrada nessa versão.
-- Registrar a assinatura não é verificá-la (BR14).
CREATE FUNCTION canteiro.contract_document_signed(p_tenant UUID, p_contract UUID, p_document UUID, p_version UUID, p_sha BYTEA)
    RETURNS boolean LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT EXISTS (
        SELECT 1 FROM canteiro.documents d
        JOIN canteiro.document_versions v ON v.tenant_id = d.tenant_id AND v.id = d.current_version_id
        WHERE d.tenant_id = p_tenant AND d.id = p_document AND d.scope_id = p_contract AND d.category = 'contrato'
          AND d.status = 'active' AND v.id = p_version AND v.sha256 = p_sha
          AND EXISTS (SELECT 1 FROM canteiro.document_signatures s WHERE s.tenant_id = v.tenant_id
                      AND s.document_id = d.id AND s.version_id = v.id AND s.version_sha256 = v.sha256))
$$;
REVOKE ALL ON FUNCTION canteiro.contract_document_signed(UUID, UUID, UUID, UUID, BYTEA) FROM PUBLIC;

-- Documento escolhido no rascunho: da categoria Contrato, na referência, versão e resumo.
CREATE FUNCTION canteiro.contract_document_fits(p_tenant UUID, p_contract UUID, p_document UUID, p_version UUID, p_sha BYTEA)
    RETURNS boolean LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT EXISTS (
        SELECT 1 FROM canteiro.documents d
        JOIN canteiro.document_versions v ON v.tenant_id = d.tenant_id AND v.document_id = d.id
        WHERE d.tenant_id = p_tenant AND d.id = p_document AND d.scope_id = p_contract AND d.category = 'contrato'
          AND v.id = p_version AND v.sha256 = p_sha)
$$;
REVOKE ALL ON FUNCTION canteiro.contract_document_fits(UUID, UUID, UUID, UUID, BYTEA) FROM PUBLIC;

-- Contrato base da remuneração percentual: outro contrato da empresa, sem ciclo de bases.
CREATE FUNCTION canteiro.contract_fee_cycle(p_tenant UUID, p_contract UUID, p_base UUID) RETURNS boolean
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    WITH RECURSIVE chain(id, depth) AS (
        SELECT p_base, 1
        UNION ALL
        SELECT c.fee_base_contract_id, chain.depth + 1 FROM canteiro.contracts c
            JOIN chain ON c.tenant_id = p_tenant AND c.id = chain.id
            WHERE c.fee_base_contract_id IS NOT NULL AND chain.depth < 1000)
    SELECT EXISTS (SELECT 1 FROM chain WHERE id = p_contract)
$$;
REVOKE ALL ON FUNCTION canteiro.contract_fee_cycle(UUID, UUID, UUID) FROM PUBLIC;

-- A outra parte é ativa e tem o papel da perspectiva: cliente na receita, fornecedor na
-- despesa.
CREATE FUNCTION canteiro.contract_party_fits(p_tenant UUID, p_party UUID, p_perspective TEXT) RETURNS boolean
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT EXISTS (SELECT 1 FROM canteiro.parties p WHERE p.tenant_id = p_tenant AND p.id = p_party AND p.status = 'active'
        AND CASE p_perspective WHEN 'revenue' THEN p.is_client ELSE p.is_supplier END)
$$;
REVOKE ALL ON FUNCTION canteiro.contract_party_fits(UUID, UUID, TEXT) FROM PUBLIC;

-- Obra com base em escolha de fornecedor fixa a despesa e o fornecedor escolhido.
CREATE FUNCTION canteiro.contract_choices_fit(p_tenant UUID, p_contract UUID, p_perspective TEXT, p_party UUID)
    RETURNS boolean LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT NOT EXISTS (
        SELECT 1 FROM canteiro.contract_works w
        WHERE w.tenant_id = p_tenant AND w.contract_id = p_contract AND w.base_kind = 'supplier_choice'
          AND (p_perspective <> 'expense' OR p_party IS DISTINCT FROM canteiro.contract_choice_party(w.tenant_id, w.base_id)))
$$;
REVOKE ALL ON FUNCTION canteiro.contract_choices_fit(UUID, UUID, TEXT, UUID) FROM PUBLIC;

-- Pronto para enviar e formalizar: o mesmo que a aplicação lista como próximo ato.
CREATE FUNCTION canteiro.contract_ready(p_tenant UUID, p_contract UUID) RETURNS boolean LANGUAGE sql STABLE
    SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT EXISTS (
        SELECT 1 FROM canteiro.contracts c
        WHERE c.tenant_id = p_tenant AND c.id = p_contract
          AND c.counterparty_id IS NOT NULL AND canteiro.contract_party_fits(c.tenant_id, c.counterparty_id, c.perspective)
          AND c.signature_date IS NOT NULL AND c.signature_date <= canteiro.contract_today()
          AND c.valid_from IS NOT NULL AND c.valid_to IS NOT NULL AND c.term_quantity IS NOT NULL
          AND c.execution_start >= c.valid_from AND c.execution_end <= c.valid_to
          AND c.readjust_kind IS NOT NULL AND c.calendar_policy IS NOT NULL
          AND c.retention_percent IS NOT NULL AND c.retention_basis IS NOT NULL
          AND (c.kind <> 'maintenance' OR c.maintenance_limit IS NOT NULL)
          AND (c.kind <> 'design' OR c.deliverables IS NOT NULL)
          AND c.declared_value IS NOT NULL
          AND EXISTS (SELECT 1 FROM canteiro.access_policies p WHERE p.tenant_id = c.tenant_id AND p.scope_id = c.id AND p.action = 'approve_change')
          AND EXISTS (SELECT 1 FROM canteiro.access_policies p WHERE p.tenant_id = c.tenant_id AND p.scope_id = c.id AND p.action = 'authorize_payment')
          AND EXISTS (SELECT 1 FROM canteiro.contract_works w WHERE w.tenant_id = c.tenant_id AND w.contract_id = c.id)
          AND canteiro.contract_choices_fit(c.tenant_id, c.id, c.perspective, c.counterparty_id)
          -- Sem tolerância: o informado é exatamente a soma das bases.
          AND c.declared_value = (SELECT sum(w.base_amount) FROM canteiro.contract_works w WHERE w.tenant_id = c.tenant_id AND w.contract_id = c.id)
          AND c.document_id IS NOT NULL
          AND canteiro.contract_document_signed(c.tenant_id, c.id, c.document_id, c.document_version_id, c.document_sha256)
          AND EXISTS (SELECT 1 FROM canteiro.contract_managers g WHERE g.tenant_id = c.tenant_id AND g.contract_id = c.id AND g.inactivated_at IS NULL))
$$;
REVOKE ALL ON FUNCTION canteiro.contract_ready(UUID, UUID) FROM PUBLIC;

-- As bases fotografadas continuam valendo, com o mesmo valor.
CREATE FUNCTION canteiro.contract_bases_current(p_tenant UUID, p_contract UUID) RETURNS boolean LANGUAGE sql STABLE
    SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT NOT EXISTS (
        SELECT 1 FROM canteiro.contract_works w
        WHERE w.tenant_id = p_tenant AND w.contract_id = p_contract
          AND canteiro.contract_base_amount(w.tenant_id, w.base_kind, w.base_id, w.budget_id, w.work_id) IS DISTINCT FROM w.base_amount)
$$;
REVOKE ALL ON FUNCTION canteiro.contract_bases_current(UUID, UUID) FROM PUBLIC;

-- Situação atual pelos eventos normais (a correção não muda a situação).
CREATE FUNCTION canteiro.contract_current_status(p_tenant UUID, p_contract UUID) RETURNS TEXT LANGUAGE sql STABLE
    SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT coalesce((SELECT e.to_state FROM canteiro.contract_status_events e
        WHERE e.tenant_id = p_tenant AND e.contract_id = p_contract AND e.kind = 'normal'
        ORDER BY e.sequence DESC LIMIT 1), 'not_started')
$$;
REVOKE ALL ON FUNCTION canteiro.contract_current_status(UUID, UUID) FROM PUBLIC;

-- Campos da capa: tudo, menos estado, situação, autoria de atos e versão.
CREATE FUNCTION canteiro.contract_cover(c canteiro.contracts) RETURNS jsonb LANGUAGE sql IMMUTABLE
    SET search_path = pg_catalog AS $$
    SELECT to_jsonb(c) - ARRAY['state','execution_status','submitted_by','submitted_at','return_reason','discard_reason',
        'formalized_by','formalized_at','formalization_grant_id','formalization_grant_version','version','updated_by','updated_at']
$$;
REVOKE ALL ON FUNCTION canteiro.contract_cover(canteiro.contracts) FROM PUBLIC;

-- 4-6. Guarda do contrato.
CREATE FUNCTION canteiro.guard_contract() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE actor UUID := canteiro.contract_actor(); scope_kind TEXT; y INTEGER; n INTEGER;
    holder UUID; limit_amount NUMERIC; editors UUID[];
BEGIN
    IF TG_OP = 'DELETE' THEN
        PERFORM canteiro.contract_refuse('Contrato não é apagado; o rascunho é descartado com motivo.');
    END IF;
    IF TG_OP = 'INSERT' THEN
        SELECT kind INTO scope_kind FROM canteiro.access_scopes WHERE tenant_id = NEW.tenant_id AND id = NEW.id;
        IF scope_kind IS DISTINCT FROM 'contract' THEN
            PERFORM canteiro.contract_refuse('O contrato é a própria referência de contrato da empresa.');
        END IF;
        IF actor IS NULL OR NEW.created_by <> actor OR NEW.updated_by <> actor
           OR NOT canteiro.budget_grant(NEW.id, 'manage_contract') THEN
            PERFORM canteiro.contract_refuse('Criar o contrato exige Gerir contrato vigente nesta referência, em nome próprio.');
        END IF;
        IF NEW.state <> 'draft' OR NEW.version <> 1 OR NEW.submitted_at IS NOT NULL OR NEW.formalized_at IS NOT NULL THEN
            PERFORM canteiro.contract_refuse('O contrato nasce como rascunho.');
        END IF;
        -- Código atribuído pelo banco: sequência atômica por empresa e ano de Brasília.
        y := extract(year FROM canteiro.contract_today())::INTEGER;
        INSERT INTO canteiro.contract_sequences(tenant_id, year, last) VALUES (NEW.tenant_id, y, 1)
            ON CONFLICT (tenant_id, year) DO UPDATE SET last = canteiro.contract_sequences.last + 1
            RETURNING last INTO n;
        NEW.year := y;
        NEW.sequence := n;
        NEW.code := 'CT-' || lpad(n::text, 5, '0') || '/' || lpad(y::text, 4, '0');
        NEW.created_at := clock_timestamp();
        NEW.updated_at := NEW.created_at;
    ELSE
        IF NEW.tenant_id <> OLD.tenant_id OR NEW.id <> OLD.id OR NEW.code <> OLD.code OR NEW.year <> OLD.year
           OR NEW.sequence <> OLD.sequence OR NEW.created_by <> OLD.created_by OR NEW.created_at <> OLD.created_at THEN
            PERFORM canteiro.contract_refuse('Identidade, código e autoria do contrato são permanentes.');
        END IF;
        IF actor IS NULL OR NEW.updated_by <> actor OR NEW.version <> OLD.version + 1 THEN
            PERFORM canteiro.contract_refuse('Cada mudança do contrato é da pessoa da transação e avança a versão.');
        END IF;
        NEW.updated_at := clock_timestamp();
        IF OLD.state = 'draft' AND NEW.state = 'draft' THEN
            IF NOT canteiro.contract_manager(NEW.id) THEN
                PERFORM canteiro.contract_refuse('Só gestor ativo do contrato, com Gerir contrato vigente, altera o rascunho.');
            END IF;
            IF NEW.submitted_at IS DISTINCT FROM OLD.submitted_at OR NEW.formalized_at IS NOT NULL OR NEW.execution_status IS NOT NULL THEN
                PERFORM canteiro.contract_refuse('Envio e formalização são atos próprios.');
            END IF;
            IF NOT canteiro.contract_choices_fit(NEW.tenant_id, NEW.id, NEW.perspective, NEW.counterparty_id) THEN
                PERFORM canteiro.contract_refuse('Há obra com base em escolha de fornecedor: o contrato é de despesa com o fornecedor escolhido.');
            END IF;
        ELSIF OLD.state = 'draft' AND NEW.state = 'submitted' THEN
            IF NOT canteiro.contract_manager(NEW.id) OR canteiro.contract_cover(NEW) <> canteiro.contract_cover(OLD)
               OR NEW.submitted_by IS DISTINCT FROM actor THEN
                PERFORM canteiro.contract_refuse('Só gestor ativo envia o rascunho para formalização, sem mudar a capa.');
            END IF;
            IF NOT canteiro.contract_ready(NEW.tenant_id, NEW.id) OR NOT canteiro.contract_bases_current(NEW.tenant_id, NEW.id) THEN
                PERFORM canteiro.contract_refuse('O rascunho ainda não está pronto para formalizar. Confira o próximo ato na ficha.');
            END IF;
            NEW.submitted_at := clock_timestamp();
            NEW.return_reason := NULL;
        ELSIF OLD.state = 'submitted' AND NEW.state = 'draft' THEN
            IF canteiro.contract_cover(NEW) <> canteiro.contract_cover(OLD) OR NEW.return_reason IS NULL
               OR NOT (canteiro.contract_manager(NEW.id) OR canteiro.budget_grant(NEW.id, 'formalize_contract')) THEN
                PERFORM canteiro.contract_refuse('Devolver ao rascunho exige gestor ou quem formaliza, com motivo, sem mudar a capa.');
            END IF;
            NEW.submitted_by := NULL;
            NEW.submitted_at := NULL;
        ELSIF OLD.state IN ('draft','submitted') AND NEW.state = 'discarded' THEN
            IF NOT canteiro.contract_manager(NEW.id) OR canteiro.contract_cover(NEW) <> canteiro.contract_cover(OLD) THEN
                PERFORM canteiro.contract_refuse('Só gestor ativo descarta o rascunho, com motivo e sem mudar a capa.');
            END IF;
        ELSIF OLD.state = 'submitted' AND NEW.state = 'formalized' THEN
            holder := canteiro.decision_grant_holder(NEW.tenant_id, NEW.formalization_grant_id, NEW.formalization_grant_version,
                actor, NEW.id, 'formalize_contract');
            SELECT g.max_amount INTO limit_amount FROM canteiro.access_grants g
                WHERE g.tenant_id = NEW.tenant_id AND g.id = NEW.formalization_grant_id;
            SELECT coalesce(array_agg(e.user_id), '{}'::UUID[]) INTO editors FROM canteiro.contract_editors e
                WHERE e.tenant_id = NEW.tenant_id AND e.contract_id = NEW.id;
            editors := editors || ARRAY(SELECT g.user_id FROM canteiro.contract_managers g
                WHERE g.tenant_id = NEW.tenant_id AND g.contract_id = NEW.id)
                || canteiro.contract_choice_people(NEW.tenant_id, NEW.id);
            IF holder IS NULL OR NEW.formalized_by IS DISTINCT FROM actor OR limit_amount IS NULL OR limit_amount < OLD.declared_value
               OR actor = ANY(editors) OR holder = ANY(editors)
               OR actor = ANY(canteiro.delegation_peers(NEW.tenant_id, NEW.id, editors, ARRAY['manage_contract','formalize_contract']))
               OR canteiro.contract_cover(NEW) <> canteiro.contract_cover(OLD) THEN
                PERFORM canteiro.contract_refuse('Formalizar exige Formalizar contrato com alçada para o valor, por pessoa que não editou nem gere o contrato, não propôs nem aprovou a escolha ligada e não tem ligação por delegação com essas pessoas.');
            END IF;
            IF NOT canteiro.contract_ready(NEW.tenant_id, NEW.id) OR NOT canteiro.contract_bases_current(NEW.tenant_id, NEW.id) THEN
                PERFORM canteiro.contract_refuse('O contrato deixou de estar pronto (documento, bases, políticas ou datas). Devolva ao rascunho para corrigir.');
            END IF;
            IF NEW.execution_status IS DISTINCT FROM 'not_started' THEN
                PERFORM canteiro.contract_refuse('O contrato formalizado começa A iniciar.');
            END IF;
            NEW.formalized_at := clock_timestamp();
        ELSIF OLD.state = 'formalized' AND NEW.state = 'formalized' THEN
            IF canteiro.contract_cover(NEW) <> canteiro.contract_cover(OLD)
               OR NEW.formalization_grant_id IS DISTINCT FROM OLD.formalization_grant_id
               OR NEW.formalized_at IS DISTINCT FROM OLD.formalized_at THEN
                PERFORM canteiro.contract_refuse('O contrato formalizado não é editado: as bases originais ficam protegidas; mudança futura usa aditivo ou correção controlada.');
            END IF;
            IF NOT canteiro.contract_manager(NEW.id)
               OR NEW.execution_status IS DISTINCT FROM canteiro.contract_current_status(NEW.tenant_id, NEW.id) THEN
                PERFORM canteiro.contract_refuse('A situação de execução muda só por evento registrado pelo gestor.');
            END IF;
        ELSE
            PERFORM canteiro.contract_refuse('Esta mudança de estado do contrato não é permitida.');
        END IF;
    END IF;
    -- Partes, base percentual e documento escolhido conferidos em toda gravação da capa.
    IF NEW.counterparty_id IS NOT NULL AND (TG_OP = 'INSERT' OR NEW.counterparty_id IS DISTINCT FROM OLD.counterparty_id
        OR NEW.perspective IS DISTINCT FROM OLD.perspective)
       AND NOT canteiro.contract_party_fits(NEW.tenant_id, NEW.counterparty_id, NEW.perspective) THEN
        PERFORM canteiro.contract_refuse('A outra parte precisa estar ativa no cadastro, como cliente na receita ou fornecedor na despesa.');
    END IF;
    IF NEW.fee_base_contract_id IS NOT NULL AND (TG_OP = 'INSERT' OR NEW.fee_base_contract_id IS DISTINCT FROM OLD.fee_base_contract_id)
       AND canteiro.contract_fee_cycle(NEW.tenant_id, NEW.id, NEW.fee_base_contract_id) THEN
        PERFORM canteiro.contract_refuse('O contrato base da remuneração percentual formaria um ciclo de bases.');
    END IF;
    IF NEW.document_id IS NOT NULL AND (TG_OP = 'INSERT' OR NEW.document_version_id IS DISTINCT FROM OLD.document_version_id)
       AND NOT canteiro.contract_document_fits(NEW.tenant_id, NEW.id, NEW.document_id, NEW.document_version_id, NEW.document_sha256) THEN
        PERFORM canteiro.contract_refuse('O instrumento é um documento da categoria Contrato nesta referência, na versão e com o resumo escolhidos.');
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_contract() FROM PUBLIC;
CREATE TRIGGER guard_contract BEFORE INSERT OR UPDATE OR DELETE ON canteiro.contracts
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_contract();

-- Nasce com gestor: conferido no fim da transação que cria o contrato.
CREATE FUNCTION canteiro.contract_has_manager() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM canteiro.contract_managers g WHERE g.tenant_id = NEW.tenant_id
                   AND g.contract_id = NEW.id AND g.inactivated_at IS NULL) THEN
        PERFORM canteiro.contract_refuse('O contrato precisa de ao menos um gestor ativo.');
    END IF;
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION canteiro.contract_has_manager() FROM PUBLIC;
CREATE CONSTRAINT TRIGGER contract_has_manager AFTER INSERT ON canteiro.contracts
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION canteiro.contract_has_manager();

-- Editores: quem criou, quem gravou o rascunho e quem incluiu ou retirou obra.
CREATE FUNCTION canteiro.note_contract_editor() RETURNS trigger LANGUAGE plpgsql SECURITY DEFINER
    SET search_path = pg_catalog AS $$
BEGIN
    IF TG_TABLE_NAME = 'contracts' THEN
        IF TG_OP = 'INSERT' OR (OLD.state = 'draft' AND NEW.state = 'draft') THEN
            INSERT INTO canteiro.contract_editors(tenant_id, contract_id, user_id)
                VALUES (NEW.tenant_id, NEW.id, NEW.updated_by) ON CONFLICT DO NOTHING;
        END IF;
    ELSIF TG_OP = 'DELETE' THEN
        INSERT INTO canteiro.contract_editors(tenant_id, contract_id, user_id)
            VALUES (OLD.tenant_id, OLD.contract_id, canteiro.contract_actor()) ON CONFLICT DO NOTHING;
    ELSE
        INSERT INTO canteiro.contract_editors(tenant_id, contract_id, user_id)
            VALUES (NEW.tenant_id, NEW.contract_id, canteiro.contract_actor()) ON CONFLICT DO NOTHING;
    END IF;
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION canteiro.note_contract_editor() FROM PUBLIC;
CREATE TRIGGER note_contract_editor AFTER INSERT OR UPDATE ON canteiro.contracts
    FOR EACH ROW EXECUTE FUNCTION canteiro.note_contract_editor();

-- Estado e autoria do contrato, lidos com os direitos do dono: o administrador que indica
-- o sucessor não lê a capa.
CREATE FUNCTION canteiro.contract_head(p_tenant UUID, p_contract UUID, OUT state TEXT, OUT created_by UUID)
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT c.state, c.created_by FROM canteiro.contracts c WHERE c.tenant_id = p_tenant AND c.id = p_contract
$$;
REVOKE ALL ON FUNCTION canteiro.contract_head(UUID, UUID) FROM PUBLIC;

-- Gestores (CT-02).
CREATE FUNCTION canteiro.guard_contract_manager() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE actor UUID := canteiro.contract_actor(); c RECORD;
BEGIN
    IF TG_OP = 'DELETE' THEN
        PERFORM canteiro.contract_refuse('Atribuição de gestor não é apagada; é inativada com motivo.');
    END IF;
    SELECT * INTO c FROM canteiro.contract_head(NEW.tenant_id, NEW.contract_id);
    IF c.state IS NULL OR c.state = 'discarded' THEN
        PERFORM canteiro.contract_refuse('O contrato não aceita mudança de gestor.');
    END IF;
    IF TG_OP = 'INSERT' THEN
        IF NEW.added_by IS DISTINCT FROM actor OR NEW.inactivated_at IS NOT NULL THEN
            PERFORM canteiro.contract_refuse('A atribuição de gestor é da pessoa da transação.');
        END IF;
        -- Quem cria vira o primeiro gestor; depois, gestor ativo indica outro. Sem gestor com
        -- Gerir contrato vigente, o administrador indica o sucessor.
        IF NOT (canteiro.contract_manager(NEW.contract_id)
                OR (NEW.user_id = actor AND c.created_by = actor AND NOT EXISTS (SELECT 1 FROM canteiro.contract_managers g
                    WHERE g.tenant_id = NEW.tenant_id AND g.contract_id = NEW.contract_id))
                OR (canteiro.actor_is_admin() AND NOT EXISTS (SELECT 1 FROM canteiro.contract_managers g
                    JOIN canteiro.access_grants a ON a.tenant_id = g.tenant_id AND a.user_id = g.user_id AND a.scope_id = g.contract_id
                    WHERE g.tenant_id = NEW.tenant_id AND g.contract_id = NEW.contract_id AND g.inactivated_at IS NULL
                      AND a.revoked_at IS NULL AND 'manage_contract' = ANY(a.actions) AND a.valid_from <= clock_timestamp()
                      AND (a.valid_until IS NULL OR a.valid_until > clock_timestamp())))) THEN
            PERFORM canteiro.contract_refuse('Indicar gestor exige ser gestor ativo com Gerir contrato.');
        END IF;
        IF NOT EXISTS (SELECT 1 FROM canteiro.access_grants a JOIN canteiro.organization_members m
                ON m.tenant_id = a.tenant_id AND m.user_id = a.user_id
            WHERE a.tenant_id = NEW.tenant_id AND a.user_id = NEW.user_id AND a.scope_id = NEW.contract_id
              AND 'manage_contract' = ANY(a.actions) AND a.revoked_at IS NULL AND a.valid_from <= clock_timestamp()
              AND (a.valid_until IS NULL OR a.valid_until > clock_timestamp()) AND m.active) THEN
            PERFORM canteiro.contract_refuse('O gestor precisa ter Gerir contrato vigente nesta referência.');
        END IF;
        NEW.added_at := clock_timestamp();
        RETURN NEW;
    END IF;
    IF NEW.tenant_id <> OLD.tenant_id OR NEW.contract_id <> OLD.contract_id OR NEW.user_id <> OLD.user_id
       OR NEW.added_by <> OLD.added_by OR NEW.added_at <> OLD.added_at OR OLD.inactivated_at IS NOT NULL
       OR NEW.inactivated_at IS NULL OR NEW.inactivated_by IS DISTINCT FROM actor OR NOT canteiro.contract_manager(NEW.contract_id) THEN
        PERFORM canteiro.contract_refuse('Só gestor ativo inativa outro gestor, uma vez, com motivo.');
    END IF;
    NEW.inactivated_at := clock_timestamp();
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_contract_manager() FROM PUBLIC;
CREATE TRIGGER guard_contract_manager BEFORE INSERT OR UPDATE OR DELETE ON canteiro.contract_managers
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_contract_manager();

-- Sempre resta um gestor: trava o contrato e conta depois de cada inativação, também com
-- duas remoções simultâneas.
CREATE FUNCTION canteiro.contract_keeps_manager() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    PERFORM 1 FROM canteiro.contracts WHERE tenant_id = NEW.tenant_id AND id = NEW.contract_id FOR UPDATE;
    IF NOT EXISTS (SELECT 1 FROM canteiro.contract_managers g WHERE g.tenant_id = NEW.tenant_id
                   AND g.contract_id = NEW.contract_id AND g.inactivated_at IS NULL) THEN
        PERFORM canteiro.contract_refuse('O contrato não fica sem gestor. Indique o substituto na mesma operação.');
    END IF;
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION canteiro.contract_keeps_manager() FROM PUBLIC;
CREATE TRIGGER contract_keeps_manager AFTER UPDATE ON canteiro.contract_managers
    FOR EACH ROW EXECUTE FUNCTION canteiro.contract_keeps_manager();

-- Obras do contrato: só no rascunho, por gestor, com base válida e lida por ele.
CREATE FUNCTION canteiro.guard_contract_work() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE row_value RECORD; c RECORD; amount NUMERIC;
BEGIN
    IF TG_OP = 'UPDATE' THEN
        PERFORM canteiro.contract_refuse('A obra do contrato não muda; retire e inclua de novo no rascunho.');
    END IF;
    row_value := CASE WHEN TG_OP = 'DELETE' THEN OLD ELSE NEW END;
    SELECT * INTO c FROM canteiro.contracts WHERE tenant_id = row_value.tenant_id AND id = row_value.contract_id FOR UPDATE;
    IF NOT FOUND OR c.state <> 'draft' OR NOT canteiro.contract_manager(row_value.contract_id) THEN
        PERFORM canteiro.contract_refuse('Obras e bases do contrato só mudam no rascunho, por gestor ativo.');
    END IF;
    IF TG_OP = 'DELETE' THEN
        RETURN OLD;
    END IF;
    IF NEW.created_by IS DISTINCT FROM canteiro.contract_actor() THEN
        PERFORM canteiro.contract_refuse('A inclusão é da pessoa da transação.');
    END IF;
    -- Obra mãe da referência ou obra com vínculo vigente ao contrato.
    IF NOT EXISTS (SELECT 1 FROM canteiro.access_scopes s WHERE s.tenant_id = NEW.tenant_id AND s.id = NEW.contract_id AND s.parent_id = NEW.work_id)
       AND NOT EXISTS (SELECT 1 FROM canteiro.work_links l WHERE l.tenant_id = NEW.tenant_id AND l.work_id = NEW.work_id
                       AND l.kind = 'contract' AND l.target_id = NEW.contract_id AND l.ended_at IS NULL) THEN
        PERFORM canteiro.contract_refuse('A obra precisa ser a obra do contrato ou estar vinculada a ele.');
    END IF;
    IF NOT EXISTS (SELECT 1 FROM canteiro.access_scopes s WHERE s.tenant_id = NEW.tenant_id AND s.id = NEW.budget_id
                   AND s.kind = 'budget' AND s.parent_id = NEW.contract_id) THEN
        PERFORM canteiro.contract_refuse('O orçamento da base pertence a este contrato.');
    END IF;
    IF (NEW.base_kind = 'budget_revision' AND NOT (canteiro.budget_grant(NEW.budget_id, 'view') OR canteiro.budget_grant(NEW.budget_id, 'edit_budget')))
       OR (NEW.base_kind = 'supplier_choice' AND NOT canteiro.quotation_reader(NEW.budget_id)) THEN
        PERFORM canteiro.contract_refuse('Para usar a base, consulte o orçamento (revisão aprovada) ou conduza ou aprove a cotação (escolha de fornecedor).');
    END IF;
    amount := canteiro.contract_base_amount(NEW.tenant_id, NEW.base_kind, NEW.base_id, NEW.budget_id, NEW.work_id);
    IF amount IS NULL OR amount <> NEW.base_amount THEN
        PERFORM canteiro.contract_refuse('A base precisa ser revisão aprovada ou escolha de fornecedor aprovada com o escopo atual, da mesma obra, com o valor atual.');
    END IF;
    IF NEW.base_kind = 'supplier_choice' THEN
        IF c.perspective <> 'expense' OR c.counterparty_id IS DISTINCT FROM canteiro.contract_choice_party(NEW.tenant_id, NEW.base_id) THEN
            PERFORM canteiro.contract_refuse('A escolha de fornecedor serve a contrato de despesa com o fornecedor escolhido como outra parte.');
        END IF;
        -- Uma escolha liga um só contrato vivo.
        PERFORM pg_advisory_xact_lock(hashtextextended('contract_choice:' || NEW.base_id::text, 0));
        IF EXISTS (SELECT 1 FROM canteiro.contract_works w JOIN canteiro.contracts o ON o.tenant_id = w.tenant_id AND o.id = w.contract_id
                   WHERE w.tenant_id = NEW.tenant_id AND w.base_id = NEW.base_id AND w.id <> NEW.id AND o.state <> 'discarded') THEN
            PERFORM canteiro.contract_refuse('Esta escolha de fornecedor já é base de outro contrato.');
        END IF;
    END IF;
    NEW.created_at := clock_timestamp();
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_contract_work() FROM PUBLIC;
CREATE TRIGGER guard_contract_work BEFORE INSERT OR UPDATE OR DELETE ON canteiro.contract_works
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_contract_work();
CREATE TRIGGER note_contract_work_editor AFTER INSERT OR DELETE ON canteiro.contract_works
    FOR EACH ROW EXECUTE FUNCTION canteiro.note_contract_editor();

-- 8. Eventos de situação (CT-03).
CREATE FUNCTION canteiro.guard_contract_status_event() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE c RECORD; last_event RECORD; target RECORD; cur_state TEXT; next_sequence INTEGER;
BEGIN
    IF TG_OP <> 'INSERT' THEN
        PERFORM canteiro.contract_refuse('Eventos de situação são anexados e nunca alterados nem apagados.');
    END IF;
    SELECT * INTO c FROM canteiro.contracts WHERE tenant_id = NEW.tenant_id AND id = NEW.contract_id FOR UPDATE;
    IF NOT FOUND OR c.state <> 'formalized' THEN
        PERFORM canteiro.contract_refuse('Só contrato formalizado recebe eventos de situação; rascunho não autoriza execução.');
    END IF;
    IF NEW.actor_id IS DISTINCT FROM canteiro.contract_actor() OR NOT canteiro.contract_manager(NEW.contract_id) THEN
        PERFORM canteiro.contract_refuse('Só gestor ativo do contrato, com Gerir contrato vigente, registra eventos.');
    END IF;
    SELECT coalesce(max(e.sequence), 0) + 1 INTO next_sequence FROM canteiro.contract_status_events e
        WHERE e.tenant_id = NEW.tenant_id AND e.contract_id = NEW.contract_id;
    IF NEW.sequence <> next_sequence THEN
        PERFORM canteiro.contract_refuse('O evento segue a sequência do contrato.');
    END IF;
    IF NEW.effective_on > canteiro.contract_today() THEN
        PERFORM canteiro.contract_refuse('A data eficaz do evento não pode estar no futuro.');
    END IF;
    IF NEW.kind = 'correction' THEN
        SELECT * INTO target FROM canteiro.contract_status_events e WHERE e.tenant_id = NEW.tenant_id AND e.id = NEW.corrects_id;
        IF NOT FOUND OR target.contract_id <> NEW.contract_id OR target.kind <> 'normal'
           OR NEW.from_state <> target.from_state OR NEW.to_state <> target.to_state THEN
            PERFORM canteiro.contract_refuse('A correção aponta um evento normal do mesmo contrato e conserva as situações dele.');
        END IF;
    ELSE
        cur_state := canteiro.contract_current_status(NEW.tenant_id, NEW.contract_id);
        SELECT * INTO last_event FROM canteiro.contract_status_events e WHERE e.tenant_id = NEW.tenant_id
            AND e.contract_id = NEW.contract_id AND e.kind = 'normal' ORDER BY e.sequence DESC LIMIT 1;
        IF NEW.from_state <> cur_state OR cur_state IS DISTINCT FROM c.execution_status THEN
            PERFORM canteiro.contract_refuse('O evento parte da situação atual do contrato.');
        END IF;
        IF NEW.effective_on < c.valid_from OR NEW.effective_on > c.valid_to THEN
            PERFORM canteiro.contract_refuse('A data do evento fica fora da vigência; fora dela, só por correção justificada.');
        END IF;
        IF NEW.to_state = 'administrative_pending' THEN
            IF cur_state = 'closed' OR NEW.resume_to IS DISTINCT FROM (CASE WHEN cur_state = 'administrative_pending'
                   THEN last_event.resume_to ELSE cur_state END) THEN
                PERFORM canteiro.contract_refuse('A pendência guarda a situação a que volta.');
            END IF;
        ELSIF cur_state = 'administrative_pending' THEN
            IF NEW.to_state IS DISTINCT FROM last_event.resume_to THEN
                PERFORM canteiro.contract_refuse('Encerrar a pendência volta à situação anterior a ela.');
            END IF;
        ELSIF NEW.to_state = cur_state THEN
            PERFORM canteiro.contract_refuse('A situação já é esta. Só a pendência administrativa se repete.');
        ELSE
            PERFORM canteiro.contract_refuse('Esta situação decorre de registro próprio, em etapa posterior.');
        END IF;
    END IF;
    NEW.recorded_at := clock_timestamp();
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_contract_status_event() FROM PUBLIC;
CREATE TRIGGER guard_contract_status_event BEFORE INSERT OR UPDATE OR DELETE ON canteiro.contract_status_events
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_contract_status_event();
CREATE TRIGGER contract_editors_history BEFORE UPDATE OR DELETE ON canteiro.contract_editors
    FOR EACH ROW EXECUTE FUNCTION canteiro.reject_history_change();

DO $$
DECLARE t TEXT;
BEGIN
    FOREACH t IN ARRAY ARRAY['contract_sequences','contracts','contract_managers','contract_works','contract_editors','contract_status_events'] LOOP
        EXECUTE format('ALTER TABLE canteiro.%I ENABLE ROW LEVEL SECURITY', t);
        EXECUTE format('ALTER TABLE canteiro.%I FORCE ROW LEVEL SECURITY', t);
        EXECUTE format('CREATE POLICY tenant_isolation ON canteiro.%I USING (tenant_id = NULLIF(current_setting(''canteiro.tenant_id'', true), '''')::UUID) WITH CHECK (tenant_id = NULLIF(current_setting(''canteiro.tenant_id'', true), '''')::UUID)', t);
        EXECUTE format('REVOKE ALL ON canteiro.%I FROM PUBLIC', t);
        EXECUTE format('CREATE TRIGGER %I BEFORE TRUNCATE ON canteiro.%I FOR EACH STATEMENT EXECUTE FUNCTION canteiro.reject_history_change()', t || '_no_truncate', t);
    END LOOP;
END $$;

-- 3. Leitura só com Consultar na referência exata do contrato.
CREATE POLICY contract_reader ON canteiro.contracts AS RESTRICTIVE FOR SELECT
    USING (canteiro.owner_context() OR canteiro.budget_grant(id, 'view'));
CREATE POLICY contract_reader ON canteiro.contract_managers AS RESTRICTIVE FOR SELECT
    USING (canteiro.owner_context() OR canteiro.budget_grant(contract_id, 'view'));
CREATE POLICY contract_reader ON canteiro.contract_works AS RESTRICTIVE FOR SELECT
    USING (canteiro.owner_context() OR canteiro.budget_grant(contract_id, 'view'));
CREATE POLICY contract_reader ON canteiro.contract_editors AS RESTRICTIVE FOR SELECT
    USING (canteiro.owner_context() OR canteiro.budget_grant(contract_id, 'view'));
CREATE POLICY contract_reader ON canteiro.contract_status_events AS RESTRICTIVE FOR SELECT
    USING (canteiro.owner_context() OR canteiro.budget_grant(contract_id, 'view'));
-- Trilha dos contratos: quem consulta o contrato, o próprio autor e os processos internos.
CREATE POLICY contract_reader ON canteiro.audit_events AS RESTRICTIVE FOR SELECT
    USING (action NOT LIKE 'contract\_%' OR canteiro.owner_context() OR canteiro.contract_actor() IS NULL
           OR actor_id = canteiro.contract_actor() OR (scope_id IS NOT NULL AND canteiro.budget_grant(scope_id, 'view')));

-- Caixa de pendências: contrato aguardando formalização.
ALTER TABLE canteiro.inbox_items DROP CONSTRAINT inbox_items_source_type_check;
ALTER TABLE canteiro.inbox_items ADD CONSTRAINT inbox_items_source_type_check
    CHECK (source_type IN ('technical_exception', 'technical_record', 'invitation', 'budget_revision', 'quotation_decision', 'contract'));
ALTER TABLE canteiro.inbox_items DROP CONSTRAINT inbox_items_required_action_check;
ALTER TABLE canteiro.inbox_items ADD CONSTRAINT inbox_items_required_action_check
    CHECK (required_action IS NULL OR required_action IN ('manage_technical', 'approve_technical_exception', 'approve_budget', 'approve_supplier_selection', 'formalize_contract'));
