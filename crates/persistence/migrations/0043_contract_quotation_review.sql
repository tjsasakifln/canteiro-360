-- Revisões independentes da correção da issue 22 (cotações) e da issue 23 (contratos).
-- Decisões 0020 e 0021. Nenhuma migração anterior é editada; as funções mudam aqui.
--
-- Cotações:
-- I-1. Antes do prazo, só encerra quando cada convidado enviou pelo sistema ou declinou:
--      proposta registrada por quem conduz não conta como resposta do convidado.
-- m1.  Abertura e encerramento gravam o relógio do banco, não o valor enviado.
-- I-2. Quem registrou proposta recebida fora do sistema não aprova a escolha.
-- I-3. A recusa de administração e de permissões de cadastros acaba quando a cotação sai
--      do recebimento (encerrada, cancelada ou substituída) ou o convite é retirado ou
--      declinado.
-- I-4. Escolha aprovada só é anulada por nova rodada com escopo diferente do aprovado.
--
-- Contratos:
-- I1.  As funções com direitos do dono deixam de ser executáveis pelo papel de execução ou
--      conferem, pela pessoa da transação, a empresa e o vínculo no contrato. A leitura do
--      orçamento com os direitos do dono vale só dentro das funções marcadas.
-- I2.  Formalização: cada condição com recusa própria (vínculo, alçada, participação,
--      delegação, capa); alçada também da origem da delegação (M5); quem registrou a
--      assinatura do instrumento não formaliza (M2).
-- I3.  Base de contrato formalizado: a revisão não é desaprovada e a escolha não é anulada;
--      a formalização trava as bases contra a corrida.
-- I7.  Código do contrato: a sequência só muda pela guarda do contrato, com recusa clara no
--      limite anual.
-- M4.  No rascunho, motivo de devolução e autoria do envio não mudam por instrução direta.

-- ---------------------------------------------------------------------------------------
-- Leitura do orçamento com os direitos do dono, só enquanto uma função do dono liga a
-- marca (e a desliga ao sair). A marca não é segredo: ligada pela própria sessão, só tem
-- efeito dentro de função do dono, e as que leem orçamento conferem quem chama.
CREATE FUNCTION canteiro.owner_reads_budget() RETURNS boolean LANGUAGE sql STABLE
    SET search_path = pg_catalog AS $$
    SELECT canteiro.owner_context() AND current_setting('canteiro.owner_reads_budget', true) = 'on'
$$;
REVOKE ALL ON FUNCTION canteiro.owner_reads_budget() FROM PUBLIC;

DROP POLICY budget_reader ON canteiro.budgets;
CREATE POLICY budget_reader ON canteiro.budgets AS RESTRICTIVE FOR SELECT
    USING (canteiro.owner_reads_budget() OR canteiro.actor_is_admin() OR canteiro.budget_grant(id, 'view')
           OR canteiro.budget_grant(id, 'edit_budget') OR canteiro.budget_grant(id, 'review_budget')
           OR canteiro.budget_grant(id, 'approve_budget'));
DROP POLICY budget_reader ON canteiro.budget_revisions;
CREATE POLICY budget_reader ON canteiro.budget_revisions AS RESTRICTIVE FOR SELECT
    USING (canteiro.owner_reads_budget() OR canteiro.actor_is_admin() OR canteiro.budget_grant(budget_id, 'view')
           OR canteiro.budget_grant(budget_id, 'edit_budget') OR canteiro.budget_grant(budget_id, 'review_budget')
           OR canteiro.budget_grant(budget_id, 'approve_budget'));

-- ---------------------------------------------------------------------------------------
-- Cotações.

-- I-1: convite ativo sem proposta vigente enviada pelo próprio fornecedor conta como sem
-- resposta, ainda que quem conduz tenha registrado proposta recebida.
CREATE OR REPLACE FUNCTION canteiro.quotation_unanswered(p_tenant UUID, p_request UUID) RETURNS boolean
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT EXISTS (SELECT 1 FROM canteiro.quotation_invitations i
        JOIN canteiro.quotation_requests q ON q.tenant_id = i.tenant_id AND q.id = i.request_id
        WHERE i.tenant_id = p_tenant AND i.request_id = p_request
          AND ((i.state = 'invited' AND NOT EXISTS (SELECT 1 FROM canteiro.quotation_proposals x
                    WHERE x.tenant_id = i.tenant_id AND x.invitation_id = i.id AND x.state = 'submitted'
                      AND x.source = 'supplier'))
               OR (i.state = 'withdrawn' AND q.opened_at IS NOT NULL AND i.updated_at >= q.opened_at)))
$$;

-- I-2: quem registrou proposta recebida fora do sistema também está envolvido (lido pela
-- lista sem conteúdo, que só responde a quem conduz ou aprova).
CREATE OR REPLACE FUNCTION canteiro.quotation_involved(p_tenant UUID, p_request UUID, p_proposer UUID) RETURNS UUID[]
    LANGUAGE sql STABLE SET search_path = pg_catalog AS $$
    SELECT coalesce(array_agg(DISTINCT u) FILTER (WHERE u IS NOT NULL), '{}'::UUID[]) FROM (
        SELECT p_proposer AS u
        UNION SELECT q.created_by FROM canteiro.quotation_requests q WHERE q.tenant_id = p_tenant AND q.id = p_request
        UNION SELECT q.comparison_by FROM canteiro.quotation_requests q WHERE q.tenant_id = p_tenant AND q.id = p_request
        UNION SELECT e.created_by FROM canteiro.quotation_equalizations e WHERE e.tenant_id = p_tenant AND e.request_id = p_request
        UNION SELECT r.submitted_by FROM canteiro.quotation_receipts(p_request) r WHERE r.source = 'buyer'
    ) x
