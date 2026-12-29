-- Revisão da correção da issue 23 (023-fix) e revisão da issue 24 (decisões 0020, 0021 e
-- 0022). Nenhuma migração anterior é editada; as funções mudam aqui.
--
-- Issue 24:
-- B1. Fotografia: item de catálogo, ou copiado dele, cujo preço difere do preço de
--     referência em algum elo da cadeia (preço alterado na planilha ou reajustado) conta
--     como preço digitado, com a data da aprovação, e exige justificativa.
-- I2. A fotografia guarda o ato de aprovação da revisão usada; desaprovada e aprovada de
--     novo, a base deixa de valer até a obra ser incluída outra vez (envio e formalização
--     recusados).
-- I3. Escolha de fornecedor com item não cotado (omitido, excluído ou equalizado) não vira
--     base de contrato: os serviços contratados precisam do preço de cada item.
-- m1. Limites da incidência também no banco; ciclo procurado por nó visitado.
-- m3. Revisões-base de contratos formalizados antes da 0045 ficam marcadas.
--
-- Issue 23 (correção):
-- I-A. Escolha de fornecedor que sustenta contrato formalizado continua valendo quando sai
--      revisão nova do orçamento; a revisão de origem da cotação também fica travada.
-- I-B. Quem respondeu por fornecedor numa cotação não cancelada nem substituída não vira
--      administrador (leria os preços internos do orçamento).
-- m2.  O escopo da cotação é comparado pelos serviços sucessores dos cotados, sem depender
--      do código, e a descrição é normalizada (espaços e caixa).
-- m4.  A inclusão como gestora do orçamento também trava o membro.

-- ---------------------------------------------------------------------------------------
-- I2. Ato de aprovação usado em cada obra com base em revisão.
CREATE TABLE canteiro.contract_work_base_acts (
    tenant_id UUID NOT NULL,
    contract_work_id UUID NOT NULL,
    act_id UUID NOT NULL,
    PRIMARY KEY (tenant_id, contract_work_id),
    FOREIGN KEY (tenant_id, contract_work_id) REFERENCES canteiro.contract_works(tenant_id, id) ON DELETE CASCADE
);
ALTER TABLE canteiro.contract_work_base_acts ENABLE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON canteiro.contract_work_base_acts
    USING (tenant_id = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID)
    WITH CHECK (tenant_id = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID);
-- Só o dono lê e grava (o papel de execução não recebe privilégio nesta tabela).
CREATE POLICY owner_only ON canteiro.contract_work_base_acts AS RESTRICTIVE
    USING (canteiro.owner_context()) WITH CHECK (canteiro.owner_context());
REVOKE ALL ON canteiro.contract_work_base_acts FROM PUBLIC;
CREATE TRIGGER contract_work_base_acts_no_truncate BEFORE TRUNCATE ON canteiro.contract_work_base_acts
    FOR EACH STATEMENT EXECUTE FUNCTION canteiro.reject_history_change();

-- Último ato de aprovação da revisão (sem conferência de quem chama: só para o dono).
CREATE FUNCTION canteiro.contract_last_approval(p_tenant UUID, p_revision UUID) RETURNS UUID
    LANGUAGE plpgsql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE prev TEXT := current_setting('canteiro.owner_reads_budget', true); v UUID;
BEGIN
    PERFORM set_config('canteiro.owner_reads_budget', 'on', true);
    SELECT a.id INTO v FROM canteiro.budget_review_acts a
        WHERE a.tenant_id = p_tenant AND a.revision_id = p_revision AND a.action = 'approve'
        ORDER BY a.created_at DESC, a.id DESC LIMIT 1;
    PERFORM set_config('canteiro.owner_reads_budget', coalesce(prev, ''), true);
    RETURN v;
END $$;
REVOKE ALL ON FUNCTION canteiro.contract_last_approval(UUID, UUID) FROM PUBLIC;

