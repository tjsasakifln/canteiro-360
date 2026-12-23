-- Correção da revisão da issue 13 e do achado N-1 da correção da issue 12: defesa em
-- profundidade no banco contra instruções diretas do papel de execução.
-- 1. Editores do rascunho só são acrescentados (nunca removidos); quem grava o rascunho
--    ou suas linhas consta entre os editores; revisão só nasce como rascunho.
-- 2. Aprovação: quem abriu ou editou o rascunho, quem concedeu Gerir projeto a quem
--    editou e quem recebeu de quem editou não aprovam; o vínculo usado é da pessoa, no
--    projeto, com Aprovar alteração, vigente e na versão gravada.
-- 3. Quem entregou não muda; aceite e devolução só com a decisão registrada na mesma
--    versão da entrega; decisão sem a mudança de situação não fecha a transação; o
--    vínculo do aceite é conferido como o da aprovação; delegação também impede.
-- 4. A revisão vigente do projeto é sempre a revisão aprovada.
-- 5. Carteira: revisão do rateio só avança com cabeçalho; revisão de trechos só avança
--    com trechos, salvo quando retira os trechos da revisão anterior.

-- Pessoas ligadas por delegação, na referência, às pessoas informadas: quem concedeu a
-- elas (titular do vínculo de origem) e quem recebeu delas, nos vínculos com algum dos
-- atos. Vínculos revogados ou vencidos contam: a edição ou a entrega já aconteceu.
CREATE FUNCTION canteiro.delegation_peers(p_tenant UUID, p_scope UUID, p_users UUID[], p_actions TEXT[])
    RETURNS UUID[] LANGUAGE sql STABLE SET search_path = pg_catalog AS $$
    SELECT coalesce(array_agg(DISTINCT peer), '{}'::UUID[]) FROM (
        SELECT s.user_id AS peer FROM canteiro.access_grants g
            JOIN canteiro.access_grants s ON s.tenant_id = g.tenant_id AND s.id = g.source_grant_id
            WHERE g.tenant_id = p_tenant AND g.scope_id = p_scope AND g.user_id = ANY(p_users) AND g.actions && p_actions
        UNION
        SELECT g.user_id FROM canteiro.access_grants g
            JOIN canteiro.access_grants s ON s.tenant_id = g.tenant_id AND s.id = g.source_grant_id
            WHERE g.tenant_id = p_tenant AND g.scope_id = p_scope AND s.user_id = ANY(p_users) AND g.actions && p_actions
    ) peers
$$;

-- Vínculo usado numa decisão: da pessoa, na referência, com o ato, vigente agora, na
-- versão gravada e, se delegado, com a origem vigente. Devolve o titular da origem (ou a
-- própria pessoa) para a conferência de impedimento; nulo quando o vínculo não serve.
CREATE FUNCTION canteiro.decision_grant_holder(p_tenant UUID, p_grant UUID, p_version BIGINT, p_actor UUID,
    p_scope UUID, p_action TEXT) RETURNS UUID LANGUAGE sql STABLE SET search_path = pg_catalog AS $$
    SELECT coalesce(s.user_id, g.user_id) FROM canteiro.access_grants g
        LEFT JOIN canteiro.access_grants s ON s.tenant_id = g.tenant_id AND s.id = g.source_grant_id
        WHERE g.tenant_id = p_tenant AND g.id = p_grant AND g.version = p_version AND g.user_id = p_actor
          AND g.scope_id = p_scope AND p_action = ANY(g.actions) AND g.revoked_at IS NULL
          AND g.valid_from <= clock_timestamp() AND (g.valid_until IS NULL OR g.valid_until > clock_timestamp())
          AND (g.source_grant_id IS NULL OR (s.revoked_at IS NULL AND s.valid_from <= clock_timestamp()
               AND (s.valid_until IS NULL OR s.valid_until > clock_timestamp()) AND p_action = ANY(s.actions)))
$$;

-- 1. Editores e nascimento do rascunho.
CREATE FUNCTION canteiro.check_revision_editors() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    IF TG_OP = 'INSERT' THEN
        IF NEW.status <> 'draft' OR NOT (NEW.editors <@ ARRAY[NEW.created_by]) THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Revisão de escopo nasce como rascunho, sem editores além de quem a abriu.';
        END IF;
        RETURN NEW;
    END IF;
    IF NOT (NEW.editors @> OLD.editors) OR NOT (NEW.editors <@ (OLD.editors || NEW.updated_by)) THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Quem editou o rascunho continua registrado; só quem grava é acrescentado.';
    END IF;
    IF OLD.status = 'draft' AND NEW.status = 'draft' AND NOT (NEW.updated_by = ANY(NEW.editors)) THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Quem grava o rascunho passa a constar entre os editores.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.check_revision_editors() FROM PUBLIC;