$$;

-- I-3: a restrição na empresa inteira vale enquanto a cotação recebe propostas e o convite
-- está ativo. A restrição no próprio orçamento (vínculo e gestão) continua até a cotação
-- ser cancelada ou substituída, porque a escolha ainda é decidida depois do encerramento.
CREATE OR REPLACE FUNCTION canteiro.quotation_responder_live(p_tenant UUID, p_user UUID) RETURNS boolean
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT EXISTS (SELECT 1 FROM canteiro.quotation_invitations i
        JOIN canteiro.quotation_requests q ON q.tenant_id = i.tenant_id AND q.id = i.request_id
        WHERE i.tenant_id = p_tenant AND i.responder_id = p_user
          AND i.state = 'invited' AND q.state IN ('draft','open'))
$$;

-- Revisão 023, I1: a conferência de gestão do orçamento, escrita na 0041, só valia quando a
-- leitura do orçamento estava aberta ao dono. Fica valendo, marcada, e com teste.
CREATE OR REPLACE FUNCTION canteiro.quotation_supplier_ok(p_budget UUID) RETURNS boolean
    LANGUAGE plpgsql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE prev TEXT := current_setting('canteiro.owner_reads_budget', true); ok boolean;
BEGIN
    PERFORM set_config('canteiro.owner_reads_budget', 'on', true);
    ok := canteiro.quotation_actor() IS NOT NULL
       AND EXISTS (SELECT 1 FROM canteiro.organization_members m
            WHERE m.tenant_id = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID
              AND m.user_id = canteiro.quotation_actor() AND m.active AND m.role = 'member'
              AND (m.valid_until IS NULL OR m.valid_until > clock_timestamp()))
       AND NOT EXISTS (SELECT 1 FROM canteiro.access_grants g
            WHERE g.tenant_id = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID
              AND g.scope_id = p_budget AND g.user_id = canteiro.quotation_actor() AND g.revoked_at IS NULL)
       AND NOT EXISTS (SELECT 1 FROM canteiro.budget_managers g
            WHERE g.tenant_id = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID
              AND g.budget_id = p_budget AND g.user_id = canteiro.quotation_actor() AND g.inactivated_at IS NULL)
       AND NOT EXISTS (SELECT 1 FROM canteiro.organization_capabilities c
            WHERE c.tenant_id = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID
              AND c.user_id = canteiro.quotation_actor() AND c.revoked_at IS NULL);
    PERFORM set_config('canteiro.owner_reads_budget', coalesce(prev, ''), true);
    RETURN ok;
END $$;

-- Revisão 022-fix m7: a promoção trava o membro; o convite trava o membro em modo
-- compartilhado; duas transações diretas não passam juntas.
CREATE FUNCTION canteiro.lock_quotation_responder() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    IF TG_TABLE_NAME = 'quotation_invitations' THEN
        PERFORM 1 FROM canteiro.organization_members m WHERE m.tenant_id = NEW.tenant_id AND m.user_id = NEW.responder_id FOR SHARE;
    ELSE
        PERFORM 1 FROM canteiro.organization_members m WHERE m.tenant_id = NEW.tenant_id AND m.user_id = NEW.user_id FOR UPDATE;
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.lock_quotation_responder() FROM PUBLIC;
CREATE TRIGGER a_lock_quotation_responder BEFORE INSERT ON canteiro.quotation_invitations
    FOR EACH ROW EXECUTE FUNCTION canteiro.lock_quotation_responder();
CREATE TRIGGER a_lock_quotation_responder BEFORE INSERT OR UPDATE ON canteiro.organization_capabilities
    FOR EACH ROW EXECUTE FUNCTION canteiro.lock_quotation_responder();