-- Cargas iniciais (I2 e m3): a segurança por linha fica desligada para o dono só durante a
-- carga, como nas migrações 0013 e 0039, e é religada em seguida.
ALTER TABLE canteiro.contract_works NO FORCE ROW LEVEL SECURITY;
ALTER TABLE canteiro.contracts NO FORCE ROW LEVEL SECURITY;
ALTER TABLE canteiro.budget_review_acts NO FORCE ROW LEVEL SECURITY;
ALTER TABLE canteiro.budget_revisions NO FORCE ROW LEVEL SECURITY;
-- Obras já incluídas antes desta migração: o ato de aprovação vigente agora.
INSERT INTO canteiro.contract_work_base_acts(tenant_id, contract_work_id, act_id)
SELECT w.tenant_id, w.id, a.id
FROM canteiro.contract_works w
CROSS JOIN LATERAL (SELECT x.id FROM canteiro.budget_review_acts x
    WHERE x.tenant_id = w.tenant_id AND x.revision_id = w.base_id AND x.action = 'approve'
    ORDER BY x.created_at DESC, x.id DESC LIMIT 1) a
WHERE w.base_kind = 'budget_revision';
-- m3: revisões-base de contratos formalizados antes da 0045 ficam marcadas como vinculadas
-- (a guarda da revisão só aceita a marca dentro da formalização; desligada durante a carga).
ALTER TABLE canteiro.budget_revisions DISABLE TRIGGER USER;
UPDATE canteiro.budget_revisions r SET contract_linked = true
WHERE NOT r.contract_linked AND r.state = 'approved' AND EXISTS (
    SELECT 1 FROM canteiro.contract_works w JOIN canteiro.contracts c ON c.tenant_id = w.tenant_id AND c.id = w.contract_id
    WHERE w.tenant_id = r.tenant_id AND w.base_kind = 'budget_revision' AND w.base_id = r.id AND c.state = 'formalized');
ALTER TABLE canteiro.budget_revisions ENABLE TRIGGER USER;
ALTER TABLE canteiro.contract_works FORCE ROW LEVEL SECURITY;
ALTER TABLE canteiro.contracts FORCE ROW LEVEL SECURITY;
ALTER TABLE canteiro.budget_review_acts FORCE ROW LEVEL SECURITY;
ALTER TABLE canteiro.budget_revisions FORCE ROW LEVEL SECURITY;
ALTER TABLE canteiro.contract_work_base_acts FORCE ROW LEVEL SECURITY;

-- ---------------------------------------------------------------------------------------
-- B1 e I2. Fotografia (substitui a da 0045). O preço só conta como do catálogo quando o
-- item, e cada cópia até ele, mantém o preço de referência gravado na inclusão; senão é
-- preço digitado ou alterado no orçamento, com a data da aprovação e justificativa exigida.
-- A fotografia lê a competência da edição do catálogo com os direitos do dono, como lê
-- o orçamento: o gestor do contrato não precisa consultar catálogos para que o item
-- copiado leve a data do preço (sem isto, a data ficava vazia).
DROP POLICY catalog_read ON canteiro.catalog_editions;
CREATE POLICY catalog_read ON canteiro.catalog_editions AS RESTRICTIVE FOR SELECT
    USING (canteiro.owner_reads_budget() OR canteiro.catalog_reader());

