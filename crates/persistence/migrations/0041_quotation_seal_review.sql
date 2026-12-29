-- Correções das revisões da issue 21 (correção) e da issue 22 (decisões 0019 e 0020).
-- 1. Autores do cabeçalho e da responsabilidade técnica contados desde a última aprovação
--    do orçamento anterior à revisão (revisão 021-fix, I-B); lista de autores lida só por
--    quem lê o orçamento (m5).
-- 2. Lacre das propostas até o encerramento efetivo do recebimento, também em rodadas
--    substituídas ou canceladas antes dele, para quem conduz e quem aprova, nas propostas,
--    linhas, documentos ligados e documentos da categoria Proposta de fornecedor (022, B1).
-- 3. Proposta de convite declinado ou retirado fora do quadro e da escolha; convite
--    retirado depois da abertura conta como pendente no encerramento antecipado (I1).
-- 4. Registro por quem conduz só antes do prazo e sem substituir proposta enviada pelo
--    próprio fornecedor (I2).
-- 5. Segregação da escolha: quem criou a cotação, equalizou, confirmou a comparação ou
--    propôs, e quem está ligado a eles por delegação, não decide (I3).
-- 6. Quem responde por fornecedor só lê e age enquanto for membro sem administração, sem
--    vínculo nem gestão no orçamento e sem permissão de cadastros; promoção, gestão e
--    permissão de cadastros recusadas enquanto responde numa cotação viva (I4).
-- 7. Escolha aprovada só é anulada pela nova rodada quando o escopo foi revisto (I7).

-- 1. Autores desde a última aprovação anterior à revisão.
CREATE OR REPLACE FUNCTION canteiro.budget_revision_authors(p_tenant UUID, p_budget UUID, p_revision UUID)
    RETURNS UUID[] LANGUAGE sql STABLE SET search_path = pg_catalog AS $$
    SELECT coalesce(array_agg(DISTINCT u), '{}'::UUID[]) FROM (
        SELECT e.user_id AS u FROM canteiro.budget_revision_editors e
            WHERE e.tenant_id = p_tenant AND e.revision_id = p_revision
        UNION
        SELECT s.user_id FROM canteiro.budget_scope_editors s
            JOIN canteiro.budget_revisions r ON r.tenant_id = s.tenant_id AND r.id = p_revision AND r.budget_id = s.budget_id
            WHERE s.tenant_id = p_tenant AND s.budget_id = p_budget
              AND s.last_at >= coalesce((SELECT max(a.created_at) FROM canteiro.budget_review_acts a
                    WHERE a.tenant_id = p_tenant AND a.budget_id = p_budget AND a.action = 'approve'
                      AND a.revision_id <> p_revision AND a.created_at <= r.created_at), '-infinity'::timestamptz)
    ) x
$$;
REVOKE ALL ON FUNCTION canteiro.budget_revision_authors(UUID, UUID, UUID) FROM PUBLIC;

CREATE POLICY budget_reader ON canteiro.budget_scope_editors AS RESTRICTIVE FOR SELECT
    USING (canteiro.owner_context() OR (tenant_id, budget_id) IN (SELECT b.tenant_id, b.id FROM canteiro.budgets b));

-- 2. Lacre: a solicitação teve o recebimento encerrado (closed_at só é gravado ao encerrar).
CREATE FUNCTION canteiro.quotation_unsealed(p_tenant UUID, p_request UUID) RETURNS boolean LANGUAGE sql STABLE
    SET search_path = pg_catalog AS $$
    SELECT EXISTS (SELECT 1 FROM canteiro.quotation_requests q
        WHERE q.tenant_id = p_tenant AND q.id = p_request AND q.closed_at IS NOT NULL)
$$;
REVOKE ALL ON FUNCTION canteiro.quotation_unsealed(UUID, UUID) FROM PUBLIC;

