-- Correção da revisão da issue 21 (decisão 0019, regras A6, A11 e A14 a A17).
-- 1. Quem altera o cabeçalho do orçamento (inclusive o responsável técnico) ou a
--    responsabilidade técnica registrada na referência do orçamento também consta entre
--    quem alterou a revisão em preparação (I1).
-- 2. Quando a regra de aprovação exige segregação, ou ainda não existe, quem alterou a
--    revisão não finaliza a conferência (I2).
-- 3. Desaprovar exige Aprovar orçamento com alçada para o total aprovado, a mesma
--    segregação da aprovação e o mesmo número de pessoas independentes que a aprovação
--    exigiu; cada pessoa registra a própria confirmação (B1). Só a revisão aprovada mais
--    recente da variação, sem outra em preparação, é desaprovada (M1).
-- 4. A fotografia aprovada é conferida contra a revisão, o total, o responsável técnico,
--    o cronograma e a regra vigentes, além do SHA-256 (I3).
-- 5. A caixa de pendências aceita itens de revisão de orçamento.

-- 1. Autores fora da planilha.
CREATE TABLE canteiro.budget_scope_editors (
    tenant_id UUID NOT NULL,
    budget_id UUID NOT NULL,
    user_id UUID NOT NULL REFERENCES canteiro_auth.users(id),
    section TEXT NOT NULL CHECK (section IN ('header', 'technical')),
    first_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    last_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, budget_id, user_id, section),
    FOREIGN KEY (tenant_id, budget_id) REFERENCES canteiro.access_scopes(tenant_id, id),
    CHECK (last_at >= first_at)
);

-- Dono do esquema: o papel de execução só lê a lista e não chama esta função; só os
-- gatilhos abaixo, de definidor, gravam. A última data só avança.
CREATE FUNCTION canteiro.note_budget_scope_editor(p_tenant UUID, p_budget UUID, p_user UUID, p_section TEXT)
    RETURNS void LANGUAGE sql SECURITY DEFINER SET search_path = pg_catalog AS $$
    INSERT INTO canteiro.budget_scope_editors(tenant_id, budget_id, user_id, section)
        SELECT p_tenant, p_budget, p_user, p_section
        WHERE p_user IS NOT NULL AND EXISTS (SELECT 1 FROM canteiro.access_scopes s
            WHERE s.tenant_id = p_tenant AND s.id = p_budget AND s.kind = 'budget')
    ON CONFLICT (tenant_id, budget_id, user_id, section)
        DO UPDATE SET last_at = greatest(canteiro.budget_scope_editors.last_at, clock_timestamp())
$$;
REVOKE ALL ON FUNCTION canteiro.note_budget_scope_editor(UUID, UUID, UUID, TEXT) FROM PUBLIC;

CREATE FUNCTION canteiro.note_budget_header_editor() RETURNS trigger LANGUAGE plpgsql SECURITY DEFINER
    SET search_path = pg_catalog AS $$
BEGIN
    PERFORM canteiro.note_budget_scope_editor(NEW.tenant_id, NEW.id, NEW.updated_by, 'header');
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION canteiro.note_budget_header_editor() FROM PUBLIC;
CREATE TRIGGER note_budget_header_editor AFTER UPDATE ON canteiro.budgets
    FOR EACH ROW EXECUTE FUNCTION canteiro.note_budget_header_editor();

CREATE FUNCTION canteiro.note_budget_technical_editor() RETURNS trigger LANGUAGE plpgsql SECURITY DEFINER
    SET search_path = pg_catalog AS $$
DECLARE row_data JSONB := to_jsonb(NEW);
BEGIN
    PERFORM canteiro.note_budget_scope_editor(NEW.tenant_id, (row_data->>'scope_id')::UUID,
        coalesce(canteiro.budget_actor(), (row_data->>TG_ARGV[0])::UUID), 'technical');
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION canteiro.note_budget_technical_editor() FROM PUBLIC;
CREATE TRIGGER note_budget_technical_editor AFTER INSERT OR UPDATE ON canteiro.technical_records
    FOR EACH ROW EXECUTE FUNCTION canteiro.note_budget_technical_editor('updated_by');