CREATE OR REPLACE FUNCTION canteiro.contract_work_snapshot() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE prev TEXT := current_setting('canteiro.owner_reads_budget', true); start_at INTEGER; approved_on DATE; act UUID;
BEGIN
    PERFORM set_config('canteiro.owner_reads_budget', 'on', true);
    PERFORM set_config('canteiro.contract_snapshot', NEW.id::text, true);
    SELECT coalesce(max(s.position), 0) INTO start_at FROM canteiro.contract_services s
        WHERE s.tenant_id = NEW.tenant_id AND s.contract_id = NEW.contract_id;
    IF NEW.base_kind = 'budget_revision' THEN
        SELECT a.id, (a.created_at AT TIME ZONE 'America/Sao_Paulo')::date INTO act, approved_on FROM canteiro.budget_review_acts a
            WHERE a.tenant_id = NEW.tenant_id AND a.revision_id = NEW.base_id AND a.action = 'approve'
            ORDER BY a.created_at DESC, a.id DESC LIMIT 1;
        INSERT INTO canteiro.contract_work_base_acts(tenant_id, contract_work_id, act_id) VALUES (NEW.tenant_id, NEW.id, act);
        INSERT INTO canteiro.contract_services(tenant_id, id, contract_id, contract_work_id, work_id, kind, position,
            group_code, group_title, code, description, unit, quantity, unit_price, line_total, price_date,
            source_kind, source_budget_id, source_revision_id, source_number, source_item_id, source_origin,
            source_catalog_edition_id, created_by, updated_by)
        SELECT NEW.tenant_id, gen_random_uuid(), NEW.contract_id, NEW.id, NEW.work_id, 'priced',
            start_at + row_number() OVER (ORDER BY gp.position, sp.position NULLS FIRST, np.position NULLS FIRST, i.position, i.id)::INTEGER,
            sg.code, g.title, i.code, i.description, i.unit, i.quantity, i.unit_price, i.line_total,
            CASE WHEN root.from_catalog THEN ed.competence ELSE approved_on END,
            'budget_revision', NEW.budget_id, r.id, r.sequence, i.id,
            CASE WHEN root.from_catalog THEN 'catalog' ELSE 'manual' END,
            CASE WHEN root.from_catalog THEN root.origin_edition_id END,
            NEW.created_by, NEW.created_by
        FROM canteiro.budget_items i
        JOIN canteiro.budget_revisions r ON r.tenant_id = i.tenant_id AND r.id = i.revision_id
        JOIN canteiro.budget_nodes n ON n.tenant_id = i.tenant_id AND n.id = i.node_id
        LEFT JOIN canteiro.budget_nodes s1 ON s1.tenant_id = n.tenant_id AND s1.id = n.parent_id
        LEFT JOIN canteiro.budget_nodes s2 ON s2.tenant_id = s1.tenant_id AND s2.id = s1.parent_id
        JOIN canteiro.budget_nodes g ON g.tenant_id = i.tenant_id AND g.id = coalesce(s2.id, s1.id, n.id) AND g.kind = 'group'
        JOIN canteiro.budget_service_groups sg ON sg.tenant_id = g.tenant_id AND sg.id = g.service_group_id
        CROSS JOIN LATERAL (SELECT g.position AS position) gp
        CROSS JOIN LATERAL (SELECT CASE WHEN s2.id IS NOT NULL THEN s1.position WHEN s1.id IS NOT NULL THEN n.position END AS position) sp
        CROSS JOIN LATERAL (SELECT CASE WHEN s2.id IS NOT NULL THEN n.position END AS position) np
        -- Origem raiz: segue as cópias até o item digitado ou do catálogo e confere o preço
        -- de referência em cada elo.
        CROSS JOIN LATERAL (
            WITH RECURSIVE chain(id, origin_kind, origin_item_id, origin_edition_id, unit_price, origin_unit_price, depth) AS (
                SELECT i.id, i.origin_kind, i.origin_item_id, i.origin_edition_id, i.unit_price, i.origin_unit_price, 1
                UNION ALL
                SELECT x.id, x.origin_kind, x.origin_item_id, x.origin_edition_id, x.unit_price, x.origin_unit_price, chain.depth + 1
                FROM canteiro.budget_items x JOIN chain ON x.tenant_id = i.tenant_id AND x.id = chain.origin_item_id
                WHERE chain.origin_kind = 'copy' AND chain.depth < 1000)
            SELECT top.origin_edition_id,
                top.origin_kind = 'catalog'
                AND top.origin_unit_price IS NOT NULL AND i.unit_price = top.origin_unit_price
                AND NOT EXISTS (SELECT 1 FROM chain c WHERE c.origin_unit_price IS NULL OR c.unit_price <> c.origin_unit_price)
                AS from_catalog
            FROM (SELECT c.origin_kind, c.origin_edition_id, c.origin_unit_price FROM chain c
                  WHERE c.origin_kind <> 'copy' ORDER BY c.depth LIMIT 1) top) root
        LEFT JOIN canteiro.catalog_editions ed ON ed.tenant_id = i.tenant_id AND ed.id = root.origin_edition_id
        WHERE i.tenant_id = NEW.tenant_id AND i.revision_id = NEW.base_id AND i.removed_at IS NULL;
    ELSE
        INSERT INTO canteiro.contract_services(tenant_id, id, contract_id, contract_work_id, work_id, kind, position,
            group_code, group_title, code, description, unit, quantity, unit_price, line_total, price_date,
            source_kind, source_budget_id, source_revision_id, source_number, source_item_id, source_decision_id,
            source_proposal_id, source_origin, created_by, updated_by)
        SELECT NEW.tenant_id, gen_random_uuid(), NEW.contract_id, NEW.id, NEW.work_id, 'priced',
            start_at + row_number() OVER (ORDER BY qi.position, qi.id)::INTEGER,
            sg.code, g.title, qi.code, qi.description, qi.unit, qi.quantity, l.unit_price,
            CASE WHEN l.unit_price IS NULL THEN 0 ELSE trunc(qi.quantity * l.unit_price, 2) END,
            (p.submitted_at AT TIME ZONE 'America/Sao_Paulo')::date,
            'supplier_choice', NEW.budget_id, q.revision_id, p.number, qi.budget_item_id, d.id, p.id, 'proposal',
            NEW.created_by, NEW.created_by
        FROM canteiro.quotation_decisions d
        JOIN canteiro.quotation_requests q ON q.tenant_id = d.tenant_id AND q.id = d.request_id
        JOIN canteiro.quotation_proposals p ON p.tenant_id = d.tenant_id AND p.id = d.proposal_id
        JOIN canteiro.quotation_items qi ON qi.tenant_id = d.tenant_id AND qi.request_id = d.request_id
        LEFT JOIN canteiro.quotation_proposal_lines l ON l.tenant_id = p.tenant_id AND l.proposal_id = p.id
            AND l.item_id = qi.id AND l.status = 'quoted'
        JOIN canteiro.budget_items i ON i.tenant_id = qi.tenant_id AND i.id = qi.budget_item_id
        JOIN canteiro.budget_nodes g ON g.tenant_id = i.tenant_id AND g.id = canteiro.budget_node_group(i.tenant_id, i.node_id)
        JOIN canteiro.budget_service_groups sg ON sg.tenant_id = g.tenant_id AND sg.id = g.service_group_id
        WHERE d.tenant_id = NEW.tenant_id AND d.id = NEW.base_id;
    END IF;
    PERFORM set_config('canteiro.contract_snapshot', '', true);
    PERFORM set_config('canteiro.owner_reads_budget', coalesce(prev, ''), true);
    RETURN NULL;
