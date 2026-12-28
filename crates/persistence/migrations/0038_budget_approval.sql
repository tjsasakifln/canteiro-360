-- Conferência, finalização e aprovação de revisão de orçamento (issue 21; decisão 0019).
-- A aplicação confere, calcula, autoriza e compara a prévia; o banco repete, contra
-- instrução direta do papel de execução:
-- 1. quem confere (Conferir orçamento) e quem aprova (Aprovar orçamento) leem o
--    orçamento na referência exata;
-- 2. o que a aprovação confere (gestores, vínculos, regra e obrigações técnicas da
--    referência do orçamento) toma a mesma trava da aprovação ao mudar;
-- 3. quem alterou cada revisão fica registrado pelo próprio banco, a cada avanço de
--    versão pela planilha, e não pode ser apagado nem trocado;
-- 4. cada ato (finalizar, devolver, assinar a aprovação, aprovar, desaprovar) é um
--    registro definitivo, só de inclusão, em nome de quem age, com vínculo vigente no
--    orçamento, na versão atual da revisão e conferido pela regra de aprovação:
--    alçada, quantidade de aprovações, impedimento de quem alterou ou finalizou a revisão
--    e de quem está ligado a essas pessoas por delegação;
-- 5. a situação da revisão só muda junto com o ato correspondente da mesma transação e
--    sem mudar mais nada; a planilha não muda na transação que finaliza;
-- 6. a revisão vinculada a contrato não volta para conferência;
-- 7. a revisão finalizada, à espera de aprovação, também conta como em preparação: uma
--    só por variação (decisão 0018, R2, estendida pela decisão 0019).

-- 7. Uma revisão em preparação (em conferência ou finalizada) por variação.
DROP INDEX canteiro.budget_revisions_preparing;
CREATE UNIQUE INDEX budget_revisions_preparing ON canteiro.budget_revisions (tenant_id, variation_id)
    WHERE state IN ('in_review', 'finalized') AND NOT contract_linked;

-- 1. Leitura.
DROP POLICY budget_reader ON canteiro.budgets;
CREATE POLICY budget_reader ON canteiro.budgets AS RESTRICTIVE FOR SELECT
    USING (canteiro.actor_is_admin() OR canteiro.budget_grant(id, 'view') OR canteiro.budget_grant(id, 'edit_budget')
           OR canteiro.budget_grant(id, 'review_budget') OR canteiro.budget_grant(id, 'approve_budget'));
DROP POLICY budget_reader ON canteiro.budget_revisions;
CREATE POLICY budget_reader ON canteiro.budget_revisions AS RESTRICTIVE FOR SELECT
    USING (canteiro.actor_is_admin() OR canteiro.budget_grant(budget_id, 'view') OR canteiro.budget_grant(budget_id, 'edit_budget')
           OR canteiro.budget_grant(budget_id, 'review_budget') OR canteiro.budget_grant(budget_id, 'approve_budget'));

-- 2. Trava da referência: a aprovação a toma antes de carregar a conferência; quem muda
-- gestores, vínculos, regra de aprovação ou obrigações técnicas da referência espera.
CREATE FUNCTION canteiro.budget_review_scope_lock(p_tenant UUID, p_scope UUID) RETURNS void LANGUAGE sql
    SET search_path = pg_catalog AS $$
    SELECT pg_advisory_xact_lock(hashtextextended('canteiro.budget_review:' || p_tenant::text || ':' || p_scope::text, 0))
$$;
REVOKE ALL ON FUNCTION canteiro.budget_review_scope_lock(UUID, UUID) FROM PUBLIC;

CREATE FUNCTION canteiro.lock_budget_review_scope() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE row_data JSONB := to_jsonb(CASE WHEN TG_OP = 'DELETE' THEN OLD ELSE NEW END);
BEGIN
    PERFORM canteiro.budget_review_scope_lock((row_data->>'tenant_id')::UUID,
        (row_data->>TG_ARGV[0])::UUID);
    RETURN CASE WHEN TG_OP = 'DELETE' THEN OLD ELSE NEW END;
