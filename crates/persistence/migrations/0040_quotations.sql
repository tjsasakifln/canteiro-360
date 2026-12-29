-- Cotações privadas e seleção de fornecedores (issue 22; ORC23; decisão 0020).
-- A aplicação autoriza, calcula o quadro e confere a prévia; o banco repete, contra
-- instrução direta do papel de execução:
-- 1. novos atos Conduzir cotação (orçamentista) e Aprovar escolha de fornecedor
--    (aprovador), só na referência de orçamento;
-- 2. sigilo: quem responde por um fornecedor lê só a própria solicitação, o próprio
--    convite e as próprias propostas; preços internos só quando o comprador os mostra;
--    quadro, equalizações, decisões, documentos de proposta, eventos de auditoria e
--    chaves de operação das cotações ficam fora do alcance do fornecedor; o administrador
--    da empresa sem os atos também não lê cotações;
-- 3. os itens são a fotografia exata dos serviços da revisão finalizada ou aprovada
--    (mesmos código, descrição, unidade, quantidade e preço interno), sem alteração;
-- 4. proposta enviada não muda: nova versão substitui a anterior, que fica guardada;
--    envio só com a solicitação aberta e antes do prazo, uma linha por item, total da
--    linha truncado e total calculado conferidos;
-- 5. equalização só de item não cotado ou excluído, com o valor do método conferido;
-- 6. comparação, decisão e aprovação recusadas com o escopo revisto; aprovação por outra
--    pessoa, sem ligação por delegação com quem propôs, com alçada para o total, com a
--    proposta válida; nenhuma linha de contrato é criada.

-- 1. Novos atos e onde valem.
ALTER TABLE canteiro.access_grants DROP CONSTRAINT access_grants_actions_check;
ALTER TABLE canteiro.access_grants ADD CONSTRAINT access_grants_actions_check CHECK (
    cardinality(actions) BETWEEN 1 AND 18
    AND actions <@ ARRAY['view','edit_budget','review_budget','record_execution','review_measurement',
        'propose_change','approve_budget','approve_change','authorize_payment','record_payment',
        'technical_accept','attach_document','edit_work','manage_project',
        'manage_technical','approve_technical_exception',
        'manage_quotation','approve_supplier_selection']::TEXT[]);

CREATE FUNCTION canteiro.check_quotation_grant() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE scope_kind TEXT;
BEGIN
    IF NEW.actions && ARRAY['manage_quotation','approve_supplier_selection']::TEXT[] THEN
        SELECT kind INTO scope_kind FROM canteiro.access_scopes WHERE tenant_id = NEW.tenant_id AND id = NEW.scope_id;
        IF scope_kind IS DISTINCT FROM 'budget' THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Conduzir cotação e Aprovar escolha de fornecedor só valem numa referência de orçamento.';
        END IF;
    END IF;
    IF 'manage_quotation' = ANY(NEW.actions) AND NEW.role <> 'budgeter' THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Conduzir cotação só pode ser concedido ao orçamentista.';
    END IF;
    IF 'approve_supplier_selection' = ANY(NEW.actions) AND NEW.role <> 'approver' THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Aprovar escolha de fornecedor só pode ser concedido ao aprovador.';
    END IF;
    -- Quem responde por fornecedor não recebe vínculo no orçamento: veria preços internos
    -- e propostas concorrentes.
    IF TG_OP = 'INSERT' AND NEW.revoked_at IS NULL
       AND canteiro.quotation_responder_on(NEW.tenant_id, NEW.scope_id, NEW.user_id) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Esta pessoa responde por um fornecedor numa cotação deste orçamento e não recebe vínculo nele.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.check_quotation_grant() FROM PUBLIC;

-- Leitura do comprador: Conduzir cotação ou Aprovar escolha de fornecedor no orçamento.
CREATE FUNCTION canteiro.quotation_reader(p_budget UUID) RETURNS boolean LANGUAGE sql STABLE
    SET search_path = pg_catalog AS $$
    SELECT canteiro.budget_grant(p_budget, 'manage_quotation') OR canteiro.budget_grant(p_budget, 'approve_supplier_selection')
$$;
REVOKE ALL ON FUNCTION canteiro.quotation_reader(UUID) FROM PUBLIC;

CREATE FUNCTION canteiro.quotation_today() RETURNS date LANGUAGE sql STABLE
    SET search_path = pg_catalog AS $$
    SELECT (clock_timestamp() AT TIME ZONE 'America/Sao_Paulo')::date
$$;
REVOKE ALL ON FUNCTION canteiro.quotation_today() FROM PUBLIC;

-- Resumo do escopo da revisão: serviços vigentes com código, descrição, unidade e
-- quantidade, sem preço. Mudou o escopo, mudou o resumo.
CREATE FUNCTION canteiro.quotation_scope_hash(p_tenant UUID, p_revision UUID) RETURNS TEXT LANGUAGE sql STABLE
    SET search_path = pg_catalog AS $$
    SELECT encode(sha256(convert_to(coalesce(string_agg(
        i.id::text || '|' || i.code || '|' || i.unit || '|' || i.quantity::text || '|' || i.description,
        E'\n' ORDER BY i.id), ''), 'UTF8')), 'hex')
    FROM canteiro.budget_items i
    WHERE i.tenant_id = p_tenant AND i.revision_id = p_revision AND i.removed_at IS NULL
$$;
REVOKE ALL ON FUNCTION canteiro.quotation_scope_hash(UUID, UUID) FROM PUBLIC;

