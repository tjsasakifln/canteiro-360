-- Autorização de início e ordem de serviço (issue 27; CT-05 adaptada; cálculos 9.2;
-- decisão 0025). Nenhuma migração anterior é editada; as guardas do contrato e dos eventos
-- de situação mudam aqui. A aplicação autoriza, calcula e mostra; o banco repete, contra
-- instrução direta do papel de execução:
-- 1. ordem de início numerada por contrato formalizado A iniciar com cronograma aprovado:
--    número, prazo pactuado, término, escopo (contrato e cronograma, com código e versão),
--    partes e valor gravados pelo banco; término = início + n dias, ou o mês civil da
--    âncora, conferido por restrição; uma ordem viva por contrato;
-- 2. datas: emissão até hoje, início a partir da emissão, execução inteira na vigência
--    (a ordem nunca altera a vigência) e depois no cronograma aprovado vigente;
-- 3. documento formal: da categoria Contrato da referência, assinado na versão vigente,
--    diferente do instrumento do contrato e de outros documentos já usados;
-- 4. preparar e descartar: gestor ativo; autorizar: Formalizar contrato vigente com alçada
--    para o valor, com segundo fator na aplicação, por pessoa que não preparou a ordem, não
--    gere nem geriu o contrato e não tem ligação por delegação com essas pessoas; início já
--    chegado; contrato e cronograma como na preparação; documento ainda assinado; gestor
--    ativo; exigências técnicas de início da execução cumpridas no início e hoje;
-- 5. a autorização passa a situação para Em andamento uma única vez, pelo banco, com
--    evento no histórico de situação; a passagem manual continua recusada;
-- 6. ordem autorizada ou descartada é definitiva: nada muda nem é apagado.

-- ---------------------------------------------------------------------------------------
-- Término da execução (cálculos 9.2): em dias, início + n; em meses, a data civil a
-- partir da âncora (o PostgreSQL leva 31/01 + 1 mês a 28/02, como o domínio). Pura.
CREATE FUNCTION canteiro.contract_term_end(p_start DATE, p_quantity INTEGER, p_unit TEXT) RETURNS DATE
    LANGUAGE sql IMMUTABLE SET search_path = pg_catalog AS $$
    SELECT CASE
        WHEN p_unit = 'days' AND p_quantity BETWEEN 1 AND 3660 THEN p_start + p_quantity
        WHEN p_unit = 'months' AND p_quantity BETWEEN 1 AND 120 THEN (p_start + make_interval(months => p_quantity))::date
    END
$$;
REVOKE ALL ON FUNCTION canteiro.contract_term_end(DATE, INTEGER, TEXT) FROM PUBLIC;