-- m1 e mesma regra de encerramento: datas pelo relógio do banco.
CREATE OR REPLACE FUNCTION canteiro.guard_quotation_request() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE actor UUID := canteiro.quotation_actor(); r canteiro.budget_revisions; p canteiro.quotation_requests;
BEGIN
    IF TG_OP = 'DELETE' THEN
        PERFORM canteiro.quotation_refuse('Solicitação de cotação não é apagada; cancele com motivo.');
    END IF;
    IF actor IS NULL OR NEW.updated_by IS DISTINCT FROM actor THEN
        PERFORM canteiro.quotation_refuse('A solicitação é gravada em nome de quem age.');
    END IF;
    IF TG_OP = 'INSERT' THEN
        IF NEW.created_by <> actor OR NEW.state <> 'draft' OR NEW.version <> 1 OR NEW.comparison_hash IS NOT NULL
           OR NEW.opened_at IS NOT NULL OR NEW.closed_at IS NOT NULL
           OR NOT canteiro.quotation_manager(NEW.budget_id, NULL) THEN
            PERFORM canteiro.quotation_refuse('Criar cotação exige Conduzir cotação neste orçamento e começa em preparação.');
        END IF;
        SELECT * INTO r FROM canteiro.budget_revisions
            WHERE tenant_id = NEW.tenant_id AND id = NEW.revision_id FOR SHARE;
        IF r.id IS NULL OR r.budget_id <> NEW.budget_id OR r.variation_id <> NEW.variation_id
           OR r.state NOT IN ('finalized','approved') OR r.sequence <> NEW.revision_sequence
           OR NEW.scope_hash <> canteiro.quotation_scope_hash(NEW.tenant_id, NEW.revision_id) THEN
            PERFORM canteiro.quotation_refuse('A cotação parte de revisão finalizada ou aprovada deste orçamento, com o resumo do escopo atual.');
        END IF;
        IF NEW.previous_id IS NOT NULL THEN
            SELECT * INTO p FROM canteiro.quotation_requests
                WHERE tenant_id = NEW.tenant_id AND id = NEW.previous_id FOR UPDATE;
            IF p.id IS NULL OR p.budget_id <> NEW.budget_id OR p.variation_id <> NEW.variation_id
               OR p.state NOT IN ('open','closed') OR NEW.round <> p.round + 1
               OR NEW.revision_sequence < p.revision_sequence THEN
                PERFORM canteiro.quotation_refuse('Nova rodada parte de cotação aberta ou em análise da mesma variação, com revisão igual ou mais nova.');
            END IF;
        END IF;
        RETURN NEW;
    END IF;
    IF NEW.tenant_id <> OLD.tenant_id OR NEW.id <> OLD.id OR NEW.budget_id <> OLD.budget_id
       OR NEW.variation_id <> OLD.variation_id OR NEW.revision_id <> OLD.revision_id
       OR NEW.revision_sequence <> OLD.revision_sequence OR NEW.scope_hash <> OLD.scope_hash
       OR NEW.round <> OLD.round OR NEW.previous_id IS DISTINCT FROM OLD.previous_id
       OR NEW.round_reason IS DISTINCT FROM OLD.round_reason
       OR NEW.created_by <> OLD.created_by OR NEW.created_at <> OLD.created_at
       OR NEW.version <> OLD.version + 1 THEN
        PERFORM canteiro.quotation_refuse('A solicitação só muda pelos atos previstos, na versão seguinte.');
    END IF;
    IF NOT canteiro.quotation_manager(NEW.budget_id, NEW.id) THEN
        PERFORM canteiro.quotation_refuse('Alterar a cotação exige Conduzir cotação neste orçamento, sem responder por fornecedor nela.');
    END IF;
    IF (NEW.opened_at IS DISTINCT FROM OLD.opened_at AND NOT (OLD.state = 'draft' AND NEW.state = 'open'))
       OR (NEW.closed_at IS DISTINCT FROM OLD.closed_at AND NOT (OLD.state = 'open' AND NEW.state = 'closed')) THEN
        PERFORM canteiro.quotation_refuse('Abertura e encerramento só são gravados ao abrir e ao encerrar o recebimento.');
    END IF;
    IF OLD.state <> 'draft' AND (NEW.title <> OLD.title OR NEW.criteria <> OLD.criteria
       OR NEW.requested_days IS DISTINCT FROM OLD.requested_days OR NEW.hide_internal_prices <> OLD.hide_internal_prices) THEN
        PERFORM canteiro.quotation_refuse('Título, condições, prazo pedido e preços internos só mudam em preparação.');
    END IF;
    IF NEW.comparison_hash IS DISTINCT FROM OLD.comparison_hash AND (OLD.comparison_hash IS NOT NULL OR NEW.state <> 'closed'
       OR OLD.state <> 'closed' OR NEW.comparison_by <> actor OR canteiro.quotation_stale(NEW.tenant_id, NEW.id)) THEN
        PERFORM canteiro.quotation_refuse('A comparação é confirmada uma vez, em análise, por quem conduz, com o escopo atual.');
    END IF;
    IF OLD.state = 'draft' AND NEW.state = 'open' THEN
        IF NEW.deadline_at <= clock_timestamp() + interval '1 minute' OR NEW.opened_at IS NULL
           OR NOT EXISTS (SELECT 1 FROM canteiro.quotation_items i WHERE i.tenant_id = NEW.tenant_id AND i.request_id = NEW.id)
           OR NOT EXISTS (SELECT 1 FROM canteiro.quotation_invitations i WHERE i.tenant_id = NEW.tenant_id AND i.request_id = NEW.id AND i.state = 'invited') THEN
            PERFORM canteiro.quotation_refuse('Abrir exige prazo futuro, ao menos um item e um fornecedor convidado.');
        END IF;
        NEW.opened_at := clock_timestamp();
    ELSIF OLD.state = 'open' AND NEW.state = 'open' THEN
        IF NEW.deadline_at IS DISTINCT FROM OLD.deadline_at AND NEW.deadline_at <= greatest(OLD.deadline_at, clock_timestamp()) THEN
            PERFORM canteiro.quotation_refuse('A prorrogação só aumenta o prazo e vale para todos os convidados.');
        END IF;
    ELSIF OLD.state = 'open' AND NEW.state = 'closed' THEN
        IF NEW.deadline_at <> OLD.deadline_at OR NEW.closed_at IS NULL
           OR (clock_timestamp() < OLD.deadline_at AND canteiro.quotation_unanswered(NEW.tenant_id, NEW.id)) THEN
            PERFORM canteiro.quotation_refuse('Antes do prazo, só se encerra quando todos os convidados enviaram pelo sistema ou declinaram.');
        END IF;
        NEW.closed_at := clock_timestamp();
    ELSIF NEW.state = 'superseded' THEN
        IF OLD.state NOT IN ('open','closed') OR NOT EXISTS (SELECT 1 FROM canteiro.quotation_requests n
            WHERE n.tenant_id = NEW.tenant_id AND n.previous_id = NEW.id) THEN
            PERFORM canteiro.quotation_refuse('A cotação só é substituída pela nova rodada.');
        END IF;
    ELSIF NEW.state = 'cancelled' THEN
        IF OLD.state NOT IN ('draft','open','closed') OR EXISTS (SELECT 1 FROM canteiro.quotation_decisions d
            WHERE d.tenant_id = NEW.tenant_id AND d.request_id = NEW.id AND d.state IN ('pending','approved')) THEN
            PERFORM canteiro.quotation_refuse('Cotação com escolha pendente ou aprovada não é cancelada.');
        END IF;
    ELSIF NOT (OLD.state = NEW.state AND OLD.state IN ('draft','closed')) THEN
        PERFORM canteiro.quotation_refuse('Esta mudança de situação da cotação não é permitida.');
    END IF;
    IF NEW.deadline_at IS DISTINCT FROM OLD.deadline_at AND NOT (NEW.state = 'open') THEN
        PERFORM canteiro.quotation_refuse('O prazo só muda ao abrir ou prorrogar.');
    END IF;
    NEW.updated_at := clock_timestamp();
    RETURN NEW;