-- 2. Solicitação (uma rodada por solicitação; a nova rodada aponta a anterior).
CREATE TABLE canteiro.quotation_requests (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    budget_id UUID NOT NULL,
    variation_id UUID NOT NULL,
    revision_id UUID NOT NULL,
    revision_sequence INTEGER NOT NULL CHECK (revision_sequence > 0),
    scope_hash TEXT NOT NULL CHECK (scope_hash ~ '^[0-9a-f]{64}$'),
    round INTEGER NOT NULL DEFAULT 1 CHECK (round BETWEEN 1 AND 10),
    previous_id UUID,
    round_reason TEXT CHECK (round_reason IS NULL OR (char_length(btrim(round_reason)) BETWEEN 10 AND 500 AND round_reason !~ '[[:cntrl:]]')),
    title TEXT NOT NULL CHECK (char_length(btrim(title)) BETWEEN 2 AND 160 AND title !~ '[[:cntrl:]]'),
    criteria TEXT NOT NULL DEFAULT '' CHECK (char_length(criteria) <= 4000 AND criteria !~ '[\x01-\x09\x0b-\x1f\x7f]'),
    requested_days INTEGER CHECK (requested_days IS NULL OR requested_days BETWEEN 1 AND 3660),
    hide_internal_prices BOOLEAN NOT NULL DEFAULT true,
    state TEXT NOT NULL DEFAULT 'draft' CHECK (state IN ('draft','open','closed','superseded','cancelled')),
    deadline_at TIMESTAMPTZ,
    opened_at TIMESTAMPTZ,
    closed_at TIMESTAMPTZ,
    comparison_hash TEXT CHECK (comparison_hash IS NULL OR comparison_hash ~ '^[0-9a-f]{64}$'),
    comparison_by UUID REFERENCES canteiro_auth.users(id),
    comparison_at TIMESTAMPTZ,
    cancel_reason TEXT CHECK (cancel_reason IS NULL OR (char_length(btrim(cancel_reason)) BETWEEN 10 AND 500 AND cancel_reason !~ '[[:cntrl:]]')),
    version BIGINT NOT NULL DEFAULT 1 CHECK (version > 0),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    updated_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, budget_id) REFERENCES canteiro.budgets(tenant_id, id),
    FOREIGN KEY (tenant_id, variation_id) REFERENCES canteiro.budget_variations(tenant_id, id),
    FOREIGN KEY (tenant_id, revision_id) REFERENCES canteiro.budget_revisions(tenant_id, id),
    FOREIGN KEY (tenant_id, previous_id) REFERENCES canteiro.quotation_requests(tenant_id, id),
    CHECK ((round = 1) = (previous_id IS NULL)),
    CHECK ((previous_id IS NULL) = (round_reason IS NULL)),
    CHECK ((state = 'draft' AND deadline_at IS NULL) OR (state <> 'draft' AND (deadline_at IS NOT NULL OR state = 'cancelled'))),
    CHECK ((comparison_hash IS NULL) = (comparison_at IS NULL) AND (comparison_at IS NULL) = (comparison_by IS NULL)),
    CHECK (comparison_hash IS NULL OR state IN ('closed','superseded','cancelled')),
    CHECK ((state = 'cancelled') = (cancel_reason IS NOT NULL))
);
CREATE UNIQUE INDEX quotation_requests_successor ON canteiro.quotation_requests(tenant_id, previous_id) WHERE previous_id IS NOT NULL;
CREATE INDEX quotation_requests_budget ON canteiro.quotation_requests(tenant_id, budget_id, state);

CREATE TABLE canteiro.quotation_items (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    request_id UUID NOT NULL,
    budget_id UUID NOT NULL,
    item_key UUID NOT NULL,
    budget_item_id UUID NOT NULL,
    position INTEGER NOT NULL CHECK (position BETWEEN 1 AND 2000),
    code TEXT NOT NULL,
    description TEXT NOT NULL,
    unit TEXT NOT NULL,
    quantity NUMERIC NOT NULL CHECK (quantity > 0 AND scale(quantity) <= 6),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, request_id) REFERENCES canteiro.quotation_requests(tenant_id, id),
    FOREIGN KEY (tenant_id, budget_item_id) REFERENCES canteiro.budget_items(tenant_id, id),
    CONSTRAINT quotation_items_key UNIQUE (tenant_id, request_id, item_key),
    CONSTRAINT quotation_items_source UNIQUE (tenant_id, request_id, budget_item_id),
    CONSTRAINT quotation_items_position UNIQUE (tenant_id, request_id, position)
);

-- Preço interno em tabela própria: sem permissão, nem a coluna chega ao fornecedor.
CREATE TABLE canteiro.quotation_item_prices (
    tenant_id UUID NOT NULL,
    item_id UUID NOT NULL,
    request_id UUID NOT NULL,
    budget_id UUID NOT NULL,
    internal_unit_price NUMERIC NOT NULL CHECK (internal_unit_price >= 0 AND scale(internal_unit_price) <= 6),
    PRIMARY KEY (tenant_id, item_id),
    FOREIGN KEY (tenant_id, item_id) REFERENCES canteiro.quotation_items(tenant_id, id)
);

CREATE TABLE canteiro.quotation_invitations (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    request_id UUID NOT NULL,
    budget_id UUID NOT NULL,
    supplier_party_id UUID NOT NULL,
    responder_id UUID NOT NULL,
    state TEXT NOT NULL DEFAULT 'invited' CHECK (state IN ('invited','declined','withdrawn')),
    state_reason TEXT CHECK (state_reason IS NULL OR (char_length(btrim(state_reason)) BETWEEN 10 AND 500 AND state_reason !~ '[[:cntrl:]]')),
    version BIGINT NOT NULL DEFAULT 1 CHECK (version > 0),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    updated_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, request_id) REFERENCES canteiro.quotation_requests(tenant_id, id),
    FOREIGN KEY (tenant_id, supplier_party_id) REFERENCES canteiro.parties(tenant_id, id),
    FOREIGN KEY (tenant_id, responder_id) REFERENCES canteiro.organization_members(tenant_id, user_id),
    CONSTRAINT quotation_invitations_supplier UNIQUE (tenant_id, request_id, supplier_party_id),
    CONSTRAINT quotation_invitations_responder UNIQUE (tenant_id, request_id, responder_id),
    CHECK ((state = 'invited') = (state_reason IS NULL))
);
CREATE INDEX quotation_invitations_responder_idx ON canteiro.quotation_invitations(tenant_id, responder_id) WHERE state <> 'withdrawn';

CREATE TABLE canteiro.quotation_proposals (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    invitation_id UUID NOT NULL,
    request_id UUID NOT NULL,
    budget_id UUID NOT NULL,
    number INTEGER NOT NULL CHECK (number BETWEEN 1 AND 1000),
    source TEXT NOT NULL CHECK (source IN ('supplier','buyer')),
    state TEXT NOT NULL DEFAULT 'submitted' CHECK (state IN ('submitted','superseded','withdrawn')),
    valid_until DATE NOT NULL CHECK (valid_until BETWEEN DATE '2000-01-01' AND DATE '2999-12-31'),
    execution_days INTEGER NOT NULL CHECK (execution_days BETWEEN 1 AND 3660),
    payment_terms TEXT NOT NULL DEFAULT '' CHECK (char_length(payment_terms) <= 2000 AND payment_terms !~ '[\x01-\x09\x0b-\x1f\x7f]'),
    exclusions TEXT NOT NULL DEFAULT '' CHECK (char_length(exclusions) <= 4000 AND exclusions !~ '[\x01-\x09\x0b-\x1f\x7f]'),
    declared_total NUMERIC CHECK (declared_total IS NULL OR (declared_total >= 0 AND scale(declared_total) <= 2 AND declared_total < 1000000000000000000)),
    computed_total NUMERIC NOT NULL CHECK (computed_total >= 0 AND scale(computed_total) <= 2),
    submitted_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    submitted_at TIMESTAMPTZ NOT NULL,
    state_by UUID REFERENCES canteiro_auth.users(id),
    state_at TIMESTAMPTZ,
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, invitation_id) REFERENCES canteiro.quotation_invitations(tenant_id, id),
    FOREIGN KEY (tenant_id, request_id) REFERENCES canteiro.quotation_requests(tenant_id, id),
    CONSTRAINT quotation_proposals_number UNIQUE (tenant_id, invitation_id, number),
    CHECK ((state = 'submitted') = (state_at IS NULL) AND (state_at IS NULL) = (state_by IS NULL))
);
CREATE UNIQUE INDEX quotation_proposals_current ON canteiro.quotation_proposals(tenant_id, invitation_id) WHERE state = 'submitted';
CREATE INDEX quotation_proposals_request ON canteiro.quotation_proposals(tenant_id, request_id, state);