END $$;
REVOKE ALL ON FUNCTION canteiro.lock_budget_review_scope() FROM PUBLIC;
DO $$
DECLARE t TEXT; c TEXT;
BEGIN
    FOR t, c IN SELECT * FROM (VALUES ('budget_managers','budget_id'), ('access_grants','scope_id'), ('access_policies','scope_id'),
        ('technical_records','scope_id'), ('technical_record_relations','scope_id'), ('technical_designations','scope_id'),
        ('technical_obligations','scope_id'), ('technical_exceptions','scope_id')) v(t, c) LOOP
        -- O nome faz esta trava vir antes dos demais gatilhos da tabela.
        EXECUTE format('CREATE TRIGGER %I BEFORE INSERT OR UPDATE OR DELETE ON canteiro.%I FOR EACH ROW EXECUTE FUNCTION canteiro.lock_budget_review_scope(%L)',
            'a0_budget_review_lock', t, c);
    END LOOP;
END $$;

-- 3. Quem alterou a revisão.
CREATE TABLE canteiro.budget_revision_editors (
    tenant_id UUID NOT NULL,
    revision_id UUID NOT NULL,
    user_id UUID NOT NULL REFERENCES canteiro_auth.users(id),
    first_version BIGINT NOT NULL CHECK (first_version > 0),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, revision_id, user_id),
    FOREIGN KEY (tenant_id, revision_id) REFERENCES canteiro.budget_revisions(tenant_id, id)
);

-- Dono do esquema: o papel de execução só lê a lista.
CREATE FUNCTION canteiro.note_budget_revision_editor() RETURNS trigger LANGUAGE plpgsql SECURITY DEFINER
    SET search_path = pg_catalog AS $$
BEGIN
    IF TG_OP = 'INSERT' THEN
        INSERT INTO canteiro.budget_revision_editors(tenant_id, revision_id, user_id, first_version)
            VALUES (NEW.tenant_id, NEW.id, NEW.created_by, NEW.version) ON CONFLICT DO NOTHING;
    ELSIF NEW.state = OLD.state AND NEW.version <> OLD.version THEN
        INSERT INTO canteiro.budget_revision_editors(tenant_id, revision_id, user_id, first_version)
            VALUES (NEW.tenant_id, NEW.id, NEW.updated_by, NEW.version) ON CONFLICT DO NOTHING;
    END IF;
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION canteiro.note_budget_revision_editor() FROM PUBLIC;
CREATE TRIGGER note_budget_revision_editor AFTER INSERT OR UPDATE ON canteiro.budget_revisions
    FOR EACH ROW EXECUTE FUNCTION canteiro.note_budget_revision_editor();

-- Revisões já gravadas: quem criou, quem gravou por último e quem registrou operação.
ALTER TABLE canteiro.budget_revisions NO FORCE ROW LEVEL SECURITY;
ALTER TABLE canteiro.budget_operations NO FORCE ROW LEVEL SECURITY;
INSERT INTO canteiro.budget_revision_editors(tenant_id, revision_id, user_id, first_version)
SELECT tenant_id, revision_id, user_id, min(version) FROM (
    SELECT r.tenant_id, r.id AS revision_id, r.created_by AS user_id, 1::BIGINT AS version FROM canteiro.budget_revisions r
    UNION ALL
    SELECT r.tenant_id, r.id, r.updated_by, r.version FROM canteiro.budget_revisions r
    UNION ALL
    SELECT o.tenant_id, o.revision_id, o.actor_id, o.to_version FROM canteiro.budget_operations o
) seen GROUP BY tenant_id, revision_id, user_id;
ALTER TABLE canteiro.budget_revisions FORCE ROW LEVEL SECURITY;
ALTER TABLE canteiro.budget_operations FORCE ROW LEVEL SECURITY;