CREATE TRIGGER check_revision_editors BEFORE INSERT OR UPDATE ON canteiro.project_scope_revisions
    FOR EACH ROW EXECUTE FUNCTION canteiro.check_revision_editors();

-- Marcos, entregas e critérios do rascunho: inclusão e exclusão só por quem consta
-- entre os editores da revisão.
CREATE FUNCTION canteiro.check_revision_content_editor() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE row_value RECORD; who UUID;
BEGIN
    IF TG_OP = 'DELETE' THEN
        row_value := OLD;
        who := NULLIF(current_setting('canteiro.actor_id', true), '')::UUID;
    ELSE
        row_value := NEW;
        who := NEW.created_by;
    END IF;
    IF NOT EXISTS (SELECT 1 FROM canteiro.project_scope_revisions r
        WHERE r.tenant_id = row_value.tenant_id AND r.project_id = row_value.project_id
          AND r.number = row_value.revision AND who = ANY(r.editors)) THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Só quem grava o rascunho altera as linhas dele.';
    END IF;
    IF TG_OP = 'DELETE' THEN RETURN OLD; END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.check_revision_content_editor() FROM PUBLIC;
DO $$
DECLARE t TEXT;
BEGIN
    FOREACH t IN ARRAY ARRAY['project_milestones','project_revision_deliverables','project_revision_criteria'] LOOP
        EXECUTE format('CREATE TRIGGER %I BEFORE INSERT OR DELETE ON canteiro.%I FOR EACH ROW EXECUTE FUNCTION canteiro.check_revision_content_editor()', t || '_editor', t);
    END LOOP;
END $$;

-- 2. Aprovação: segregação também por delegação e vínculo conferido.
CREATE FUNCTION canteiro.check_revision_approver() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE involved UUID[]; holder UUID;
BEGIN
    IF NOT (OLD.status = 'draft' AND NEW.status = 'approved') THEN
        RETURN NEW;
    END IF;
    involved := NEW.editors || NEW.created_by;
    holder := canteiro.decision_grant_holder(NEW.tenant_id, NEW.approval_grant_id, NEW.approval_grant_version,
        NEW.approved_by, NEW.project_id, 'approve_change');
    IF holder IS NULL THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A aprovação exige um vínculo vigente de quem aprova, no projeto, com Aprovar alteração.';
    END IF;
    involved := involved || canteiro.delegation_peers(NEW.tenant_id, NEW.project_id, involved, ARRAY['manage_project']);
    IF NEW.approved_by = ANY(involved) OR holder = ANY(involved) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Quem abriu ou editou o rascunho, ou está ligado por delegação a quem editou, não o aprova.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.check_revision_approver() FROM PUBLIC;
CREATE TRIGGER check_revision_approver BEFORE UPDATE ON canteiro.project_scope_revisions
    FOR EACH ROW EXECUTE FUNCTION canteiro.check_revision_approver();