-- Quem responde por fornecedor continua apto: membro sem administração, sem vínculo nem
-- gestão no orçamento e sem permissão de cadastros (lido com os direitos do dono).
CREATE FUNCTION canteiro.quotation_supplier_ok(p_budget UUID) RETURNS boolean
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT canteiro.quotation_actor() IS NOT NULL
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
              AND c.user_id = canteiro.quotation_actor() AND c.revoked_at IS NULL)
$$;
REVOKE ALL ON FUNCTION canteiro.quotation_supplier_ok(UUID) FROM PUBLIC;

-- O que a tela lacrada mostra a quem conduz ou aprova: quem enviou, a versão e quando,
-- sem conteúdo (lido com os direitos do dono, só por quem conduz ou aprova).
CREATE FUNCTION canteiro.quotation_receipts(p_request UUID)
    RETURNS TABLE (id UUID, invitation_id UUID, number INTEGER, source TEXT, state TEXT, submitted_by UUID, submitted_at TIMESTAMPTZ)
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT p.id, p.invitation_id, p.number, p.source, p.state, p.submitted_by, p.submitted_at
    FROM canteiro.quotation_proposals p
    JOIN canteiro.quotation_requests q ON q.tenant_id = p.tenant_id AND q.id = p.request_id
    WHERE p.tenant_id = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID AND p.request_id = p_request
      AND canteiro.quotation_actor() IS NOT NULL AND canteiro.quotation_reader(q.budget_id)
    ORDER BY p.invitation_id, p.number
$$;
REVOKE ALL ON FUNCTION canteiro.quotation_receipts(UUID) FROM PUBLIC;

-- Próximo número de versão do convite e proposta vigente enviada pelo próprio fornecedor,
-- conferidos sem abrir o lacre.
CREATE FUNCTION canteiro.quotation_next_number(p_tenant UUID, p_invitation UUID) RETURNS INTEGER
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT coalesce(max(p.number), 0) + 1 FROM canteiro.quotation_proposals p
    WHERE p.tenant_id = p_tenant AND p.invitation_id = p_invitation
$$;
REVOKE ALL ON FUNCTION canteiro.quotation_next_number(UUID, UUID) FROM PUBLIC;

CREATE FUNCTION canteiro.quotation_supplier_current(p_tenant UUID, p_invitation UUID) RETURNS boolean
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT EXISTS (SELECT 1 FROM canteiro.quotation_proposals p
        WHERE p.tenant_id = p_tenant AND p.invitation_id = p_invitation AND p.state = 'submitted' AND p.source = 'supplier')
$$;
REVOKE ALL ON FUNCTION canteiro.quotation_supplier_current(UUID, UUID) FROM PUBLIC;

-- Há convidado sem resposta: convite ativo sem proposta vigente, ou convite retirado
-- depois da abertura (retirar não encurta o prazo de ninguém).
CREATE FUNCTION canteiro.quotation_unanswered(p_tenant UUID, p_request UUID) RETURNS boolean
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT EXISTS (SELECT 1 FROM canteiro.quotation_invitations i
        JOIN canteiro.quotation_requests q ON q.tenant_id = i.tenant_id AND q.id = i.request_id
        WHERE i.tenant_id = p_tenant AND i.request_id = p_request
          AND ((i.state = 'invited' AND NOT EXISTS (SELECT 1 FROM canteiro.quotation_proposals x
                    WHERE x.tenant_id = i.tenant_id AND x.invitation_id = i.id AND x.state = 'submitted'))
               OR (i.state = 'withdrawn' AND q.opened_at IS NOT NULL AND i.updated_at >= q.opened_at)))
$$;
REVOKE ALL ON FUNCTION canteiro.quotation_unanswered(UUID, UUID) FROM PUBLIC;