CREATE TABLE canteiro.contract_start_orders (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    contract_id UUID NOT NULL,
    number INTEGER NOT NULL CHECK (number BETWEEN 1 AND 99),
    state TEXT NOT NULL CHECK (state IN ('draft','authorized','discarded')),
    issued_on DATE NOT NULL,
    start_date DATE NOT NULL,
    term_quantity INTEGER NOT NULL,
    term_unit TEXT NOT NULL CHECK (term_unit IN ('days','months')),
    end_date DATE NOT NULL,
    term_days INTEGER NOT NULL,
    contract_code TEXT NOT NULL,
    contract_version BIGINT NOT NULL,
    perspective TEXT NOT NULL CHECK (perspective IN ('revenue','expense')),
    counterparty_id UUID NOT NULL,
    declared_value NUMERIC NOT NULL CHECK (declared_value > 0 AND declared_value < 1000000000000000000 AND scale(declared_value) <= 2),
    valid_from DATE NOT NULL,
    valid_to DATE NOT NULL,
    schedule_id UUID NOT NULL,
    schedule_number INTEGER NOT NULL,
    schedule_version BIGINT NOT NULL,
    document_id UUID NOT NULL,
    document_version_id UUID NOT NULL,
    document_sha256 BYTEA NOT NULL CHECK (octet_length(document_sha256) = 32),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    updated_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    authorized_by UUID REFERENCES canteiro_auth.users(id),
    authorized_at TIMESTAMPTZ,
    authorization_grant_id UUID,
    authorization_grant_version BIGINT,
    authorized_txid BIGINT,
    discarded_by UUID REFERENCES canteiro_auth.users(id),
    discarded_at TIMESTAMPTZ,
    discard_reason TEXT CHECK (discard_reason IS NULL OR (char_length(btrim(discard_reason)) BETWEEN 10 AND 1000 AND discard_reason !~ '[[:cntrl:]]')),
    version BIGINT NOT NULL DEFAULT 1 CHECK (version > 0),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, contract_id) REFERENCES canteiro.contracts(tenant_id, id),
    FOREIGN KEY (tenant_id, counterparty_id) REFERENCES canteiro.parties(tenant_id, id),
    FOREIGN KEY (tenant_id, schedule_id) REFERENCES canteiro.contract_schedules(tenant_id, id),
    FOREIGN KEY (tenant_id, document_id) REFERENCES canteiro.documents(tenant_id, id),
    FOREIGN KEY (tenant_id, document_version_id) REFERENCES canteiro.document_versions(tenant_id, id),
    FOREIGN KEY (tenant_id, authorization_grant_id) REFERENCES canteiro.access_grants(tenant_id, id),
    CONSTRAINT contract_start_orders_number UNIQUE (tenant_id, contract_id, number),
    -- Término pela política documentada, repetida aqui: nunca 30 dias por mês.
    CHECK (end_date IS NOT DISTINCT FROM canteiro.contract_term_end(start_date, term_quantity, term_unit)),
    CHECK (term_days = end_date - start_date),
    CHECK (start_date >= issued_on),
    CHECK (start_date >= valid_from AND end_date <= valid_to),
    CHECK ((state = 'authorized') = (authorized_by IS NOT NULL) AND (authorized_by IS NULL) = (authorized_at IS NULL)
           AND (authorized_by IS NULL) = (authorization_grant_id IS NULL) AND (authorization_grant_id IS NULL) = (authorization_grant_version IS NULL)
           AND (authorized_by IS NULL) = (authorized_txid IS NULL)),
    CHECK ((state = 'discarded') = (discarded_by IS NOT NULL) AND (discarded_by IS NULL) = (discarded_at IS NULL)
           AND (discarded_by IS NULL) = (discard_reason IS NULL)),
    CHECK (authorized_by IS NULL OR authorized_by <> created_by)
);
-- Uma ordem viva (em preparação ou autorizada) por contrato: repetir não inicia de novo.
CREATE UNIQUE INDEX contract_start_orders_live ON canteiro.contract_start_orders(tenant_id, contract_id) WHERE state <> 'discarded';
-- Um documento sustenta uma só ordem viva.
CREATE UNIQUE INDEX contract_start_orders_document ON canteiro.contract_start_orders(tenant_id, document_id) WHERE state <> 'discarded';

-- ---------------------------------------------------------------------------------------
-- Obras do contrato (obra mãe da referência, obras vinculadas e obras com base) e a
-- própria referência: onde as exigências técnicas de início da execução valem.
CREATE FUNCTION canteiro.contract_start_scopes(p_tenant UUID, p_contract UUID) RETURNS UUID[]
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT array_agg(DISTINCT x) FILTER (WHERE x IS NOT NULL) FROM (
        SELECT p_contract AS x
        UNION ALL SELECT s.parent_id FROM canteiro.access_scopes s WHERE s.tenant_id = p_tenant AND s.id = p_contract
        UNION ALL SELECT w.work_id FROM canteiro.contract_works w WHERE w.tenant_id = p_tenant AND w.contract_id = p_contract
        UNION ALL SELECT l.work_id FROM canteiro.work_links l WHERE l.tenant_id = p_tenant AND l.kind = 'contract'
            AND l.target_id = p_contract AND l.ended_at IS NULL) s
$$;
REVOKE ALL ON FUNCTION canteiro.contract_start_scopes(UUID, UUID) FROM PUBLIC;