-- 4. Atos da conferência e da aprovação.
CREATE TABLE canteiro.budget_review_acts (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    budget_id UUID NOT NULL,
    revision_id UUID NOT NULL,
    action TEXT NOT NULL CHECK (action IN ('finalize','return','sign','approve','unapprove')),
    -- Versão da revisão em que o ato foi feito; os atos que mudam a situação a avançam.
    revision_version BIGINT NOT NULL CHECK (revision_version > 0),
    -- Resumo SHA-256 do que foi conferido na prévia (finalizar, assinar e aprovar).
    review_hash TEXT CHECK (review_hash IS NULL OR review_hash ~ '^[0-9a-f]{64}$'),
    -- Resumo de cada seção (lista JSON), para dizer o que mudou depois do ato.
    sections TEXT CHECK (sections IS NULL OR octet_length(sections) <= 1024),
    reason TEXT CHECK (reason IS NULL OR (char_length(btrim(reason)) BETWEEN 10 AND 500 AND reason !~ '[[:cntrl:]]')),
    grant_id UUID,
    grant_version BIGINT,
    -- Titular da alçada (a própria pessoa ou a origem da delegação), preenchido pelo banco.
    authority_holder UUID,
    total NUMERIC CHECK (total IS NULL OR (total >= 0 AND scale(total) <= 2)),
    required_approvals SMALLINT CHECK (required_approvals IS NULL OR required_approvals BETWEEN 1 AND 2),
    policy_version BIGINT,
    -- Fotografia aprovada em JSON canônico (texto) e seu SHA-256, só na aprovação.
    snapshot TEXT CHECK (snapshot IS NULL OR octet_length(snapshot) <= 33554432),
    snapshot_sha256 TEXT CHECK (snapshot_sha256 IS NULL OR snapshot_sha256 ~ '^[0-9a-f]{64}$'),
    approval_id UUID,
    actor_id UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, budget_id) REFERENCES canteiro.budgets(tenant_id, id),
    FOREIGN KEY (tenant_id, revision_id) REFERENCES canteiro.budget_revisions(tenant_id, id),
    FOREIGN KEY (tenant_id, grant_id) REFERENCES canteiro.access_grants(tenant_id, id),
    FOREIGN KEY (tenant_id, approval_id) REFERENCES canteiro.budget_review_acts(tenant_id, id),
    CHECK ((action IN ('finalize','sign','approve')) = (review_hash IS NOT NULL AND sections IS NOT NULL)),
    CHECK ((action IN ('return','unapprove')) = (reason IS NOT NULL)),
    CHECK ((action IN ('sign','approve','unapprove')) = (grant_id IS NOT NULL AND grant_version IS NOT NULL)),
    CHECK ((action IN ('sign','approve')) = (total IS NOT NULL AND required_approvals IS NOT NULL AND policy_version IS NOT NULL)),
    CHECK ((action = 'approve') = (snapshot IS NOT NULL AND snapshot_sha256 IS NOT NULL)),
    CHECK ((action = 'unapprove') = (approval_id IS NOT NULL))
);
CREATE INDEX budget_review_acts_revision ON canteiro.budget_review_acts (tenant_id, revision_id, created_at);
-- Uma assinatura por pessoa para o mesmo conteúdo da mesma versão.
CREATE UNIQUE INDEX budget_review_acts_signed ON canteiro.budget_review_acts (tenant_id, revision_id, revision_version, review_hash, actor_id)
    WHERE action = 'sign';
-- Um ato que muda a situação por versão da revisão.
CREATE UNIQUE INDEX budget_review_acts_transition ON canteiro.budget_review_acts (tenant_id, revision_id, revision_version)
    WHERE action <> 'sign';
-- Uma desaprovação por aprovação.
CREATE UNIQUE INDEX budget_review_acts_revoked ON canteiro.budget_review_acts (tenant_id, approval_id)
    WHERE action = 'unapprove';

-- Grupo de um nível (grupo, etapa ou subetapa): até dois saltos.
CREATE FUNCTION canteiro.budget_node_group(p_tenant UUID, p_node UUID) RETURNS UUID LANGUAGE sql STABLE
    SET search_path = pg_catalog AS $$
    SELECT coalesce(g.id, s.id, n.id) FROM canteiro.budget_nodes n
        LEFT JOIN canteiro.budget_nodes s ON s.tenant_id = n.tenant_id AND s.id = n.parent_id
        LEFT JOIN canteiro.budget_nodes g ON g.tenant_id = s.tenant_id AND g.id = s.parent_id
        WHERE n.tenant_id = p_tenant AND n.id = p_node
$$;
REVOKE ALL ON FUNCTION canteiro.budget_node_group(UUID, UUID) FROM PUBLIC;

-- Pessoas impedidas de aprovar a revisão quando a regra exige segregação: quem alterou a
-- revisão, quem a finalizou nesta versão e quem está ligado a elas por delegação nos
-- atos de editar, conferir ou aprovar orçamento.
CREATE FUNCTION canteiro.budget_review_impeded(p_tenant UUID, p_budget UUID, p_revision UUID, p_version BIGINT)
    RETURNS UUID[] LANGUAGE plpgsql STABLE SET search_path = pg_catalog AS $$