CREATE TABLE canteiro.quotation_proposal_lines (
    tenant_id UUID NOT NULL,
    proposal_id UUID NOT NULL,
    item_id UUID NOT NULL,
    request_id UUID NOT NULL,
    budget_id UUID NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('quoted','omitted','excluded')),
    unit_price NUMERIC CHECK (unit_price IS NULL OR (unit_price >= 0 AND scale(unit_price) <= 6 AND unit_price < 100000000000000)),
    line_total NUMERIC CHECK (line_total IS NULL OR scale(line_total) <= 2),
    note TEXT NOT NULL DEFAULT '' CHECK (char_length(note) <= 500 AND note !~ '[[:cntrl:]]'),
    PRIMARY KEY (tenant_id, proposal_id, item_id),
    FOREIGN KEY (tenant_id, proposal_id) REFERENCES canteiro.quotation_proposals(tenant_id, id),
    FOREIGN KEY (tenant_id, item_id) REFERENCES canteiro.quotation_items(tenant_id, id),
    CHECK ((status = 'quoted') = (unit_price IS NOT NULL) AND (unit_price IS NULL) = (line_total IS NULL))
);

CREATE TABLE canteiro.quotation_proposal_documents (
    tenant_id UUID NOT NULL,
    proposal_id UUID NOT NULL,
    document_id UUID NOT NULL,
    budget_id UUID NOT NULL,
    PRIMARY KEY (tenant_id, proposal_id, document_id),
    FOREIGN KEY (tenant_id, proposal_id) REFERENCES canteiro.quotation_proposals(tenant_id, id),
    FOREIGN KEY (tenant_id, document_id) REFERENCES canteiro.documents(tenant_id, id)
);

CREATE TABLE canteiro.quotation_equalizations (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    request_id UUID NOT NULL,
    budget_id UUID NOT NULL,
    proposal_id UUID NOT NULL,
    item_id UUID NOT NULL,
    method TEXT NOT NULL CHECK (method IN ('highest_quoted','internal_price','manual')),
    amount NUMERIC NOT NULL CHECK (amount >= 0 AND scale(amount) <= 2 AND amount < 1000000000000000000),
    reason TEXT NOT NULL DEFAULT '' CHECK (char_length(reason) <= 1000 AND reason !~ '[[:cntrl:]]'),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    superseded_by UUID REFERENCES canteiro_auth.users(id),
    superseded_at TIMESTAMPTZ,
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, proposal_id, item_id) REFERENCES canteiro.quotation_proposal_lines(tenant_id, proposal_id, item_id),
    CHECK (method <> 'manual' OR char_length(btrim(reason)) BETWEEN 10 AND 1000),
    CHECK ((superseded_at IS NULL) = (superseded_by IS NULL))
);
CREATE UNIQUE INDEX quotation_equalizations_active ON canteiro.quotation_equalizations(tenant_id, proposal_id, item_id) WHERE superseded_at IS NULL;

CREATE TABLE canteiro.quotation_decisions (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    request_id UUID NOT NULL,
    budget_id UUID NOT NULL,
    proposal_id UUID NOT NULL,
    comparison_hash TEXT NOT NULL CHECK (comparison_hash ~ '^[0-9a-f]{64}$'),
    amount NUMERIC NOT NULL CHECK (amount >= 0 AND scale(amount) <= 2),
    criteria TEXT[] NOT NULL CHECK (cardinality(criteria) BETWEEN 1 AND 7
        AND criteria <@ ARRAY['price','deadline','complete_scope','qualification','history','conditions','other']::TEXT[]),
    reasons TEXT NOT NULL CHECK (char_length(btrim(reasons)) BETWEEN 10 AND 2000 AND reasons !~ '[\x01-\x09\x0b-\x1f\x7f]'),
    not_lowest_reason TEXT NOT NULL DEFAULT '' CHECK (char_length(not_lowest_reason) <= 2000 AND not_lowest_reason !~ '[\x01-\x09\x0b-\x1f\x7f]'),
    single_reason TEXT NOT NULL DEFAULT '' CHECK (char_length(single_reason) <= 2000 AND single_reason !~ '[\x01-\x09\x0b-\x1f\x7f]'),
    state TEXT NOT NULL DEFAULT 'pending' CHECK (state IN ('pending','approved','rejected','invalidated')),
    proposed_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    proposed_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    decided_by UUID REFERENCES canteiro_auth.users(id),
    decided_at TIMESTAMPTZ,
    decision_reason TEXT CHECK (decision_reason IS NULL OR (char_length(btrim(decision_reason)) BETWEEN 10 AND 500 AND decision_reason !~ '[[:cntrl:]]')),
    decision_grant_id UUID,
    decision_grant_version BIGINT,
    version BIGINT NOT NULL DEFAULT 1 CHECK (version > 0),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, request_id) REFERENCES canteiro.quotation_requests(tenant_id, id),
    FOREIGN KEY (tenant_id, proposal_id) REFERENCES canteiro.quotation_proposals(tenant_id, id),
    CHECK ((state = 'pending') = (decided_at IS NULL) AND (decided_at IS NULL) = (decided_by IS NULL)),
    CHECK (state NOT IN ('rejected','invalidated') OR decision_reason IS NOT NULL),
    CHECK ((state = 'approved') = (decision_grant_id IS NOT NULL) AND (decision_grant_id IS NULL) = (decision_grant_version IS NULL))
);
CREATE UNIQUE INDEX quotation_decisions_live ON canteiro.quotation_decisions(tenant_id, request_id) WHERE state IN ('pending','approved');