CREATE TRIGGER note_budget_technical_editor AFTER INSERT OR UPDATE ON canteiro.technical_designations
    FOR EACH ROW EXECUTE FUNCTION canteiro.note_budget_technical_editor('updated_by');
CREATE TRIGGER note_budget_technical_editor AFTER INSERT ON canteiro.technical_record_relations
    FOR EACH ROW EXECUTE FUNCTION canteiro.note_budget_technical_editor('created_by');
CREATE TRIGGER budget_scope_editors_history BEFORE DELETE ON canteiro.budget_scope_editors
    FOR EACH ROW EXECUTE FUNCTION canteiro.reject_history_change();
CREATE TRIGGER budget_scope_editors_no_truncate BEFORE TRUNCATE ON canteiro.budget_scope_editors
    FOR EACH STATEMENT EXECUTE FUNCTION canteiro.reject_history_change();

ALTER TABLE canteiro.budget_scope_editors ENABLE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON canteiro.budget_scope_editors
    USING (tenant_id = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID)
    WITH CHECK (tenant_id = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID);
REVOKE ALL ON canteiro.budget_scope_editors FROM PUBLIC;

-- Mudanças já gravadas: quem gravou por último o cabeçalho e a responsabilidade técnica
-- de cada orçamento (as anteriores só constam no histórico).
ALTER TABLE canteiro.budgets NO FORCE ROW LEVEL SECURITY;
ALTER TABLE canteiro.technical_records NO FORCE ROW LEVEL SECURITY;
ALTER TABLE canteiro.technical_designations NO FORCE ROW LEVEL SECURITY;
INSERT INTO canteiro.budget_scope_editors(tenant_id, budget_id, user_id, section, first_at, last_at)
SELECT tenant_id, id, updated_by, 'header', updated_at, updated_at FROM canteiro.budgets WHERE version > 1
ON CONFLICT DO NOTHING;
INSERT INTO canteiro.budget_scope_editors(tenant_id, budget_id, user_id, section, first_at, last_at)
SELECT x.tenant_id, x.scope_id, x.updated_by, 'technical', min(x.updated_at), max(x.updated_at) FROM (
    SELECT tenant_id, scope_id, updated_by, updated_at FROM canteiro.technical_records
    UNION ALL SELECT tenant_id, scope_id, updated_by, updated_at FROM canteiro.technical_designations
) x JOIN canteiro.budgets b ON b.tenant_id = x.tenant_id AND b.id = x.scope_id
GROUP BY x.tenant_id, x.scope_id, x.updated_by
ON CONFLICT DO NOTHING;
ALTER TABLE canteiro.budgets FORCE ROW LEVEL SECURITY;
ALTER TABLE canteiro.technical_records FORCE ROW LEVEL SECURITY;
ALTER TABLE canteiro.technical_designations FORCE ROW LEVEL SECURITY;
-- A lista só passa a valer a regra também para o dono depois da carga inicial.
ALTER TABLE canteiro.budget_scope_editors FORCE ROW LEVEL SECURITY;

-- Quem alterou a revisão: a planilha, o cronograma e a autoria registrados na revisão, e
-- o cabeçalho e a responsabilidade técnica do orçamento desde que a revisão existe.
CREATE FUNCTION canteiro.budget_revision_authors(p_tenant UUID, p_budget UUID, p_revision UUID)
    RETURNS UUID[] LANGUAGE sql STABLE SET search_path = pg_catalog AS $$
    SELECT coalesce(array_agg(DISTINCT u), '{}'::UUID[]) FROM (
        SELECT e.user_id AS u FROM canteiro.budget_revision_editors e
            WHERE e.tenant_id = p_tenant AND e.revision_id = p_revision
        UNION
        SELECT s.user_id FROM canteiro.budget_scope_editors s
            JOIN canteiro.budget_revisions r ON r.tenant_id = s.tenant_id AND r.id = p_revision AND r.budget_id = s.budget_id
            WHERE s.tenant_id = p_tenant AND s.budget_id = p_budget AND s.last_at >= r.created_at
    ) x
$$;
REVOKE ALL ON FUNCTION canteiro.budget_revision_authors(UUID, UUID, UUID) FROM PUBLIC;

CREATE OR REPLACE FUNCTION canteiro.budget_review_impeded(p_tenant UUID, p_budget UUID, p_revision UUID, p_version BIGINT)
    RETURNS UUID[] LANGUAGE plpgsql STABLE SET search_path = pg_catalog AS $$