END $$;

-- ---------------------------------------------------------------------------------------
-- I3. Escolha com item não cotado não vira base: cada item precisa de preço da proposta.
CREATE FUNCTION canteiro.contract_choice_complete_value(p_tenant UUID, p_decision UUID) RETURNS boolean
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT EXISTS (SELECT 1 FROM canteiro.quotation_decisions d WHERE d.tenant_id = p_tenant AND d.id = p_decision)
       AND NOT EXISTS (
        SELECT 1 FROM canteiro.quotation_decisions d
        JOIN canteiro.quotation_items qi ON qi.tenant_id = d.tenant_id AND qi.request_id = d.request_id
        WHERE d.tenant_id = p_tenant AND d.id = p_decision
          AND NOT EXISTS (SELECT 1 FROM canteiro.quotation_proposal_lines l WHERE l.tenant_id = d.tenant_id
                          AND l.proposal_id = d.proposal_id AND l.item_id = qi.id AND l.status = 'quoted'
                          AND l.unit_price IS NOT NULL))
$$;
REVOKE ALL ON FUNCTION canteiro.contract_choice_complete_value(UUID, UUID) FROM PUBLIC;

-- A aplicação avisa antes de incluir: só a quem conduz ou aprova a cotação do orçamento.
CREATE FUNCTION canteiro.contract_choice_complete(p_tenant UUID, p_decision UUID) RETURNS boolean
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT canteiro.contract_actor() IS NOT NULL
       AND p_tenant = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID
       AND EXISTS (SELECT 1 FROM canteiro.quotation_decisions d WHERE d.tenant_id = p_tenant AND d.id = p_decision
                   AND canteiro.quotation_reader(d.budget_id))
       AND canteiro.contract_choice_complete_value(p_tenant, p_decision)
$$;
REVOKE ALL ON FUNCTION canteiro.contract_choice_complete(UUID, UUID) FROM PUBLIC;

CREATE FUNCTION canteiro.guard_contract_work_choice() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
BEGIN
    IF NEW.base_kind = 'supplier_choice' AND NOT canteiro.contract_choice_complete_value(NEW.tenant_id, NEW.base_id) THEN
        PERFORM canteiro.contract_refuse('A proposta escolhida tem item não cotado (omitido, excluído ou equalizado) e não vira serviços contratados. Use a revisão aprovada do orçamento como base.');
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_contract_work_choice() FROM PUBLIC;
CREATE TRIGGER guard_contract_work_choice BEFORE INSERT ON canteiro.contract_works
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_contract_work_choice();