-- Quem responde por um fornecedor numa cotação viva do orçamento. Lida com os direitos
-- do dono para que o administrador que concede vínculos veja o impedimento sem ler a cotação.
CREATE FUNCTION canteiro.quotation_responder_on(p_tenant UUID, p_budget UUID, p_user UUID) RETURNS boolean
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT EXISTS (SELECT 1 FROM canteiro.quotation_invitations i
        JOIN canteiro.quotation_requests q ON q.tenant_id = i.tenant_id AND q.id = i.request_id
        WHERE i.tenant_id = p_tenant AND i.budget_id = p_budget AND i.responder_id = p_user
          AND i.state <> 'withdrawn' AND q.state IN ('draft','open','closed'))
$$;
REVOKE ALL ON FUNCTION canteiro.quotation_responder_on(UUID, UUID, UUID) FROM PUBLIC;

-- Pessoa da transação.
CREATE FUNCTION canteiro.quotation_actor() RETURNS UUID LANGUAGE sql STABLE
    SET search_path = pg_catalog AS $$
    SELECT NULLIF(current_setting('canteiro.actor_id', true), '')::UUID
$$;
REVOKE ALL ON FUNCTION canteiro.quotation_actor() FROM PUBLIC;

-- Quem responde por um fornecedor nesta solicitação (convite não retirado).
CREATE FUNCTION canteiro.quotation_responder(p_request UUID) RETURNS boolean LANGUAGE sql STABLE
    SET search_path = pg_catalog AS $$
    SELECT EXISTS (SELECT 1 FROM canteiro.quotation_invitations i
        WHERE i.tenant_id = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID
          AND i.request_id = p_request AND i.responder_id = canteiro.quotation_actor() AND i.state <> 'withdrawn')
$$;
REVOKE ALL ON FUNCTION canteiro.quotation_responder(UUID) FROM PUBLIC;

-- O convite é da pessoa da transação e não foi retirado.
CREATE FUNCTION canteiro.quotation_own_invitation(p_invitation UUID) RETURNS boolean LANGUAGE sql STABLE
    SET search_path = pg_catalog AS $$
    SELECT EXISTS (SELECT 1 FROM canteiro.quotation_invitations i
        WHERE i.tenant_id = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID
          AND i.id = p_invitation AND i.responder_id = canteiro.quotation_actor() AND i.state <> 'withdrawn')
$$;
REVOKE ALL ON FUNCTION canteiro.quotation_own_invitation(UUID) FROM PUBLIC;

-- Conduz a cotação: Conduzir cotação no orçamento e não responde por fornecedor nela.
CREATE FUNCTION canteiro.quotation_manager(p_budget UUID, p_request UUID) RETURNS boolean LANGUAGE sql STABLE
    SET search_path = pg_catalog AS $$
    SELECT canteiro.quotation_actor() IS NOT NULL AND canteiro.budget_grant(p_budget, 'manage_quotation')
        AND (p_request IS NULL OR NOT canteiro.quotation_responder(p_request))
$$;
REVOKE ALL ON FUNCTION canteiro.quotation_manager(UUID, UUID) FROM PUBLIC;

-- O escopo da solicitação foi revisto: a revisão base saiu de finalizada ou aprovada,
-- há revisão mais nova na variação ou os serviços mudaram.
CREATE FUNCTION canteiro.quotation_stale(p_tenant UUID, p_request UUID) RETURNS boolean LANGUAGE sql STABLE
    SET search_path = pg_catalog AS $$
    SELECT coalesce((SELECT r.state NOT IN ('finalized','approved')
            OR EXISTS (SELECT 1 FROM canteiro.budget_revisions n WHERE n.tenant_id = q.tenant_id
                       AND n.variation_id = q.variation_id AND n.sequence > q.revision_sequence)
            OR canteiro.quotation_scope_hash(q.tenant_id, q.revision_id) <> q.scope_hash
        FROM canteiro.quotation_requests q
        JOIN canteiro.budget_revisions r ON r.tenant_id = q.tenant_id AND r.id = q.revision_id
        WHERE q.tenant_id = p_tenant AND q.id = p_request), true)
$$;
REVOKE ALL ON FUNCTION canteiro.quotation_stale(UUID, UUID) FROM PUBLIC;

-- Vínculo de aprovação com alçada para o valor: devolve o titular (a própria pessoa ou
-- quem delegou), nulo quando o vínculo não serve.
CREATE FUNCTION canteiro.quotation_authority(p_tenant UUID, p_grant UUID, p_version BIGINT, p_actor UUID,
    p_budget UUID, p_amount NUMERIC) RETURNS UUID LANGUAGE sql STABLE SET search_path = pg_catalog AS $$
    SELECT canteiro.decision_grant_holder(p_tenant, p_grant, p_version, p_actor, p_budget, 'approve_supplier_selection')
    WHERE EXISTS (SELECT 1 FROM canteiro.access_grants g
        LEFT JOIN canteiro.access_grants s ON s.tenant_id = g.tenant_id AND s.id = g.source_grant_id
        JOIN canteiro.organization_members m ON m.tenant_id = g.tenant_id AND m.user_id = g.user_id
        WHERE g.tenant_id = p_tenant AND g.id = p_grant AND g.max_amount >= p_amount
          AND (s.id IS NULL OR s.max_amount >= p_amount)
          AND m.active AND (m.valid_until IS NULL OR m.valid_until > clock_timestamp()))
$$;
REVOKE ALL ON FUNCTION canteiro.quotation_authority(UUID, UUID, BIGINT, UUID, UUID, NUMERIC) FROM PUBLIC;

CREATE FUNCTION canteiro.quotation_refuse(message TEXT) RETURNS void LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = message;
END $$;
REVOKE ALL ON FUNCTION canteiro.quotation_refuse(TEXT) FROM PUBLIC;

-- 3. Solicitação: autoria, base finalizada ou aprovada e transições.
CREATE FUNCTION canteiro.guard_quotation_request() RETURNS trigger LANGUAGE plpgsql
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
           OR (clock_timestamp() < OLD.deadline_at AND EXISTS (
               SELECT 1 FROM canteiro.quotation_invitations i WHERE i.tenant_id = NEW.tenant_id AND i.request_id = NEW.id
                 AND i.state = 'invited' AND NOT EXISTS (SELECT 1 FROM canteiro.quotation_proposals x
                     WHERE x.tenant_id = i.tenant_id AND x.invitation_id = i.id AND x.state = 'submitted'))) THEN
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
REVOKE ALL ON FUNCTION canteiro.guard_quotation_request() FROM PUBLIC;
CREATE TRIGGER guard_quotation_request BEFORE INSERT OR UPDATE OR DELETE ON canteiro.quotation_requests
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_quotation_request();