-- Quem age na cotação e não decide a escolha: quem propôs, quem criou a solicitação, quem
-- confirmou a comparação e quem equalizou (inclusive equalização substituída).
CREATE FUNCTION canteiro.quotation_involved(p_tenant UUID, p_request UUID, p_proposer UUID) RETURNS UUID[]
    LANGUAGE sql STABLE SET search_path = pg_catalog AS $$
    SELECT coalesce(array_agg(DISTINCT u) FILTER (WHERE u IS NOT NULL), '{}'::UUID[]) FROM (
        SELECT p_proposer AS u
        UNION SELECT q.created_by FROM canteiro.quotation_requests q WHERE q.tenant_id = p_tenant AND q.id = p_request
        UNION SELECT q.comparison_by FROM canteiro.quotation_requests q WHERE q.tenant_id = p_tenant AND q.id = p_request
        UNION SELECT e.created_by FROM canteiro.quotation_equalizations e WHERE e.tenant_id = p_tenant AND e.request_id = p_request
    ) x
$$;
REVOKE ALL ON FUNCTION canteiro.quotation_involved(UUID, UUID, UUID) FROM PUBLIC;

CREATE POLICY quotation_seal ON canteiro.quotation_proposals AS RESTRICTIVE FOR SELECT
    USING (canteiro.owner_context() OR canteiro.quotation_own_invitation(invitation_id)
           OR submitted_by = canteiro.quotation_actor() OR canteiro.quotation_unsealed(tenant_id, request_id));
CREATE POLICY quotation_seal ON canteiro.quotation_proposal_lines AS RESTRICTIVE FOR SELECT
    USING (canteiro.owner_context() OR (tenant_id, proposal_id) IN (SELECT p.tenant_id, p.id FROM canteiro.quotation_proposals p));
CREATE POLICY quotation_seal ON canteiro.quotation_proposal_documents AS RESTRICTIVE FOR SELECT
    USING (canteiro.owner_context() OR (tenant_id, proposal_id) IN (SELECT p.tenant_id, p.id FROM canteiro.quotation_proposals p));

-- Documento da categoria Proposta de fornecedor: lê quem o enviou ou, quando ligado a
-- proposta de cotação já encerrada, quem conduz ou aprova (política anterior). Documento
-- de outra pessoa ainda sem ligação, ou ligado só a cotação lacrada, fica fechado.
CREATE FUNCTION canteiro.quotation_document_unsealed(p_tenant UUID, p_document UUID) RETURNS boolean
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT EXISTS (SELECT 1 FROM canteiro.quotation_proposal_documents x
        JOIN canteiro.quotation_proposals p ON p.tenant_id = x.tenant_id AND p.id = x.proposal_id
        JOIN canteiro.quotation_requests q ON q.tenant_id = p.tenant_id AND q.id = p.request_id
        WHERE x.tenant_id = p_tenant AND x.document_id = p_document AND q.closed_at IS NOT NULL)
$$;
REVOKE ALL ON FUNCTION canteiro.quotation_document_unsealed(UUID, UUID) FROM PUBLIC;

CREATE POLICY proposal_seal ON canteiro.documents AS RESTRICTIVE FOR SELECT
    USING (category <> 'proposta' OR canteiro.owner_context() OR canteiro.quotation_actor() IS NULL
           OR created_by = canteiro.quotation_actor() OR canteiro.quotation_document_unsealed(tenant_id, id));
CREATE POLICY proposal_seal ON canteiro.document_uploads AS RESTRICTIVE FOR SELECT
    USING (category IS DISTINCT FROM 'proposta' OR canteiro.owner_context() OR canteiro.quotation_actor() IS NULL
           OR created_by = canteiro.quotation_actor()
           OR (document_id IS NOT NULL AND (tenant_id, document_id) IN (SELECT d.tenant_id, d.id FROM canteiro.documents d)));

-- 6. Leitura do fornecedor condicionada à aptidão, em cada leitura.
DROP POLICY quotation_reader ON canteiro.quotation_requests;
CREATE POLICY quotation_reader ON canteiro.quotation_requests AS RESTRICTIVE FOR SELECT
    USING (canteiro.owner_context() OR canteiro.quotation_reader(budget_id)
           OR (canteiro.quotation_responder(id) AND canteiro.quotation_supplier_ok(budget_id)));