END $$;

-- I-4: a escolha aprovada só cai pela nova rodada que parte de escopo diferente do
-- aprovado (duplicar a revisão sem mudança não basta).
CREATE OR REPLACE FUNCTION canteiro.guard_quotation_decision() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE actor UUID := canteiro.quotation_actor(); q canteiro.quotation_requests; p canteiro.quotation_proposals;
        holder UUID; involved UUID[]; active_invitation boolean;
BEGIN
    IF TG_OP = 'DELETE' THEN
        PERFORM canteiro.quotation_refuse('Decisão de escolha não é apagada.');
    END IF;
    SELECT * INTO q FROM canteiro.quotation_requests WHERE tenant_id = NEW.tenant_id AND id = NEW.request_id FOR SHARE;
    SELECT * INTO p FROM canteiro.quotation_proposals WHERE tenant_id = NEW.tenant_id AND id = NEW.proposal_id;
    IF actor IS NULL OR q.id IS NULL OR p.request_id IS DISTINCT FROM q.id OR NEW.budget_id <> q.budget_id THEN
        PERFORM canteiro.quotation_refuse('A decisão é desta cotação, em nome de quem age.');
    END IF;
    active_invitation := EXISTS (SELECT 1 FROM canteiro.quotation_invitations i WHERE i.tenant_id = p.tenant_id
                                 AND i.id = p.invitation_id AND i.state = 'invited');
    IF TG_OP = 'INSERT' THEN
        IF NEW.state <> 'pending' OR NEW.proposed_by <> actor OR NEW.version <> 1 OR q.state <> 'closed'
           OR q.comparison_hash IS DISTINCT FROM NEW.comparison_hash OR p.state <> 'submitted' OR NOT active_invitation
           OR NOT canteiro.quotation_manager(q.budget_id, q.id) OR canteiro.quotation_stale(q.tenant_id, q.id)
           OR canteiro.quotation_equalized_total(p.tenant_id, p.id) IS DISTINCT FROM NEW.amount
           OR p.valid_until < canteiro.quotation_today() THEN
            PERFORM canteiro.quotation_refuse('Propor a escolha exige Conduzir cotação, comparação confirmada com o escopo atual, proposta vigente de convite ativo, completa ou equalizada e válida.');
        END IF;
        NEW.proposed_at := clock_timestamp();
        RETURN NEW;
    END IF;
    IF (NEW.id, NEW.request_id, NEW.budget_id, NEW.proposal_id, NEW.comparison_hash, NEW.amount, NEW.criteria, NEW.reasons,
        NEW.not_lowest_reason, NEW.single_reason, NEW.proposed_by, NEW.proposed_at)
       IS DISTINCT FROM (OLD.id, OLD.request_id, OLD.budget_id, OLD.proposal_id, OLD.comparison_hash, OLD.amount, OLD.criteria, OLD.reasons,
        OLD.not_lowest_reason, OLD.single_reason, OLD.proposed_by, OLD.proposed_at)
       OR NEW.version <> OLD.version + 1 OR NEW.decided_by IS DISTINCT FROM actor THEN
        PERFORM canteiro.quotation_refuse('A decisão só muda de situação, na versão seguinte, em nome de quem decide.');
    END IF;
    IF OLD.state = 'pending' AND NEW.state IN ('approved','rejected') THEN
        involved := canteiro.quotation_involved(NEW.tenant_id, q.id, OLD.proposed_by);
        holder := CASE WHEN NEW.state = 'approved' THEN canteiro.quotation_authority(NEW.tenant_id, NEW.decision_grant_id,
                      NEW.decision_grant_version, actor, NEW.budget_id, NEW.amount) END;
        IF actor = ANY(involved) OR canteiro.quotation_responder(q.id) OR q.state <> 'closed'
           OR NOT canteiro.budget_grant(q.budget_id, 'approve_supplier_selection')
           OR actor = ANY(canteiro.delegation_peers(NEW.tenant_id, NEW.budget_id, involved,
                          ARRAY['manage_quotation','approve_supplier_selection']))
           OR (NEW.state = 'approved' AND (holder IS NULL OR holder = ANY(involved)
               OR canteiro.quotation_stale(q.tenant_id, q.id) OR p.valid_until < canteiro.quotation_today()
               OR p.state <> 'submitted' OR NOT active_invitation)) THEN
            PERFORM canteiro.quotation_refuse('Aprovar ou recusar a escolha exige Aprovar escolha de fornecedor com alçada para o total, por outra pessoa que não criou a cotação, não equalizou, não confirmou a comparação, não propôs nem registrou proposta recebida, sem ligação por delegação com elas, com o escopo atual e a proposta válida.');
        END IF;
    ELSIF OLD.state IN ('pending','approved') AND NEW.state = 'invalidated' THEN
        IF NOT canteiro.quotation_manager(q.budget_id, q.id) OR NOT EXISTS (SELECT 1 FROM canteiro.quotation_requests n
            WHERE n.tenant_id = q.tenant_id AND n.previous_id = q.id)
           OR (OLD.state = 'approved' AND (NOT canteiro.quotation_stale(q.tenant_id, q.id)
               OR NOT EXISTS (SELECT 1 FROM canteiro.quotation_requests n WHERE n.tenant_id = q.tenant_id
                              AND n.previous_id = q.id AND n.scope_hash <> q.scope_hash))) THEN
            PERFORM canteiro.quotation_refuse('A escolha só é anulada pela nova rodada, por quem conduz; a escolha aprovada, só quando a nova rodada parte de escopo diferente do aprovado.');
        END IF;
    ELSE
        PERFORM canteiro.quotation_refuse('Esta mudança de decisão não é permitida.');
    END IF;
    NEW.decided_at := clock_timestamp();
    RETURN NEW;