DECLARE involved UUID[];
BEGIN
    SELECT coalesce(array_agg(DISTINCT u), '{}'::UUID[]) INTO involved FROM (
        SELECT unnest(canteiro.budget_revision_authors(p_tenant, p_budget, p_revision)) AS u
        UNION
        SELECT a.actor_id FROM canteiro.budget_review_acts a
            WHERE a.tenant_id = p_tenant AND a.revision_id = p_revision AND a.action = 'finalize'
              AND a.revision_version = p_version - 1
    ) x;
    RETURN involved || canteiro.delegation_peers(p_tenant, p_budget, involved,
        ARRAY['edit_budget','review_budget','approve_budget']);
END $$;

-- 3. Confirmação da desaprovação.
ALTER TABLE canteiro.budget_review_acts DROP CONSTRAINT budget_review_acts_action_check;
ALTER TABLE canteiro.budget_review_acts ADD CONSTRAINT budget_review_acts_action_check
    CHECK (action IN ('finalize','return','sign','approve','unapprove_sign','unapprove'));
ALTER TABLE canteiro.budget_review_acts DROP CONSTRAINT budget_review_acts_check1;
ALTER TABLE canteiro.budget_review_acts ADD CONSTRAINT budget_review_acts_check1
    CHECK ((action IN ('return','unapprove_sign','unapprove')) = (reason IS NOT NULL));
ALTER TABLE canteiro.budget_review_acts DROP CONSTRAINT budget_review_acts_check2;
ALTER TABLE canteiro.budget_review_acts ADD CONSTRAINT budget_review_acts_check2
    CHECK ((action IN ('sign','approve','unapprove_sign','unapprove')) = (grant_id IS NOT NULL AND grant_version IS NOT NULL));
ALTER TABLE canteiro.budget_review_acts DROP CONSTRAINT budget_review_acts_check5;
ALTER TABLE canteiro.budget_review_acts ADD CONSTRAINT budget_review_acts_check5
    CHECK ((action IN ('unapprove_sign','unapprove')) = (approval_id IS NOT NULL));
DROP INDEX canteiro.budget_review_acts_transition;
CREATE UNIQUE INDEX budget_review_acts_transition ON canteiro.budget_review_acts (tenant_id, revision_id, revision_version)
    WHERE action NOT IN ('sign','unapprove_sign');
-- Uma confirmação por pessoa para a mesma aprovação.
CREATE UNIQUE INDEX budget_review_acts_unapproval_signed ON canteiro.budget_review_acts (tenant_id, approval_id, actor_id)
    WHERE action = 'unapprove_sign';

CREATE OR REPLACE FUNCTION canteiro.check_budget_review_act() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE expected TEXT;
BEGIN
    IF NEW.action IN ('sign', 'unapprove_sign') THEN RETURN NULL; END IF;
    expected := CASE NEW.action WHEN 'finalize' THEN 'finalized' WHEN 'approve' THEN 'approved' ELSE 'in_review' END;
    IF NOT EXISTS (SELECT 1 FROM canteiro.budget_revisions x WHERE x.tenant_id = NEW.tenant_id AND x.id = NEW.revision_id
           AND x.state = expected AND x.version = NEW.revision_version + 1) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'O ato muda a situação da revisão na mesma transação.';
    END IF;
    RETURN NULL;
END $$;

-- Número de pessoas e titulares independentes entre os pares (pessoa, titular).
CREATE FUNCTION canteiro.budget_independent_count(p_signers UUID[], p_holders UUID[]) RETURNS integer
    LANGUAGE sql IMMUTABLE SET search_path = pg_catalog AS $$
    SELECT CASE
        WHEN EXISTS (SELECT 1 FROM unnest(p_signers, p_holders) x(s, h) JOIN unnest(p_signers, p_holders) y(s, h)
                     ON x.s <> y.s AND x.h <> y.h AND x.s <> y.h AND x.h <> y.s) THEN 2
        WHEN cardinality(p_signers) > 0 THEN 1 ELSE 0 END
$$;
REVOKE ALL ON FUNCTION canteiro.budget_independent_count(UUID[], UUID[]) FROM PUBLIC;