-- 4. Itens: fotografia exata dos serviços da revisão base, gravada em preparação.
CREATE FUNCTION canteiro.guard_quotation_item() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE q canteiro.quotation_requests; b canteiro.budget_items;
BEGIN
    IF TG_OP <> 'INSERT' THEN
        PERFORM canteiro.quotation_refuse('Itens da cotação não mudam depois de gravados.');
    END IF;
    SELECT * INTO q FROM canteiro.quotation_requests WHERE tenant_id = NEW.tenant_id AND id = NEW.request_id;
    SELECT * INTO b FROM canteiro.budget_items WHERE tenant_id = NEW.tenant_id AND id = NEW.budget_item_id;
    IF q.id IS NULL OR q.state <> 'draft' OR NEW.budget_id <> q.budget_id OR q.updated_by <> canteiro.quotation_actor()
       OR NOT canteiro.quotation_manager(q.budget_id, q.id) THEN
        PERFORM canteiro.quotation_refuse('Itens entram na cotação em preparação, por quem a conduz.');
    END IF;
    IF b.id IS NULL OR b.revision_id <> q.revision_id OR b.removed_at IS NOT NULL OR b.code <> NEW.code
       OR b.description <> NEW.description OR b.unit <> NEW.unit OR b.quantity <> NEW.quantity THEN
        PERFORM canteiro.quotation_refuse('O item da cotação repete exatamente o serviço da revisão base.');
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_quotation_item() FROM PUBLIC;
CREATE TRIGGER guard_quotation_item BEFORE INSERT OR UPDATE OR DELETE ON canteiro.quotation_items
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_quotation_item();

CREATE FUNCTION canteiro.guard_quotation_item_price() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE i canteiro.quotation_items; b canteiro.budget_items;
BEGIN
    IF TG_OP <> 'INSERT' THEN
        PERFORM canteiro.quotation_refuse('Preço interno da cotação não muda depois de gravado.');
    END IF;
    SELECT * INTO i FROM canteiro.quotation_items WHERE tenant_id = NEW.tenant_id AND id = NEW.item_id;
    SELECT * INTO b FROM canteiro.budget_items WHERE tenant_id = NEW.tenant_id AND id = i.budget_item_id;
    IF i.id IS NULL OR i.request_id <> NEW.request_id OR i.budget_id <> NEW.budget_id OR b.unit_price <> NEW.internal_unit_price
       OR NOT canteiro.quotation_manager(i.budget_id, i.request_id)
       OR EXISTS (SELECT 1 FROM canteiro.quotation_requests q WHERE q.tenant_id = NEW.tenant_id AND q.id = NEW.request_id AND q.state <> 'draft') THEN
        PERFORM canteiro.quotation_refuse('O preço interno é o da revisão base, gravado em preparação.');
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_quotation_item_price() FROM PUBLIC;
CREATE TRIGGER guard_quotation_item_price BEFORE INSERT OR UPDATE OR DELETE ON canteiro.quotation_item_prices
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_quotation_item_price();

-- 5. Convites: fornecedor ativo, pessoa da empresa sem vínculo no orçamento.
CREATE FUNCTION canteiro.guard_quotation_invitation() RETURNS trigger LANGUAGE plpgsql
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
                      AND g.budget_id = q.budget_id AND g.user_id = NEW.responder_id AND g.inactivated_at IS NULL) THEN
            PERFORM canteiro.quotation_refuse('Quem responde pelo fornecedor é membro ativo da empresa, não administrador, sem vínculo neste orçamento e diferente de quem convida.');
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
        IF actor <> OLD.responder_id OR q.state <> 'open' OR clock_timestamp() >= q.deadline_at THEN
            PERFORM canteiro.quotation_refuse('Só quem responde pelo fornecedor declina, com a cotação aberta e antes do prazo.');
        END IF;
    ELSE
        PERFORM canteiro.quotation_refuse('Esta mudança de convite não é permitida.');
    END IF;
    NEW.updated_at := clock_timestamp();
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_quotation_invitation() FROM PUBLIC;
CREATE TRIGGER guard_quotation_invitation BEFORE INSERT OR UPDATE OR DELETE ON canteiro.quotation_invitations
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_quotation_invitation();

-- 6. Propostas: enviadas não mudam; nova versão substitui a anterior.
CREATE FUNCTION canteiro.guard_quotation_proposal() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE actor UUID := canteiro.quotation_actor(); q canteiro.quotation_requests; i canteiro.quotation_invitations;
BEGIN
    IF TG_OP = 'DELETE' THEN
        PERFORM canteiro.quotation_refuse('Proposta enviada não é apagada.');
    END IF;
    -- Trava o convite (envios do mesmo fornecedor em fila) e lê a solicitação travada em
    -- modo compartilhado: o encerramento espera o envio, e o envio espera o encerramento.
    SELECT * INTO i FROM canteiro.quotation_invitations WHERE tenant_id = NEW.tenant_id AND id = NEW.invitation_id FOR UPDATE;
    SELECT * INTO q FROM canteiro.quotation_requests WHERE tenant_id = NEW.tenant_id AND id = i.request_id FOR SHARE;
    IF actor IS NULL OR q.id IS NULL OR q.state <> 'open' OR NEW.request_id <> q.id OR NEW.budget_id <> q.budget_id THEN
        PERFORM canteiro.quotation_refuse('Propostas entram e saem só com a cotação aberta.');
    END IF;
    IF TG_OP = 'INSERT' THEN
        IF NEW.state <> 'submitted' OR NEW.submitted_by <> actor OR i.state <> 'invited'
           OR NEW.number <> coalesce((SELECT max(x.number) FROM canteiro.quotation_proposals x
                   WHERE x.tenant_id = NEW.tenant_id AND x.invitation_id = NEW.invitation_id), 0) + 1
           OR NEW.valid_until < canteiro.quotation_today() THEN
            PERFORM canteiro.quotation_refuse('A proposta entra como nova versão enviada, do convite ativo, com validade a partir de hoje.');
        END IF;
        IF NEW.source = 'supplier' AND (actor <> i.responder_id OR clock_timestamp() >= q.deadline_at) THEN
            PERFORM canteiro.quotation_refuse('Só quem responde pelo fornecedor envia a proposta, antes do prazo.');
        END IF;
        IF NEW.source = 'buyer' AND NOT canteiro.quotation_manager(q.budget_id, q.id) THEN
            PERFORM canteiro.quotation_refuse('Registrar proposta recebida exige Conduzir cotação neste orçamento.');
        END IF;
        -- Marca do envio: linhas e documentos só entram na mesma transação.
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
        IF NOT ((actor = i.responder_id AND i.state = 'invited' AND clock_timestamp() < q.deadline_at)
                OR canteiro.quotation_manager(q.budget_id, q.id)) THEN
            PERFORM canteiro.quotation_refuse('A versão anterior só é substituída por quem pode enviar a nova.');
        END IF;
    ELSIF NEW.state = 'withdrawn' THEN
        IF actor <> i.responder_id OR clock_timestamp() >= q.deadline_at THEN
            PERFORM canteiro.quotation_refuse('Só quem responde pelo fornecedor retira a proposta, antes do prazo.');
        END IF;
    ELSE
        PERFORM canteiro.quotation_refuse('Esta mudança de proposta não é permitida.');
    END IF;
    NEW.state_at := clock_timestamp();
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_quotation_proposal() FROM PUBLIC;
CREATE TRIGGER guard_quotation_proposal BEFORE INSERT OR UPDATE OR DELETE ON canteiro.quotation_proposals
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_quotation_proposal();