DROP POLICY quotation_reader ON canteiro.quotation_items;
CREATE POLICY quotation_reader ON canteiro.quotation_items AS RESTRICTIVE FOR SELECT
    USING (canteiro.owner_context() OR canteiro.quotation_reader(budget_id)
           OR (canteiro.quotation_responder(request_id) AND canteiro.quotation_supplier_ok(budget_id)));
DROP POLICY quotation_reader ON canteiro.quotation_item_prices;
CREATE POLICY quotation_reader ON canteiro.quotation_item_prices AS RESTRICTIVE FOR SELECT
    USING (canteiro.owner_context() OR canteiro.quotation_reader(budget_id)
           OR (canteiro.quotation_responder(request_id) AND canteiro.quotation_supplier_ok(budget_id)
               AND EXISTS (SELECT 1 FROM canteiro.quotation_requests q WHERE q.tenant_id = quotation_item_prices.tenant_id
                           AND q.id = quotation_item_prices.request_id AND NOT q.hide_internal_prices)));
DROP POLICY quotation_reader ON canteiro.quotation_invitations;
CREATE POLICY quotation_reader ON canteiro.quotation_invitations AS RESTRICTIVE FOR SELECT
    USING (canteiro.owner_context() OR canteiro.quotation_reader(budget_id)
           OR (responder_id = canteiro.quotation_actor() AND state <> 'withdrawn' AND canteiro.quotation_supplier_ok(budget_id)));
DROP POLICY quotation_reader ON canteiro.quotation_proposals;
CREATE POLICY quotation_reader ON canteiro.quotation_proposals AS RESTRICTIVE FOR SELECT
    USING (canteiro.owner_context() OR canteiro.quotation_reader(budget_id)
           OR (canteiro.quotation_own_invitation(invitation_id) AND canteiro.quotation_supplier_ok(budget_id)));

-- Quem responde numa cotação viva não vira administrador, gestor do orçamento nem recebe
-- permissão de cadastros.
CREATE FUNCTION canteiro.quotation_responder_live(p_tenant UUID, p_user UUID) RETURNS boolean
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT EXISTS (SELECT 1 FROM canteiro.quotation_invitations i
        JOIN canteiro.quotation_requests q ON q.tenant_id = i.tenant_id AND q.id = i.request_id
        WHERE i.tenant_id = p_tenant AND i.responder_id = p_user
          AND i.state <> 'withdrawn' AND q.state IN ('draft','open','closed'))
$$;
REVOKE ALL ON FUNCTION canteiro.quotation_responder_live(UUID, UUID) FROM PUBLIC;

CREATE FUNCTION canteiro.check_quotation_responder() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    IF TG_TABLE_NAME = 'organization_members' THEN
        IF NEW.role = 'administrator' AND OLD.role IS DISTINCT FROM 'administrator'
           AND canteiro.quotation_responder_live(NEW.tenant_id, NEW.user_id) THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Esta pessoa responde por um fornecedor numa cotação em andamento e não vira administradora.';
        END IF;
    ELSIF TG_TABLE_NAME = 'budget_managers' THEN
        IF NEW.inactivated_at IS NULL AND canteiro.quotation_responder_on(NEW.tenant_id, NEW.budget_id, NEW.user_id) THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Esta pessoa responde por um fornecedor numa cotação deste orçamento e não vira gestora dele.';
        END IF;
    ELSIF NEW.revoked_at IS NULL AND (TG_OP = 'INSERT' OR OLD.revoked_at IS NOT NULL)
          AND canteiro.quotation_responder_live(NEW.tenant_id, NEW.user_id) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Esta pessoa responde por um fornecedor numa cotação em andamento e não recebe permissão de cadastros.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.check_quotation_responder() FROM PUBLIC;
CREATE TRIGGER check_quotation_responder BEFORE UPDATE ON canteiro.organization_members
    FOR EACH ROW EXECUTE FUNCTION canteiro.check_quotation_responder();
CREATE TRIGGER check_quotation_responder BEFORE INSERT ON canteiro.budget_managers
    FOR EACH ROW EXECUTE FUNCTION canteiro.check_quotation_responder();