-- Exigências técnicas do início da execução cumpridas na data: para cada exigência ativa
-- de evento `execution_start` nas referências do contrato, exceção aprovada vigente na
-- data, atuação aberta (exigência de atuação) ou registro aceito da mesma referência, na
-- atividade, no período, não invalidado, não encerrado, não substituído, com documento e,
-- em ART e RRT, profissional ativo do conselho com atuação aberta na atividade. Repete o
-- núcleo da avaliação da aplicação (C360 obrigações técnicas); a aplicação mostra o detalhe.
CREATE FUNCTION canteiro.contract_start_technical_ok(p_tenant UUID, p_contract UUID, p_on DATE) RETURNS boolean
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT NOT EXISTS (
        SELECT 1 FROM canteiro.technical_obligations o
        WHERE o.tenant_id = p_tenant AND o.active AND o.gate = 'execution_start'
          AND o.scope_id = ANY(canteiro.contract_start_scopes(p_tenant, p_contract))
          AND NOT EXISTS (
            SELECT 1 FROM canteiro.technical_exceptions e
            WHERE e.tenant_id = o.tenant_id AND e.obligation_id = o.id AND e.obligation_version = o.version
              AND (e.status = 'approved' OR (e.status = 'revoked' AND (e.revoked_at AT TIME ZONE 'America/Sao_Paulo')::date > p_on))
              AND (e.decided_at AT TIME ZONE 'America/Sao_Paulo')::date <= p_on
              AND (e.valid_until IS NULL OR e.valid_until >= p_on))
          AND NOT (o.requirement = 'designation' AND EXISTS (
            SELECT 1 FROM canteiro.technical_designations g
            JOIN canteiro.professionals p ON p.tenant_id = g.tenant_id AND p.id = g.professional_id
            WHERE g.tenant_id = o.tenant_id AND g.scope_id = o.scope_id AND g.activity = o.activity
              AND g.starts_on <= p_on AND (g.ends_on IS NULL OR g.ends_on >= p_on) AND p.status = 'active'))
          AND NOT (o.requirement <> 'designation' AND EXISTS (
            SELECT 1 FROM canteiro.technical_records r
            WHERE r.tenant_id = o.tenant_id AND r.scope_id = o.scope_id
              AND (r.kind = o.requirement OR (o.requirement = 'art_or_rrt' AND r.kind IN ('art','rrt')))
              AND r.status <> 'invalidated' AND o.activity = ANY(r.activities)
              AND r.valid_from <= p_on AND (r.valid_until IS NULL OR r.valid_until >= p_on)
              AND (r.ended_on IS NULL OR r.ended_on >= p_on) AND r.document_version_id IS NOT NULL
              AND NOT EXISTS (SELECT 1 FROM canteiro.technical_record_relations x WHERE x.tenant_id = r.tenant_id
                  AND x.relation = 'substitutes' AND x.to_record = r.id AND x.effective_on <= p_on)
              AND (r.kind NOT IN ('art','rrt') OR EXISTS (
                SELECT 1 FROM canteiro.professionals p
                JOIN canteiro.technical_designations g ON g.tenant_id = p.tenant_id AND g.professional_id = p.id
                    AND g.scope_id = r.scope_id
                WHERE p.tenant_id = r.tenant_id AND p.id = r.professional_id AND p.status = 'active'
                  AND p.council = r.council AND g.activity = o.activity
                  AND g.starts_on <= p_on AND (g.ends_on IS NULL OR g.ends_on >= p_on))))))
$$;
REVOKE ALL ON FUNCTION canteiro.contract_start_technical_ok(UUID, UUID, DATE) FROM PUBLIC;

-- Ordem autorizada nesta transação pela pessoa da transação (com a data de início, quando
-- informada): única porta de A iniciar para Em andamento.
CREATE FUNCTION canteiro.contract_start_now(p_tenant UUID, p_contract UUID, p_on DATE) RETURNS boolean
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT EXISTS (SELECT 1 FROM canteiro.contract_start_orders o
        WHERE o.tenant_id = p_tenant AND o.contract_id = p_contract AND o.state = 'authorized'
          AND o.authorized_by = canteiro.contract_actor() AND o.authorized_txid = txid_current()
          AND (p_on IS NULL OR o.start_date = p_on))
$$;
REVOKE ALL ON FUNCTION canteiro.contract_start_now(UUID, UUID, DATE) FROM PUBLIC;