DECLARE involved UUID[];
BEGIN
    SELECT coalesce(array_agg(DISTINCT u), '{}'::UUID[]) INTO involved FROM (
        SELECT e.user_id AS u FROM canteiro.budget_revision_editors e
            WHERE e.tenant_id = p_tenant AND e.revision_id = p_revision
        UNION
        SELECT a.actor_id FROM canteiro.budget_review_acts a
            WHERE a.tenant_id = p_tenant AND a.revision_id = p_revision AND a.action = 'finalize'
              AND a.revision_version = p_version - 1
    ) x;
    RETURN involved || canteiro.delegation_peers(p_tenant, p_budget, involved,
        ARRAY['edit_budget','review_budget','approve_budget']);
END $$;
REVOKE ALL ON FUNCTION canteiro.budget_review_impeded(UUID, UUID, UUID, BIGINT) FROM PUBLIC;

-- O que o banco confere da conferência: serviços, nenhuma quantidade zero, cronograma
-- definido que fecha 100% em cada grupo com serviços e responsável técnico ativo. As
-- obrigações técnicas e os avisos ficam na aplicação, que grava o resultado com o ato.
CREATE FUNCTION canteiro.budget_revision_complete(p_tenant UUID, p_budget UUID, p_revision UUID) RETURNS boolean
    LANGUAGE sql STABLE SET search_path = pg_catalog AS $$
    SELECT EXISTS (SELECT 1 FROM canteiro.budget_items i WHERE i.tenant_id = p_tenant
               AND i.revision_id = p_revision AND i.removed_at IS NULL)
       AND NOT EXISTS (SELECT 1 FROM canteiro.budget_items i WHERE i.tenant_id = p_tenant
               AND i.revision_id = p_revision AND i.removed_at IS NULL AND i.quantity = 0)
       AND EXISTS (SELECT 1 FROM canteiro.budget_schedules s WHERE s.tenant_id = p_tenant AND s.revision_id = p_revision)
       AND EXISTS (SELECT 1 FROM canteiro.budgets b JOIN canteiro.professionals f ON f.tenant_id = b.tenant_id
               AND f.id = b.technical_professional_id AND f.status = 'active'
               WHERE b.tenant_id = p_tenant AND b.id = p_budget)
       AND NOT EXISTS (
               SELECT 1 FROM (SELECT DISTINCT canteiro.budget_node_group(i.tenant_id, i.node_id) AS g
                   FROM canteiro.budget_items i WHERE i.tenant_id = p_tenant AND i.revision_id = p_revision
                     AND i.removed_at IS NULL) used
               WHERE (SELECT coalesce(sum(c.percent), 0) FROM canteiro.budget_schedule_cells c
                   JOIN canteiro.budget_schedule_periods q ON q.tenant_id = c.tenant_id AND q.id = c.period_id
                   WHERE c.tenant_id = p_tenant AND c.revision_id = p_revision AND c.group_id = used.g) <> 100)
$$;
REVOKE ALL ON FUNCTION canteiro.budget_revision_complete(UUID, UUID, UUID) FROM PUBLIC;

CREATE FUNCTION canteiro.guard_budget_review_act() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE
    actor UUID := canteiro.budget_actor();
    r RECORD;
    p RECORD;
    revision_total NUMERIC;
    needed SMALLINT;
    holder UUID;
    impeded UUID[];
    signers INTEGER;