END $$;

-- ---------------------------------------------------------------------------------------
-- Contratos.

-- Pessoa da transação com vínculo no contrato (Consultar, Gerir ou Formalizar), na empresa
-- da sessão.
CREATE FUNCTION canteiro.contract_caller(p_tenant UUID, p_contract UUID) RETURNS boolean LANGUAGE sql STABLE
    SET search_path = pg_catalog AS $$
    SELECT canteiro.contract_actor() IS NOT NULL
       AND p_tenant = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID
       AND (canteiro.budget_grant(p_contract, 'view') OR canteiro.budget_grant(p_contract, 'manage_contract')
            OR canteiro.budget_grant(p_contract, 'formalize_contract'))
$$;
REVOKE ALL ON FUNCTION canteiro.contract_caller(UUID, UUID) FROM PUBLIC;

-- Quem age no contrato: gestor ativo ou quem tem Formalizar contrato, na empresa da sessão.
CREATE FUNCTION canteiro.contract_actor_on(p_tenant UUID, p_contract UUID) RETURNS boolean LANGUAGE sql STABLE
    SET search_path = pg_catalog AS $$
    SELECT canteiro.contract_actor() IS NOT NULL
       AND p_tenant = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID
       AND (canteiro.contract_manager(p_contract) OR canteiro.budget_grant(p_contract, 'formalize_contract'))
$$;
REVOKE ALL ON FUNCTION canteiro.contract_actor_on(UUID, UUID) FROM PUBLIC;

-- Valor da base, sem conferência de quem chama: só para as funções e guardas do contrato.
CREATE FUNCTION canteiro.contract_base_value(p_tenant UUID, p_kind TEXT, p_base UUID, p_budget UUID, p_work UUID)
    RETURNS NUMERIC LANGUAGE plpgsql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE prev TEXT := current_setting('canteiro.owner_reads_budget', true); v NUMERIC;
BEGIN
    PERFORM set_config('canteiro.owner_reads_budget', 'on', true);
    v := CASE p_kind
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
    END;
    PERFORM set_config('canteiro.owner_reads_budget', coalesce(prev, ''), true);
    RETURN v;
END $$;
REVOKE ALL ON FUNCTION canteiro.contract_base_value(UUID, TEXT, UUID, UUID, UUID) FROM PUBLIC;

-- A função antiga passa a usar a interna e deixa de ser executável pelo papel de execução
-- (migration.rs retira o privilégio).
CREATE OR REPLACE FUNCTION canteiro.contract_base_amount(p_tenant UUID, p_kind TEXT, p_base UUID, p_budget UUID, p_work UUID)
    RETURNS NUMERIC LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT canteiro.contract_base_value(p_tenant, p_kind, p_base, p_budget, p_work)
$$;

CREATE OR REPLACE FUNCTION canteiro.contract_bases_current(p_tenant UUID, p_contract UUID) RETURNS boolean LANGUAGE sql STABLE
    SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT NOT EXISTS (
        SELECT 1 FROM canteiro.contract_works w
        WHERE w.tenant_id = p_tenant AND w.contract_id = p_contract
          AND canteiro.contract_base_value(w.tenant_id, w.base_kind, w.base_id, w.budget_id, w.work_id) IS DISTINCT FROM w.base_amount)
$$;

-- Bases que o gestor ativo pode usar: revisão aprovada de orçamento que ele consulta ou
-- edita; escolha aprovada de cotação que ele conduz ou aprova.
CREATE OR REPLACE FUNCTION canteiro.contract_base_options(p_tenant UUID, p_contract UUID)
    RETURNS TABLE(budget_id UUID, work_id UUID, base_kind TEXT, base_id UUID, amount NUMERIC, ordinal INTEGER)
    LANGUAGE plpgsql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
#variable_conflict use_column
DECLARE prev TEXT := current_setting('canteiro.owner_reads_budget', true);
BEGIN
    PERFORM set_config('canteiro.owner_reads_budget', 'on', true);
    RETURN QUERY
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
              AND (canteiro.budget_grant(r.budget_id, 'view') OR canteiro.budget_grant(r.budget_id, 'edit_budget'))
        UNION ALL
        SELECT d.budget_id, v.work_id, 'supplier_choice', d.id, q.round
            FROM canteiro.quotation_decisions d
            JOIN canteiro.quotation_requests q ON q.tenant_id = d.tenant_id AND q.id = d.request_id
            JOIN canteiro.budget_variations v ON v.tenant_id = q.tenant_id AND v.id = q.variation_id
            WHERE d.tenant_id = p_tenant AND d.state = 'approved' AND d.budget_id IN (SELECT id FROM budgets)
              AND v.work_id IN (SELECT work_id FROM works) AND canteiro.quotation_reader(d.budget_id))
    SELECT o.budget_id, o.work_id, o.base_kind, o.base_id,
        canteiro.contract_base_value(p_tenant, o.base_kind, o.base_id, o.budget_id, o.work_id), o.ordinal
    FROM options o
    WHERE canteiro.contract_actor() IS NOT NULL
      AND p_tenant = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID
      AND canteiro.contract_manager(p_contract)
      AND canteiro.contract_base_value(p_tenant, o.base_kind, o.base_id, o.budget_id, o.work_id) IS NOT NULL
    ORDER BY o.budget_id, o.work_id, o.base_kind, o.ordinal, o.base_id
    LIMIT 200;
    PERFORM set_config('canteiro.owner_reads_budget', coalesce(prev, ''), true);