CREATE TRIGGER check_quotation_responder BEFORE INSERT OR UPDATE ON canteiro.organization_capabilities
    FOR EACH ROW EXECUTE FUNCTION canteiro.check_quotation_responder();

-- Solicitação: abertura e encerramento só nas transições próprias (o lacre depende disso);
-- encerramento antecipado conferido sem abrir o lacre.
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
    ELSIF OLD.state = 'open' AND NEW.state = 'open' THEN
        IF NEW.deadline_at IS DISTINCT FROM OLD.deadline_at AND NEW.deadline_at <= greatest(OLD.deadline_at, clock_timestamp()) THEN
            PERFORM canteiro.quotation_refuse('A prorrogação só aumenta o prazo e vale para todos os convidados.');
        END IF;
    ELSIF OLD.state = 'open' AND NEW.state = 'closed' THEN
        IF NEW.deadline_at <> OLD.deadline_at OR NEW.closed_at IS NULL
           OR (clock_timestamp() < OLD.deadline_at AND canteiro.quotation_unanswered(NEW.tenant_id, NEW.id)) THEN
            PERFORM canteiro.quotation_refuse('Antes do prazo, só se encerra quando todos os convidados enviaram ou declinaram.');
        END IF;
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

-- Propostas: registro por quem conduz antes do prazo e sem substituir a do fornecedor;
-- atos do fornecedor só enquanto apto; número da versão conferido sem abrir o lacre.
CREATE OR REPLACE FUNCTION canteiro.guard_quotation_proposal() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE actor UUID := canteiro.quotation_actor(); q canteiro.quotation_requests; i canteiro.quotation_invitations;
BEGIN
    IF TG_OP = 'DELETE' THEN
        PERFORM canteiro.quotation_refuse('Proposta enviada não é apagada.');
    END IF;
    SELECT * INTO i FROM canteiro.quotation_invitations WHERE tenant_id = NEW.tenant_id AND id = NEW.invitation_id FOR UPDATE;
    SELECT * INTO q FROM canteiro.quotation_requests WHERE tenant_id = NEW.tenant_id AND id = i.request_id FOR SHARE;
    IF actor IS NULL OR q.id IS NULL OR q.state <> 'open' OR NEW.request_id <> q.id OR NEW.budget_id <> q.budget_id THEN
        PERFORM canteiro.quotation_refuse('Propostas entram e saem só com a cotação aberta.');
    END IF;
    IF TG_OP = 'INSERT' THEN
        IF NEW.state <> 'submitted' OR NEW.submitted_by <> actor OR i.state <> 'invited'
           OR NEW.number <> canteiro.quotation_next_number(NEW.tenant_id, NEW.invitation_id)
           OR NEW.valid_until < canteiro.quotation_today() OR clock_timestamp() >= q.deadline_at THEN
            PERFORM canteiro.quotation_refuse('A proposta entra como nova versão enviada, do convite ativo, antes do prazo, com validade a partir de hoje.');
        END IF;
        IF NEW.source = 'supplier' AND (actor <> i.responder_id OR NOT canteiro.quotation_supplier_ok(q.budget_id)) THEN
            PERFORM canteiro.quotation_refuse('Só quem responde pelo fornecedor envia a proposta, antes do prazo.');
        END IF;
        IF NEW.source = 'buyer' AND (NOT canteiro.quotation_manager(q.budget_id, q.id)
           OR canteiro.quotation_supplier_current(NEW.tenant_id, NEW.invitation_id)) THEN
            PERFORM canteiro.quotation_refuse('Registrar proposta recebida exige Conduzir cotação e não substitui proposta enviada pelo próprio fornecedor.');
        END IF;
        NEW.submitted_at := now();
        RETURN NEW;
    END IF;
    IF NEW.tenant_id <> OLD.tenant_id OR NEW.id <> OLD.id OR NEW.invitation_id <> OLD.invitation_id
       OR NEW.request_id <> OLD.request_id OR NEW.budget_id <> OLD.budget_id OR NEW.number <> OLD.number
       OR NEW.source <> OLD.source OR NEW.valid_until <> OLD.valid_until OR NEW.execution_days <> OLD.execution_days
       OR NEW.payment_terms <> OLD.payment_terms OR NEW.exclusions <> OLD.exclusions
       OR NEW.declared_total IS DISTINCT FROM OLD.declared_total OR NEW.computed_total <> OLD.computed_total
       OR NEW.submitted_by <> OLD.submitted_by OR NEW.submitted_at <> OLD.submitted_at
       OR OLD.state <> 'submitted' OR NEW.state_by IS DISTINCT FROM actor THEN
        PERFORM canteiro.quotation_refuse('Proposta enviada não muda; envie nova versão.');
    END IF;
    IF NEW.state = 'superseded' THEN
        IF clock_timestamp() >= q.deadline_at OR NOT (
               (actor = i.responder_id AND i.state = 'invited' AND canteiro.quotation_supplier_ok(q.budget_id))
               OR (OLD.source = 'buyer' AND canteiro.quotation_manager(q.budget_id, q.id))) THEN
            PERFORM canteiro.quotation_refuse('A versão anterior só é substituída por quem pode enviar a nova, antes do prazo.');
        END IF;
    ELSIF NEW.state = 'withdrawn' THEN
        IF actor <> i.responder_id OR clock_timestamp() >= q.deadline_at OR NOT canteiro.quotation_supplier_ok(q.budget_id) THEN
            PERFORM canteiro.quotation_refuse('Só quem responde pelo fornecedor retira a proposta, antes do prazo.');
        END IF;
    ELSE
        PERFORM canteiro.quotation_refuse('Esta mudança de proposta não é permitida.');
    END IF;
    NEW.state_at := clock_timestamp();
    RETURN NEW;