-- Mensagens separadas para cada motivo da recusa da aprovação (mesma regra da 0019).
CREATE OR REPLACE FUNCTION canteiro.check_scope_approval() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE previous INTEGER;
BEGIN
    IF NOT (OLD.status = 'draft' AND NEW.status = 'approved') THEN
        RETURN NULL;
    END IF;
    SELECT max(r.number) INTO previous FROM canteiro.project_scope_revisions r
        WHERE r.tenant_id = NEW.tenant_id AND r.project_id = NEW.project_id
          AND r.status IN ('approved','superseded') AND r.number <> NEW.number;
    IF NEW.based_on IS DISTINCT FROM previous THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A revisão não pode ser aprovada: ela não parte da última revisão aprovada.';
    END IF;
    IF NEW.based_on IS NOT NULL AND char_length(btrim(NEW.change_reason)) < 5 THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A revisão não pode ser aprovada: informe o motivo da mudança do escopo.';
    END IF;
    IF char_length(btrim(NEW.scope_text)) < 2
       OR NOT EXISTS (SELECT 1 FROM canteiro.project_revision_deliverables d
            WHERE d.tenant_id = NEW.tenant_id AND d.project_id = NEW.project_id AND d.revision = NEW.number)
       OR EXISTS (SELECT 1 FROM canteiro.project_revision_deliverables d
            WHERE d.tenant_id = NEW.tenant_id AND d.project_id = NEW.project_id AND d.revision = NEW.number
              AND (num_nonnulls(d.responsible_member_id, d.responsible_professional_id) = 0
                   OR NOT EXISTS (SELECT 1 FROM canteiro.project_revision_criteria c
                        WHERE c.tenant_id = d.tenant_id AND c.project_id = d.project_id AND c.revision = d.revision AND c.code = d.code))) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A revisão não pode ser aprovada: descreva o escopo e dê a toda entrega responsável e ao menos um critério de aceite.';
    END IF;
    IF EXISTS (SELECT 1 FROM canteiro.project_deliverables s
        WHERE s.tenant_id = NEW.tenant_id AND s.project_id = NEW.project_id AND s.status IN ('accepted','delivered')
          AND (
            (SELECT to_jsonb(x) - 'revision' - 'position' - 'created_by' FROM canteiro.project_revision_deliverables x
              WHERE x.tenant_id = s.tenant_id AND x.project_id = s.project_id AND x.revision = NEW.number AND x.code = s.code)
            IS DISTINCT FROM
            (SELECT to_jsonb(x) - 'revision' - 'position' - 'created_by' FROM canteiro.project_revision_deliverables x
              WHERE x.tenant_id = s.tenant_id AND x.project_id = s.project_id AND x.revision = previous AND x.code = s.code)
            OR (SELECT array_agg(c.text ORDER BY c.position) FROM canteiro.project_revision_criteria c
              WHERE c.tenant_id = s.tenant_id AND c.project_id = s.project_id AND c.revision = NEW.number AND c.code = s.code)
            IS DISTINCT FROM
            (SELECT array_agg(c.text ORDER BY c.position) FROM canteiro.project_revision_criteria c
              WHERE c.tenant_id = s.tenant_id AND c.project_id = s.project_id AND c.revision = previous AND c.code = s.code)))
       OR EXISTS (SELECT 1 FROM canteiro.project_deliverables s
        JOIN canteiro.project_revision_deliverables x ON x.tenant_id = s.tenant_id AND x.project_id = s.project_id
             AND x.revision = NEW.number AND x.code = s.code
        WHERE s.tenant_id = NEW.tenant_id AND s.project_id = NEW.project_id AND s.status = 'cancelled') THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Entrega aceita ou aguardando aceite não muda nem sai do escopo; entrega cancelada não volta com o mesmo código.';
    END IF;
    RETURN NULL;
END $$;

-- 3. Entrega: quem entregou é permanente enquanto entregue ou aceita; entrar em
--    entregue grava quem faz a mudança; aceite e devolução exigem a decisão da mesma
--    pessoa, na versão da entrega.
CREATE FUNCTION canteiro.check_deliverable_change() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    IF OLD.status = 'delivered' AND NEW.status IN ('delivered','accepted')
       AND (NEW.delivered_by IS DISTINCT FROM OLD.delivered_by OR NEW.delivered_at IS DISTINCT FROM OLD.delivered_at) THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Quem registrou a entrega e quando não mudam.';
    END IF;
    IF NEW.status = 'delivered' AND OLD.status <> 'delivered' AND NEW.delivered_by IS DISTINCT FROM NEW.updated_by THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'A entrega é registrada em nome de quem faz o registro.';
    END IF;
    IF OLD.status = 'delivered' AND NEW.status IN ('accepted','in_progress') AND NOT EXISTS (
        SELECT 1 FROM canteiro.project_deliverable_decisions x
        WHERE x.tenant_id = OLD.tenant_id AND x.deliverable_id = OLD.id AND x.deliverable_version = OLD.version
          AND x.created_by = NEW.updated_by
          AND x.decision = CASE NEW.status WHEN 'accepted' THEN 'accepted' ELSE 'returned' END) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Aceite ou devolução só com a decisão registrada sobre esta versão da entrega.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.check_deliverable_change() FROM PUBLIC;
CREATE TRIGGER check_deliverable_change BEFORE UPDATE ON canteiro.project_deliverables
    FOR EACH ROW EXECUTE FUNCTION canteiro.check_deliverable_change();