-- Proposta completa ao fim da transação: uma linha por item, total calculado igual à
-- soma das linhas cotadas e, quando registrada pelo comprador, ao menos um documento.
CREATE FUNCTION canteiro.check_quotation_proposal() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE p canteiro.quotation_proposals;
BEGIN
    SELECT * INTO p FROM canteiro.quotation_proposals WHERE tenant_id = NEW.tenant_id AND id = NEW.id;
    IF (SELECT count(*) FROM canteiro.quotation_proposal_lines l WHERE l.tenant_id = p.tenant_id AND l.proposal_id = p.id)
       <> (SELECT count(*) FROM canteiro.quotation_items i WHERE i.tenant_id = p.tenant_id AND i.request_id = p.request_id)
       OR NOT EXISTS (SELECT 1 FROM canteiro.quotation_proposal_lines l WHERE l.tenant_id = p.tenant_id AND l.proposal_id = p.id AND l.status = 'quoted')
       OR p.computed_total <> (SELECT coalesce(sum(l.line_total), 0) FROM canteiro.quotation_proposal_lines l
                               WHERE l.tenant_id = p.tenant_id AND l.proposal_id = p.id AND l.status = 'quoted') THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A proposta tem uma linha por item, ao menos um item cotado e total igual à soma das linhas.';
    END IF;
    IF p.source = 'buyer' AND NOT EXISTS (SELECT 1 FROM canteiro.quotation_proposal_documents d
        WHERE d.tenant_id = p.tenant_id AND d.proposal_id = p.id) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Proposta registrada pelo comprador exige o documento recebido.';
    END IF;
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION canteiro.check_quotation_proposal() FROM PUBLIC;
CREATE CONSTRAINT TRIGGER check_quotation_proposal AFTER INSERT ON canteiro.quotation_proposals
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION canteiro.check_quotation_proposal();

CREATE FUNCTION canteiro.guard_quotation_line() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE p canteiro.quotation_proposals; i canteiro.quotation_items;
BEGIN
    IF TG_OP <> 'INSERT' THEN
        PERFORM canteiro.quotation_refuse('Linhas de proposta enviada não mudam.');
    END IF;
    SELECT * INTO p FROM canteiro.quotation_proposals WHERE tenant_id = NEW.tenant_id AND id = NEW.proposal_id;
    SELECT * INTO i FROM canteiro.quotation_items WHERE tenant_id = NEW.tenant_id AND id = NEW.item_id;
    IF p.id IS NULL OR p.submitted_by <> canteiro.quotation_actor() OR p.submitted_at <> now() OR p.state <> 'submitted'
       OR i.id IS NULL OR i.request_id <> p.request_id OR NEW.request_id <> p.request_id OR NEW.budget_id <> p.budget_id THEN
        PERFORM canteiro.quotation_refuse('Linhas entram com a proposta, na mesma transação, para itens desta cotação.');
    END IF;
    IF NEW.status = 'quoted' AND NEW.line_total <> trunc(i.quantity * NEW.unit_price, 2) THEN
        PERFORM canteiro.quotation_refuse('O total da linha é a quantidade vezes o preço unitário, truncado em duas casas.');
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_quotation_line() FROM PUBLIC;
CREATE TRIGGER guard_quotation_line BEFORE INSERT OR UPDATE OR DELETE ON canteiro.quotation_proposal_lines
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_quotation_line();

CREATE FUNCTION canteiro.guard_quotation_document() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE p canteiro.quotation_proposals;
BEGIN
    IF TG_OP <> 'INSERT' THEN
        PERFORM canteiro.quotation_refuse('Documentos de proposta enviada não mudam.');
    END IF;
    SELECT * INTO p FROM canteiro.quotation_proposals WHERE tenant_id = NEW.tenant_id AND id = NEW.proposal_id;
    IF p.id IS NULL OR p.source <> 'buyer' OR p.submitted_by <> canteiro.quotation_actor() OR p.submitted_at <> now()
       OR NEW.budget_id <> p.budget_id
       OR NOT EXISTS (SELECT 1 FROM canteiro.documents d WHERE d.tenant_id = NEW.tenant_id AND d.id = NEW.document_id
                      AND d.scope_id = p.budget_id AND d.category = 'proposta' AND d.status = 'active') THEN
        PERFORM canteiro.quotation_refuse('O documento da proposta é da categoria Proposta de fornecedor, ativo, neste orçamento, junto com o registro.');
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_quotation_document() FROM PUBLIC;
CREATE TRIGGER guard_quotation_document BEFORE INSERT OR UPDATE OR DELETE ON canteiro.quotation_proposal_documents
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_quotation_document();

-- 7. Equalização: item faltante, em análise antes de confirmar, com o valor do método.
CREATE FUNCTION canteiro.guard_quotation_equalization() RETURNS trigger LANGUAGE plpgsql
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
       OR l.status NOT IN ('omitted','excluded') THEN
        PERFORM canteiro.quotation_refuse('Só item não cotado ou excluído da proposta vigente é equalizado.');
    END IF;
    IF NEW.method = 'internal_price' THEN
        SELECT trunc(i.quantity * x.internal_unit_price, 2) INTO expected FROM canteiro.quotation_items i
            JOIN canteiro.quotation_item_prices x ON x.tenant_id = i.tenant_id AND x.item_id = i.id
            WHERE i.tenant_id = NEW.tenant_id AND i.id = NEW.item_id;
    ELSIF NEW.method = 'highest_quoted' THEN
        SELECT max(o.line_total) INTO expected FROM canteiro.quotation_proposal_lines o
            JOIN canteiro.quotation_proposals op ON op.tenant_id = o.tenant_id AND op.id = o.proposal_id
            WHERE o.tenant_id = NEW.tenant_id AND o.item_id = NEW.item_id AND o.status = 'quoted'
              AND op.state = 'submitted' AND op.id <> NEW.proposal_id AND op.request_id = q.id;
    ELSE
        expected := NEW.amount;
    END IF;
    IF expected IS NULL OR expected <> NEW.amount THEN
        PERFORM canteiro.quotation_refuse('O valor de equalização é o do método escolhido.');
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_quotation_equalization() FROM PUBLIC;
CREATE TRIGGER guard_quotation_equalization BEFORE INSERT OR UPDATE OR DELETE ON canteiro.quotation_equalizations
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_quotation_equalization();