END $$;

-- Convite: o fornecedor só declina enquanto apto.
CREATE OR REPLACE FUNCTION canteiro.guard_quotation_invitation() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE actor UUID := canteiro.quotation_actor(); q canteiro.quotation_requests;
BEGIN
    IF TG_OP = 'DELETE' THEN
        PERFORM canteiro.quotation_refuse('Convite não é apagado; retire com motivo.');
    END IF;
    IF actor IS NULL OR NEW.updated_by IS DISTINCT FROM actor THEN
        PERFORM canteiro.quotation_refuse('O convite é gravado em nome de quem age.');
    END IF;
    SELECT * INTO q FROM canteiro.quotation_requests WHERE tenant_id = NEW.tenant_id AND id = NEW.request_id;
    IF TG_OP = 'INSERT' THEN
        IF q.id IS NULL OR q.state <> 'draft' OR NEW.budget_id <> q.budget_id OR NEW.created_by <> actor
           OR NEW.state <> 'invited' OR NEW.version <> 1 OR NOT canteiro.quotation_manager(q.budget_id, q.id) THEN
            PERFORM canteiro.quotation_refuse('Convidar exige Conduzir cotação, com a cotação em preparação.');
        END IF;
        IF (SELECT count(*) FROM canteiro.quotation_invitations i WHERE i.tenant_id = NEW.tenant_id AND i.request_id = NEW.request_id) >= 30 THEN
            PERFORM canteiro.quotation_refuse('A cotação aceita até 30 convites.');
        END IF;
        IF NOT EXISTS (SELECT 1 FROM canteiro.parties p WHERE p.tenant_id = NEW.tenant_id AND p.id = NEW.supplier_party_id
                       AND p.is_supplier AND p.status = 'active') THEN
            PERFORM canteiro.quotation_refuse('Convide um cadastro ativo marcado como fornecedor.');
        END IF;
        IF NEW.responder_id = actor OR NOT EXISTS (SELECT 1 FROM canteiro.organization_members m
               WHERE m.tenant_id = NEW.tenant_id AND m.user_id = NEW.responder_id AND m.active AND m.role = 'member'
                 AND (m.valid_until IS NULL OR m.valid_until > clock_timestamp()))
           OR EXISTS (SELECT 1 FROM canteiro.access_grants g WHERE g.tenant_id = NEW.tenant_id
                      AND g.scope_id = q.budget_id AND g.user_id = NEW.responder_id AND g.revoked_at IS NULL)
           OR EXISTS (SELECT 1 FROM canteiro.budget_managers g WHERE g.tenant_id = NEW.tenant_id
                      AND g.budget_id = q.budget_id AND g.user_id = NEW.responder_id AND g.inactivated_at IS NULL)
           OR EXISTS (SELECT 1 FROM canteiro.organization_capabilities c WHERE c.tenant_id = NEW.tenant_id
                      AND c.user_id = NEW.responder_id AND c.revoked_at IS NULL) THEN
            PERFORM canteiro.quotation_refuse('Quem responde pelo fornecedor é membro ativo da empresa, não administrador, sem vínculo neste orçamento, sem permissão de cadastros e diferente de quem convida.');
        END IF;
        RETURN NEW;
    END IF;
    IF NEW.tenant_id <> OLD.tenant_id OR NEW.id <> OLD.id OR NEW.request_id <> OLD.request_id
       OR NEW.budget_id <> OLD.budget_id OR NEW.supplier_party_id <> OLD.supplier_party_id
       OR NEW.responder_id <> OLD.responder_id OR NEW.created_by <> OLD.created_by
       OR NEW.created_at <> OLD.created_at OR NEW.version <> OLD.version + 1 OR OLD.state <> 'invited' THEN
        PERFORM canteiro.quotation_refuse('O convite só muda uma vez: retirado por quem conduz ou declinado pelo fornecedor.');
    END IF;
    IF NEW.state = 'withdrawn' THEN
        IF q.state NOT IN ('draft','open') OR NOT canteiro.quotation_manager(q.budget_id, q.id) THEN
            PERFORM canteiro.quotation_refuse('Retirar convite exige Conduzir cotação, antes de encerrar o recebimento.');
        END IF;
    ELSIF NEW.state = 'declined' THEN
        IF actor <> OLD.responder_id OR q.state <> 'open' OR clock_timestamp() >= q.deadline_at
           OR NOT canteiro.quotation_supplier_ok(q.budget_id) THEN
            PERFORM canteiro.quotation_refuse('Só quem responde pelo fornecedor declina, com a cotação aberta e antes do prazo.');
        END IF;
    ELSE
        PERFORM canteiro.quotation_refuse('Esta mudança de convite não é permitida.');
    END IF;
    NEW.updated_at := clock_timestamp();
    RETURN NEW;
