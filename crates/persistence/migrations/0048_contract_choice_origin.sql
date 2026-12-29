-- Correção das revisões 024-fix e 025 (decisões 0020, 0022 e 0023). Nenhuma migração
-- anterior é editada; as funções mudam aqui.
-- 1. I-1 (024-fix e 025): a revisão de origem da cotação cuja escolha sustenta contrato
--    formalizado não volta para conferência (nem é desaprovada, como já era). Escolha cuja
--    revisão de origem voltou para conferência ou foi desaprovada depois da cotação não
--    entra em contrato, e a obra já incluída com ela deixa de valer no rascunho e no envio:
--    a estrutura de etapas e o rastreio do item não divergem do que foi cotado.
-- 2. m2 (024-fix): a formalização trava as revisões de base e de origem de uma vez, para
--    atualização sem chave, em ordem de identificador, antes das demais guardas.
-- 3. m4 (024-fix): resumo de escopo de revisão que não sucede nenhum serviço cotado é nulo,
--    e nulo não conta como escopo diferente para anular a escolha aprovada.
-- 4. m2 (025): a recusa de incidência em contrato global lê o regime com o contrato travado.

-- ---------------------------------------------------------------------------------------
-- 1. Origem da cotação intacta: nenhum ato de devolução ou de desaprovação da revisão de
--    origem depois da criação da cotação. Revisão finalizada ou aprovada não é editada; só
--    volta a ser editável por um desses atos, que ficam registrados.
CREATE FUNCTION canteiro.quotation_origin_intact(p_tenant UUID, p_decision UUID) RETURNS boolean
    LANGUAGE plpgsql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE prev TEXT := current_setting('canteiro.owner_reads_budget', true); ok BOOLEAN;
BEGIN
    PERFORM set_config('canteiro.owner_reads_budget', 'on', true);
    SELECT NOT EXISTS (SELECT 1 FROM canteiro.budget_review_acts a
               WHERE a.tenant_id = q.tenant_id AND a.revision_id = q.revision_id
                 AND a.action IN ('return','unapprove') AND a.created_at >= q.created_at)
        INTO ok
        FROM canteiro.quotation_decisions d
        JOIN canteiro.quotation_requests q ON q.tenant_id = d.tenant_id AND q.id = d.request_id
        WHERE d.tenant_id = p_tenant AND d.id = p_decision;
    PERFORM set_config('canteiro.owner_reads_budget', coalesce(prev, ''), true);
    RETURN coalesce(ok, false);
END $$;
REVOKE ALL ON FUNCTION canteiro.quotation_origin_intact(UUID, UUID) FROM PUBLIC;

-- A aplicação avisa antes de incluir: só a quem conduz ou aprova a cotação do orçamento.
CREATE FUNCTION canteiro.contract_choice_origin_intact(p_tenant UUID, p_decision UUID) RETURNS boolean
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT canteiro.contract_actor() IS NOT NULL
       AND p_tenant = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID
       AND EXISTS (SELECT 1 FROM canteiro.quotation_decisions d WHERE d.tenant_id = p_tenant AND d.id = p_decision
                   AND canteiro.quotation_reader(d.budget_id))
       AND canteiro.quotation_origin_intact(p_tenant, p_decision)
$$;
REVOKE ALL ON FUNCTION canteiro.contract_choice_origin_intact(UUID, UUID) FROM PUBLIC;

-- Inclusão da escolha (substitui a da 0046): proposta completa e origem intacta.
CREATE OR REPLACE FUNCTION canteiro.guard_contract_work_choice() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
BEGIN
    IF NEW.base_kind = 'supplier_choice' AND NOT canteiro.contract_choice_complete_value(NEW.tenant_id, NEW.base_id) THEN
        PERFORM canteiro.contract_refuse('A proposta escolhida tem item não cotado (omitido, excluído ou equalizado) e não vira serviços contratados. Use a revisão aprovada do orçamento como base.');
    END IF;
    IF NEW.base_kind = 'supplier_choice' AND NOT canteiro.quotation_origin_intact(NEW.tenant_id, NEW.base_id) THEN
        PERFORM canteiro.contract_refuse('A revisão do orçamento cotada voltou para conferência ou foi desaprovada depois da cotação, e a escolha não vira serviços contratados. Use a revisão aprovada do orçamento como base ou faça nova cotação.');
    END IF;
    RETURN NEW;
END $$;