-- ---------------------------------------------------------------------------------------
-- I-A e I2. Bases atuais (substitui a da 0043).
-- * Rascunho e enviado: a base vale com o valor atual e, na revisão, com o mesmo ato de
--   aprovação usado na fotografia (desaprovada e aprovada de novo, deixa de valer).
-- * Formalizado: a escolha de fornecedor continua aprovada com o mesmo valor; revisão nova
--   do orçamento não a desfaz (os valores contratados estão fotografados).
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
              END)
$$;

-- I-A. Revisão de origem da cotação cuja escolha sustenta contrato formalizado: também não
-- é desaprovada. A guarda (substitui a da 0043) espera a formalização em curso.
CREATE OR REPLACE FUNCTION canteiro.contract_base_held(p_tenant UUID, p_base UUID) RETURNS boolean LANGUAGE sql STABLE
    SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT EXISTS (SELECT 1 FROM canteiro.contract_works w JOIN canteiro.contracts c ON c.tenant_id = w.tenant_id AND c.id = w.contract_id
                   WHERE w.tenant_id = p_tenant AND w.base_id = p_base AND c.state = 'formalized')
        OR EXISTS (SELECT 1 FROM canteiro.contract_works w
                   JOIN canteiro.contracts c ON c.tenant_id = w.tenant_id AND c.id = w.contract_id
                   JOIN canteiro.quotation_decisions d ON d.tenant_id = w.tenant_id AND d.id = w.base_id
                   JOIN canteiro.quotation_requests q ON q.tenant_id = d.tenant_id AND q.id = d.request_id
                   WHERE w.tenant_id = p_tenant AND w.base_kind = 'supplier_choice' AND q.revision_id = p_base
                     AND c.state = 'formalized')
$$;
REVOKE ALL ON FUNCTION canteiro.contract_base_held(UUID, UUID) FROM PUBLIC;

CREATE OR REPLACE FUNCTION canteiro.guard_contract_base() RETURNS trigger LANGUAGE plpgsql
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
    IF canteiro.contract_base_held(NEW.tenant_id, base) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', CONSTRAINT = 'contract_base_locked',
            MESSAGE = 'Esta base sustenta contrato formalizado e não é desfeita; a mudança segue por aditivo.';
    END IF;
    RETURN NEW;
END $$;

-- A formalização trava também a revisão de origem de cada escolha ligada, antes das
-- demais conferências (o nome faz esta guarda rodar primeiro).
CREATE FUNCTION canteiro.contract_lock_choice_origin() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE prev TEXT;
BEGIN
    IF OLD.state = 'submitted' AND NEW.state = 'formalized' THEN
        prev := current_setting('canteiro.owner_reads_budget', true);
        PERFORM set_config('canteiro.owner_reads_budget', 'on', true);
        PERFORM 1 FROM canteiro.budget_revisions r
            JOIN canteiro.quotation_requests q ON q.tenant_id = r.tenant_id AND q.revision_id = r.id
            JOIN canteiro.quotation_decisions d ON d.tenant_id = q.tenant_id AND d.request_id = q.id
            JOIN canteiro.contract_works w ON w.tenant_id = d.tenant_id AND w.base_id = d.id AND w.base_kind = 'supplier_choice'
            WHERE w.tenant_id = NEW.tenant_id AND w.contract_id = NEW.id FOR SHARE OF r;
        PERFORM set_config('canteiro.owner_reads_budget', coalesce(prev, ''), true);
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.contract_lock_choice_origin() FROM PUBLIC;
CREATE TRIGGER a_contract_lock_choice_origin BEFORE UPDATE ON canteiro.contracts
    FOR EACH ROW EXECUTE FUNCTION canteiro.contract_lock_choice_origin();

-- Aviso da aplicação (substitui o da 0043), com a mesma regra da guarda.
CREATE OR REPLACE FUNCTION canteiro.contract_base_locked(p_tenant UUID, p_budget UUID, p_base UUID) RETURNS boolean LANGUAGE sql STABLE
    SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT canteiro.contract_actor() IS NOT NULL
       AND p_tenant = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID
       AND (canteiro.budget_grant(p_budget, 'approve_budget') OR canteiro.budget_grant(p_budget, 'manage_quotation'))
       AND EXISTS (SELECT 1 FROM canteiro.contract_works w WHERE w.tenant_id = p_tenant AND w.budget_id = p_budget)
       AND canteiro.contract_base_held(p_tenant, p_base)