-- Documento já usado por outra peça do contrato (instrumento ou reprogramação).
CREATE FUNCTION canteiro.contract_document_used(p_tenant UUID, p_contract UUID, p_document UUID) RETURNS boolean
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT EXISTS (SELECT 1 FROM canteiro.contracts c WHERE c.tenant_id = p_tenant AND c.id = p_contract AND c.document_id = p_document)
        OR EXISTS (SELECT 1 FROM canteiro.contract_schedules s WHERE s.tenant_id = p_tenant AND s.contract_id = p_contract
                   AND s.document_id = p_document AND s.state <> 'discarded')
$$;
REVOKE ALL ON FUNCTION canteiro.contract_document_used(UUID, UUID, UUID) FROM PUBLIC;

-- ---------------------------------------------------------------------------------------
-- Guarda da ordem de início.
CREATE FUNCTION canteiro.guard_contract_start_order() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE actor UUID := canteiro.contract_actor(); c canteiro.contracts; cur canteiro.contract_schedules;
    top INTEGER; holder UUID; limit_amount NUMERIC; source_grant UUID; source_limit NUMERIC; involved UUID[]; today DATE := canteiro.contract_today();
BEGIN
    IF TG_OP = 'DELETE' THEN
        PERFORM canteiro.contract_refuse('Ordem de início não é apagada: em preparação é descartada com motivo; autorizada fica no histórico.');
    END IF;
    IF actor IS NULL OR NEW.tenant_id IS DISTINCT FROM NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID THEN
        PERFORM canteiro.contract_refuse('A ordem de início muda só pela pessoa da transação, na empresa da sessão.');
    END IF;
    -- Trava o contrato antes de ler a situação (mesma ordem da aplicação: contrato, ordem).
    SELECT * INTO c FROM canteiro.contracts WHERE tenant_id = NEW.tenant_id AND id = NEW.contract_id FOR UPDATE;
    IF NOT FOUND OR c.state <> 'formalized' THEN
        PERFORM canteiro.contract_refuse('Só o contrato formalizado recebe ordem de início.');
    END IF;
    SELECT * INTO cur FROM canteiro.contract_schedules
        WHERE tenant_id = NEW.tenant_id AND contract_id = NEW.contract_id AND state = 'approved'
        ORDER BY number DESC LIMIT 1;
    IF TG_OP = 'INSERT' THEN
        IF NOT canteiro.contract_manager(NEW.contract_id) OR NEW.created_by IS DISTINCT FROM actor OR NEW.updated_by IS DISTINCT FROM actor THEN
            PERFORM canteiro.contract_refuse('Só gestor ativo do contrato, em nome próprio, prepara a ordem de início.');
        END IF;
        IF NEW.state <> 'draft' OR NEW.authorized_by IS NOT NULL OR NEW.discarded_by IS NOT NULL THEN
            PERFORM canteiro.contract_refuse('A ordem de início nasce em preparação.');
        END IF;
        IF c.execution_status IS DISTINCT FROM 'not_started' THEN
            PERFORM canteiro.contract_refuse('A execução deste contrato já começou ou não está A iniciar: a ordem de início vale uma única vez.');
        END IF;
        IF cur.id IS NULL THEN
            PERFORM canteiro.contract_refuse('A ordem de início exige cronograma contratual aprovado.');
        END IF;
        SELECT max(number) INTO top FROM canteiro.contract_start_orders WHERE tenant_id = NEW.tenant_id AND contract_id = NEW.contract_id;
        NEW.number := coalesce(top, 0) + 1;
        IF NEW.number > 99 THEN
            PERFORM canteiro.contract_refuse('O contrato chegou ao limite de 99 ordens de início.');
        END IF;
        -- Prazo, escopo, partes e valor vêm do contrato formalizado e do cronograma vigente.
        NEW.term_quantity := c.term_quantity;
        NEW.term_unit := c.term_unit;
        NEW.end_date := canteiro.contract_term_end(NEW.start_date, c.term_quantity, c.term_unit);
        NEW.term_days := NEW.end_date - NEW.start_date;
        NEW.contract_code := c.code;
        NEW.contract_version := c.version;
        NEW.perspective := c.perspective;
        NEW.counterparty_id := c.counterparty_id;
        NEW.declared_value := c.declared_value;
        NEW.valid_from := c.valid_from;
        NEW.valid_to := c.valid_to;
        NEW.schedule_id := cur.id;
        NEW.schedule_number := cur.number;
        NEW.schedule_version := cur.version;
        NEW.version := 1;
        NEW.created_at := clock_timestamp();
        NEW.updated_at := NEW.created_at;
        IF NEW.issued_on > today THEN
            PERFORM canteiro.contract_refuse('A emissão da ordem de início não fica no futuro.');
        END IF;
        IF NEW.start_date < NEW.issued_on THEN
            PERFORM canteiro.contract_refuse('O início da execução não antecede a emissão da ordem.');
        END IF;
        IF NEW.end_date IS NULL OR NEW.start_date < c.valid_from OR NEW.end_date > c.valid_to THEN
            PERFORM canteiro.contract_refuse('A execução da ordem de início fica inteira na vigência do contrato; a ordem não altera a vigência.');
        END IF;
        IF NEW.start_date < cur.start_date OR NEW.end_date > cur.end_date THEN
            PERFORM canteiro.contract_refuse('A execução da ordem de início fica dentro do cronograma aprovado vigente.');
        END IF;
        IF NOT canteiro.contract_document_signed(NEW.tenant_id, NEW.contract_id, NEW.document_id, NEW.document_version_id, NEW.document_sha256)
           OR canteiro.contract_document_used(NEW.tenant_id, NEW.contract_id, NEW.document_id) THEN
            PERFORM canteiro.contract_refuse('A ordem de início usa documento próprio da categoria Contrato, assinado na versão vigente, diferente do instrumento do contrato e das reprogramações.');
        END IF;
        RETURN NEW;
    END IF;
    -- Atualização: só a situação, a versão e a autoria dos atos mudam.
    IF (to_jsonb(NEW) - ARRAY['state','version','updated_by','updated_at','authorized_by','authorized_at',
            'authorization_grant_id','authorization_grant_version','authorized_txid','discarded_by','discarded_at','discard_reason'])
       IS DISTINCT FROM (to_jsonb(OLD) - ARRAY['state','version','updated_by','updated_at','authorized_by','authorized_at',
            'authorization_grant_id','authorization_grant_version','authorized_txid','discarded_by','discarded_at','discard_reason']) THEN
        PERFORM canteiro.contract_refuse('Número, datas, prazo, escopo, partes, valor e documento da ordem de início são gravados na preparação e não mudam; para mudar, descarte e prepare outra.');
    END IF;
    IF OLD.state <> 'draft' THEN
        PERFORM canteiro.contract_refuse('Ordem de início autorizada ou descartada é definitiva: nada muda. Repetir a autorização não inicia de novo nem duplica o prazo.');
    END IF;
    IF NEW.updated_by IS DISTINCT FROM actor OR NEW.version <> OLD.version + 1 THEN
        PERFORM canteiro.contract_refuse('Cada mudança da ordem de início é da pessoa da transação e avança a versão.');
    END IF;
    NEW.updated_at := clock_timestamp();
    IF NEW.state = 'discarded' THEN
        IF NOT canteiro.contract_manager(NEW.contract_id) OR NEW.discarded_by IS DISTINCT FROM actor OR NEW.authorized_by IS NOT NULL THEN
            PERFORM canteiro.contract_refuse('Só gestor ativo do contrato descarta a ordem em preparação, em nome próprio, com motivo.');
        END IF;
        NEW.discarded_at := clock_timestamp();
        RETURN NEW;
    END IF;
    IF NEW.state <> 'authorized' OR NEW.discarded_by IS NOT NULL THEN
        PERFORM canteiro.contract_refuse('A ordem em preparação só é autorizada ou descartada.');
    END IF;
    -- Autorização: vínculo, alçada e segregação.
    holder := canteiro.decision_grant_holder(NEW.tenant_id, NEW.authorization_grant_id, NEW.authorization_grant_version,
        actor, NEW.contract_id, 'formalize_contract');
    SELECT g.max_amount, g.source_grant_id INTO limit_amount, source_grant FROM canteiro.access_grants g
        WHERE g.tenant_id = NEW.tenant_id AND g.id = NEW.authorization_grant_id;
    IF source_grant IS NOT NULL THEN
        SELECT s.max_amount INTO source_limit FROM canteiro.access_grants s
            WHERE s.tenant_id = NEW.tenant_id AND s.id = source_grant;
        limit_amount := CASE WHEN source_limit IS NULL THEN NULL ELSE least(limit_amount, source_limit) END;
    END IF;
    involved := ARRAY[OLD.created_by] || ARRAY(SELECT g.user_id FROM canteiro.contract_managers g
        WHERE g.tenant_id = NEW.tenant_id AND g.contract_id = NEW.contract_id);
    IF holder IS NULL OR NEW.authorized_by IS DISTINCT FROM actor OR limit_amount IS NULL OR limit_amount < OLD.declared_value THEN
        PERFORM canteiro.contract_refuse('Autorizar o início exige Formalizar contrato vigente neste contrato, no vínculo da própria pessoa, com alçada (e a da origem, quando delegado) para o valor.');
    END IF;
    IF actor = ANY(involved) OR holder = ANY(involved) OR canteiro.budget_grant(NEW.contract_id, 'manage_contract')
       OR actor = ANY(canteiro.delegation_peers(NEW.tenant_id, NEW.contract_id, involved, ARRAY['manage_contract','formalize_contract'])) THEN
        PERFORM canteiro.contract_refuse('Quem preparou a ordem, quem gere ou geriu o contrato e quem está ligado a essas pessoas por delegação não autorizam o início.');
    END IF;
    IF c.execution_status IS DISTINCT FROM 'not_started' OR c.version <> OLD.contract_version THEN
        PERFORM canteiro.contract_refuse('O contrato mudou depois da preparação ou a execução já começou. Descarte esta ordem e prepare outra.');
    END IF;
    IF cur.id IS DISTINCT FROM OLD.schedule_id OR cur.version <> OLD.schedule_version THEN
        PERFORM canteiro.contract_refuse('O cronograma aprovado mudou depois da preparação. Descarte esta ordem e prepare outra.');
    END IF;
    IF OLD.start_date > today THEN
        PERFORM canteiro.contract_refuse('O início da execução ainda não chegou: a ordem é autorizada a partir do dia de início.');
    END IF;
    IF NOT canteiro.contract_document_signed(NEW.tenant_id, NEW.contract_id, OLD.document_id, OLD.document_version_id, OLD.document_sha256) THEN
        PERFORM canteiro.contract_refuse('O documento da ordem de início deixou de estar assinado na versão vigente.');
    END IF;
    -- Gestor ativo: indicação aberta, vínculo da empresa vigente e Gerir contrato vigente na
    -- referência exata (com a origem vigente, quando delegado), como em budget_grant.
    IF NOT EXISTS (SELECT 1 FROM canteiro.contract_managers g
        JOIN canteiro.access_grants a ON a.tenant_id = g.tenant_id AND a.user_id = g.user_id AND a.scope_id = g.contract_id
        JOIN canteiro.organization_members m ON m.tenant_id = g.tenant_id AND m.user_id = g.user_id
        LEFT JOIN canteiro.access_grants s ON s.tenant_id = a.tenant_id AND s.id = a.source_grant_id
        WHERE g.tenant_id = NEW.tenant_id AND g.contract_id = NEW.contract_id AND g.inactivated_at IS NULL
          AND m.active AND (m.valid_until IS NULL OR m.valid_until > clock_timestamp())
          AND a.revoked_at IS NULL AND 'manage_contract' = ANY(a.actions) AND a.valid_from <= clock_timestamp()
          AND (a.valid_until IS NULL OR a.valid_until > clock_timestamp())
          AND (a.source_grant_id IS NULL OR (s.revoked_at IS NULL AND s.valid_from <= clock_timestamp()
               AND (s.valid_until IS NULL OR s.valid_until > clock_timestamp()) AND 'manage_contract' = ANY(s.actions)))) THEN
        PERFORM canteiro.contract_refuse('O contrato precisa de gestor ativo, com Gerir contrato vigente, para iniciar a execução.');
    END IF;
    IF NOT canteiro.contract_start_technical_ok(NEW.tenant_id, NEW.contract_id, OLD.start_date)
       OR NOT canteiro.contract_start_technical_ok(NEW.tenant_id, NEW.contract_id, today) THEN
        PERFORM canteiro.contract_refuse('Há exigência técnica do início da execução sem registro válido (ART, RRT, licença ou atuação) no início ou hoje.');
    END IF;
    NEW.authorized_at := clock_timestamp();
    NEW.authorized_txid := txid_current();
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_contract_start_order() FROM PUBLIC;
CREATE TRIGGER guard_contract_start_order BEFORE INSERT OR UPDATE OR DELETE ON canteiro.contract_start_orders
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_contract_start_order();