BEGIN
    IF TG_OP <> 'INSERT' THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Os atos da conferência e da aprovação são definitivos.';
    END IF;
    -- Sem autor não há ato: nenhum processo age em nome do sistema.
    IF actor IS NULL OR NEW.actor_id IS DISTINCT FROM actor THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'O ato é registrado em nome de quem age.';
    END IF;
    NEW.created_at := clock_timestamp();
    SELECT x.budget_id, x.state, x.contract_linked, x.version, x.updated_at INTO r FROM canteiro.budget_revisions x
        WHERE x.tenant_id = NEW.tenant_id AND x.id = NEW.revision_id FOR UPDATE;
    IF NOT FOUND OR r.budget_id IS DISTINCT FROM NEW.budget_id THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'A revisão não está disponível.';
    END IF;
    IF NEW.revision_version IS DISTINCT FROM r.version THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'O ato se refere a uma versão antiga da revisão.';
    END IF;
    NEW.authority_holder := NULL;
    IF NEW.action = 'finalize' THEN
        IF r.state <> 'in_review' OR r.contract_linked THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Só a revisão em conferência e sem contrato é finalizada.';
        END IF;
        IF NOT canteiro.budget_grant(NEW.budget_id, 'review_budget') THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Finalizar exige Conferir orçamento vigente no orçamento.';
        END IF;
        -- A planilha não muda na transação que finaliza.
        IF r.updated_at >= now() THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A revisão mudou nesta transação; confira de novo antes de finalizar.';
        END IF;
        -- O responsável não muda nem é inativado até o fim da transação.
        PERFORM 1 FROM canteiro.budgets b JOIN canteiro.professionals f ON f.tenant_id = b.tenant_id
            AND f.id = b.technical_professional_id WHERE b.tenant_id = NEW.tenant_id AND b.id = NEW.budget_id FOR SHARE;
        IF NOT canteiro.budget_revision_complete(NEW.tenant_id, NEW.budget_id, NEW.revision_id) THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A conferência tem pendências que impedem finalizar.';
        END IF;
        RETURN NEW;
    END IF;
    IF NEW.action = 'return' THEN
        IF r.state <> 'finalized' OR r.contract_linked THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Só a revisão finalizada é devolvida para ajuste.';
        END IF;
        IF NOT (canteiro.budget_grant(NEW.budget_id, 'review_budget') OR canteiro.budget_grant(NEW.budget_id, 'approve_budget')) THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Devolver exige Conferir ou Aprovar orçamento vigente no orçamento.';
        END IF;
        RETURN NEW;
    END IF;
    IF NEW.action = 'unapprove' THEN
        IF r.state <> 'approved' THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Só a revisão aprovada é desaprovada.';
        END IF;
        IF r.contract_linked THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A revisão vinculada a contrato não é desaprovada.';
        END IF;
        holder := canteiro.decision_grant_holder(NEW.tenant_id, NEW.grant_id, NEW.grant_version, actor,
            NEW.budget_id, 'approve_budget');
        IF holder IS NULL OR NOT canteiro.budget_grant(NEW.budget_id, 'approve_budget') THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Desaprovar exige Aprovar orçamento vigente no orçamento.';
        END IF;
        IF NOT EXISTS (SELECT 1 FROM canteiro.budget_review_acts a WHERE a.tenant_id = NEW.tenant_id
               AND a.id = NEW.approval_id AND a.revision_id = NEW.revision_id AND a.action = 'approve'
               AND a.revision_version = r.version - 1) THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A desaprovação se refere à aprovação vigente da revisão.';
        END IF;
        NEW.authority_holder := holder;
        RETURN NEW;
    END IF;
    -- Assinar e aprovar: revisão finalizada, regra de aprovação do orçamento, alçada e
    -- impedimentos.
    IF r.state <> 'finalized' OR r.contract_linked THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Só a revisão finalizada é aprovada.';
    END IF;
    PERFORM canteiro.budget_review_scope_lock(NEW.tenant_id, NEW.budget_id);
    PERFORM 1 FROM canteiro.budgets b JOIN canteiro.professionals f ON f.tenant_id = b.tenant_id
        AND f.id = b.technical_professional_id WHERE b.tenant_id = NEW.tenant_id AND b.id = NEW.budget_id FOR SHARE;
    IF NOT canteiro.budget_revision_complete(NEW.tenant_id, NEW.budget_id, NEW.revision_id) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A conferência tem pendências que impedem aprovar.';
    END IF;
    SELECT x.threshold, x.approvals_above_threshold, x.segregate_proposer, x.version INTO p
        FROM canteiro.access_policies x
        WHERE x.tenant_id = NEW.tenant_id AND x.scope_id = NEW.budget_id AND x.action = 'approve_budget';
    IF NOT FOUND OR p.version IS DISTINCT FROM NEW.policy_version THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A aprovação segue a regra de aprovação vigente do orçamento.';
    END IF;
    SELECT coalesce(sum(i.line_total), 0) INTO revision_total FROM canteiro.budget_items i
        WHERE i.tenant_id = NEW.tenant_id AND i.revision_id = NEW.revision_id AND i.removed_at IS NULL;
    needed := CASE WHEN revision_total >= p.threshold THEN p.approvals_above_threshold ELSE 1 END;
    IF NEW.total IS DISTINCT FROM revision_total OR NEW.required_approvals IS DISTINCT FROM needed THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A aprovação registra o total da revisão e as aprovações exigidas.';
    END IF;
    impeded := CASE WHEN p.segregate_proposer
        THEN canteiro.budget_review_impeded(NEW.tenant_id, NEW.budget_id, NEW.revision_id, r.version) ELSE '{}'::UUID[] END;
    holder := canteiro.decision_grant_holder(NEW.tenant_id, NEW.grant_id, NEW.grant_version, actor,
        NEW.budget_id, 'approve_budget');
    IF holder IS NULL OR NOT canteiro.budget_grant(NEW.budget_id, 'approve_budget')
       OR NOT EXISTS (SELECT 1 FROM canteiro.access_grants g WHERE g.tenant_id = NEW.tenant_id
           AND g.id = NEW.grant_id AND g.max_amount >= revision_total) THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Aprovar exige Aprovar orçamento vigente no orçamento, com alçada para o total.';
    END IF;
    IF actor = ANY(impeded) OR holder = ANY(impeded) THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Quem alterou ou finalizou a revisão, ou está ligado por delegação a essa pessoa, não a aprova.';
    END IF;
    NEW.authority_holder := holder;
    IF NEW.action = 'sign' THEN
        -- O mesmo titular não assina duas vezes o mesmo conteúdo, nem por delegação.
        IF EXISTS (SELECT 1 FROM canteiro.budget_review_acts a WHERE a.tenant_id = NEW.tenant_id
               AND a.revision_id = NEW.revision_id AND a.revision_version = r.version AND a.action = 'sign'
               AND a.review_hash = NEW.review_hash AND (a.authority_holder = holder OR a.actor_id = actor)) THEN
            RAISE EXCEPTION USING ERRCODE = '23505', MESSAGE = 'Esta aprovação já foi registrada para esta versão.';
        END IF;
        RETURN NEW;
    END IF;
    -- Aprovar: quem completa assinou nesta transação; contam as assinaturas do mesmo
    -- conteúdo e versão cujo vínculo ainda vale, com alçada e sem impedimento, de pessoas
    -- e titulares independentes.
    IF NOT EXISTS (SELECT 1 FROM canteiro.budget_review_acts a WHERE a.tenant_id = NEW.tenant_id
           AND a.revision_id = NEW.revision_id AND a.revision_version = r.version AND a.action = 'sign'
           AND a.review_hash = NEW.review_hash AND a.actor_id = actor AND a.created_at >= now()) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A aprovação vem com a assinatura de quem aprova.';
    END IF;
    WITH valid AS (
        SELECT a.actor_id AS signer, canteiro.decision_grant_holder(a.tenant_id, a.grant_id, a.grant_version, a.actor_id,
                a.budget_id, 'approve_budget') AS titular
            FROM canteiro.budget_review_acts a JOIN canteiro.access_grants g ON g.tenant_id = a.tenant_id AND g.id = a.grant_id
            JOIN canteiro.organization_members m ON m.tenant_id = a.tenant_id AND m.user_id = a.actor_id
                AND m.active AND (m.valid_until IS NULL OR m.valid_until > clock_timestamp())
            WHERE a.tenant_id = NEW.tenant_id AND a.revision_id = NEW.revision_id AND a.revision_version = r.version
              AND a.action = 'sign' AND a.review_hash = NEW.review_hash AND g.max_amount >= revision_total
    ), ok AS (
        SELECT v.signer, v.titular FROM valid v
            WHERE v.titular IS NOT NULL AND NOT (v.signer = ANY(impeded)) AND NOT (v.titular = ANY(impeded))
    )
    SELECT CASE
        WHEN EXISTS (SELECT 1 FROM ok x JOIN ok y ON x.signer <> y.signer AND x.titular <> y.titular
                     AND x.signer <> y.titular AND x.titular <> y.signer) THEN 2
        WHEN EXISTS (SELECT 1 FROM ok) THEN 1 ELSE 0 END INTO signers;
    IF signers < needed THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Faltam aprovações independentes para esta revisão.';
    END IF;
    IF NEW.snapshot_sha256 IS DISTINCT FROM encode(sha256(convert_to(NEW.snapshot, 'UTF8')), 'hex') THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'O resumo SHA-256 é o da fotografia aprovada.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_budget_review_act() FROM PUBLIC;