-- Bases atuais (substitui a da 0046): no rascunho e no envio, a escolha também exige a
-- origem intacta.
CREATE OR REPLACE FUNCTION canteiro.contract_bases_current(p_tenant UUID, p_contract UUID) RETURNS boolean LANGUAGE sql STABLE
    SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT NOT EXISTS (
        SELECT 1 FROM canteiro.contract_works w
        JOIN canteiro.contracts c ON c.tenant_id = w.tenant_id AND c.id = w.contract_id
        WHERE w.tenant_id = p_tenant AND w.contract_id = p_contract
          AND CASE
              WHEN c.state = 'formalized' AND w.base_kind = 'supplier_choice' THEN NOT EXISTS (
                  SELECT 1 FROM canteiro.quotation_decisions d WHERE d.tenant_id = w.tenant_id AND d.id = w.base_id
                    AND d.budget_id = w.budget_id AND d.state = 'approved' AND d.amount = w.base_amount)
              ELSE canteiro.contract_base_value(w.tenant_id, w.base_kind, w.base_id, w.budget_id, w.work_id) IS DISTINCT FROM w.base_amount
                  OR (w.base_kind = 'budget_revision' AND (SELECT a.act_id FROM canteiro.contract_work_base_acts a
                        WHERE a.tenant_id = w.tenant_id AND a.contract_work_id = w.id)
                      IS DISTINCT FROM canteiro.contract_last_approval(w.tenant_id, w.base_id))
                  OR (w.base_kind = 'supplier_choice' AND NOT canteiro.quotation_origin_intact(w.tenant_id, w.base_id))
              END)
$$;

-- A guarda (substitui a da 0046) recusa também a devolução para conferência da revisão
-- que sustenta contrato formalizado, como base ou como origem da cotação da escolha.
CREATE OR REPLACE FUNCTION canteiro.guard_contract_base() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE base UUID; prev TEXT;
BEGIN
    IF TG_TABLE_NAME = 'budget_review_acts' THEN
        IF NEW.action NOT IN ('unapprove_sign','unapprove','return') THEN
            RETURN NEW;
        END IF;
        -- Espera a formalização em curso, que trava a revisão.
        prev := current_setting('canteiro.owner_reads_budget', true);
        PERFORM set_config('canteiro.owner_reads_budget', 'on', true);
        PERFORM 1 FROM canteiro.budget_revisions r WHERE r.tenant_id = NEW.tenant_id AND r.id = NEW.revision_id FOR UPDATE;
        PERFORM set_config('canteiro.owner_reads_budget', coalesce(prev, ''), true);
        base := NEW.revision_id;
        IF NEW.action = 'return' AND canteiro.contract_base_held(NEW.tenant_id, base) THEN
            RAISE EXCEPTION USING ERRCODE = '23514', CONSTRAINT = 'contract_base_locked',
                MESSAGE = 'Esta revisão é origem da cotação da escolha que sustenta contrato formalizado e não volta para conferência; a mudança segue por aditivo.';
        END IF;
    ELSE
        IF NEW.state IS NOT DISTINCT FROM OLD.state OR NEW.state <> 'invalidated' THEN
            RETURN NEW;
        END IF;
        base := NEW.id;
    END IF;
    IF canteiro.contract_base_held(NEW.tenant_id, base) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', CONSTRAINT = 'contract_base_locked',
            MESSAGE = 'Esta base sustenta contrato formalizado e não é desfeita; a mudança segue por aditivo.';
    END IF;
    RETURN NEW;
END $$;

-- Aviso da aplicação (substitui o da 0046): também a quem confere o orçamento, que pode
-- devolver a revisão finalizada.
CREATE OR REPLACE FUNCTION canteiro.contract_base_locked(p_tenant UUID, p_budget UUID, p_base UUID) RETURNS boolean LANGUAGE sql STABLE
    SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT canteiro.contract_actor() IS NOT NULL
       AND p_tenant = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID
       AND (canteiro.budget_grant(p_budget, 'approve_budget') OR canteiro.budget_grant(p_budget, 'manage_quotation')
            OR canteiro.budget_grant(p_budget, 'review_budget'))
       AND EXISTS (SELECT 1 FROM canteiro.contract_works w WHERE w.tenant_id = p_tenant AND w.budget_id = p_budget)
       AND canteiro.contract_base_held(p_tenant, p_base)
$$;