-- Total equalizado da proposta: só quando todo item faltante tem equalização ativa.
CREATE FUNCTION canteiro.quotation_equalized_total(p_tenant UUID, p_proposal UUID) RETURNS NUMERIC LANGUAGE sql STABLE
    SET search_path = pg_catalog AS $$
    SELECT CASE WHEN (SELECT count(*) FROM canteiro.quotation_proposal_lines l WHERE l.tenant_id = p_tenant
                        AND l.proposal_id = p_proposal AND l.status <> 'quoted')
                   = (SELECT count(*) FROM canteiro.quotation_equalizations e WHERE e.tenant_id = p_tenant
                        AND e.proposal_id = p_proposal AND e.superseded_at IS NULL)
           THEN p.computed_total + coalesce((SELECT sum(e.amount) FROM canteiro.quotation_equalizations e
                WHERE e.tenant_id = p_tenant AND e.proposal_id = p_proposal AND e.superseded_at IS NULL), 0)
           END
    FROM canteiro.quotation_proposals p WHERE p.tenant_id = p_tenant AND p.id = p_proposal
$$;
REVOKE ALL ON FUNCTION canteiro.quotation_equalized_total(UUID, UUID) FROM PUBLIC;

-- 8. Decisão: proposta por quem conduz; aprovada ou recusada por outra pessoa com alçada.
CREATE FUNCTION canteiro.guard_quotation_decision() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE actor UUID := canteiro.quotation_actor(); q canteiro.quotation_requests; p canteiro.quotation_proposals;
        holder UUID;
BEGIN
    IF TG_OP = 'DELETE' THEN
        PERFORM canteiro.quotation_refuse('Decisão de escolha não é apagada.');
    END IF;
    SELECT * INTO q FROM canteiro.quotation_requests WHERE tenant_id = NEW.tenant_id AND id = NEW.request_id FOR SHARE;
    SELECT * INTO p FROM canteiro.quotation_proposals WHERE tenant_id = NEW.tenant_id AND id = NEW.proposal_id;
    IF actor IS NULL OR q.id IS NULL OR p.request_id IS DISTINCT FROM q.id OR NEW.budget_id <> q.budget_id THEN
        PERFORM canteiro.quotation_refuse('A decisão é desta cotação, em nome de quem age.');
    END IF;
    IF TG_OP = 'INSERT' THEN
        IF NEW.state <> 'pending' OR NEW.proposed_by <> actor OR NEW.version <> 1 OR q.state <> 'closed'
           OR q.comparison_hash IS DISTINCT FROM NEW.comparison_hash OR p.state <> 'submitted'
           OR NOT canteiro.quotation_manager(q.budget_id, q.id) OR canteiro.quotation_stale(q.tenant_id, q.id)
           OR canteiro.quotation_equalized_total(p.tenant_id, p.id) IS DISTINCT FROM NEW.amount
           OR p.valid_until < canteiro.quotation_today() THEN
            PERFORM canteiro.quotation_refuse('Propor a escolha exige Conduzir cotação, comparação confirmada com o escopo atual, proposta vigente, completa ou equalizada e válida.');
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
        holder := CASE WHEN NEW.state = 'approved' THEN canteiro.quotation_authority(NEW.tenant_id, NEW.decision_grant_id,
                      NEW.decision_grant_version, actor, NEW.budget_id, NEW.amount) END;
        IF actor = OLD.proposed_by OR canteiro.quotation_responder(q.id) OR q.state <> 'closed'
           OR NOT canteiro.budget_grant(q.budget_id, 'approve_supplier_selection')
           OR actor = ANY(canteiro.delegation_peers(NEW.tenant_id, NEW.budget_id, ARRAY[OLD.proposed_by],
                          ARRAY['manage_quotation','approve_supplier_selection']))
           OR (NEW.state = 'approved' AND (holder IS NULL OR holder = OLD.proposed_by
               OR canteiro.quotation_stale(q.tenant_id, q.id) OR p.valid_until < canteiro.quotation_today()
               OR p.state <> 'submitted')) THEN
            PERFORM canteiro.quotation_refuse('Aprovar ou recusar a escolha exige Aprovar escolha de fornecedor com alçada para o total, por outra pessoa sem ligação com quem propôs, com o escopo atual e a proposta válida.');
        END IF;
    ELSIF OLD.state IN ('pending','approved') AND NEW.state = 'invalidated' THEN
        IF NOT canteiro.quotation_manager(q.budget_id, q.id) OR NOT EXISTS (SELECT 1 FROM canteiro.quotation_requests n
            WHERE n.tenant_id = q.tenant_id AND n.previous_id = q.id) THEN
            PERFORM canteiro.quotation_refuse('A escolha só é anulada pela nova rodada, por quem conduz.');
        END IF;
    ELSE
        PERFORM canteiro.quotation_refuse('Esta mudança de decisão não é permitida.');
    END IF;
    NEW.decided_at := clock_timestamp();
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_quotation_decision() FROM PUBLIC;
CREATE TRIGGER guard_quotation_decision BEFORE INSERT OR UPDATE OR DELETE ON canteiro.quotation_decisions
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_quotation_decision();

DO $$
DECLARE t TEXT;
BEGIN
    FOREACH t IN ARRAY ARRAY['quotation_requests','quotation_items','quotation_item_prices','quotation_invitations',
        'quotation_proposals','quotation_proposal_lines','quotation_proposal_documents','quotation_equalizations','quotation_decisions'] LOOP
        EXECUTE format('ALTER TABLE canteiro.%I ENABLE ROW LEVEL SECURITY', t);
        EXECUTE format('ALTER TABLE canteiro.%I FORCE ROW LEVEL SECURITY', t);
        EXECUTE format('CREATE POLICY tenant_isolation ON canteiro.%I USING (tenant_id = NULLIF(current_setting(''canteiro.tenant_id'', true), '''')::UUID) WITH CHECK (tenant_id = NULLIF(current_setting(''canteiro.tenant_id'', true), '''')::UUID)', t);
        EXECUTE format('REVOKE ALL ON canteiro.%I FROM PUBLIC', t);
        EXECUTE format('CREATE TRIGGER %I BEFORE TRUNCATE ON canteiro.%I FOR EACH STATEMENT EXECUTE FUNCTION canteiro.reject_history_change()', t || '_no_truncate', t);
    END LOOP;