END $$;

-- 3. Equalização só de proposta de convite ativo; o maior preço vem só de convites ativos.
CREATE OR REPLACE FUNCTION canteiro.guard_quotation_equalization() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE actor UUID := canteiro.quotation_actor(); q canteiro.quotation_requests; l canteiro.quotation_proposal_lines;
        p canteiro.quotation_proposals; expected NUMERIC;
BEGIN
    IF TG_OP = 'DELETE' THEN
        PERFORM canteiro.quotation_refuse('Equalização não é apagada; substitua por outra.');
    END IF;
    SELECT * INTO q FROM canteiro.quotation_requests WHERE tenant_id = NEW.tenant_id AND id = NEW.request_id FOR SHARE;
    IF q.id IS NULL OR q.state <> 'closed' OR q.comparison_hash IS NOT NULL OR NEW.budget_id <> q.budget_id
       OR NOT canteiro.quotation_manager(q.budget_id, q.id) THEN
        PERFORM canteiro.quotation_refuse('Equalizar exige Conduzir cotação, com a cotação em análise e a comparação ainda não confirmada.');
    END IF;
    IF TG_OP = 'UPDATE' THEN
        IF OLD.superseded_at IS NOT NULL OR NEW.superseded_by IS DISTINCT FROM actor
           OR (NEW.id, NEW.request_id, NEW.proposal_id, NEW.item_id, NEW.method, NEW.amount, NEW.reason, NEW.created_by, NEW.created_at)
              IS DISTINCT FROM (OLD.id, OLD.request_id, OLD.proposal_id, OLD.item_id, OLD.method, OLD.amount, OLD.reason, OLD.created_by, OLD.created_at) THEN
            PERFORM canteiro.quotation_refuse('A equalização só é substituída, uma vez, por quem conduz.');
        END IF;
        NEW.superseded_at := clock_timestamp();
        RETURN NEW;
    END IF;
    SELECT * INTO p FROM canteiro.quotation_proposals WHERE tenant_id = NEW.tenant_id AND id = NEW.proposal_id;
    SELECT * INTO l FROM canteiro.quotation_proposal_lines WHERE tenant_id = NEW.tenant_id AND proposal_id = NEW.proposal_id AND item_id = NEW.item_id;
    IF NEW.created_by <> actor OR NEW.superseded_at IS NOT NULL OR p.request_id <> q.id OR p.state <> 'submitted'
       OR l.status NOT IN ('omitted','excluded')
       OR NOT EXISTS (SELECT 1 FROM canteiro.quotation_invitations i WHERE i.tenant_id = p.tenant_id
                      AND i.id = p.invitation_id AND i.state = 'invited') THEN
        PERFORM canteiro.quotation_refuse('Só item não cotado ou excluído da proposta vigente de convite ativo é equalizado.');
    END IF;
    IF NEW.method = 'internal_price' THEN
        SELECT trunc(i.quantity * x.internal_unit_price, 2) INTO expected FROM canteiro.quotation_items i
            JOIN canteiro.quotation_item_prices x ON x.tenant_id = i.tenant_id AND x.item_id = i.id
            WHERE i.tenant_id = NEW.tenant_id AND i.id = NEW.item_id;
    ELSIF NEW.method = 'highest_quoted' THEN
        SELECT max(o.line_total) INTO expected FROM canteiro.quotation_proposal_lines o
            JOIN canteiro.quotation_proposals op ON op.tenant_id = o.tenant_id AND op.id = o.proposal_id
            JOIN canteiro.quotation_invitations oi ON oi.tenant_id = op.tenant_id AND oi.id = op.invitation_id
            WHERE o.tenant_id = NEW.tenant_id AND o.item_id = NEW.item_id AND o.status = 'quoted'
              AND op.state = 'submitted' AND oi.state = 'invited' AND op.id <> NEW.proposal_id AND op.request_id = q.id;
    ELSE
        expected := NEW.amount;
    END IF;
    IF expected IS NULL OR expected <> NEW.amount THEN
        PERFORM canteiro.quotation_refuse('O valor de equalização é o do método escolhido.');
    END IF;
    RETURN NEW;
