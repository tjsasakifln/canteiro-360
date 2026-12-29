-- Revisão 022-fix, I-4 (complemento): o resumo do escopo da cotação inclui o identificador
-- de cada serviço, que muda a cada revisão copiada. Para dizer se o escopo da cotação mudou,
-- compara-se o retrato gravado na cotação com os serviços de mesmo código da revisão nova
-- (código, unidade, quantidade e descrição), sem os identificadores.
CREATE FUNCTION canteiro.quotation_scope_signature(p_tenant UUID, p_request UUID, p_revision UUID) RETURNS TEXT LANGUAGE sql STABLE
    SET search_path = pg_catalog AS $$
    -- Com p_revision nulo, o retrato gravado na cotação; com p_revision, os serviços da
    -- revisão com os mesmos códigos da cotação.
    SELECT encode(sha256(convert_to(coalesce(string_agg(
        x.code || '|' || x.unit || '|' || trim_scale(x.quantity)::text || '|' || x.description,
        E'\n' ORDER BY x.code, x.unit, x.quantity, x.description), ''), 'UTF8')), 'hex')
    FROM (
        SELECT i.code, i.unit, i.quantity, i.description FROM canteiro.quotation_items i
        WHERE p_revision IS NULL AND i.tenant_id = p_tenant AND i.request_id = p_request
        UNION ALL
        SELECT b.code, b.unit, b.quantity, b.description FROM canteiro.budget_items b
        WHERE p_revision IS NOT NULL AND b.tenant_id = p_tenant AND b.revision_id = p_revision AND b.removed_at IS NULL
          AND b.code IN (SELECT i.code FROM canteiro.quotation_items i WHERE i.tenant_id = p_tenant AND i.request_id = p_request)
    ) x
$$;
REVOKE ALL ON FUNCTION canteiro.quotation_scope_signature(UUID, UUID, UUID) FROM PUBLIC;

-- A escolha aprovada só é anulada por nova rodada de conteúdo diferente.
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
                              AND n.previous_id = q.id
                              AND canteiro.quotation_scope_signature(q.tenant_id, q.id, n.revision_id)
                                  <> canteiro.quotation_scope_signature(q.tenant_id, q.id, NULL)))) THEN
            PERFORM canteiro.quotation_refuse('A escolha só é anulada pela nova rodada, por quem conduz; a escolha aprovada, só quando a nova rodada parte de escopo diferente do aprovado.');
        END IF;
    ELSE
        PERFORM canteiro.quotation_refuse('Esta mudança de decisão não é permitida.');
    END IF;
    NEW.decided_at := clock_timestamp();
    RETURN NEW;
END $$;