-- Decisão: versão atual da entrega, vínculo de Dar aceite técnico conferido e
-- impedimento também por delegação de quem entregou ou responde pela entrega.
CREATE FUNCTION canteiro.check_decision_grant() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE d canteiro.project_deliverables; involved UUID[]; holder UUID;
BEGIN
    SELECT * INTO d FROM canteiro.project_deliverables WHERE tenant_id = NEW.tenant_id AND id = NEW.deliverable_id;
    IF d.version IS DISTINCT FROM NEW.deliverable_version THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A decisão se refere a uma versão antiga da entrega.';
    END IF;
    holder := canteiro.decision_grant_holder(NEW.tenant_id, NEW.grant_id, NEW.grant_version, NEW.created_by,
        NEW.project_id, 'technical_accept');
    IF holder IS NULL THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A decisão exige um vínculo vigente de quem decide, no projeto, com Dar aceite técnico.';
    END IF;
    involved := array_remove(ARRAY[d.delivered_by, NEW.responsible_member_id], NULL);
    involved := involved || canteiro.delegation_peers(NEW.tenant_id, NEW.project_id, involved,
        ARRAY['manage_project','record_execution','technical_accept']);
    IF NEW.created_by = ANY(involved) OR holder = ANY(involved) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Quem registrou a entrega ou responde por ela, ou está ligado por delegação a essa pessoa, não decide o aceite.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.check_decision_grant() FROM PUBLIC;
CREATE TRIGGER check_decision_grant BEFORE INSERT ON canteiro.project_deliverable_decisions
    FOR EACH ROW EXECUTE FUNCTION canteiro.check_decision_grant();

-- Decisão sem a mudança de situação correspondente não fecha a transação.
CREATE FUNCTION canteiro.check_decision_applied() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM canteiro.project_deliverables d
        WHERE d.tenant_id = NEW.tenant_id AND d.id = NEW.deliverable_id AND d.version > NEW.deliverable_version
          AND (NEW.decision <> 'accepted' OR d.status = 'accepted')) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A decisão de aceite ou devolução exige a mudança da situação da entrega na mesma operação.';
    END IF;
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION canteiro.check_decision_applied() FROM PUBLIC;
CREATE CONSTRAINT TRIGGER check_decision_applied AFTER INSERT ON canteiro.project_deliverable_decisions
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION canteiro.check_decision_applied();

-- 4. Revisão vigente: o projeto aponta para a revisão aprovada; aprovar e substituir só
--    fecham com o projeto apontando para a revisão aprovada.
CREATE FUNCTION canteiro.check_current_revision() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE project UUID; tenant UUID;
BEGIN
    IF TG_TABLE_NAME = 'projects' THEN
        project := NEW.id;
    ELSE
        project := NEW.project_id;
    END IF;
    tenant := NEW.tenant_id;
    IF EXISTS (SELECT 1 FROM canteiro.projects p WHERE p.tenant_id = tenant AND p.id = project
        AND p.current_revision IS DISTINCT FROM (SELECT r.number FROM canteiro.project_scope_revisions r
            WHERE r.tenant_id = tenant AND r.project_id = project AND r.status = 'approved')) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A revisão vigente do projeto precisa ser a revisão aprovada do escopo.';
    END IF;
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION canteiro.check_current_revision() FROM PUBLIC;
CREATE CONSTRAINT TRIGGER check_current_revision AFTER UPDATE ON canteiro.projects
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION canteiro.check_current_revision();
CREATE CONSTRAINT TRIGGER check_current_revision AFTER UPDATE ON canteiro.project_scope_revisions
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION canteiro.check_current_revision();

-- 5. Carteira: revisão nova de rateio tem cabeçalho; revisão nova de trechos tem trechos,
--    salvo quando retira os trechos que a revisão anterior tinha.
CREATE FUNCTION canteiro.check_portfolio_revision_content() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    IF NEW.allocation_revision IS DISTINCT FROM OLD.allocation_revision AND NOT EXISTS (
        SELECT 1 FROM canteiro.work_allocations a
        WHERE a.tenant_id = NEW.tenant_id AND a.work_id = NEW.id AND a.revision = NEW.allocation_revision) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A revisão do rateio só avança com o rateio gravado.';
    END IF;
    IF NEW.segments_revision IS DISTINCT FROM OLD.segments_revision AND NOT EXISTS (
        SELECT 1 FROM canteiro.work_segments s
        WHERE s.tenant_id = NEW.tenant_id AND s.work_id = NEW.id AND s.revision IN (NEW.segments_revision, OLD.segments_revision)) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A revisão de trechos só avança com trechos gravados ou para retirar os trechos existentes.';
    END IF;
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION canteiro.check_portfolio_revision_content() FROM PUBLIC;
CREATE CONSTRAINT TRIGGER check_portfolio_revision_content AFTER UPDATE ON canteiro.works
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION canteiro.check_portfolio_revision_content();