$$;

-- ---------------------------------------------------------------------------------------
-- m1 (issue 24). Limites da incidência no banco, com o contrato travado antes da guarda.
CREATE FUNCTION canteiro.contract_incidence_limits() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE i RECORD; n INTEGER; cap INTEGER;
BEGIN
    IF TG_TABLE_NAME = 'contract_services' THEN
        IF NEW.kind = 'incidence' THEN
            PERFORM 1 FROM canteiro.contracts c WHERE c.tenant_id = NEW.tenant_id AND c.id = NEW.contract_id FOR UPDATE;
            IF (SELECT count(*) FROM canteiro.contract_services s WHERE s.tenant_id = NEW.tenant_id
                AND s.contract_id = NEW.contract_id AND s.kind = 'incidence') >= 20 THEN
                PERFORM canteiro.contract_refuse('O contrato chegou ao limite de 20 incidências.');
            END IF;
        END IF;
        RETURN NEW;
    END IF;
    -- m2 (issue 24): a autoinclusão tem recusa própria, antes da conferência do ciclo.
    IF NEW.service_id = NEW.incidence_id THEN
        PERFORM canteiro.contract_refuse('A incidência não inclui nem exclui a si mesma.');
    END IF;
    SELECT s.contract_id, s.list_version INTO i FROM canteiro.contract_services s
        WHERE s.tenant_id = NEW.tenant_id AND s.id = NEW.incidence_id;
    IF FOUND THEN
        PERFORM 1 FROM canteiro.contracts c WHERE c.tenant_id = NEW.tenant_id AND c.id = i.contract_id FOR UPDATE;
        SELECT count(*) INTO n FROM canteiro.contract_incidence_bases b WHERE b.tenant_id = NEW.tenant_id
            AND b.incidence_id = NEW.incidence_id AND b.list_version = NEW.list_version AND b.entry_kind = NEW.entry_kind;
        cap := CASE NEW.entry_kind WHEN 'title' THEN 200 WHEN 'exclude' THEN 2000 ELSE 20 END;
        IF n >= cap THEN
            PERFORM canteiro.contract_refuse('A lista da incidência passa do limite (200 títulos, 2.000 exclusões, 20 incidências).');
        END IF;
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.contract_incidence_limits() FROM PUBLIC;
CREATE TRIGGER a_contract_incidence_limits BEFORE INSERT ON canteiro.contract_services
    FOR EACH ROW EXECUTE FUNCTION canteiro.contract_incidence_limits();
CREATE TRIGGER a_contract_incidence_limits BEFORE INSERT ON canteiro.contract_incidence_bases
    FOR EACH ROW EXECUTE FUNCTION canteiro.contract_incidence_limits();

-- Ciclo por nó visitado: cada par (início, nó) aparece uma vez, sem limite de profundidade.
CREATE OR REPLACE FUNCTION canteiro.contract_incidence_cycle(p_tenant UUID, p_contract UUID, p_from UUID, p_to UUID)
    RETURNS boolean LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    WITH RECURSIVE edges(src, dst) AS (
        SELECT b.incidence_id, b.service_id FROM canteiro.contract_incidence_bases b
        JOIN canteiro.contract_services s ON s.tenant_id = b.tenant_id AND s.id = b.incidence_id
            AND s.list_version = b.list_version
        WHERE b.tenant_id = p_tenant AND s.contract_id = p_contract AND b.entry_kind = 'incidence'
        UNION
        SELECT p_from, p_to WHERE p_from IS NOT NULL AND p_to IS NOT NULL),
    walk(start, node) AS (
        SELECT src, dst FROM edges
        UNION
        SELECT w.start, e.dst FROM walk w JOIN edges e ON e.src = w.node)
    SELECT EXISTS (SELECT 1 FROM walk WHERE start = node)
$$;