CREATE OR REPLACE FUNCTION canteiro.guard_budget_review_act() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE
    actor UUID := canteiro.budget_actor();
    r RECORD;
    p RECORD;
    ap RECORD;
    sc RECORD;
    revision_total NUMERIC;
    item_count INTEGER;
    needed SMALLINT;
    holder UUID;
    impeded UUID[];
    signers INTEGER;
    segregate BOOLEAN;
    snap JSONB;
    professional UUID;
    signer_ids UUID[];
    holder_ids UUID[];
BEGIN
    IF TG_OP <> 'INSERT' THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Os atos da conferência e da aprovação são definitivos.';
    END IF;
    -- Sem autor não há ato: nenhum processo age em nome do sistema.
    IF actor IS NULL OR NEW.actor_id IS DISTINCT FROM actor THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'O ato é registrado em nome de quem age.';
    END IF;
    NEW.created_at := clock_timestamp();
    SELECT x.budget_id, x.variation_id, x.sequence, x.state, x.contract_linked, x.version, x.updated_at INTO r
        FROM canteiro.budget_revisions x
        WHERE x.tenant_id = NEW.tenant_id AND x.id = NEW.revision_id FOR UPDATE;
    IF NOT FOUND OR r.budget_id IS DISTINCT FROM NEW.budget_id THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'A revisão não está disponível.';
    END IF;
    IF NEW.revision_version IS DISTINCT FROM r.version THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'O ato se refere a uma versão antiga da revisão.';
    END IF;
    NEW.authority_holder := NULL;
    SELECT x.threshold, x.approvals_above_threshold, x.segregate_proposer, x.version INTO p
        FROM canteiro.access_policies x
        WHERE x.tenant_id = NEW.tenant_id AND x.scope_id = NEW.budget_id AND x.action = 'approve_budget';
    -- Sem regra definida, vale a segregação.
    segregate := NOT FOUND OR p.segregate_proposer;
    IF NEW.action = 'finalize' THEN
        IF r.state <> 'in_review' OR r.contract_linked THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Só a revisão em conferência e sem contrato é finalizada.';
        END IF;
        IF NOT canteiro.budget_grant(NEW.budget_id, 'review_budget') THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Finalizar exige Conferir orçamento vigente no orçamento.';
        END IF;
        IF segregate THEN
            impeded := canteiro.budget_revision_authors(NEW.tenant_id, NEW.budget_id, NEW.revision_id);
            impeded := impeded || canteiro.delegation_peers(NEW.tenant_id, NEW.budget_id, impeded,
                ARRAY['edit_budget','review_budget','approve_budget']);
            IF actor = ANY(impeded) THEN
                RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Quem alterou a revisão, ou está ligado por delegação a essa pessoa, não finaliza a conferência.';
            END IF;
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
    IF NEW.action IN ('unapprove_sign', 'unapprove') THEN
        IF r.state <> 'approved' THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Só a revisão aprovada é desaprovada.';
        END IF;
        IF r.contract_linked THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A revisão vinculada a contrato não é desaprovada.';
        END IF;
        IF EXISTS (SELECT 1 FROM canteiro.budget_revisions x WHERE x.tenant_id = NEW.tenant_id
               AND x.variation_id = r.variation_id AND x.id <> NEW.revision_id
               AND ((x.state IN ('in_review', 'finalized') AND NOT x.contract_linked)
                    OR (x.state = 'approved' AND x.sequence > r.sequence))) THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Só a revisão aprovada mais recente da variação, sem outra revisão em preparação, é desaprovada.';
        END IF;
        SELECT a.total, a.required_approvals INTO ap FROM canteiro.budget_review_acts a
            WHERE a.tenant_id = NEW.tenant_id AND a.id = NEW.approval_id AND a.revision_id = NEW.revision_id
              AND a.action = 'approve' AND a.revision_version = r.version - 1;
        IF NOT FOUND THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A desaprovação se refere à aprovação vigente da revisão.';
        END IF;
        PERFORM canteiro.budget_review_scope_lock(NEW.tenant_id, NEW.budget_id);
        -- O mesmo número de pessoas independentes que a aprovação exigiu, ou o da regra
        -- atual, se for maior.
        needed := greatest(ap.required_approvals,
            CASE WHEN p.version IS NOT NULL AND ap.total >= p.threshold THEN p.approvals_above_threshold ELSE 1 END);
        impeded := CASE WHEN segregate
            THEN canteiro.budget_review_impeded(NEW.tenant_id, NEW.budget_id, NEW.revision_id, r.version - 1) ELSE '{}'::UUID[] END;
        holder := canteiro.decision_grant_holder(NEW.tenant_id, NEW.grant_id, NEW.grant_version, actor,
            NEW.budget_id, 'approve_budget');
        IF holder IS NULL OR NOT canteiro.budget_grant(NEW.budget_id, 'approve_budget')
           OR NOT EXISTS (SELECT 1 FROM canteiro.access_grants g WHERE g.tenant_id = NEW.tenant_id
               AND g.id = NEW.grant_id AND g.max_amount >= ap.total) THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Desaprovar exige Aprovar orçamento vigente no orçamento, com alçada para o total aprovado.';
        END IF;
        IF actor = ANY(impeded) OR holder = ANY(impeded) THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Quem alterou ou finalizou a revisão, ou está ligado por delegação a essa pessoa, não a desaprova.';
        END IF;
        NEW.authority_holder := holder;
        IF NEW.action = 'unapprove_sign' THEN
            IF EXISTS (SELECT 1 FROM canteiro.budget_review_acts a WHERE a.tenant_id = NEW.tenant_id
                   AND a.approval_id = NEW.approval_id AND a.action = 'unapprove_sign'
                   AND (a.authority_holder = holder OR a.actor_id = actor)) THEN
                RAISE EXCEPTION USING ERRCODE = '23505', MESSAGE = 'Esta confirmação de desaprovação já foi registrada.';
            END IF;
            RETURN NEW;
        END IF;
        IF NOT EXISTS (SELECT 1 FROM canteiro.budget_review_acts a WHERE a.tenant_id = NEW.tenant_id
               AND a.approval_id = NEW.approval_id AND a.action = 'unapprove_sign' AND a.actor_id = actor
               AND a.created_at >= now()) THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A desaprovação vem com a confirmação de quem desaprova.';
        END IF;
        SELECT coalesce(array_agg(v.signer), '{}'), coalesce(array_agg(v.titular), '{}') INTO signer_ids, holder_ids FROM (
            SELECT a.actor_id AS signer, canteiro.decision_grant_holder(a.tenant_id, a.grant_id, a.grant_version, a.actor_id,
                    a.budget_id, 'approve_budget') AS titular
                FROM canteiro.budget_review_acts a JOIN canteiro.access_grants g ON g.tenant_id = a.tenant_id AND g.id = a.grant_id
                JOIN canteiro.organization_members m ON m.tenant_id = a.tenant_id AND m.user_id = a.actor_id
                    AND m.active AND (m.valid_until IS NULL OR m.valid_until > clock_timestamp())
                WHERE a.tenant_id = NEW.tenant_id AND a.approval_id = NEW.approval_id AND a.action = 'unapprove_sign'
                  AND a.revision_version = r.version AND g.max_amount >= ap.total
        ) v WHERE v.titular IS NOT NULL AND NOT (v.signer = ANY(impeded)) AND NOT (v.titular = ANY(impeded));
        IF canteiro.budget_independent_count(signer_ids, holder_ids) < needed THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Faltam confirmações independentes para desaprovar esta revisão.';
        END IF;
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
    IF p.version IS NULL OR p.version IS DISTINCT FROM NEW.policy_version THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A aprovação segue a regra de aprovação vigente do orçamento.';
    END IF;
    SELECT coalesce(sum(i.line_total), 0), count(*) INTO revision_total, item_count FROM canteiro.budget_items i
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
    SELECT coalesce(array_agg(v.signer), '{}'), coalesce(array_agg(v.titular), '{}') INTO signer_ids, holder_ids FROM (
        SELECT a.actor_id AS signer, canteiro.decision_grant_holder(a.tenant_id, a.grant_id, a.grant_version, a.actor_id,
                a.budget_id, 'approve_budget') AS titular
            FROM canteiro.budget_review_acts a JOIN canteiro.access_grants g ON g.tenant_id = a.tenant_id AND g.id = a.grant_id
            JOIN canteiro.organization_members m ON m.tenant_id = a.tenant_id AND m.user_id = a.actor_id
                AND m.active AND (m.valid_until IS NULL OR m.valid_until > clock_timestamp())
            WHERE a.tenant_id = NEW.tenant_id AND a.revision_id = NEW.revision_id AND a.revision_version = r.version
              AND a.action = 'sign' AND a.review_hash = NEW.review_hash AND g.max_amount >= revision_total
    ) v WHERE v.titular IS NOT NULL AND NOT (v.signer = ANY(impeded)) AND NOT (v.titular = ANY(impeded));
    signers := canteiro.budget_independent_count(signer_ids, holder_ids);
    IF signers < needed THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Faltam aprovações independentes para esta revisão.';
    END IF;
    IF NEW.snapshot_sha256 IS DISTINCT FROM encode(sha256(convert_to(NEW.snapshot, 'UTF8')), 'hex') THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'O resumo SHA-256 é o da fotografia aprovada.';
    END IF;
    -- A fotografia descreve esta revisão como está gravada agora.
    BEGIN
        snap := NEW.snapshot::jsonb;
    EXCEPTION WHEN others THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A fotografia aprovada não é um documento JSON válido.';
    END;
    SELECT b.technical_professional_id INTO professional FROM canteiro.budgets b
        WHERE b.tenant_id = NEW.tenant_id AND b.id = NEW.budget_id;
    SELECT s.start_date, s.duration_days INTO sc FROM canteiro.budget_schedules s
        WHERE s.tenant_id = NEW.tenant_id AND s.revision_id = NEW.revision_id;
    IF jsonb_typeof(snap) <> 'object'
       OR snap->>'resumo_conferencia' IS DISTINCT FROM NEW.review_hash
       OR snap#>>'{conteudo,revisao,orcamento}' IS DISTINCT FROM NEW.budget_id::text
       OR snap#>>'{conteudo,revisao,revisao_id}' IS DISTINCT FROM NEW.revision_id::text
       OR snap#>>'{conteudo,revisao,versao_revisao}' IS DISTINCT FROM r.version::text
       OR coalesce(snap#>>'{conteudo,servicos,total}', '') !~ '^[0-9]{1,18}(\.[0-9]{1,6})?$'
       OR (snap#>>'{conteudo,servicos,total}')::numeric IS DISTINCT FROM revision_total
       OR jsonb_typeof(snap#>'{conteudo,servicos,servicos}') IS DISTINCT FROM 'array'
       OR jsonb_array_length(CASE WHEN jsonb_typeof(snap#>'{conteudo,servicos,servicos}') = 'array'
              THEN snap#>'{conteudo,servicos,servicos}' ELSE '[]'::jsonb END) <> item_count
       OR snap#>>'{conteudo,responsavel,id}' IS DISTINCT FROM professional::text
       OR snap#>>'{conteudo,cronograma,inicio}' IS DISTINCT FROM sc.start_date::text
       OR snap#>>'{conteudo,cronograma,prazo_dias}' IS DISTINCT FROM sc.duration_days::text
       OR snap#>>'{conteudo,regra,versao}' IS DISTINCT FROM p.version::text
       OR snap#>>'{aprovacao,aprovacoes_exigidas}' IS DISTINCT FROM needed::text THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A fotografia aprovada não corresponde à revisão, ao total, ao responsável técnico, ao cronograma ou à regra vigentes.';
    END IF;
    RETURN NEW;
END $$;

-- 5. Caixa de pendências: confirmação de desaprovação e aviso a quem aprovou.
ALTER TABLE canteiro.inbox_items DROP CONSTRAINT inbox_items_source_type_check;
ALTER TABLE canteiro.inbox_items ADD CONSTRAINT inbox_items_source_type_check
    CHECK (source_type IN ('technical_exception', 'technical_record', 'invitation', 'budget_revision'));
ALTER TABLE canteiro.inbox_items DROP CONSTRAINT inbox_items_required_action_check;
ALTER TABLE canteiro.inbox_items ADD CONSTRAINT inbox_items_required_action_check
    CHECK (required_action IS NULL OR required_action IN ('manage_technical', 'approve_technical_exception', 'approve_budget'));