END $$;

-- Fornecedor escolhido: a quem tem vínculo num contrato que usa a escolha como base, ou a
-- quem conduz ou aprova a cotação.
CREATE OR REPLACE FUNCTION canteiro.contract_choice_party(p_tenant UUID, p_decision UUID) RETURNS UUID LANGUAGE sql STABLE
    SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT i.supplier_party_id FROM canteiro.quotation_decisions d
    JOIN canteiro.quotation_proposals p ON p.tenant_id = d.tenant_id AND p.id = d.proposal_id
    JOIN canteiro.quotation_invitations i ON i.tenant_id = p.tenant_id AND i.id = p.invitation_id
    WHERE d.tenant_id = p_tenant AND d.id = p_decision
      AND canteiro.contract_actor() IS NOT NULL
      AND p_tenant = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID
      AND (canteiro.quotation_reader(d.budget_id) OR EXISTS (SELECT 1 FROM canteiro.contract_works w
           WHERE w.tenant_id = d.tenant_id AND w.base_id = d.id AND canteiro.contract_caller(w.tenant_id, w.contract_id)))
$$;

-- Quem propôs ou aprovou a escolha ligada: só a quem gere ou formaliza o contrato.
CREATE OR REPLACE FUNCTION canteiro.contract_choice_people(p_tenant UUID, p_contract UUID) RETURNS UUID[] LANGUAGE sql STABLE
    SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT coalesce(array_agg(DISTINCT u) FILTER (WHERE u IS NOT NULL), '{}'::UUID[]) FROM (
        SELECT d.proposed_by AS u FROM canteiro.contract_works w
            JOIN canteiro.quotation_decisions d ON d.tenant_id = w.tenant_id AND d.id = w.base_id
            WHERE w.tenant_id = p_tenant AND w.contract_id = p_contract AND w.base_kind = 'supplier_choice'
        UNION ALL
        SELECT d.decided_by FROM canteiro.contract_works w
            JOIN canteiro.quotation_decisions d ON d.tenant_id = w.tenant_id AND d.id = w.base_id
            WHERE w.tenant_id = p_tenant AND w.contract_id = p_contract AND w.base_kind = 'supplier_choice') x
    WHERE canteiro.contract_actor_on(p_tenant, p_contract)
$$;

-- M2: quem registrou assinatura na versão escolhida do instrumento (decisão 0021,
-- pendente de confirmação). Só a quem gere ou formaliza o contrato.
CREATE FUNCTION canteiro.contract_signers(p_tenant UUID, p_contract UUID) RETURNS UUID[] LANGUAGE sql STABLE
    SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT coalesce(array_agg(DISTINCT s.recorded_by), '{}'::UUID[]) FROM canteiro.contracts c
    JOIN canteiro.document_signatures s ON s.tenant_id = c.tenant_id AND s.document_id = c.document_id
        AND s.version_id = c.document_version_id
    WHERE c.tenant_id = p_tenant AND c.id = p_contract AND canteiro.contract_actor_on(p_tenant, p_contract)
$$;
REVOKE ALL ON FUNCTION canteiro.contract_signers(UUID, UUID) FROM PUBLIC;

-- Prontidão, bases e operabilidade lidas pela ficha: só a quem tem vínculo no contrato.
CREATE FUNCTION canteiro.contract_checks(p_tenant UUID, p_contract UUID, OUT ready boolean, OUT bases_current boolean, OUT operable boolean)
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT s.ok AND canteiro.contract_ready(p_tenant, p_contract), s.ok AND canteiro.contract_bases_current(p_tenant, p_contract),
        s.ok AND EXISTS (SELECT 1 FROM canteiro.contracts c WHERE c.tenant_id = p_tenant AND c.id = p_contract AND c.state = 'formalized')
    FROM (SELECT canteiro.contract_caller(p_tenant, p_contract) AS ok) s
$$;
REVOKE ALL ON FUNCTION canteiro.contract_checks(UUID, UUID) FROM PUBLIC;

-- Os módulos seguintes consultam a operabilidade em nome de quem tem vínculo no contrato.
CREATE OR REPLACE FUNCTION canteiro.contract_operable(p_tenant UUID, p_contract UUID) RETURNS boolean LANGUAGE sql STABLE
    SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT canteiro.contract_caller(p_tenant, p_contract)
       AND EXISTS (SELECT 1 FROM canteiro.contracts c WHERE c.tenant_id = p_tenant AND c.id = p_contract AND c.state = 'formalized')
$$;

-- Assinatura do instrumento, consultada na lista de documentos do contrato.
CREATE OR REPLACE FUNCTION canteiro.contract_document_signed(p_tenant UUID, p_contract UUID, p_document UUID, p_version UUID, p_sha BYTEA)
    RETURNS boolean LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT canteiro.contract_caller(p_tenant, p_contract) AND EXISTS (
        SELECT 1 FROM canteiro.documents d
        JOIN canteiro.document_versions v ON v.tenant_id = d.tenant_id AND v.id = d.current_version_id
        WHERE d.tenant_id = p_tenant AND d.id = p_document AND d.scope_id = p_contract AND d.category = 'contrato'
          AND d.status = 'active' AND v.id = p_version AND v.sha256 = p_sha
          AND EXISTS (SELECT 1 FROM canteiro.document_signatures s WHERE s.tenant_id = v.tenant_id
                      AND s.document_id = d.id AND s.version_id = v.id AND s.version_sha256 = v.sha256))