-- Transição para Em andamento, uma única vez, na mesma transação da autorização: evento de
-- situação com a data de início da ordem e a situação do contrato avançada pelo banco.
CREATE FUNCTION canteiro.contract_start_transition() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE next_sequence INTEGER;
BEGIN
    IF NEW.state <> 'authorized' OR OLD.state = 'authorized' THEN
        RETURN NULL;
    END IF;
    SELECT coalesce(max(e.sequence), 0) + 1 INTO next_sequence FROM canteiro.contract_status_events e
        WHERE e.tenant_id = NEW.tenant_id AND e.contract_id = NEW.contract_id;
    INSERT INTO canteiro.contract_status_events(tenant_id, id, contract_id, sequence, kind, from_state, to_state,
        effective_on, justification, actor_id)
    VALUES (NEW.tenant_id, gen_random_uuid(), NEW.contract_id, next_sequence, 'normal', 'not_started', 'in_progress',
        NEW.start_date, 'Ordem de início nº ' || NEW.number || ' autorizada: execução a partir de '
            || to_char(NEW.start_date, 'DD/MM/YYYY') || ', término em ' || to_char(NEW.end_date, 'DD/MM/YYYY') || '.',
        NEW.authorized_by);
    UPDATE canteiro.contracts SET execution_status = 'in_progress', version = version + 1, updated_by = NEW.authorized_by
        WHERE tenant_id = NEW.tenant_id AND id = NEW.contract_id AND execution_status = 'not_started';
    IF NOT FOUND THEN
        PERFORM canteiro.contract_refuse('A execução deste contrato já começou: a ordem de início vale uma única vez.');
    END IF;
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION canteiro.contract_start_transition() FROM PUBLIC;
CREATE TRIGGER contract_start_transition AFTER UPDATE ON canteiro.contract_start_orders
    FOR EACH ROW EXECUTE FUNCTION canteiro.contract_start_transition();