END $$;

-- 5 e 7. Decisão: proposta de convite ativo; segregação ampliada; anulação da escolha
-- aprovada só com o escopo revisto.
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
            PERFORM canteiro.quotation_refuse('Aprovar ou recusar a escolha exige Aprovar escolha de fornecedor com alçada para o total, por outra pessoa que não criou a cotação, não equalizou, não confirmou a comparação nem propôs, sem ligação por delegação com elas, com o escopo atual e a proposta válida.');
        END IF;
    ELSIF OLD.state IN ('pending','approved') AND NEW.state = 'invalidated' THEN
        IF NOT canteiro.quotation_manager(q.budget_id, q.id) OR NOT EXISTS (SELECT 1 FROM canteiro.quotation_requests n
            WHERE n.tenant_id = q.tenant_id AND n.previous_id = q.id)
           OR (OLD.state = 'approved' AND NOT canteiro.quotation_stale(q.tenant_id, q.id)) THEN
            PERFORM canteiro.quotation_refuse('A escolha só é anulada pela nova rodada, por quem conduz; a escolha aprovada, só com o escopo revisto.');
        END IF;
    ELSE
        PERFORM canteiro.quotation_refuse('Esta mudança de decisão não é permitida.');
    END IF;
    NEW.decided_at := clock_timestamp();
    RETURN NEW;
END $$;