-- ---------------------------------------------------------------------------------------
-- 2. m2 (024-fix). A formalização trava de uma vez as revisões de base e as de origem das
--    escolhas ligadas, para atualização sem chave e em ordem de identificador (substitui a
--    da 0046). A marca de vínculo gravada depois, na mesma transação, não precisa subir a
--    trava; quem desaprova ou devolve espera.
CREATE OR REPLACE FUNCTION canteiro.contract_lock_choice_origin() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE prev TEXT;
BEGIN
    IF OLD.state = 'submitted' AND NEW.state = 'formalized' THEN
        prev := current_setting('canteiro.owner_reads_budget', true);
        PERFORM set_config('canteiro.owner_reads_budget', 'on', true);
        PERFORM 1 FROM canteiro.budget_revisions r
            WHERE r.tenant_id = NEW.tenant_id AND r.id IN (
                SELECT w.base_id FROM canteiro.contract_works w
                WHERE w.tenant_id = NEW.tenant_id AND w.contract_id = NEW.id AND w.base_kind = 'budget_revision'
                UNION
                SELECT q.revision_id FROM canteiro.contract_works w
                JOIN canteiro.quotation_decisions d ON d.tenant_id = w.tenant_id AND d.id = w.base_id
                JOIN canteiro.quotation_requests q ON q.tenant_id = d.tenant_id AND q.id = d.request_id
                WHERE w.tenant_id = NEW.tenant_id AND w.contract_id = NEW.id AND w.base_kind = 'supplier_choice')
            ORDER BY r.id FOR NO KEY UPDATE;
        PERFORM set_config('canteiro.owner_reads_budget', coalesce(prev, ''), true);
    END IF;
    RETURN NEW;
END $$;

-- ---------------------------------------------------------------------------------------
-- 3. m4 (024-fix). Revisão sem nenhum serviço que suceda os cotados dá resumo nulo; a
--    guarda da anulação compara com "<>", e nulo não conta como escopo diferente.
CREATE OR REPLACE FUNCTION canteiro.quotation_scope_signature(p_tenant UUID, p_request UUID, p_revision UUID) RETURNS TEXT LANGUAGE sql STABLE
    SET search_path = pg_catalog AS $$
    SELECT CASE WHEN p_revision IS NOT NULL
                 AND NOT EXISTS (SELECT 1 FROM canteiro.quotation_successors(p_tenant, p_request, p_revision)) THEN NULL
    ELSE (
    SELECT encode(sha256(convert_to(coalesce(string_agg(
        x.item_key::text || '|' || x.code || '|' || x.unit || '|' || trim_scale(x.quantity)::text || '|'
            || lower(regexp_replace(btrim(x.description), '\s+', ' ', 'g')),
        E'\n' ORDER BY x.item_key, x.code, x.unit, x.quantity, x.description), ''), 'UTF8')), 'hex')
    FROM (
        SELECT i.item_key, i.code, i.unit, i.quantity, i.description FROM canteiro.quotation_items i
        WHERE p_revision IS NULL AND i.tenant_id = p_tenant AND i.request_id = p_request
        UNION ALL
        SELECT s.item_key, b.code, b.unit, b.quantity, b.description
        FROM canteiro.quotation_successors(p_tenant, p_request, p_revision) s
        JOIN canteiro.budget_items b ON b.tenant_id = p_tenant AND b.id = s.budget_item_id
        WHERE p_revision IS NOT NULL
    ) x) END
$$;

-- ---------------------------------------------------------------------------------------
-- 4. m2 (025). Incidência em contrato global: o regime é lido com o contrato travado, e a
--    troca de regime em curso termina antes.
CREATE OR REPLACE FUNCTION canteiro.guard_contract_global_incidence() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE reg TEXT;
BEGIN
    IF NEW.kind = 'incidence' THEN
        SELECT c.regime INTO reg FROM canteiro.contracts c
            WHERE c.tenant_id = NEW.tenant_id AND c.id = NEW.contract_id FOR UPDATE;
        IF reg = 'global_price' THEN
            PERFORM canteiro.contract_refuse('Contrato por preço global não recebe incidência percentual: o preço global é a soma das etapas. Use o regime de preço unitário para remunerar por incidência.');
        END IF;
    END IF;
    RETURN NEW;
END $$;

COMMENT ON FUNCTION canteiro.quotation_origin_intact(UUID, UUID) IS 'Revisão de origem da cotação sem devolução nem desaprovação depois da cotação (0048).';