-- ---------------------------------------------------------------------------------------
-- I-B (023-fix). Quem respondeu por fornecedor numa cotação que ainda vale (convite não
-- retirado, cotação não cancelada nem substituída) não vira administrador.
CREATE FUNCTION canteiro.quotation_responder_kept(p_tenant UUID, p_user UUID) RETURNS boolean
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT EXISTS (SELECT 1 FROM canteiro.quotation_invitations i
        JOIN canteiro.quotation_requests q ON q.tenant_id = i.tenant_id AND q.id = i.request_id
        WHERE i.tenant_id = p_tenant AND i.responder_id = p_user
          AND i.state <> 'withdrawn' AND q.state IN ('draft','open','closed'))
$$;
REVOKE ALL ON FUNCTION canteiro.quotation_responder_kept(UUID, UUID) FROM PUBLIC;

-- A aplicação avisa antes: só ao administrador da empresa da sessão.
CREATE FUNCTION canteiro.quotation_responder_admin_block(p_tenant UUID, p_user UUID) RETURNS boolean
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT p_tenant = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID
       AND canteiro.actor_is_admin()
       AND canteiro.quotation_responder_kept(p_tenant, p_user)
$$;
REVOKE ALL ON FUNCTION canteiro.quotation_responder_admin_block(UUID, UUID) FROM PUBLIC;

-- Passa a rodar com os direitos do dono: a conferência nova não é executável pelo papel de
-- execução.
CREATE OR REPLACE FUNCTION canteiro.check_quotation_responder() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
BEGIN
    IF TG_TABLE_NAME = 'organization_members' THEN
        IF NEW.role = 'administrator' AND OLD.role IS DISTINCT FROM 'administrator'
           AND canteiro.quotation_responder_kept(NEW.tenant_id, NEW.user_id) THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Esta pessoa respondeu por um fornecedor numa cotação que ainda vale e não vira administradora.';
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

-- m4 (023-fix). A inclusão como gestora do orçamento trava o membro, como a promoção.
CREATE TRIGGER a_lock_quotation_responder BEFORE INSERT ON canteiro.budget_managers
    FOR EACH ROW EXECUTE FUNCTION canteiro.lock_quotation_responder();

-- ---------------------------------------------------------------------------------------
-- m2 (023-fix). Escopo pela sucessão dos serviços cotados.
-- Serviços da revisão que sucedem (pela cadeia de criação de revisões) os serviços cotados,
-- com a chave do item na cotação. Lida com os direitos de quem chama.
CREATE FUNCTION canteiro.quotation_successors(p_tenant UUID, p_request UUID, p_revision UUID)
    RETURNS TABLE(budget_item_id UUID, item_key UUID) LANGUAGE sql STABLE SET search_path = pg_catalog AS $$
    WITH RECURSIVE quoted AS (
        SELECT i.budget_item_id, i.item_key FROM canteiro.quotation_items i
        WHERE i.tenant_id = p_tenant AND i.request_id = p_request),
    back(item_id, cur, depth) AS (
        SELECT b.id, b.id, 0 FROM canteiro.budget_items b
        WHERE b.tenant_id = p_tenant AND b.revision_id = p_revision AND b.removed_at IS NULL
        UNION ALL
        SELECT back.item_id, x.predecessor_item_id, back.depth + 1 FROM back
        JOIN canteiro.budget_items x ON x.tenant_id = p_tenant AND x.id = back.cur
        WHERE x.predecessor_item_id IS NOT NULL AND back.depth < 1000
          AND back.cur NOT IN (SELECT q.budget_item_id FROM quoted q))
    SELECT DISTINCT back.item_id, q.item_key FROM back JOIN quoted q ON q.budget_item_id = back.cur
$$;
REVOKE ALL ON FUNCTION canteiro.quotation_successors(UUID, UUID, UUID) FROM PUBLIC;

CREATE OR REPLACE FUNCTION canteiro.quotation_scope_signature(p_tenant UUID, p_request UUID, p_revision UUID) RETURNS TEXT LANGUAGE sql STABLE
    SET search_path = pg_catalog AS $$
    -- Com p_revision nulo, o retrato gravado na cotação; com p_revision, os serviços da
    -- revisão que sucedem os cotados (o serviço retirado falta e muda o resumo).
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
    ) x
$$;

COMMENT ON TABLE canteiro.contract_work_base_acts IS 'Ato de aprovação da revisão usado na fotografia da obra do contrato (0046).';