CREATE TRIGGER guard_budget_review_act BEFORE INSERT OR UPDATE OR DELETE ON canteiro.budget_review_acts
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_budget_review_act();
CREATE TRIGGER budget_review_acts_no_truncate BEFORE TRUNCATE ON canteiro.budget_review_acts
    FOR EACH STATEMENT EXECUTE FUNCTION canteiro.reject_history_change();
CREATE TRIGGER budget_revision_editors_history BEFORE UPDATE OR DELETE ON canteiro.budget_revision_editors
    FOR EACH ROW EXECUTE FUNCTION canteiro.reject_history_change();
CREATE TRIGGER budget_revision_editors_no_truncate BEFORE TRUNCATE ON canteiro.budget_revision_editors
    FOR EACH STATEMENT EXECUTE FUNCTION canteiro.reject_history_change();

-- O ato que muda a situação termina com a revisão na nova situação e na versão seguinte.
CREATE FUNCTION canteiro.check_budget_review_act() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE expected TEXT;
BEGIN
    IF NEW.action = 'sign' THEN RETURN NULL; END IF;
    expected := CASE NEW.action WHEN 'finalize' THEN 'finalized' WHEN 'approve' THEN 'approved' ELSE 'in_review' END;
    IF NOT EXISTS (SELECT 1 FROM canteiro.budget_revisions x WHERE x.tenant_id = NEW.tenant_id AND x.id = NEW.revision_id
           AND x.state = expected AND x.version = NEW.revision_version + 1) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'O ato muda a situação da revisão na mesma transação.';
    END IF;
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION canteiro.check_budget_review_act() FROM PUBLIC;
CREATE CONSTRAINT TRIGGER check_budget_review_act AFTER INSERT ON canteiro.budget_review_acts
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION canteiro.check_budget_review_act();