ALTER TABLE canteiro.contract_start_orders ENABLE ROW LEVEL SECURITY;
ALTER TABLE canteiro.contract_start_orders FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON canteiro.contract_start_orders
    USING (tenant_id = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID)
    WITH CHECK (tenant_id = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID);
-- Leitura só com Consultar na referência do contrato (o dono lê pelas funções internas).
CREATE POLICY contract_reader ON canteiro.contract_start_orders AS RESTRICTIVE FOR SELECT
    USING (canteiro.owner_context() OR canteiro.budget_grant(contract_id, 'view'));
REVOKE ALL ON canteiro.contract_start_orders FROM PUBLIC;
CREATE TRIGGER contract_start_orders_no_truncate BEFORE TRUNCATE ON canteiro.contract_start_orders
    FOR EACH STATEMENT EXECUTE FUNCTION canteiro.reject_history_change();

-- Conferências lidas pela ficha, na empresa da sessão e só a quem tem vínculo no contrato:
-- exigências técnicas no início e hoje, e documento ainda assinado.
CREATE FUNCTION canteiro.contract_start_checks(p_tenant UUID, p_order UUID,
    OUT technical_start boolean, OUT technical_today boolean, OUT document_signed boolean)
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT canteiro.contract_start_technical_ok(o.tenant_id, o.contract_id, o.start_date),
        canteiro.contract_start_technical_ok(o.tenant_id, o.contract_id, canteiro.contract_today()),
        canteiro.contract_document_signed(o.tenant_id, o.contract_id, o.document_id, o.document_version_id, o.document_sha256)
    FROM canteiro.contract_start_orders o
    WHERE o.tenant_id = p_tenant AND o.id = p_order AND canteiro.contract_caller(p_tenant, o.contract_id)