$$;

-- Limite anual do código: conferido pela aplicação antes de abrir, com mensagem própria.
CREATE FUNCTION canteiro.contract_sequence_full(p_tenant UUID) RETURNS boolean LANGUAGE sql STABLE
    SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT canteiro.contract_actor() IS NOT NULL
       AND p_tenant = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID
       AND EXISTS (SELECT 1 FROM canteiro.contract_sequences s WHERE s.tenant_id = p_tenant
                   AND s.year = extract(year FROM canteiro.contract_today())::INTEGER AND s.last >= 99999)
$$;
REVOKE ALL ON FUNCTION canteiro.contract_sequence_full(UUID) FROM PUBLIC;

-- Guarda do contrato com os direitos do dono: a sequência só muda por aqui (I7), as bases
-- são lidas e travadas na formalização (I3), e cada condição da formalização tem recusa
-- própria (I2).
CREATE OR REPLACE FUNCTION canteiro.guard_contract() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE actor UUID := canteiro.contract_actor(); scope_kind TEXT; y INTEGER; n INTEGER;
    holder UUID; limit_amount NUMERIC; source_limit NUMERIC; source_grant UUID; impeded UUID[]; prev TEXT;
BEGIN
    IF TG_OP = 'DELETE' THEN
        PERFORM canteiro.contract_refuse('Contrato não é apagado; o rascunho é descartado com motivo.');
    END IF;
    IF NEW.tenant_id IS DISTINCT FROM NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID THEN
        PERFORM canteiro.contract_refuse('O contrato é gravado na empresa da sessão.');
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
            WHERE canteiro.contract_sequences.last < 99999
            RETURNING last INTO n;
        IF n IS NULL THEN
            RAISE EXCEPTION USING ERRCODE = '23514', CONSTRAINT = 'contract_sequence_limit',
                MESSAGE = 'A empresa chegou a 99.999 contratos neste ano; o próximo código só existe no ano seguinte.';
        END IF;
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
            -- M4: o motivo da devolução e a autoria do envio só mudam pelos atos próprios.
            IF NEW.return_reason IS DISTINCT FROM OLD.return_reason OR NEW.submitted_by IS DISTINCT FROM OLD.submitted_by
               OR NEW.discard_reason IS DISTINCT FROM OLD.discard_reason THEN
                PERFORM canteiro.contract_refuse('Motivo da devolução e autoria do envio não mudam no rascunho.');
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
            IF holder IS NULL OR NEW.formalized_by IS DISTINCT FROM actor THEN
                PERFORM canteiro.contract_refuse('Formalizar exige Formalizar contrato vigente nesta referência, no vínculo da própria pessoa.');
            END IF;
            SELECT g.max_amount, g.source_grant_id INTO limit_amount, source_grant FROM canteiro.access_grants g
                WHERE g.tenant_id = NEW.tenant_id AND g.id = NEW.formalization_grant_id;
            IF source_grant IS NOT NULL THEN
                SELECT s.max_amount INTO source_limit FROM canteiro.access_grants s
                    WHERE s.tenant_id = NEW.tenant_id AND s.id = source_grant;
                limit_amount := CASE WHEN source_limit IS NULL THEN NULL ELSE least(limit_amount, source_limit) END;
            END IF;
            IF limit_amount IS NULL OR limit_amount < OLD.declared_value THEN
                PERFORM canteiro.contract_refuse('A alçada do vínculo usado, e da origem dele quando delegado, não cobre o valor do contrato.');
            END IF;
            SELECT coalesce(array_agg(e.user_id), '{}'::UUID[]) INTO impeded FROM canteiro.contract_editors e
                WHERE e.tenant_id = NEW.tenant_id AND e.contract_id = NEW.id;
            impeded := impeded || ARRAY(SELECT g.user_id FROM canteiro.contract_managers g
                WHERE g.tenant_id = NEW.tenant_id AND g.contract_id = NEW.id)
                || canteiro.contract_choice_people(NEW.tenant_id, NEW.id)
                || canteiro.contract_signers(NEW.tenant_id, NEW.id)
                || ARRAY[OLD.created_by, OLD.submitted_by];
            IF actor = ANY(impeded) OR holder = ANY(impeded) THEN
                PERFORM canteiro.contract_refuse('Quem editou, gere ou enviou o contrato, propôs ou aprovou a escolha ligada ou registrou a assinatura do instrumento não formaliza.');
            END IF;
            IF actor = ANY(canteiro.delegation_peers(NEW.tenant_id, NEW.id, impeded, ARRAY['manage_contract','formalize_contract'])) THEN
                PERFORM canteiro.contract_refuse('Quem está ligado por delegação a quem editou, gere ou enviou o contrato ou participou da escolha ligada não formaliza.');
            END IF;
            IF canteiro.contract_cover(NEW) <> canteiro.contract_cover(OLD) THEN
                PERFORM canteiro.contract_refuse('Formalizar não muda a capa do contrato.');
            END IF;
            -- As bases ficam travadas até o fim da transação: a desaprovação da revisão e a
            -- anulação da escolha esperam e, depois, encontram o contrato formalizado.
            prev := current_setting('canteiro.owner_reads_budget', true);
            PERFORM set_config('canteiro.owner_reads_budget', 'on', true);
            PERFORM 1 FROM canteiro.budget_revisions r JOIN canteiro.contract_works w
                ON w.tenant_id = r.tenant_id AND w.base_id = r.id AND w.base_kind = 'budget_revision'
                WHERE w.tenant_id = NEW.tenant_id AND w.contract_id = NEW.id FOR SHARE OF r;
            PERFORM set_config('canteiro.owner_reads_budget', coalesce(prev, ''), true);
            PERFORM 1 FROM canteiro.quotation_decisions d JOIN canteiro.contract_works w
                ON w.tenant_id = d.tenant_id AND w.base_id = d.id AND w.base_kind = 'supplier_choice'
                WHERE w.tenant_id = NEW.tenant_id AND w.contract_id = NEW.id FOR SHARE OF d;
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