END $$;

-- 9. Sigilo na leitura (restritivas, somadas ao isolamento por empresa).
CREATE POLICY quotation_reader ON canteiro.quotation_requests AS RESTRICTIVE FOR SELECT
    USING (canteiro.owner_context() OR canteiro.quotation_reader(budget_id) OR canteiro.quotation_responder(id));
CREATE POLICY quotation_reader ON canteiro.quotation_items AS RESTRICTIVE FOR SELECT
    USING (canteiro.owner_context() OR canteiro.quotation_reader(budget_id) OR canteiro.quotation_responder(request_id));
CREATE POLICY quotation_reader ON canteiro.quotation_item_prices AS RESTRICTIVE FOR SELECT
    USING (canteiro.owner_context() OR canteiro.quotation_reader(budget_id) OR (canteiro.quotation_responder(request_id)
           AND EXISTS (SELECT 1 FROM canteiro.quotation_requests q WHERE q.tenant_id = quotation_item_prices.tenant_id
                       AND q.id = quotation_item_prices.request_id AND NOT q.hide_internal_prices)));
CREATE POLICY quotation_reader ON canteiro.quotation_invitations AS RESTRICTIVE FOR SELECT
    USING (canteiro.owner_context() OR canteiro.quotation_reader(budget_id) OR (responder_id = canteiro.quotation_actor() AND state <> 'withdrawn'));
CREATE POLICY quotation_reader ON canteiro.quotation_proposals AS RESTRICTIVE FOR SELECT
    USING (canteiro.owner_context() OR canteiro.quotation_reader(budget_id) OR canteiro.quotation_own_invitation(invitation_id));
CREATE POLICY quotation_reader ON canteiro.quotation_proposal_lines AS RESTRICTIVE FOR SELECT
    USING (canteiro.owner_context() OR canteiro.quotation_reader(budget_id) OR (tenant_id, proposal_id) IN (SELECT p.tenant_id, p.id FROM canteiro.quotation_proposals p));
CREATE POLICY quotation_reader ON canteiro.quotation_proposal_documents AS RESTRICTIVE FOR SELECT
    USING (canteiro.owner_context() OR canteiro.quotation_reader(budget_id));
CREATE POLICY quotation_reader ON canteiro.quotation_equalizations AS RESTRICTIVE FOR SELECT
    USING (canteiro.owner_context() OR canteiro.quotation_reader(budget_id));
CREATE POLICY quotation_reader ON canteiro.quotation_decisions AS RESTRICTIVE FOR SELECT
    USING (canteiro.owner_context() OR canteiro.quotation_reader(budget_id));

-- Documentos da categoria Proposta de fornecedor: só quem conduz ou aprova a cotação no
-- orçamento lê (também a versão e a assinatura). O processo de inspeção, sem pessoa na
-- transação, continua lendo para concluir o envio.
ALTER TABLE canteiro.documents DROP CONSTRAINT documents_category_check;
ALTER TABLE canteiro.documents ADD CONSTRAINT documents_category_check
    CHECK (category IN ('memorial','projeto','especificacao','contrato','fotografia','comprovante','outro','proposta'));
ALTER TABLE canteiro.document_uploads DROP CONSTRAINT document_uploads_category_check;
ALTER TABLE canteiro.document_uploads ADD CONSTRAINT document_uploads_category_check
    CHECK (category IS NULL OR category IN ('memorial','projeto','especificacao','contrato','fotografia','comprovante','outro','proposta'));
CREATE POLICY proposal_reader ON canteiro.documents AS RESTRICTIVE FOR SELECT
    USING (category <> 'proposta' OR canteiro.quotation_actor() IS NULL OR canteiro.quotation_reader(scope_id));
CREATE POLICY proposal_reader ON canteiro.document_versions AS RESTRICTIVE FOR SELECT
    USING ((tenant_id, document_id) IN (SELECT d.tenant_id, d.id FROM canteiro.documents d));
CREATE POLICY proposal_reader ON canteiro.document_signatures AS RESTRICTIVE FOR SELECT
    USING ((tenant_id, document_id) IN (SELECT d.tenant_id, d.id FROM canteiro.documents d));
CREATE POLICY proposal_reader ON canteiro.document_uploads AS RESTRICTIVE FOR SELECT
    USING (canteiro.owner_context() OR canteiro.quotation_actor() IS NULL OR created_by = canteiro.quotation_actor()
           OR canteiro.quotation_reader(scope_id)
           OR (category IS DISTINCT FROM 'proposta'
               AND (document_id IS NULL OR (tenant_id, document_id) IN (SELECT d.tenant_id, d.id FROM canteiro.documents d))));

-- Eventos de auditoria das cotações: quem conduz ou aprova, o próprio autor e os
-- processos internos. Chaves de operação do fornecedor: só o próprio autor.
CREATE POLICY quotation_reader ON canteiro.audit_events AS RESTRICTIVE FOR SELECT
    USING (action NOT LIKE 'quotation\_%' OR canteiro.owner_context() OR canteiro.quotation_actor() IS NULL
           OR actor_id = canteiro.quotation_actor() OR (scope_id IS NOT NULL AND canteiro.quotation_reader(scope_id)));
CREATE POLICY supplier_keys ON canteiro.operation_keys AS RESTRICTIVE FOR SELECT
    USING (act NOT LIKE 'quotation\_supplier.%' OR canteiro.owner_context() OR canteiro.quotation_actor() IS NULL
           OR actor_id = canteiro.quotation_actor());

CREATE TRIGGER check_quotation_grant BEFORE INSERT OR UPDATE ON canteiro.access_grants
    FOR EACH ROW EXECUTE FUNCTION canteiro.check_quotation_grant();

-- Caixa de pendências: escolha de fornecedor aguardando aprovação.
ALTER TABLE canteiro.inbox_items DROP CONSTRAINT inbox_items_source_type_check;
ALTER TABLE canteiro.inbox_items ADD CONSTRAINT inbox_items_source_type_check
    CHECK (source_type IN ('technical_exception', 'technical_record', 'invitation', 'budget_revision', 'quotation_decision'));
ALTER TABLE canteiro.inbox_items DROP CONSTRAINT inbox_items_required_action_check;
ALTER TABLE canteiro.inbox_items ADD CONSTRAINT inbox_items_required_action_check
    CHECK (required_action IS NULL OR required_action IN ('manage_technical', 'approve_technical_exception', 'approve_budget', 'approve_supplier_selection'));