-- 5. Situação da revisão: só com o ato da mesma transação, e nada mais muda junto.
CREATE OR REPLACE FUNCTION canteiro.guard_budget_revision() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE src RECORD; act TEXT;
BEGIN
    IF TG_OP = 'INSERT' THEN
        IF NEW.created_by IS DISTINCT FROM canteiro.budget_actor() OR NEW.updated_by IS DISTINCT FROM NEW.created_by
           OR NOT (canteiro.actor_is_admin() OR canteiro.budget_editor(NEW.budget_id)) THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Revisão incluída pelo administrador ou por gestor com vínculo de edição.';
        END IF;
        IF NEW.state <> 'in_review' OR NEW.contract_linked OR NEW.version <> 1
           OR NOT EXISTS (SELECT 1 FROM canteiro.budget_variations v WHERE v.tenant_id = NEW.tenant_id
               AND v.id = NEW.variation_id AND v.budget_id = NEW.budget_id) THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A revisão nasce em conferência, sem contrato e sem aprovação, na variação do mesmo orçamento.';
        END IF;
        IF NEW.sequence = 1 THEN
            IF NEW.source_revision_id IS NOT NULL THEN
                RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A primeira revisão da variação não tem revisão de origem.';
            END IF;
            RETURN NEW;
        END IF;
        -- Nova revisão temporal (issue 20): só gestor com vínculo de edição.
        IF NOT canteiro.budget_editor(NEW.budget_id) THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Nova revisão só por gestor com vínculo de edição neste orçamento.';
        END IF;
        SELECT r.variation_id, r.budget_id INTO src FROM canteiro.budget_revisions r
            WHERE r.tenant_id = NEW.tenant_id AND r.id = NEW.source_revision_id;
        IF NOT FOUND OR src.variation_id IS DISTINCT FROM NEW.variation_id OR src.budget_id IS DISTINCT FROM NEW.budget_id THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A nova revisão parte de uma revisão da mesma variação.';
        END IF;
        IF NEW.sequence IS DISTINCT FROM (SELECT max(r.sequence) + 1 FROM canteiro.budget_revisions r
            WHERE r.tenant_id = NEW.tenant_id AND r.variation_id = NEW.variation_id) THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A nova revisão recebe o número seguinte da variação.';
        END IF;
        IF NEW.creation_mode = 'update' AND NOT EXISTS (SELECT 1 FROM canteiro.catalog_editions e
            WHERE e.tenant_id = NEW.tenant_id AND e.id = NEW.price_edition_id AND e.status = 'published' AND e.withdrawn_at IS NULL) THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A atualização usa uma edição de catálogo disponibilizada e não retirada.';
        END IF;
        -- Marca da transação que criou a revisão: as linhas copiadas são gravadas nela.
        NEW.created_at := now();
        NEW.updated_at := now();
        RETURN NEW;
    END IF;
    IF NEW.tenant_id IS DISTINCT FROM OLD.tenant_id OR NEW.id IS DISTINCT FROM OLD.id
       OR NEW.budget_id IS DISTINCT FROM OLD.budget_id OR NEW.variation_id IS DISTINCT FROM OLD.variation_id
       OR NEW.sequence IS DISTINCT FROM OLD.sequence
       OR NEW.contract_linked IS DISTINCT FROM OLD.contract_linked OR NEW.created_by IS DISTINCT FROM OLD.created_by
       OR NEW.created_at IS DISTINCT FROM OLD.created_at
       OR NEW.source_revision_id IS DISTINCT FROM OLD.source_revision_id OR NEW.creation_mode IS DISTINCT FROM OLD.creation_mode
       OR NEW.price_edition_id IS DISTINCT FROM OLD.price_edition_id OR NEW.creation_reason IS DISTINCT FROM OLD.creation_reason THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Sequência, origem, autoria e vínculo de contrato da revisão não mudam.';
    END IF;
    -- Situação (issue 21): só com o ato registrado de quem age, nesta transação e na versão
    -- atual; muda só a situação, a versão seguinte e o autor. O horário da última
    -- alteração da planilha não muda, e a planilha não muda junto.
    IF NEW.state IS DISTINCT FROM OLD.state THEN
        act := CASE
            WHEN OLD.state = 'in_review' AND NEW.state = 'finalized' THEN 'finalize'
            WHEN OLD.state = 'finalized' AND NEW.state = 'in_review' THEN 'return'
            WHEN OLD.state = 'finalized' AND NEW.state = 'approved' THEN 'approve'
            WHEN OLD.state = 'approved' AND NEW.state = 'in_review' AND NOT OLD.contract_linked THEN 'unapprove'
        END;
        IF act IS NULL OR canteiro.budget_actor() IS NULL OR NEW.updated_by IS DISTINCT FROM canteiro.budget_actor()
           OR NEW.version <> OLD.version + 1 OR NEW.updated_at IS DISTINCT FROM OLD.updated_at
           OR OLD.updated_at >= now()
           OR NOT EXISTS (SELECT 1 FROM canteiro.budget_review_acts a WHERE a.tenant_id = NEW.tenant_id
               AND a.revision_id = NEW.id AND a.action = act AND a.revision_version = OLD.version
               AND a.actor_id = canteiro.budget_actor() AND a.created_at >= now()) THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'A situação da revisão muda só com o ato registrado de quem age, na versão atual, sem mudar a planilha junto.';
        END IF;
        RETURN NEW;
    END IF;
    IF OLD.source_revision_id IS NOT NULL AND OLD.created_at = now() THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A revisão criada agora não muda na mesma operação; altere depois, com a reserva de edição.';
    END IF;
    IF NEW.version <> OLD.version + 1 OR NEW.updated_by IS DISTINCT FROM canteiro.budget_actor()
       OR NOT canteiro.budget_sheet_writable(NEW.id) THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'A revisão só muda com a reserva de edição vigente de gestor com vínculo de edição.';
    END IF;
    NEW.updated_at := now();
    RETURN NEW;
END $$;

DO $$
DECLARE t TEXT;
BEGIN
    FOREACH t IN ARRAY ARRAY['budget_revision_editors','budget_review_acts'] LOOP
        EXECUTE format('ALTER TABLE canteiro.%I ENABLE ROW LEVEL SECURITY', t);
        EXECUTE format('ALTER TABLE canteiro.%I FORCE ROW LEVEL SECURITY', t);
        EXECUTE format('CREATE POLICY tenant_isolation ON canteiro.%I USING (tenant_id = NULLIF(current_setting(''canteiro.tenant_id'', true), '''')::UUID) WITH CHECK (tenant_id = NULLIF(current_setting(''canteiro.tenant_id'', true), '''')::UUID)', t);
        EXECUTE format('CREATE POLICY budget_reader ON canteiro.%I AS RESTRICTIVE FOR SELECT USING ((tenant_id, revision_id) IN (SELECT r.tenant_id, r.id FROM canteiro.budget_revisions r))', t);
        EXECUTE format('REVOKE ALL ON canteiro.%I FROM PUBLIC', t);
    END LOOP;
END $$;