$$;
REVOKE ALL ON FUNCTION canteiro.contract_start_checks(UUID, UUID) FROM PUBLIC;

-- ---------------------------------------------------------------------------------------
-- Guarda do contrato (0043) com a única mudança: a situação passa de A iniciar para Em
-- andamento também pela ordem de início autorizada nesta transação.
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
            -- Issue 27: a passagem de A iniciar para Em andamento é da ordem de início
            -- autorizada nesta transação, pela pessoa que a autorizou.
            IF NOT (canteiro.contract_manager(NEW.id)
                    OR (OLD.execution_status = 'not_started' AND NEW.execution_status = 'in_progress'
                        AND canteiro.contract_start_now(NEW.tenant_id, NEW.id, NULL)))
               OR NEW.execution_status IS DISTINCT FROM canteiro.contract_current_status(NEW.tenant_id, NEW.id) THEN
                PERFORM canteiro.contract_refuse('A situação de execução muda só por evento registrado pelo gestor ou pela ordem de início autorizada.');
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

-- Guarda dos eventos de situação (0042) com a única mudança: A iniciar para Em andamento
-- pela ordem de início autorizada nesta transação; a passagem manual continua recusada.
CREATE OR REPLACE FUNCTION canteiro.guard_contract_status_event() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE c RECORD; last_event RECORD; target RECORD; cur_state TEXT; next_sequence INTEGER; by_order BOOLEAN;
BEGIN
    IF TG_OP <> 'INSERT' THEN
        PERFORM canteiro.contract_refuse('Eventos de situação são anexados e nunca alterados nem apagados.');
    END IF;
    SELECT * INTO c FROM canteiro.contracts WHERE tenant_id = NEW.tenant_id AND id = NEW.contract_id FOR UPDATE;
    IF NOT FOUND OR c.state <> 'formalized' THEN
        PERFORM canteiro.contract_refuse('Só contrato formalizado recebe eventos de situação; rascunho não autoriza execução.');
    END IF;
    -- Issue 27: A iniciar para Em andamento só pela ordem de início autorizada nesta
    -- transação, pela pessoa que a autorizou, com a data de início da ordem.
    by_order := NEW.kind = 'normal' AND NEW.from_state = 'not_started' AND NEW.to_state = 'in_progress'
        AND canteiro.contract_start_now(NEW.tenant_id, NEW.contract_id, NEW.effective_on);
    IF NEW.actor_id IS DISTINCT FROM canteiro.contract_actor()
       OR NOT (canteiro.contract_manager(NEW.contract_id) OR by_order) THEN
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
        -- Issue 27: o início da execução tem a data da ordem de início autorizada.
        IF target.from_state = 'not_started' AND target.to_state = 'in_progress' THEN
            PERFORM canteiro.contract_refuse('O início da execução tem a data da ordem de início autorizada e não se corrige por evento.');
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
        ELSIF by_order AND cur_state = 'not_started' THEN
            NULL;
        ELSIF NEW.to_state = cur_state THEN
            PERFORM canteiro.contract_refuse('A situação já é esta. Só a pendência administrativa se repete.');
        ELSE
            PERFORM canteiro.contract_refuse('Esta situação decorre de registro próprio: Em andamento só pela ordem de início autorizada; paralisação, conclusão e encerramento em etapa posterior.');
        END IF;
    END IF;
    NEW.recorded_at := clock_timestamp();
    RETURN NEW;
END $$;

-- Caixa de pendências: ordem de início aguardando autorização e aviso de execução iniciada
-- aos gestores.
ALTER TABLE canteiro.inbox_items DROP CONSTRAINT inbox_items_source_type_check;
ALTER TABLE canteiro.inbox_items ADD CONSTRAINT inbox_items_source_type_check
    CHECK (source_type IN ('technical_exception', 'technical_record', 'invitation', 'budget_revision', 'quotation_decision', 'contract', 'contract_start_order'));
ALTER TABLE canteiro.inbox_items DROP CONSTRAINT inbox_items_required_action_check;
ALTER TABLE canteiro.inbox_items ADD CONSTRAINT inbox_items_required_action_check
    CHECK (required_action IS NULL OR required_action IN ('manage_technical', 'approve_technical_exception', 'approve_budget', 'approve_supplier_selection', 'formalize_contract', 'manage_contract'));

COMMENT ON TABLE canteiro.contract_start_orders IS 'Ordens de início da execução: uma viva por contrato; autorizada passa a situação para Em andamento uma vez (issue 27).';