-- As demais guardas leem com os direitos do dono: a conferência do administrador que
-- indica o sucessor enxerga os gestores mesmo sem Consultar no contrato (revisão 023, I4).
ALTER FUNCTION canteiro.guard_contract_manager() SECURITY DEFINER;
ALTER FUNCTION canteiro.contract_keeps_manager() SECURITY DEFINER;
ALTER FUNCTION canteiro.contract_has_manager() SECURITY DEFINER;
ALTER FUNCTION canteiro.guard_contract_status_event() SECURITY DEFINER;

CREATE OR REPLACE FUNCTION canteiro.guard_contract_work() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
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
    amount := canteiro.contract_base_value(NEW.tenant_id, NEW.base_kind, NEW.base_id, NEW.budget_id, NEW.work_id);
    IF amount IS NULL OR amount <> NEW.base_amount THEN
        PERFORM canteiro.contract_refuse('A base precisa ser revisão aprovada ou escolha de fornecedor aprovada com o escopo atual, da mesma obra, com o valor atual.');
    END IF;
    IF NEW.base_kind = 'supplier_choice' THEN
        IF c.perspective <> 'expense' OR c.counterparty_id IS DISTINCT FROM canteiro.contract_choice_party(NEW.tenant_id, NEW.base_id) THEN
            PERFORM canteiro.contract_refuse('A escolha de fornecedor serve a contrato de despesa com o fornecedor escolhido como outra parte.');
        END IF;
        PERFORM pg_advisory_xact_lock(hashtextextended('contract_choice:' || NEW.base_id::text, 0));
        IF EXISTS (SELECT 1 FROM canteiro.contract_works w JOIN canteiro.contracts o ON o.tenant_id = w.tenant_id AND o.id = w.contract_id
                   WHERE w.tenant_id = NEW.tenant_id AND w.base_id = NEW.base_id AND w.id <> NEW.id AND o.state <> 'discarded') THEN
            PERFORM canteiro.contract_refuse('Esta escolha de fornecedor já é base de outro contrato.');
        END IF;
    END IF;
    NEW.created_at := clock_timestamp();
    RETURN NEW;
END $$;

-- I3: base de contrato formalizado. A revisão não é desaprovada e a escolha não é anulada;
-- a mudança segue por aditivo, em etapa própria.
CREATE FUNCTION canteiro.guard_contract_base() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE base UUID; prev TEXT;
BEGIN
    IF TG_TABLE_NAME = 'budget_review_acts' THEN
        IF NEW.action NOT IN ('unapprove_sign','unapprove') THEN
            RETURN NEW;
        END IF;
        -- Espera a formalização em curso, que trava a revisão em modo compartilhado.
        prev := current_setting('canteiro.owner_reads_budget', true);
        PERFORM set_config('canteiro.owner_reads_budget', 'on', true);
        PERFORM 1 FROM canteiro.budget_revisions r WHERE r.tenant_id = NEW.tenant_id AND r.id = NEW.revision_id FOR UPDATE;
        PERFORM set_config('canteiro.owner_reads_budget', coalesce(prev, ''), true);
        base := NEW.revision_id;
    ELSE
        IF NEW.state IS NOT DISTINCT FROM OLD.state OR NEW.state <> 'invalidated' THEN
            RETURN NEW;
        END IF;
        base := NEW.id;
    END IF;
    IF EXISTS (SELECT 1 FROM canteiro.contract_works w JOIN canteiro.contracts c ON c.tenant_id = w.tenant_id AND c.id = w.contract_id
               WHERE w.tenant_id = NEW.tenant_id AND w.base_id = base AND c.state = 'formalized') THEN
        RAISE EXCEPTION USING ERRCODE = '23514', CONSTRAINT = 'contract_base_locked',
            MESSAGE = 'Esta base sustenta contrato formalizado e não é desfeita; a mudança segue por aditivo.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_contract_base() FROM PUBLIC;
CREATE TRIGGER contract_base_locked BEFORE INSERT ON canteiro.budget_review_acts
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_contract_base();
CREATE TRIGGER contract_base_locked BEFORE UPDATE ON canteiro.quotation_decisions
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_contract_base();

-- A aplicação avisa antes de tentar desaprovar ou anular base de contrato formalizado. Só
-- responde a quem pode desfazer a base: aprovador do orçamento ou quem conduz a cotação.
CREATE FUNCTION canteiro.contract_base_locked(p_tenant UUID, p_budget UUID, p_base UUID) RETURNS boolean LANGUAGE sql STABLE
    SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT canteiro.contract_actor() IS NOT NULL
       AND p_tenant = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID
       AND (canteiro.budget_grant(p_budget, 'approve_budget') OR canteiro.budget_grant(p_budget, 'manage_quotation'))
       AND EXISTS (SELECT 1 FROM canteiro.contract_works w JOIN canteiro.contracts c ON c.tenant_id = w.tenant_id AND c.id = w.contract_id
                   WHERE w.tenant_id = p_tenant AND w.budget_id = p_budget AND w.base_id = p_base AND c.state = 'formalized')
$$;
REVOKE ALL ON FUNCTION canteiro.contract_base_locked(UUID, UUID, UUID) FROM PUBLIC;
