-- Paralisação, retomada e ajuste de prazo (issue 30; PA-01 e PA-02 adaptadas; cálculos 9 e
-- 9.3; decisão 0028, pendente de confirmação). Nenhuma migração anterior é editada; as
-- guardas do contrato, dos eventos de situação, da reprogramação e do diário mudam aqui. A
-- aplicação autoriza, calcula e mostra; o banco repete, contra instrução direta do papel de
-- execução:
-- 1. frente: o contrato inteiro ou um grupo de serviço do cronograma aprovado vigente; uma
--    paralisação aberta (em preparação ou parada) por frente, garantida por índice único;
--    intervalos `[início, retomada)` da mesma frente não se sobrepõem, e a do contrato
--    inteiro conflita com a de qualquer grupo (conferência sob a trava do contrato);
-- 2. ordem de paralisação: emissão, início, prazo estimado opcional, causa, justificativa,
--    responsável (gestor ativo), percentual físico com duas casas, evidência de comunicação,
--    termo assinado próprio e foto histórica com data até o início; autorizada por quem tem
--    Formalizar contrato com alçada, sem ter preparado, sem gerir nem ter gerido o contrato e
--    sem ligação por delegação; no contrato inteiro, a situação passa para Paralisado pelo
--    banco, com evento no histórico de situação;
-- 3. ordem de retomada própria (data, justificativa, termo assinado e autorização com a
--    mesma segregação); fecha o intervalo uma única vez; a projeção do término passa a valer
--    só se couber na vigência; no contrato inteiro, a situação volta para Em andamento;
-- 4. registro de ajuste de prazo (equivalente privado ao apostilamento): Em preparação,
--    Aprovado (Aprovar alteração, mesma segregação) e Aplicado (gestor, uma única vez, com o
--    cronograma aprovado cobrindo o novo término); muda só o prazo formal da frente, nunca a
--    vigência, o preço ou o escopo; o novo término nunca passa do fim da vigência;
-- 5. atos de execução no escopo parado (serviço executado e foto de serviço no diário com
--    data no intervalo) são recusados; o registro anterior, datado antes do início, continua;
--    ocorrência factual de execução irregular é registrada sem liberar cobrança;
-- 6. registros autorizados, aplicados ou descartados são definitivos: nada é apagado.

-- ---------------------------------------------------------------------------------------
-- 1. Tabelas.
CREATE TABLE canteiro.contract_pauses (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    contract_id UUID NOT NULL,
    number INTEGER NOT NULL CHECK (number BETWEEN 1 AND 99),
    state TEXT NOT NULL CHECK (state IN ('draft','paused','resumed','discarded')),
    -- Frente: nulo é o contrato inteiro; senão, o grupo de serviço do cronograma aprovado.
    group_code TEXT CHECK (group_code IS NULL OR (char_length(btrim(group_code)) BETWEEN 1 AND 20 AND group_code !~ '[[:cntrl:]]')),
    group_title TEXT CHECK (group_title IS NULL OR (char_length(btrim(group_title)) BETWEEN 1 AND 200 AND group_title !~ '[[:cntrl:]]')),
    issued_on DATE NOT NULL,
    start_on DATE NOT NULL,
    estimated_resume_on DATE,
    cause TEXT NOT NULL CHECK (cause IN ('client_request','payment','weather','technical','safety','legal','supply','other')),
    justification TEXT NOT NULL CHECK (char_length(btrim(justification)) BETWEEN 20 AND 2000 AND justification !~ '[\x01-\x09\x0b-\x1f\x7f]'),
    responsible_id UUID NOT NULL REFERENCES canteiro_auth.users(id),
    physical_percent NUMERIC NOT NULL CHECK (physical_percent >= 0 AND physical_percent <= 100 AND scale(physical_percent) <= 2),
    communication TEXT NOT NULL CHECK (char_length(btrim(communication)) BETWEEN 10 AND 1000 AND communication !~ '[[:cntrl:]]'),
    document_id UUID NOT NULL,
    document_version_id UUID NOT NULL,
    document_sha256 BYTEA NOT NULL CHECK (octet_length(document_sha256) = 32),
    contract_version BIGINT NOT NULL,
    -- Prazo formal da frente e fim da vigência na preparação, gravados pelo banco.
    formal_end_on DATE NOT NULL,
    valid_to DATE NOT NULL,
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    updated_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    authorized_by UUID REFERENCES canteiro_auth.users(id),
    authorized_at TIMESTAMPTZ,
    authorization_grant_id UUID,
    authorization_grant_version BIGINT,
    authorized_txid BIGINT,
    resumed_on DATE,
    resume_id UUID,
    discarded_by UUID REFERENCES canteiro_auth.users(id),
    discarded_at TIMESTAMPTZ,
    discard_reason TEXT CHECK (discard_reason IS NULL OR (char_length(btrim(discard_reason)) BETWEEN 10 AND 1000 AND discard_reason !~ '[[:cntrl:]]')),
    version BIGINT NOT NULL DEFAULT 1 CHECK (version > 0),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, contract_id) REFERENCES canteiro.contracts(tenant_id, id),
    FOREIGN KEY (tenant_id, document_id) REFERENCES canteiro.documents(tenant_id, id),
    FOREIGN KEY (tenant_id, document_version_id) REFERENCES canteiro.document_versions(tenant_id, id),
    FOREIGN KEY (tenant_id, authorization_grant_id) REFERENCES canteiro.access_grants(tenant_id, id),
    CONSTRAINT contract_pauses_number UNIQUE (tenant_id, contract_id, number),
    CHECK ((group_code IS NULL) = (group_title IS NULL)),
    CHECK (start_on >= issued_on),
    CHECK (estimated_resume_on IS NULL OR estimated_resume_on > start_on),
    CHECK (resumed_on IS NULL OR resumed_on > start_on),
    CHECK (start_on <= valid_to),
    CHECK ((state IN ('paused','resumed')) = (authorized_by IS NOT NULL) AND (authorized_by IS NULL) = (authorized_at IS NULL)
           AND (authorized_by IS NULL) = (authorization_grant_id IS NULL) AND (authorization_grant_id IS NULL) = (authorization_grant_version IS NULL)
           AND (authorized_by IS NULL) = (authorized_txid IS NULL)),
    CHECK ((state = 'resumed') = (resumed_on IS NOT NULL) AND (resumed_on IS NULL) = (resume_id IS NULL)),
    CHECK ((state = 'discarded') = (discarded_by IS NOT NULL) AND (discarded_by IS NULL) = (discarded_at IS NULL)
           AND (discarded_by IS NULL) = (discard_reason IS NULL)),
    CHECK (authorized_by IS NULL OR authorized_by <> created_by)
);
-- Uma paralisação aberta (em preparação ou parada) por frente: duas ordens concorrentes da
-- mesma frente não entram juntas.
CREATE UNIQUE INDEX contract_pauses_open ON canteiro.contract_pauses(tenant_id, contract_id, coalesce(group_code, ''))
    WHERE state IN ('draft','paused');
CREATE UNIQUE INDEX contract_pauses_document ON canteiro.contract_pauses(tenant_id, document_id) WHERE state <> 'discarded';

CREATE TABLE canteiro.contract_resume_orders (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    contract_id UUID NOT NULL,
    pause_id UUID NOT NULL,
    number INTEGER NOT NULL CHECK (number BETWEEN 1 AND 99),
    state TEXT NOT NULL CHECK (state IN ('draft','authorized','discarded')),
    issued_on DATE NOT NULL,
    resume_on DATE NOT NULL,
    justification TEXT NOT NULL CHECK (char_length(btrim(justification)) BETWEEN 20 AND 2000 AND justification !~ '[\x01-\x09\x0b-\x1f\x7f]'),
    document_id UUID NOT NULL,
    document_version_id UUID NOT NULL,
    document_sha256 BYTEA NOT NULL CHECK (octet_length(document_sha256) = 32),
    contract_version BIGINT NOT NULL,
    -- Dias apurados `[início, retomada)` e projeção do término da frente, pelo banco.
    days INTEGER NOT NULL CHECK (days BETWEEN 1 AND 3660),
    projected_end DATE NOT NULL,
    valid_to DATE NOT NULL,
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
    FOREIGN KEY (tenant_id, pause_id) REFERENCES canteiro.contract_pauses(tenant_id, id),
    FOREIGN KEY (tenant_id, document_id) REFERENCES canteiro.documents(tenant_id, id),
    FOREIGN KEY (tenant_id, document_version_id) REFERENCES canteiro.document_versions(tenant_id, id),
    FOREIGN KEY (tenant_id, authorization_grant_id) REFERENCES canteiro.access_grants(tenant_id, id),
    CONSTRAINT contract_resume_orders_number UNIQUE (tenant_id, pause_id, number),
    CHECK (resume_on >= issued_on),
    -- Projeção além da vigência não é retomada com esse prazo: depende de aditivo (issue 40).
    CHECK (projected_end <= valid_to),
    CHECK ((state = 'authorized') = (authorized_by IS NOT NULL) AND (authorized_by IS NULL) = (authorized_at IS NULL)
           AND (authorized_by IS NULL) = (authorization_grant_id IS NULL) AND (authorization_grant_id IS NULL) = (authorization_grant_version IS NULL)
           AND (authorized_by IS NULL) = (authorized_txid IS NULL)),
    CHECK ((state = 'discarded') = (discarded_by IS NOT NULL) AND (discarded_by IS NULL) = (discarded_at IS NULL)
           AND (discarded_by IS NULL) = (discard_reason IS NULL)),
    CHECK (authorized_by IS NULL OR authorized_by <> created_by)
);
-- Uma ordem de retomada viva por paralisação: repetir não cria outro intervalo.
CREATE UNIQUE INDEX contract_resume_orders_live ON canteiro.contract_resume_orders(tenant_id, pause_id) WHERE state <> 'discarded';
CREATE UNIQUE INDEX contract_resume_orders_document ON canteiro.contract_resume_orders(tenant_id, document_id) WHERE state <> 'discarded';
ALTER TABLE canteiro.contract_pauses ADD CONSTRAINT contract_pauses_resume
    FOREIGN KEY (tenant_id, resume_id) REFERENCES canteiro.contract_resume_orders(tenant_id, id);

CREATE TABLE canteiro.contract_term_adjustments (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    contract_id UUID NOT NULL,
    pause_id UUID NOT NULL,
    number INTEGER NOT NULL CHECK (number BETWEEN 1 AND 99),
    state TEXT NOT NULL CHECK (state IN ('draft','approved','applied','discarded')),
    group_code TEXT,
    -- Memória gravada pelo banco: dias da paralisação, prazo original da ordem de início,
    -- dias já consolidados na frente, término anterior e novo término.
    days INTEGER NOT NULL CHECK (days BETWEEN 1 AND 3660),
    original_days INTEGER NOT NULL CHECK (original_days > 0),
    accumulated_before INTEGER NOT NULL CHECK (accumulated_before >= 0),
    previous_end DATE NOT NULL,
    new_end DATE NOT NULL,
    valid_to DATE NOT NULL,
    justification TEXT NOT NULL CHECK (char_length(btrim(justification)) BETWEEN 20 AND 2000 AND justification !~ '[\x01-\x09\x0b-\x1f\x7f]'),
    memory TEXT NOT NULL CHECK (char_length(btrim(memory)) BETWEEN 20 AND 2000 AND memory !~ '[\x01-\x09\x0b-\x1f\x7f]'),
    document_id UUID NOT NULL,
    document_version_id UUID NOT NULL,
    document_sha256 BYTEA NOT NULL CHECK (octet_length(document_sha256) = 32),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    updated_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    approved_by UUID REFERENCES canteiro_auth.users(id),
    approved_at TIMESTAMPTZ,
    approval_grant_id UUID,
    approval_grant_version BIGINT,
    applied_by UUID REFERENCES canteiro_auth.users(id),
    applied_at TIMESTAMPTZ,
    schedule_id UUID,
    schedule_number INTEGER,
    schedule_version BIGINT,
    discarded_by UUID REFERENCES canteiro_auth.users(id),
    discarded_at TIMESTAMPTZ,
    discard_reason TEXT CHECK (discard_reason IS NULL OR (char_length(btrim(discard_reason)) BETWEEN 10 AND 1000 AND discard_reason !~ '[[:cntrl:]]')),
    version BIGINT NOT NULL DEFAULT 1 CHECK (version > 0),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, contract_id) REFERENCES canteiro.contracts(tenant_id, id),
    FOREIGN KEY (tenant_id, pause_id) REFERENCES canteiro.contract_pauses(tenant_id, id),
    FOREIGN KEY (tenant_id, document_id) REFERENCES canteiro.documents(tenant_id, id),
    FOREIGN KEY (tenant_id, document_version_id) REFERENCES canteiro.document_versions(tenant_id, id),
    FOREIGN KEY (tenant_id, approval_grant_id) REFERENCES canteiro.access_grants(tenant_id, id),
    FOREIGN KEY (tenant_id, schedule_id) REFERENCES canteiro.contract_schedules(tenant_id, id),
    CONSTRAINT contract_term_adjustments_number UNIQUE (tenant_id, contract_id, number),
    -- Novo término é o anterior mais os dias; nunca passa do fim da vigência (issue 40).
    CHECK (new_end = previous_end + days),
    CHECK (new_end <= valid_to),
    CHECK ((state IN ('approved','applied')) = (approved_by IS NOT NULL) AND (approved_by IS NULL) = (approved_at IS NULL)
           AND (approved_by IS NULL) = (approval_grant_id IS NULL) AND (approval_grant_id IS NULL) = (approval_grant_version IS NULL)),
    CHECK ((state = 'applied') = (applied_by IS NOT NULL) AND (applied_by IS NULL) = (applied_at IS NULL)
           AND (applied_by IS NULL) = (schedule_id IS NULL) AND (schedule_id IS NULL) = (schedule_number IS NULL)
           AND (schedule_id IS NULL) = (schedule_version IS NULL)),
    CHECK ((state = 'discarded') = (discarded_by IS NOT NULL) AND (discarded_by IS NULL) = (discarded_at IS NULL)
           AND (discarded_by IS NULL) = (discard_reason IS NULL)),
    CHECK (approved_by IS NULL OR approved_by <> created_by)
);
-- Um registro vivo por paralisação: aplicar de novo não soma os dias.
CREATE UNIQUE INDEX contract_term_adjustments_live ON canteiro.contract_term_adjustments(tenant_id, pause_id) WHERE state <> 'discarded';
CREATE UNIQUE INDEX contract_term_adjustments_document ON canteiro.contract_term_adjustments(tenant_id, document_id) WHERE state <> 'discarded';

CREATE TABLE canteiro.contract_pause_photos (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    contract_id UUID NOT NULL,
    pause_id UUID NOT NULL,
    -- Nulo: foto histórica da ordem de paralisação; senão, vistoria da ordem de retomada.
    resume_id UUID,
    position INTEGER NOT NULL CHECK (position BETWEEN 1 AND 10),
    purpose TEXT NOT NULL CHECK (purpose IN ('historical','inspection')),
    document_id UUID NOT NULL,
    document_version_id UUID NOT NULL,
    sha256 BYTEA NOT NULL CHECK (octet_length(sha256) = 32),
    caption TEXT NOT NULL CHECK (char_length(btrim(caption)) BETWEEN 3 AND 200 AND caption !~ '[[:cntrl:]]'),
    taken_on DATE NOT NULL,
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, contract_id) REFERENCES canteiro.contracts(tenant_id, id),
    FOREIGN KEY (tenant_id, pause_id) REFERENCES canteiro.contract_pauses(tenant_id, id),
    FOREIGN KEY (tenant_id, resume_id) REFERENCES canteiro.contract_resume_orders(tenant_id, id),
    FOREIGN KEY (tenant_id, document_id) REFERENCES canteiro.documents(tenant_id, id),
    FOREIGN KEY (tenant_id, document_version_id) REFERENCES canteiro.document_versions(tenant_id, id),
    CONSTRAINT contract_pause_photos_position UNIQUE NULLS NOT DISTINCT (tenant_id, pause_id, resume_id, position),
    CONSTRAINT contract_pause_photos_once UNIQUE NULLS NOT DISTINCT (tenant_id, pause_id, resume_id, document_id),
    CHECK ((resume_id IS NULL) = (purpose = 'historical'))
);

CREATE TABLE canteiro.contract_pause_occurrences (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    contract_id UUID NOT NULL,
    pause_id UUID NOT NULL,
    number INTEGER NOT NULL CHECK (number BETWEEN 1 AND 999),
    occurred_on DATE NOT NULL,
    description TEXT NOT NULL CHECK (char_length(btrim(description)) BETWEEN 20 AND 2000 AND description !~ '[\x01-\x09\x0b-\x1f\x7f]'),
    document_id UUID,
    document_version_id UUID,
    -- Registrar a ocorrência não autoriza o fato nem libera cobrança (PA-01).
    billing_released BOOLEAN NOT NULL DEFAULT false CHECK (billing_released = false),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, contract_id) REFERENCES canteiro.contracts(tenant_id, id),
    FOREIGN KEY (tenant_id, pause_id) REFERENCES canteiro.contract_pauses(tenant_id, id),
    FOREIGN KEY (tenant_id, document_id) REFERENCES canteiro.documents(tenant_id, id),
    FOREIGN KEY (tenant_id, document_version_id) REFERENCES canteiro.document_versions(tenant_id, id),
    CONSTRAINT contract_pause_occurrences_number UNIQUE (tenant_id, pause_id, number),
    CHECK ((document_id IS NULL) = (document_version_id IS NULL))
);

-- ---------------------------------------------------------------------------------------
-- 2. Funções internas.

-- Prazo formal da frente (cálculos 9.3): término da ordem de início autorizada mais os dias
-- dos registros de ajuste aplicados no contrato inteiro e, para um grupo, também nesse
-- grupo. Nulo sem ordem de início autorizada.
CREATE FUNCTION canteiro.contract_formal_end(p_tenant UUID, p_contract UUID, p_group TEXT) RETURNS DATE
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT o.end_date + coalesce((SELECT sum(a.days) FROM canteiro.contract_term_adjustments a
        WHERE a.tenant_id = p_tenant AND a.contract_id = p_contract AND a.state = 'applied'
          AND (a.group_code IS NULL OR a.group_code = p_group)), 0)::INTEGER
    FROM canteiro.contract_start_orders o
    WHERE o.tenant_id = p_tenant AND o.contract_id = p_contract AND o.state = 'authorized'
$$;
REVOKE ALL ON FUNCTION canteiro.contract_formal_end(UUID, UUID, TEXT) FROM PUBLIC;

-- Dias de paralisações retomadas ainda sem registro de ajuste aplicado, na mesma frente
-- (para um grupo, também as do contrato inteiro), fora a paralisação informada.
CREATE FUNCTION canteiro.contract_pending_days(p_tenant UUID, p_contract UUID, p_group TEXT, p_except UUID) RETURNS INTEGER
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT coalesce(sum(p.resumed_on - p.start_on), 0)::INTEGER FROM canteiro.contract_pauses p
    WHERE p.tenant_id = p_tenant AND p.contract_id = p_contract AND p.state = 'resumed'
      AND p.id IS DISTINCT FROM p_except
      AND (p.group_code IS NULL OR p.group_code = p_group)
      AND NOT EXISTS (SELECT 1 FROM canteiro.contract_term_adjustments a
          WHERE a.tenant_id = p.tenant_id AND a.pause_id = p.id AND a.state = 'applied')
$$;
REVOKE ALL ON FUNCTION canteiro.contract_pending_days(UUID, UUID, TEXT, UUID) FROM PUBLIC;

-- Documento já usado por outra peça viva do contrato: instrumento, reprogramação, ordem de
-- início, paralisação, retomada ou registro de ajuste. Um documento sustenta um só ato.
CREATE FUNCTION canteiro.contract_document_taken(p_tenant UUID, p_contract UUID, p_document UUID) RETURNS boolean
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT EXISTS (SELECT 1 FROM canteiro.contracts c WHERE c.tenant_id = p_tenant AND c.id = p_contract AND c.document_id = p_document)
        OR EXISTS (SELECT 1 FROM canteiro.contract_schedules s WHERE s.tenant_id = p_tenant AND s.contract_id = p_contract
                   AND s.document_id = p_document AND s.state <> 'discarded')
        OR EXISTS (SELECT 1 FROM canteiro.contract_start_orders o WHERE o.tenant_id = p_tenant AND o.contract_id = p_contract
                   AND o.document_id = p_document AND o.state <> 'discarded')
        OR EXISTS (SELECT 1 FROM canteiro.contract_pauses p WHERE p.tenant_id = p_tenant AND p.contract_id = p_contract
                   AND p.document_id = p_document AND p.state <> 'discarded')
        OR EXISTS (SELECT 1 FROM canteiro.contract_resume_orders r WHERE r.tenant_id = p_tenant AND r.contract_id = p_contract
                   AND r.document_id = p_document AND r.state <> 'discarded')
        OR EXISTS (SELECT 1 FROM canteiro.contract_term_adjustments a WHERE a.tenant_id = p_tenant AND a.contract_id = p_contract
                   AND a.document_id = p_document AND a.state <> 'discarded')
$$;
REVOKE ALL ON FUNCTION canteiro.contract_document_taken(UUID, UUID, UUID) FROM PUBLIC;

-- A ordem de início (0051) e a reprogramação também não usam documento da paralisação.
CREATE OR REPLACE FUNCTION canteiro.contract_document_used(p_tenant UUID, p_contract UUID, p_document UUID) RETURNS boolean
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT EXISTS (SELECT 1 FROM canteiro.contracts c WHERE c.tenant_id = p_tenant AND c.id = p_contract AND c.document_id = p_document)
        OR EXISTS (SELECT 1 FROM canteiro.contract_schedules s WHERE s.tenant_id = p_tenant AND s.contract_id = p_contract
                   AND s.document_id = p_document AND s.state <> 'discarded')
        OR EXISTS (SELECT 1 FROM canteiro.contract_pauses p WHERE p.tenant_id = p_tenant AND p.contract_id = p_contract
                   AND p.document_id = p_document AND p.state <> 'discarded')
        OR EXISTS (SELECT 1 FROM canteiro.contract_resume_orders r WHERE r.tenant_id = p_tenant AND r.contract_id = p_contract
                   AND r.document_id = p_document AND r.state <> 'discarded')
        OR EXISTS (SELECT 1 FROM canteiro.contract_term_adjustments a WHERE a.tenant_id = p_tenant AND a.contract_id = p_contract
                   AND a.document_id = p_document AND a.state <> 'discarded')
$$;

-- Última data com serviço executado registrado em diário confirmado na frente.
CREATE FUNCTION canteiro.contract_front_last_execution(p_tenant UUID, p_contract UUID, p_group TEXT) RETURNS DATE
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT max(d.diary_date) FROM canteiro.contract_services s
    JOIN canteiro.field_diary_services x ON x.tenant_id = s.tenant_id AND x.service_id = s.id
    JOIN canteiro.field_diary_revisions r ON r.tenant_id = x.tenant_id AND r.id = x.revision_id AND r.state = 'confirmed'
    JOIN canteiro.field_diaries d ON d.tenant_id = r.tenant_id AND d.id = r.diary_id
    WHERE s.tenant_id = p_tenant AND s.contract_id = p_contract AND (p_group IS NULL OR s.group_code = p_group)
$$;
REVOKE ALL ON FUNCTION canteiro.contract_front_last_execution(UUID, UUID, TEXT) FROM PUBLIC;

-- Paralisação autorizada que cobre o serviço no dia: número, ou nulo quando livre.
CREATE FUNCTION canteiro.contract_service_paused(p_tenant UUID, p_service UUID, p_on DATE) RETURNS INTEGER
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT min(p.number) FROM canteiro.contract_services s
    JOIN canteiro.contract_pauses p ON p.tenant_id = s.tenant_id AND p.contract_id = s.contract_id
    WHERE s.tenant_id = p_tenant AND s.id = p_service AND p.state IN ('paused','resumed')
      AND (p.group_code IS NULL OR p.group_code = s.group_code)
      AND p_on >= p.start_on AND (p.resumed_on IS NULL OR p_on < p.resumed_on)
$$;
REVOKE ALL ON FUNCTION canteiro.contract_service_paused(UUID, UUID, DATE) FROM PUBLIC;

-- Paralisação ou retomada do contrato inteiro autorizada nesta transação pela pessoa da
-- transação, na data informada: única porta para Paralisado e de volta para Em andamento.
CREATE FUNCTION canteiro.contract_pause_now(p_tenant UUID, p_contract UUID, p_on DATE, p_resume BOOLEAN) RETURNS boolean
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT CASE WHEN p_resume THEN EXISTS (SELECT 1 FROM canteiro.contract_resume_orders r
            JOIN canteiro.contract_pauses p ON p.tenant_id = r.tenant_id AND p.id = r.pause_id
            WHERE r.tenant_id = p_tenant AND r.contract_id = p_contract AND r.state = 'authorized' AND p.group_code IS NULL
              AND r.authorized_by = canteiro.contract_actor() AND r.authorized_txid = txid_current()
              AND (p_on IS NULL OR r.resume_on = p_on))
        ELSE EXISTS (SELECT 1 FROM canteiro.contract_pauses p
            WHERE p.tenant_id = p_tenant AND p.contract_id = p_contract AND p.state = 'paused' AND p.group_code IS NULL
              AND p.authorized_by = canteiro.contract_actor() AND p.authorized_txid = txid_current()
              AND (p_on IS NULL OR p.start_on = p_on))
    END
$$;
REVOKE ALL ON FUNCTION canteiro.contract_pause_now(UUID, UUID, DATE, BOOLEAN) FROM PUBLIC;

-- Decisão sobre paralisação, retomada ou registro de ajuste: vínculo da própria pessoa com o
-- ato na referência do contrato (Formalizar contrato com alçada para o valor, ou Aprovar
-- alteração), sem ter preparado, sem gerir nem ter gerido o contrato (indicação ou vínculo
-- com Gerir contrato, vigente ou não) e sem ligação por delegação com essas pessoas. Nulo
-- quando serve; senão, o motivo.
CREATE FUNCTION canteiro.contract_pause_decider(p_tenant UUID, p_contract UUID, p_grant UUID, p_grant_version BIGINT,
    p_action TEXT, p_preparers UUID[], p_value NUMERIC) RETURNS TEXT
    LANGUAGE plpgsql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE actor UUID := canteiro.contract_actor(); holder UUID; limit_amount NUMERIC; source_grant UUID; source_limit NUMERIC; involved UUID[];
BEGIN
    holder := canteiro.decision_grant_holder(p_tenant, p_grant, p_grant_version, actor, p_contract, p_action);
    IF holder IS NULL THEN
        RETURN 'A decisão exige o vínculo vigente da própria pessoa neste contrato, com o ato pedido.';
    END IF;
    IF p_action = 'formalize_contract' THEN
        SELECT g.max_amount, g.source_grant_id INTO limit_amount, source_grant FROM canteiro.access_grants g
            WHERE g.tenant_id = p_tenant AND g.id = p_grant;
        IF source_grant IS NOT NULL THEN
            SELECT s.max_amount INTO source_limit FROM canteiro.access_grants s WHERE s.tenant_id = p_tenant AND s.id = source_grant;
            limit_amount := CASE WHEN source_limit IS NULL THEN NULL ELSE least(limit_amount, source_limit) END;
        END IF;
        IF limit_amount IS NULL OR limit_amount < p_value THEN
            RETURN 'A alçada do vínculo usado, e da origem dele quando delegado, não cobre o valor do contrato.';
        END IF;
    END IF;
    involved := p_preparers || ARRAY(SELECT g.user_id FROM canteiro.contract_managers g
        WHERE g.tenant_id = p_tenant AND g.contract_id = p_contract)
        || ARRAY(SELECT a.user_id FROM canteiro.access_grants a
        WHERE a.tenant_id = p_tenant AND a.scope_id = p_contract AND 'manage_contract' = ANY(a.actions));
    IF actor = ANY(involved) OR holder = ANY(involved) OR canteiro.budget_grant(p_contract, 'manage_contract')
       OR actor = ANY(canteiro.delegation_peers(p_tenant, p_contract, involved, ARRAY['manage_contract', p_action])) THEN
        RETURN 'Quem preparou, quem gere ou geriu o contrato e quem está ligado a essas pessoas por delegação não decidem.';
    END IF;
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION canteiro.contract_pause_decider(UUID, UUID, UUID, BIGINT, TEXT, UUID[], NUMERIC) FROM PUBLIC;

-- Mensagem da contenção: a projeção passa do fim da vigência (cálculos 9; issue 40).
CREATE FUNCTION canteiro.contract_pause_beyond(p_end DATE, p_valid_to DATE) RETURNS TEXT
    LANGUAGE sql IMMUTABLE SET search_path = pg_catalog AS $$
    SELECT 'A projeção do término da execução, ' || to_char(p_end, 'DD/MM/YYYY') || ', passa do fim da vigência, '
        || to_char(p_valid_to, 'DD/MM/YYYY') || '. A retomada e a consolidação com esse prazo ficam bloqueadas: ampliar a vigência depende de aditivo, que ainda não existe nesta versão.'
$$;
REVOKE ALL ON FUNCTION canteiro.contract_pause_beyond(DATE, DATE) FROM PUBLIC;

-- Gestor ativo: indicação aberta, vínculo da empresa vigente e Gerir contrato vigente na
-- referência exata (com a origem vigente, quando delegado), como na ordem de início (0054).
CREATE FUNCTION canteiro.contract_active_manager(p_tenant UUID, p_contract UUID, p_user UUID) RETURNS boolean
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT EXISTS (SELECT 1 FROM canteiro.contract_managers g
        JOIN canteiro.access_grants a ON a.tenant_id = g.tenant_id AND a.user_id = g.user_id AND a.scope_id = g.contract_id
        JOIN canteiro.organization_members m ON m.tenant_id = g.tenant_id AND m.user_id = g.user_id
        LEFT JOIN canteiro.access_grants s ON s.tenant_id = a.tenant_id AND s.id = a.source_grant_id
        WHERE g.tenant_id = p_tenant AND g.contract_id = p_contract AND g.user_id = p_user AND g.inactivated_at IS NULL
          AND m.active AND (m.valid_until IS NULL OR m.valid_until > clock_timestamp())
          AND a.revoked_at IS NULL AND 'manage_contract' = ANY(a.actions) AND a.valid_from <= clock_timestamp()
          AND (a.valid_until IS NULL OR a.valid_until > clock_timestamp())
          AND (a.source_grant_id IS NULL OR (s.revoked_at IS NULL AND s.valid_from <= clock_timestamp()
               AND (s.valid_until IS NULL OR s.valid_until > clock_timestamp()) AND 'manage_contract' = ANY(s.actions))))
$$;
REVOKE ALL ON FUNCTION canteiro.contract_active_manager(UUID, UUID, UUID) FROM PUBLIC;

-- ---------------------------------------------------------------------------------------
-- 3. Guarda da ordem de paralisação.
CREATE FUNCTION canteiro.guard_contract_pause() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE actor UUID := canteiro.contract_actor(); c canteiro.contracts; so canteiro.contract_start_orders;
    cur canteiro.contract_schedules; top INTEGER; other canteiro.contract_pauses; why TEXT; last_on DATE;
    today DATE := canteiro.contract_today(); executed DATE;
BEGIN
    IF TG_OP = 'DELETE' THEN
        PERFORM canteiro.contract_refuse('Ordem de paralisação não é apagada: em preparação é descartada com motivo; autorizada fica no histórico.');
    END IF;
    IF actor IS NULL OR NEW.tenant_id IS DISTINCT FROM NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID THEN
        PERFORM canteiro.contract_refuse('A paralisação muda só pela pessoa da transação, na empresa da sessão.');
    END IF;
    -- Trava o contrato antes de ler as outras paralisações (mesma ordem da aplicação).
    SELECT * INTO c FROM canteiro.contracts WHERE tenant_id = NEW.tenant_id AND id = NEW.contract_id FOR UPDATE;
    IF NOT FOUND OR c.state <> 'formalized' THEN
        PERFORM canteiro.contract_refuse('Só contrato formalizado, com execução iniciada, recebe paralisação.');
    END IF;
    SELECT * INTO so FROM canteiro.contract_start_orders WHERE tenant_id = NEW.tenant_id AND contract_id = NEW.contract_id AND state = 'authorized';
    IF TG_OP = 'INSERT' THEN
        IF NOT canteiro.contract_manager(NEW.contract_id) OR NEW.created_by IS DISTINCT FROM actor OR NEW.updated_by IS DISTINCT FROM actor THEN
            PERFORM canteiro.contract_refuse('Só gestor ativo do contrato, em nome próprio, prepara a ordem de paralisação.');
        END IF;
        IF NEW.state <> 'draft' OR NEW.authorized_by IS NOT NULL OR NEW.discarded_by IS NOT NULL OR NEW.resumed_on IS NOT NULL THEN
            PERFORM canteiro.contract_refuse('A ordem de paralisação nasce em preparação.');
        END IF;
        IF so.id IS NULL OR c.execution_status IS DISTINCT FROM 'in_progress' THEN
            PERFORM canteiro.contract_refuse('A paralisação vale para contrato Em andamento, depois da ordem de início autorizada. Contrato já paralisado retoma antes de nova paralisação; pendência administrativa aberta é encerrada antes.');
        END IF;
        -- Frente: contrato inteiro ou grupo do cronograma aprovado vigente.
        IF NEW.group_code IS NOT NULL THEN
            SELECT * INTO cur FROM canteiro.contract_schedules WHERE tenant_id = NEW.tenant_id AND contract_id = NEW.contract_id
                AND state = 'approved' ORDER BY number DESC LIMIT 1;
            SELECT g.title INTO NEW.group_title FROM canteiro.contract_schedule_groups g
                WHERE g.tenant_id = NEW.tenant_id AND g.schedule_id = cur.id AND g.group_code = NEW.group_code;
            IF NEW.group_title IS NULL THEN
                PERFORM canteiro.contract_refuse('A frente parcial é um grupo de serviço do cronograma aprovado vigente.');
            END IF;
        ELSE
            NEW.group_title := NULL;
        END IF;
        IF NOT canteiro.contract_active_manager(NEW.tenant_id, NEW.contract_id, NEW.responsible_id) THEN
            PERFORM canteiro.contract_refuse('O responsável pela paralisação é gestor ativo do contrato.');
        END IF;
        IF NEW.issued_on > today OR NEW.start_on < so.start_date OR NEW.start_on < c.valid_from OR NEW.start_on > c.valid_to THEN
            PERFORM canteiro.contract_refuse('A emissão não fica no futuro e o início da paralisação fica entre o início da execução e o fim da vigência.');
        END IF;
        last_on := canteiro.contract_last_status_on(NEW.tenant_id, NEW.contract_id);
        IF last_on IS NOT NULL AND NEW.start_on < last_on THEN
            PERFORM canteiro.contract_refuse('O início da paralisação não antecede o último registro de situação do contrato, de ' || to_char(last_on, 'DD/MM/YYYY') || '.');
        END IF;
        NEW.formal_end_on := canteiro.contract_formal_end(NEW.tenant_id, NEW.contract_id, NEW.group_code);
        IF NEW.start_on > NEW.formal_end_on THEN
            PERFORM canteiro.contract_refuse('A paralisação começa até o término formal da execução da frente, ' || to_char(NEW.formal_end_on, 'DD/MM/YYYY') || '.');
        END IF;
        -- Intervalos da mesma frente, e do contrato inteiro com qualquer grupo, não se
        -- sobrepõem: o novo intervalo começa no início e fica aberto até a retomada.
        SELECT * INTO other FROM canteiro.contract_pauses p WHERE p.tenant_id = NEW.tenant_id AND p.contract_id = NEW.contract_id
            AND p.state <> 'discarded' AND (NEW.group_code IS NULL OR p.group_code IS NULL OR p.group_code = NEW.group_code)
            AND (p.resumed_on IS NULL OR p.resumed_on > NEW.start_on)
            ORDER BY p.number LIMIT 1;
        IF FOUND THEN
            PERFORM canteiro.contract_refuse('O intervalo pedido se sobrepõe à paralisação nº ' || other.number || ' ('
                || CASE WHEN other.group_code IS NULL THEN 'contrato inteiro' ELSE 'grupo ' || other.group_code END || ', de '
                || to_char(other.start_on, 'DD/MM/YYYY') || CASE WHEN other.resumed_on IS NULL THEN ', em aberto' ELSE ' a '
                || to_char(other.resumed_on, 'DD/MM/YYYY') END || ').');
        END IF;
        executed := canteiro.contract_front_last_execution(NEW.tenant_id, NEW.contract_id, NEW.group_code);
        IF executed IS NOT NULL AND executed >= NEW.start_on THEN
            PERFORM canteiro.contract_refuse('Há serviço executado registrado no diário em ' || to_char(executed, 'DD/MM/YYYY') || ', dentro do intervalo pedido: a paralisação começa depois do último registro de execução da frente.');
        END IF;
        IF NOT canteiro.contract_document_signed(NEW.tenant_id, NEW.contract_id, NEW.document_id, NEW.document_version_id, NEW.document_sha256)
           OR canteiro.contract_document_taken(NEW.tenant_id, NEW.contract_id, NEW.document_id) THEN
            PERFORM canteiro.contract_refuse('O termo de paralisação é documento próprio da categoria Contrato, assinado na versão vigente, ainda não usado por outro ato do contrato.');
        END IF;
        SELECT max(number) INTO top FROM canteiro.contract_pauses WHERE tenant_id = NEW.tenant_id AND contract_id = NEW.contract_id;
        NEW.number := coalesce(top, 0) + 1;
        IF NEW.number > 99 THEN
            PERFORM canteiro.contract_refuse('O contrato chegou ao limite de 99 paralisações.');
        END IF;
        NEW.contract_version := c.version;
        NEW.valid_to := c.valid_to;
        NEW.version := 1;
        NEW.created_at := clock_timestamp();
        NEW.updated_at := NEW.created_at;
        RETURN NEW;
    END IF;
    -- Atualização: só a situação, a retomada, a versão e a autoria dos atos mudam.
    IF (to_jsonb(NEW) - ARRAY['state','version','updated_by','updated_at','authorized_by','authorized_at','authorization_grant_id',
            'authorization_grant_version','authorized_txid','resumed_on','resume_id','discarded_by','discarded_at','discard_reason'])
       IS DISTINCT FROM (to_jsonb(OLD) - ARRAY['state','version','updated_by','updated_at','authorized_by','authorized_at','authorization_grant_id',
            'authorization_grant_version','authorized_txid','resumed_on','resume_id','discarded_by','discarded_at','discard_reason']) THEN
        PERFORM canteiro.contract_refuse('Frente, datas, causa, percentual físico, responsável e termo da paralisação são gravados na preparação e não mudam; para mudar, descarte e prepare outra.');
    END IF;
    IF NEW.updated_by IS DISTINCT FROM actor OR NEW.version <> OLD.version + 1 THEN
        PERFORM canteiro.contract_refuse('Cada mudança da paralisação é da pessoa da transação e avança a versão.');
    END IF;
    NEW.updated_at := clock_timestamp();
    IF OLD.state = 'paused' AND NEW.state = 'resumed' THEN
        -- Só pela ordem de retomada autorizada nesta transação, pela pessoa que a autorizou.
        IF NEW.authorized_by IS DISTINCT FROM OLD.authorized_by OR NEW.authorized_txid IS DISTINCT FROM OLD.authorized_txid
           OR NEW.discarded_by IS NOT NULL OR NOT EXISTS (SELECT 1 FROM canteiro.contract_resume_orders r
            WHERE r.tenant_id = NEW.tenant_id AND r.id = NEW.resume_id AND r.pause_id = NEW.id AND r.state = 'authorized'
              AND r.authorized_by = actor AND r.authorized_txid = txid_current() AND r.resume_on = NEW.resumed_on) THEN
            PERFORM canteiro.contract_refuse('A paralisação termina só pela ordem de retomada autorizada, uma única vez.');
        END IF;
        RETURN NEW;
    END IF;
    IF OLD.state <> 'draft' THEN
        PERFORM canteiro.contract_refuse('Paralisação autorizada, retomada ou descartada é definitiva: nada muda. Repetir não cria outro intervalo nem soma dias.');
    END IF;
    IF NEW.resumed_on IS NOT NULL OR NEW.resume_id IS NOT NULL THEN
        PERFORM canteiro.contract_refuse('A retomada é ato próprio da paralisação autorizada.');
    END IF;
    IF NEW.state = 'discarded' THEN
        IF NOT canteiro.contract_manager(NEW.contract_id) OR NEW.discarded_by IS DISTINCT FROM actor OR NEW.authorized_by IS NOT NULL THEN
            PERFORM canteiro.contract_refuse('Só gestor ativo do contrato descarta a ordem em preparação, em nome próprio, com motivo.');
        END IF;
        NEW.discarded_at := clock_timestamp();
        RETURN NEW;
    END IF;
    IF NEW.state <> 'paused' OR NEW.discarded_by IS NOT NULL OR NEW.authorized_by IS DISTINCT FROM actor THEN
        PERFORM canteiro.contract_refuse('A ordem em preparação só é autorizada ou descartada, em nome próprio.');
    END IF;
    why := canteiro.contract_pause_decider(NEW.tenant_id, NEW.contract_id, NEW.authorization_grant_id, NEW.authorization_grant_version,
        'formalize_contract', ARRAY[OLD.created_by], c.declared_value);
    IF why IS NOT NULL THEN
        PERFORM canteiro.contract_refuse('Autorizar a paralisação exige Formalizar contrato com alçada para o valor. ' || why);
    END IF;
    IF c.execution_status IS DISTINCT FROM 'in_progress' THEN
        PERFORM canteiro.contract_refuse('A situação do contrato deixou de ser Em andamento. Descarte esta ordem; com o contrato Em andamento, prepare outra.');
    END IF;
    IF c.version <> OLD.contract_version THEN
        PERFORM canteiro.contract_refuse('O contrato mudou depois da preparação. Descarte esta ordem e prepare outra.');
    END IF;
    IF OLD.start_on > today THEN
        PERFORM canteiro.contract_refuse('O início da paralisação ainda não chegou: a ordem é autorizada a partir desse dia.');
    END IF;
    last_on := canteiro.contract_last_status_on(NEW.tenant_id, NEW.contract_id);
    IF last_on IS NOT NULL AND OLD.start_on < last_on THEN
        PERFORM canteiro.contract_refuse('O início da paralisação antecede o último registro de situação do contrato. Descarte esta ordem e prepare outra.');
    END IF;
    executed := canteiro.contract_front_last_execution(NEW.tenant_id, NEW.contract_id, OLD.group_code);
    IF executed IS NOT NULL AND executed >= OLD.start_on THEN
        PERFORM canteiro.contract_refuse('Há serviço executado registrado no diário em ' || to_char(executed, 'DD/MM/YYYY') || ', dentro do intervalo: descarte esta ordem e prepare outra com início depois desse registro.');
    END IF;
    IF NOT canteiro.contract_document_signed(NEW.tenant_id, NEW.contract_id, OLD.document_id, OLD.document_version_id, OLD.document_sha256) THEN
        PERFORM canteiro.contract_refuse('O termo de paralisação deixou de estar assinado na versão vigente.');
    END IF;
    IF NOT EXISTS (SELECT 1 FROM canteiro.contract_pause_photos f WHERE f.tenant_id = NEW.tenant_id AND f.pause_id = NEW.id AND f.resume_id IS NULL) THEN
        PERFORM canteiro.contract_refuse('A paralisação exige foto histórica com data até o início.');
    END IF;
    IF NOT canteiro.contract_active_manager(NEW.tenant_id, NEW.contract_id, OLD.responsible_id) THEN
        PERFORM canteiro.contract_refuse('O responsável indicado deixou de ser gestor ativo do contrato. Descarte esta ordem e prepare outra.');
    END IF;
    NEW.authorized_at := clock_timestamp();
    NEW.authorized_txid := txid_current();
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_contract_pause() FROM PUBLIC;
CREATE TRIGGER guard_contract_pause BEFORE INSERT OR UPDATE OR DELETE ON canteiro.contract_pauses
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_contract_pause();

-- Paralisação do contrato inteiro autorizada: evento de situação com a data de início e a
-- situação Paralisado gravada pelo banco, na mesma transação. Pausa parcial não muda a
-- situação do contrato.
CREATE FUNCTION canteiro.contract_pause_transition() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE next_sequence INTEGER;
BEGIN
    IF NEW.state <> 'paused' OR OLD.state <> 'draft' OR NEW.group_code IS NOT NULL THEN
        RETURN NULL;
    END IF;
    SELECT coalesce(max(e.sequence), 0) + 1 INTO next_sequence FROM canteiro.contract_status_events e
        WHERE e.tenant_id = NEW.tenant_id AND e.contract_id = NEW.contract_id;
    INSERT INTO canteiro.contract_status_events(tenant_id, id, contract_id, sequence, kind, from_state, to_state,
        effective_on, justification, actor_id)
    VALUES (NEW.tenant_id, gen_random_uuid(), NEW.contract_id, next_sequence, 'normal', 'in_progress', 'paused',
        NEW.start_on, 'Paralisação nº ' || NEW.number || ' autorizada: execução do contrato inteiro suspensa a partir de '
            || to_char(NEW.start_on, 'DD/MM/YYYY') || '.', NEW.authorized_by);
    UPDATE canteiro.contracts SET execution_status = 'paused', version = version + 1, updated_by = NEW.authorized_by
        WHERE tenant_id = NEW.tenant_id AND id = NEW.contract_id AND execution_status = 'in_progress';
    IF NOT FOUND THEN
        PERFORM canteiro.contract_refuse('A situação do contrato deixou de ser Em andamento.');
    END IF;
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION canteiro.contract_pause_transition() FROM PUBLIC;
CREATE TRIGGER contract_pause_transition AFTER UPDATE ON canteiro.contract_pauses
    FOR EACH ROW EXECUTE FUNCTION canteiro.contract_pause_transition();

-- ---------------------------------------------------------------------------------------
-- 4. Guarda da ordem de retomada.
CREATE FUNCTION canteiro.guard_contract_resume_order() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE actor UUID := canteiro.contract_actor(); c canteiro.contracts; p canteiro.contract_pauses; top INTEGER; why TEXT;
    today DATE := canteiro.contract_today(); last_on DATE; projected DATE;
BEGIN
    IF TG_OP = 'DELETE' THEN
        PERFORM canteiro.contract_refuse('Ordem de retomada não é apagada: em preparação é descartada com motivo; autorizada fica no histórico.');
    END IF;
    IF actor IS NULL OR NEW.tenant_id IS DISTINCT FROM NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID THEN
        PERFORM canteiro.contract_refuse('A retomada muda só pela pessoa da transação, na empresa da sessão.');
    END IF;
    SELECT * INTO c FROM canteiro.contracts WHERE tenant_id = NEW.tenant_id AND id = NEW.contract_id FOR UPDATE;
    SELECT * INTO p FROM canteiro.contract_pauses WHERE tenant_id = NEW.tenant_id AND id = NEW.pause_id FOR UPDATE;
    IF NOT FOUND OR p.contract_id IS DISTINCT FROM NEW.contract_id OR c.state IS DISTINCT FROM 'formalized' THEN
        PERFORM canteiro.contract_refuse('A retomada aponta uma paralisação deste contrato formalizado.');
    END IF;
    IF TG_OP = 'INSERT' THEN
        IF NOT canteiro.contract_manager(NEW.contract_id) OR NEW.created_by IS DISTINCT FROM actor OR NEW.updated_by IS DISTINCT FROM actor THEN
            PERFORM canteiro.contract_refuse('Só gestor ativo do contrato, em nome próprio, prepara a ordem de retomada.');
        END IF;
        IF NEW.state <> 'draft' OR NEW.authorized_by IS NOT NULL OR NEW.discarded_by IS NOT NULL THEN
            PERFORM canteiro.contract_refuse('A ordem de retomada nasce em preparação.');
        END IF;
        IF p.state <> 'paused' THEN
            PERFORM canteiro.contract_refuse('Só paralisação autorizada e ainda aberta recebe ordem de retomada. Repetir não cria outro intervalo.');
        END IF;
        IF (p.group_code IS NULL AND c.execution_status IS DISTINCT FROM 'paused')
           OR (p.group_code IS NOT NULL AND c.execution_status IS DISTINCT FROM 'in_progress') THEN
            PERFORM canteiro.contract_refuse('A situação do contrato não permite a retomada agora: pendência administrativa aberta é encerrada antes.');
        END IF;
        IF NEW.issued_on > today OR NEW.resume_on <= p.start_on THEN
            PERFORM canteiro.contract_refuse('A emissão não fica no futuro e a retomada fica depois do início da paralisação.');
        END IF;
        NEW.days := NEW.resume_on - p.start_on;
        projected := canteiro.contract_formal_end(NEW.tenant_id, NEW.contract_id, p.group_code)
            + canteiro.contract_pending_days(NEW.tenant_id, NEW.contract_id, p.group_code, p.id) + NEW.days;
        IF projected IS NULL OR projected > c.valid_to THEN
            PERFORM canteiro.contract_refuse(canteiro.contract_pause_beyond(projected, c.valid_to));
        END IF;
        IF NOT canteiro.contract_document_signed(NEW.tenant_id, NEW.contract_id, NEW.document_id, NEW.document_version_id, NEW.document_sha256)
           OR canteiro.contract_document_taken(NEW.tenant_id, NEW.contract_id, NEW.document_id) THEN
            PERFORM canteiro.contract_refuse('A ordem de retomada usa documento próprio da categoria Contrato, assinado na versão vigente, ainda não usado por outro ato do contrato.');
        END IF;
        SELECT max(number) INTO top FROM canteiro.contract_resume_orders WHERE tenant_id = NEW.tenant_id AND pause_id = NEW.pause_id;
        NEW.number := coalesce(top, 0) + 1;
        IF NEW.number > 99 THEN
            PERFORM canteiro.contract_refuse('A paralisação chegou ao limite de 99 ordens de retomada.');
        END IF;
        NEW.projected_end := projected;
        NEW.valid_to := c.valid_to;
        NEW.contract_version := c.version;
        NEW.version := 1;
        NEW.created_at := clock_timestamp();
        NEW.updated_at := NEW.created_at;
        RETURN NEW;
    END IF;
    IF (to_jsonb(NEW) - ARRAY['state','version','updated_by','updated_at','authorized_by','authorized_at','authorization_grant_id',
            'authorization_grant_version','authorized_txid','discarded_by','discarded_at','discard_reason'])
       IS DISTINCT FROM (to_jsonb(OLD) - ARRAY['state','version','updated_by','updated_at','authorized_by','authorized_at','authorization_grant_id',
            'authorization_grant_version','authorized_txid','discarded_by','discarded_at','discard_reason']) THEN
        PERFORM canteiro.contract_refuse('Datas, dias, projeção, justificativa e documento da retomada são gravados na preparação e não mudam; para mudar, descarte e prepare outra.');
    END IF;
    IF OLD.state <> 'draft' THEN
        PERFORM canteiro.contract_refuse('Ordem de retomada autorizada ou descartada é definitiva: nada muda. Repetir não cria outro intervalo nem soma dias.');
    END IF;
    IF NEW.updated_by IS DISTINCT FROM actor OR NEW.version <> OLD.version + 1 THEN
        PERFORM canteiro.contract_refuse('Cada mudança da retomada é da pessoa da transação e avança a versão.');
    END IF;
    NEW.updated_at := clock_timestamp();
    IF NEW.state = 'discarded' THEN
        IF NOT canteiro.contract_manager(NEW.contract_id) OR NEW.discarded_by IS DISTINCT FROM actor OR NEW.authorized_by IS NOT NULL THEN
            PERFORM canteiro.contract_refuse('Só gestor ativo do contrato descarta a ordem de retomada em preparação, em nome próprio, com motivo.');
        END IF;
        NEW.discarded_at := clock_timestamp();
        RETURN NEW;
    END IF;
    IF NEW.state <> 'authorized' OR NEW.discarded_by IS NOT NULL OR NEW.authorized_by IS DISTINCT FROM actor THEN
        PERFORM canteiro.contract_refuse('A ordem de retomada em preparação só é autorizada ou descartada, em nome próprio.');
    END IF;
    why := canteiro.contract_pause_decider(NEW.tenant_id, NEW.contract_id, NEW.authorization_grant_id, NEW.authorization_grant_version,
        'formalize_contract', ARRAY[OLD.created_by, p.created_by], c.declared_value);
    IF why IS NOT NULL THEN
        PERFORM canteiro.contract_refuse('Autorizar a retomada exige Formalizar contrato com alçada para o valor. ' || why);
    END IF;
    IF p.state <> 'paused' THEN
        PERFORM canteiro.contract_refuse('A paralisação já foi retomada: repetir não cria outro intervalo nem soma dias.');
    END IF;
    IF (p.group_code IS NULL AND c.execution_status IS DISTINCT FROM 'paused')
       OR (p.group_code IS NOT NULL AND c.execution_status IS DISTINCT FROM 'in_progress') OR c.version <> OLD.contract_version THEN
        PERFORM canteiro.contract_refuse('O contrato mudou depois da preparação da retomada ou está em pendência administrativa. Encerre a pendência, descarte esta ordem e prepare outra.');
    END IF;
    IF OLD.resume_on > today THEN
        PERFORM canteiro.contract_refuse('A data de retomada ainda não chegou: a ordem é autorizada a partir desse dia.');
    END IF;
    last_on := canteiro.contract_last_status_on(NEW.tenant_id, NEW.contract_id);
    IF last_on IS NOT NULL AND OLD.resume_on < last_on THEN
        PERFORM canteiro.contract_refuse('A retomada antecede o último registro de situação do contrato. Descarte esta ordem e prepare outra.');
    END IF;
    projected := canteiro.contract_formal_end(NEW.tenant_id, NEW.contract_id, p.group_code)
        + canteiro.contract_pending_days(NEW.tenant_id, NEW.contract_id, p.group_code, p.id) + OLD.days;
    IF projected IS NULL OR projected > c.valid_to THEN
        PERFORM canteiro.contract_refuse(canteiro.contract_pause_beyond(projected, c.valid_to));
    END IF;
    IF NOT canteiro.contract_document_signed(NEW.tenant_id, NEW.contract_id, OLD.document_id, OLD.document_version_id, OLD.document_sha256) THEN
        PERFORM canteiro.contract_refuse('O documento da retomada deixou de estar assinado na versão vigente.');
    END IF;
    NEW.authorized_at := clock_timestamp();
    NEW.authorized_txid := txid_current();
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_contract_resume_order() FROM PUBLIC;
CREATE TRIGGER guard_contract_resume_order BEFORE INSERT OR UPDATE OR DELETE ON canteiro.contract_resume_orders
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_contract_resume_order();

-- Retomada autorizada: fecha o intervalo da paralisação uma única vez e, no contrato
-- inteiro, devolve a situação para Em andamento com evento na data da retomada.
CREATE FUNCTION canteiro.contract_resume_transition() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE next_sequence INTEGER; p canteiro.contract_pauses;
BEGIN
    IF NEW.state <> 'authorized' OR OLD.state <> 'draft' THEN
        RETURN NULL;
    END IF;
    UPDATE canteiro.contract_pauses SET state = 'resumed', resumed_on = NEW.resume_on, resume_id = NEW.id,
        version = version + 1, updated_by = NEW.authorized_by
        WHERE tenant_id = NEW.tenant_id AND id = NEW.pause_id AND state = 'paused'
        RETURNING * INTO p;
    IF NOT FOUND THEN
        PERFORM canteiro.contract_refuse('A paralisação já foi retomada: repetir não cria outro intervalo nem soma dias.');
    END IF;
    IF p.group_code IS NULL THEN
        SELECT coalesce(max(e.sequence), 0) + 1 INTO next_sequence FROM canteiro.contract_status_events e
            WHERE e.tenant_id = NEW.tenant_id AND e.contract_id = NEW.contract_id;
        INSERT INTO canteiro.contract_status_events(tenant_id, id, contract_id, sequence, kind, from_state, to_state,
            effective_on, justification, actor_id)
        VALUES (NEW.tenant_id, gen_random_uuid(), NEW.contract_id, next_sequence, 'normal', 'paused', 'in_progress',
            NEW.resume_on, 'Retomada da paralisação nº ' || p.number || ' autorizada: execução a partir de '
                || to_char(NEW.resume_on, 'DD/MM/YYYY') || ', com ' || NEW.days || ' dias de paralisação apurados.', NEW.authorized_by);
        UPDATE canteiro.contracts SET execution_status = 'in_progress', version = version + 1, updated_by = NEW.authorized_by
            WHERE tenant_id = NEW.tenant_id AND id = NEW.contract_id AND execution_status = 'paused';
        IF NOT FOUND THEN
            PERFORM canteiro.contract_refuse('A situação do contrato deixou de ser Paralisado.');
        END IF;
    END IF;
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION canteiro.contract_resume_transition() FROM PUBLIC;
CREATE TRIGGER contract_resume_transition AFTER UPDATE ON canteiro.contract_resume_orders
    FOR EACH ROW EXECUTE FUNCTION canteiro.contract_resume_transition();

-- ---------------------------------------------------------------------------------------
-- 5. Guarda do registro de ajuste de prazo.
CREATE FUNCTION canteiro.guard_contract_term_adjustment() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE actor UUID := canteiro.contract_actor(); c canteiro.contracts; p canteiro.contract_pauses; so canteiro.contract_start_orders;
    cur canteiro.contract_schedules; top INTEGER; why TEXT; formal DATE;
BEGIN
    IF TG_OP = 'DELETE' THEN
        PERFORM canteiro.contract_refuse('Registro de ajuste de prazo não é apagado: antes da aplicação é descartado com motivo; aplicado fica no histórico.');
    END IF;
    IF actor IS NULL OR NEW.tenant_id IS DISTINCT FROM NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID THEN
        PERFORM canteiro.contract_refuse('O registro de ajuste muda só pela pessoa da transação, na empresa da sessão.');
    END IF;
    SELECT * INTO c FROM canteiro.contracts WHERE tenant_id = NEW.tenant_id AND id = NEW.contract_id FOR UPDATE;
    SELECT * INTO p FROM canteiro.contract_pauses WHERE tenant_id = NEW.tenant_id AND id = NEW.pause_id;
    IF NOT FOUND OR p.contract_id IS DISTINCT FROM NEW.contract_id OR c.state IS DISTINCT FROM 'formalized' THEN
        PERFORM canteiro.contract_refuse('O registro de ajuste aponta uma paralisação deste contrato formalizado.');
    END IF;
    formal := canteiro.contract_formal_end(NEW.tenant_id, NEW.contract_id, p.group_code);
    IF TG_OP = 'INSERT' THEN
        IF NOT canteiro.contract_manager(NEW.contract_id) OR NEW.created_by IS DISTINCT FROM actor OR NEW.updated_by IS DISTINCT FROM actor THEN
            PERFORM canteiro.contract_refuse('Só gestor ativo do contrato, em nome próprio, prepara o registro de ajuste de prazo.');
        END IF;
        IF NEW.state <> 'draft' OR NEW.approved_by IS NOT NULL OR NEW.applied_by IS NOT NULL OR NEW.discarded_by IS NOT NULL THEN
            PERFORM canteiro.contract_refuse('O registro de ajuste nasce em preparação.');
        END IF;
        IF p.state <> 'resumed' THEN
            PERFORM canteiro.contract_refuse('O registro de ajuste consolida paralisação já retomada por ordem autorizada.');
        END IF;
        SELECT * INTO so FROM canteiro.contract_start_orders WHERE tenant_id = NEW.tenant_id AND contract_id = NEW.contract_id AND state = 'authorized';
        NEW.group_code := p.group_code;
        NEW.days := p.resumed_on - p.start_on;
        NEW.original_days := so.term_days;
        NEW.accumulated_before := (formal - so.end_date);
        NEW.previous_end := formal;
        NEW.new_end := formal + NEW.days;
        NEW.valid_to := c.valid_to;
        IF NEW.new_end > c.valid_to THEN
            PERFORM canteiro.contract_refuse(canteiro.contract_pause_beyond(NEW.new_end, c.valid_to));
        END IF;
        IF NOT canteiro.contract_document_signed(NEW.tenant_id, NEW.contract_id, NEW.document_id, NEW.document_version_id, NEW.document_sha256)
           OR canteiro.contract_document_taken(NEW.tenant_id, NEW.contract_id, NEW.document_id) THEN
            PERFORM canteiro.contract_refuse('O registro de ajuste usa documento próprio da categoria Contrato, assinado na versão vigente, ainda não usado por outro ato do contrato.');
        END IF;
        SELECT max(number) INTO top FROM canteiro.contract_term_adjustments WHERE tenant_id = NEW.tenant_id AND contract_id = NEW.contract_id;
        NEW.number := coalesce(top, 0) + 1;
        IF NEW.number > 99 THEN
            PERFORM canteiro.contract_refuse('O contrato chegou ao limite de 99 registros de ajuste de prazo.');
        END IF;
        NEW.version := 1;
        NEW.created_at := clock_timestamp();
        NEW.updated_at := NEW.created_at;
        RETURN NEW;
    END IF;
    IF (to_jsonb(NEW) - ARRAY['state','version','updated_by','updated_at','approved_by','approved_at','approval_grant_id',
            'approval_grant_version','applied_by','applied_at','schedule_id','schedule_number','schedule_version',
            'discarded_by','discarded_at','discard_reason'])
       IS DISTINCT FROM (to_jsonb(OLD) - ARRAY['state','version','updated_by','updated_at','approved_by','approved_at','approval_grant_id',
            'approval_grant_version','applied_by','applied_at','schedule_id','schedule_number','schedule_version',
            'discarded_by','discarded_at','discard_reason']) THEN
        PERFORM canteiro.contract_refuse('Dias, datas, memória, justificativa e documento do registro de ajuste são gravados na preparação e não mudam; para mudar, descarte e prepare outro.');
    END IF;
    IF OLD.state IN ('applied','discarded') THEN
        PERFORM canteiro.contract_refuse('Registro de ajuste aplicado ou descartado é definitivo: aplicar de novo não soma os dias.');
    END IF;
    IF NEW.updated_by IS DISTINCT FROM actor OR NEW.version <> OLD.version + 1 THEN
        PERFORM canteiro.contract_refuse('Cada mudança do registro de ajuste é da pessoa da transação e avança a versão.');
    END IF;
    NEW.updated_at := clock_timestamp();
    IF NEW.state = 'discarded' THEN
        IF NOT canteiro.contract_manager(NEW.contract_id) OR NEW.discarded_by IS DISTINCT FROM actor OR NEW.applied_by IS NOT NULL
           OR NEW.approved_by IS DISTINCT FROM OLD.approved_by THEN
            PERFORM canteiro.contract_refuse('Só gestor ativo descarta o registro de ajuste ainda não aplicado, em nome próprio, com motivo.');
        END IF;
        NEW.discarded_at := clock_timestamp();
        RETURN NEW;
    END IF;
    IF NEW.discarded_by IS NOT NULL THEN
        PERFORM canteiro.contract_refuse('O descarte é ato próprio.');
    END IF;
    IF formal IS DISTINCT FROM OLD.previous_end THEN
        PERFORM canteiro.contract_refuse('O prazo formal da frente mudou depois da preparação. Descarte este registro e prepare outro.');
    END IF;
    IF OLD.new_end > c.valid_to THEN
        PERFORM canteiro.contract_refuse(canteiro.contract_pause_beyond(OLD.new_end, c.valid_to));
    END IF;
    IF OLD.state = 'draft' AND NEW.state = 'approved' THEN
        IF NEW.approved_by IS DISTINCT FROM actor OR NEW.applied_by IS NOT NULL THEN
            PERFORM canteiro.contract_refuse('A aprovação é da pessoa da transação e não aplica o registro.');
        END IF;
        why := canteiro.contract_pause_decider(NEW.tenant_id, NEW.contract_id, NEW.approval_grant_id, NEW.approval_grant_version,
            'approve_change', ARRAY[OLD.created_by], NULL);
        IF why IS NOT NULL THEN
            PERFORM canteiro.contract_refuse('Aprovar o registro de ajuste exige Aprovar alteração neste contrato. ' || why);
        END IF;
        IF NOT canteiro.contract_document_signed(NEW.tenant_id, NEW.contract_id, OLD.document_id, OLD.document_version_id, OLD.document_sha256) THEN
            PERFORM canteiro.contract_refuse('O documento do registro de ajuste deixou de estar assinado na versão vigente.');
        END IF;
        NEW.approved_at := clock_timestamp();
        RETURN NEW;
    END IF;
    IF OLD.state = 'approved' AND NEW.state = 'applied' THEN
        IF NOT canteiro.contract_manager(NEW.contract_id) OR NEW.applied_by IS DISTINCT FROM actor
           OR NEW.approved_by IS DISTINCT FROM OLD.approved_by OR NEW.approval_grant_id IS DISTINCT FROM OLD.approval_grant_id THEN
            PERFORM canteiro.contract_refuse('Só gestor ativo do contrato aplica o registro aprovado, em nome próprio.');
        END IF;
        -- Cronograma compatível: a versão aprovada vigente cobre o novo término.
        SELECT * INTO cur FROM canteiro.contract_schedules WHERE tenant_id = NEW.tenant_id AND contract_id = NEW.contract_id
            AND state = 'approved' ORDER BY number DESC LIMIT 1;
        IF cur.id IS NULL OR cur.end_date < OLD.new_end THEN
            PERFORM canteiro.contract_refuse('O cronograma aprovado termina em ' || coalesce(to_char(cur.end_date, 'DD/MM/YYYY'), 'data nenhuma')
                || ', antes do novo término, ' || to_char(OLD.new_end, 'DD/MM/YYYY') || '. Aprove antes a reprogramação do cronograma com esse término e o instrumento assinado.');
        END IF;
        NEW.schedule_id := cur.id;
        NEW.schedule_number := cur.number;
        NEW.schedule_version := cur.version;
        NEW.applied_at := clock_timestamp();
        RETURN NEW;
    END IF;
    PERFORM canteiro.contract_refuse('O registro de ajuste segue Em preparação, Aprovado e Aplicado, uma única vez.');
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_contract_term_adjustment() FROM PUBLIC;
CREATE TRIGGER guard_contract_term_adjustment BEFORE INSERT OR UPDATE OR DELETE ON canteiro.contract_term_adjustments
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_contract_term_adjustment();

-- ---------------------------------------------------------------------------------------
-- 6. Fotos e ocorrências.
CREATE FUNCTION canteiro.guard_contract_pause_photo() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE actor UUID := canteiro.contract_actor(); p canteiro.contract_pauses; r canteiro.contract_resume_orders;
    doc canteiro.documents; ver canteiro.document_versions;
BEGIN
    IF TG_OP <> 'INSERT' THEN
        PERFORM canteiro.contract_refuse('Foto da paralisação não muda nem é apagada: fica com a ordem, que é descartada quando não segue.');
    END IF;
    IF actor IS NULL OR NEW.tenant_id IS DISTINCT FROM NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID
       OR NEW.created_by IS DISTINCT FROM actor THEN
        PERFORM canteiro.contract_refuse('A foto é anexada pela pessoa da transação, na empresa da sessão.');
    END IF;
    SELECT * INTO p FROM canteiro.contract_pauses WHERE tenant_id = NEW.tenant_id AND id = NEW.pause_id;
    IF NOT FOUND OR p.contract_id IS DISTINCT FROM NEW.contract_id THEN
        PERFORM canteiro.contract_refuse('A foto aponta uma paralisação deste contrato.');
    END IF;
    IF NEW.resume_id IS NULL THEN
        -- Foto histórica: com a ordem em preparação, por quem a preparou, até o início.
        IF p.state <> 'draft' OR p.created_by <> actor OR NEW.taken_on > p.start_on THEN
            PERFORM canteiro.contract_refuse('Foto histórica entra na ordem de paralisação em preparação, por quem a preparou, com data até o início da paralisação.');
        END IF;
    ELSE
        SELECT * INTO r FROM canteiro.contract_resume_orders WHERE tenant_id = NEW.tenant_id AND id = NEW.resume_id;
        IF NOT FOUND OR r.pause_id <> NEW.pause_id OR r.state <> 'draft' OR r.created_by <> actor
           OR NEW.taken_on <= p.start_on OR NEW.taken_on > r.resume_on THEN
            PERFORM canteiro.contract_refuse('Foto de vistoria entra na ordem de retomada em preparação, por quem a preparou, com data depois do início e até a retomada; não substitui a foto histórica.');
        END IF;
    END IF;
    IF NEW.taken_on > canteiro.contract_today() THEN
        PERFORM canteiro.contract_refuse('A data da foto não fica no futuro.');
    END IF;
    SELECT * INTO doc FROM canteiro.documents WHERE tenant_id = NEW.tenant_id AND id = NEW.document_id;
    SELECT * INTO ver FROM canteiro.document_versions WHERE tenant_id = NEW.tenant_id AND id = NEW.document_version_id;
    IF doc.scope_id IS DISTINCT FROM NEW.contract_id OR doc.category IS DISTINCT FROM 'fotografia' OR doc.status IS DISTINCT FROM 'active'
       OR doc.current_version_id IS DISTINCT FROM NEW.document_version_id OR ver.document_id IS DISTINCT FROM doc.id
       OR ver.sha256 IS DISTINCT FROM NEW.sha256 OR ver.media_type NOT IN ('image/png','image/jpeg') THEN
        PERFORM canteiro.contract_refuse('A foto é documento ativo da categoria Fotografia deste contrato, em imagem PNG ou JPEG, na versão vigente.');
    END IF;
    NEW.created_at := clock_timestamp();
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_contract_pause_photo() FROM PUBLIC;
CREATE TRIGGER guard_contract_pause_photo BEFORE INSERT OR UPDATE OR DELETE ON canteiro.contract_pause_photos
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_contract_pause_photo();

CREATE FUNCTION canteiro.guard_contract_pause_occurrence() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE actor UUID := canteiro.contract_actor(); p canteiro.contract_pauses; doc canteiro.documents; top INTEGER;
BEGIN
    IF TG_OP <> 'INSERT' THEN
        PERFORM canteiro.contract_refuse('Ocorrência de execução irregular é registro definitivo: não muda nem é apagada.');
    END IF;
    IF actor IS NULL OR NEW.tenant_id IS DISTINCT FROM NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID
       OR NEW.created_by IS DISTINCT FROM actor OR NOT canteiro.contract_manager(NEW.contract_id) THEN
        PERFORM canteiro.contract_refuse('Só gestor ativo do contrato, em nome próprio, registra ocorrência de execução irregular.');
    END IF;
    SELECT * INTO p FROM canteiro.contract_pauses WHERE tenant_id = NEW.tenant_id AND id = NEW.pause_id FOR UPDATE;
    IF NOT FOUND OR p.contract_id IS DISTINCT FROM NEW.contract_id OR p.state NOT IN ('paused','resumed') THEN
        PERFORM canteiro.contract_refuse('A ocorrência aponta paralisação autorizada deste contrato.');
    END IF;
    IF NEW.occurred_on < p.start_on OR NEW.occurred_on > canteiro.contract_today()
       OR (p.resumed_on IS NOT NULL AND NEW.occurred_on >= p.resumed_on) THEN
        PERFORM canteiro.contract_refuse('A ocorrência fica dentro do intervalo da paralisação e não no futuro.');
    END IF;
    IF NEW.document_id IS NOT NULL THEN
        SELECT * INTO doc FROM canteiro.documents WHERE tenant_id = NEW.tenant_id AND id = NEW.document_id;
        IF doc.scope_id IS DISTINCT FROM NEW.contract_id OR doc.status IS DISTINCT FROM 'active'
           OR doc.current_version_id IS DISTINCT FROM NEW.document_version_id THEN
            PERFORM canteiro.contract_refuse('A evidência é documento ativo deste contrato, na versão vigente.');
        END IF;
    END IF;
    IF NEW.billing_released THEN
        PERFORM canteiro.contract_refuse('Registrar a ocorrência não libera cobrança.');
    END IF;
    SELECT max(number) INTO top FROM canteiro.contract_pause_occurrences WHERE tenant_id = NEW.tenant_id AND pause_id = NEW.pause_id;
    NEW.number := coalesce(top, 0) + 1;
    IF NEW.number > 999 THEN
        PERFORM canteiro.contract_refuse('A paralisação chegou ao limite de 999 ocorrências.');
    END IF;
    NEW.created_at := clock_timestamp();
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_contract_pause_occurrence() FROM PUBLIC;
CREATE TRIGGER guard_contract_pause_occurrence BEFORE INSERT OR UPDATE OR DELETE ON canteiro.contract_pause_occurrences
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_contract_pause_occurrence();

-- ---------------------------------------------------------------------------------------
-- 7. Isolamento por empresa, leitura com Consultar no contrato e nada de esvaziamento.
DO $$
DECLARE t TEXT;
BEGIN
    FOREACH t IN ARRAY ARRAY['contract_pauses','contract_resume_orders','contract_term_adjustments','contract_pause_photos','contract_pause_occurrences'] LOOP
        EXECUTE format('ALTER TABLE canteiro.%I ENABLE ROW LEVEL SECURITY', t);
        EXECUTE format('ALTER TABLE canteiro.%I FORCE ROW LEVEL SECURITY', t);
        EXECUTE format('CREATE POLICY tenant_isolation ON canteiro.%I USING (tenant_id = NULLIF(current_setting(''canteiro.tenant_id'', true), '''')::UUID) WITH CHECK (tenant_id = NULLIF(current_setting(''canteiro.tenant_id'', true), '''')::UUID)', t);
        EXECUTE format('CREATE POLICY contract_reader ON canteiro.%I AS RESTRICTIVE FOR SELECT USING (canteiro.owner_context() OR canteiro.budget_grant(contract_id, ''view''))', t);
        EXECUTE format('REVOKE ALL ON canteiro.%I FROM PUBLIC', t);
        EXECUTE format('CREATE TRIGGER %I BEFORE TRUNCATE ON canteiro.%I FOR EACH STATEMENT EXECUTE FUNCTION canteiro.reject_history_change()', t || '_no_truncate', t);
    END LOOP;
END $$;

-- ---------------------------------------------------------------------------------------
-- 8. Guarda do contrato (0051) com a única mudança: a situação passa de Em andamento para
--    Paralisado e de volta pela paralisação e pela retomada autorizadas nesta transação.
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
            -- Issues 27 e 30: Em andamento pela ordem de início; Paralisado e a volta para Em
            -- andamento pela paralisação e pela retomada do contrato inteiro, autorizadas
            -- nesta transação pela pessoa que as autorizou.
            IF NOT (canteiro.contract_manager(NEW.id)
                    OR (OLD.execution_status = 'not_started' AND NEW.execution_status = 'in_progress'
                        AND canteiro.contract_start_now(NEW.tenant_id, NEW.id, NULL))
                    OR (OLD.execution_status = 'in_progress' AND NEW.execution_status = 'paused'
                        AND canteiro.contract_pause_now(NEW.tenant_id, NEW.id, NULL, false))
                    OR (OLD.execution_status = 'paused' AND NEW.execution_status = 'in_progress'
                        AND canteiro.contract_pause_now(NEW.tenant_id, NEW.id, NULL, true)))
               OR NEW.execution_status IS DISTINCT FROM canteiro.contract_current_status(NEW.tenant_id, NEW.id) THEN
                PERFORM canteiro.contract_refuse('A situação de execução muda só por evento registrado pelo gestor, pela ordem de início, pela paralisação ou pela retomada autorizadas.');
            END IF;
        ELSE
            PERFORM canteiro.contract_refuse('Esta mudança de estado do contrato não é permitida.');
        END IF;
    END IF;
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

-- ---------------------------------------------------------------------------------------
-- 9. Guarda dos eventos de situação (0051) com a única mudança: Em andamento para Paralisado
--    pela paralisação do contrato inteiro e de volta pela retomada, autorizadas nesta
--    transação, na data da ordem; essas datas não se corrigem por evento.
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
    by_order := NEW.kind = 'normal' AND (
        (NEW.from_state = 'not_started' AND NEW.to_state = 'in_progress'
            AND canteiro.contract_start_now(NEW.tenant_id, NEW.contract_id, NEW.effective_on))
        OR (NEW.from_state = 'in_progress' AND NEW.to_state = 'paused'
            AND canteiro.contract_pause_now(NEW.tenant_id, NEW.contract_id, NEW.effective_on, false))
        OR (NEW.from_state = 'paused' AND NEW.to_state = 'in_progress'
            AND canteiro.contract_pause_now(NEW.tenant_id, NEW.contract_id, NEW.effective_on, true)));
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
        IF (target.from_state = 'not_started' AND target.to_state = 'in_progress') THEN
            PERFORM canteiro.contract_refuse('O início da execução tem a data da ordem de início autorizada e não se corrige por evento.');
        END IF;
        IF (target.from_state = 'in_progress' AND target.to_state = 'paused') OR (target.from_state = 'paused' AND target.to_state = 'in_progress') THEN
            PERFORM canteiro.contract_refuse('Paralisação e retomada têm a data das ordens autorizadas e não se corrigem por evento.');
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
        ELSIF by_order THEN
            NULL;
        ELSIF NEW.to_state = cur_state THEN
            PERFORM canteiro.contract_refuse('A situação já é esta. Só a pendência administrativa se repete.');
        ELSE
            PERFORM canteiro.contract_refuse('Esta situação decorre de registro próprio: Em andamento pela ordem de início ou pela retomada autorizada; Paralisado pela ordem de paralisação autorizada; conclusão e encerramento em etapa posterior.');
        END IF;
    END IF;
    NEW.recorded_at := clock_timestamp();
    RETURN NEW;
END $$;

-- ---------------------------------------------------------------------------------------
-- 10. Reprogramação e ordem de início (0052) com as mudanças da issue 30: depois do início,
--     o término da reprogramação continua o da versão vigente ou passa a ser o novo término
--     de um registro de ajuste aprovado e ainda não aplicado; documento de paralisação,
--     retomada ou ajuste não sustenta reprogramação.
CREATE OR REPLACE FUNCTION canteiro.guard_contract_schedule_start() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE cur canteiro.contract_schedules;
BEGIN
    IF TG_OP = 'UPDATE' AND NOT (OLD.state = 'draft' AND NEW.state = 'approved') THEN
        RETURN NEW;
    END IF;
    IF TG_OP = 'INSERT' AND NEW.document_id IS NOT NULL AND EXISTS (SELECT 1 FROM canteiro.contract_start_orders o
        WHERE o.tenant_id = NEW.tenant_id AND o.contract_id = NEW.contract_id AND o.document_id = NEW.document_id
          AND o.state <> 'discarded') THEN
        PERFORM canteiro.contract_refuse('O instrumento de prorrogação não pode ser o documento de uma ordem de início: cada documento sustenta um só ato do contrato. Envie o instrumento próprio em Documentos.');
    END IF;
    IF TG_OP = 'INSERT' AND NEW.document_id IS NOT NULL AND (
        EXISTS (SELECT 1 FROM canteiro.contract_pauses p WHERE p.tenant_id = NEW.tenant_id AND p.contract_id = NEW.contract_id
            AND p.document_id = NEW.document_id AND p.state <> 'discarded')
        OR EXISTS (SELECT 1 FROM canteiro.contract_resume_orders r WHERE r.tenant_id = NEW.tenant_id AND r.contract_id = NEW.contract_id
            AND r.document_id = NEW.document_id AND r.state <> 'discarded')
        OR EXISTS (SELECT 1 FROM canteiro.contract_term_adjustments a WHERE a.tenant_id = NEW.tenant_id AND a.contract_id = NEW.contract_id
            AND a.document_id = NEW.document_id AND a.state <> 'discarded')) THEN
        PERFORM canteiro.contract_refuse('O instrumento de prorrogação não pode ser o documento de uma paralisação, retomada ou registro de ajuste: cada documento sustenta um só ato do contrato. Envie o instrumento próprio em Documentos.');
    END IF;
    SELECT * INTO cur FROM canteiro.contract_schedules
        WHERE tenant_id = NEW.tenant_id AND contract_id = NEW.contract_id AND state = 'approved' AND id <> NEW.id
        ORDER BY number DESC LIMIT 1;
    IF cur.id IS NOT NULL AND NEW.end_date IS DISTINCT FROM cur.end_date AND EXISTS (SELECT 1 FROM canteiro.contract_start_orders o
        WHERE o.tenant_id = NEW.tenant_id AND o.contract_id = NEW.contract_id AND o.state = 'authorized')
       AND NOT EXISTS (SELECT 1 FROM canteiro.contract_term_adjustments a WHERE a.tenant_id = NEW.tenant_id
        AND a.contract_id = NEW.contract_id AND a.state = 'approved' AND a.new_end = NEW.end_date) THEN
        PERFORM canteiro.contract_refuse('A execução já começou pela ordem de início: depois do início, a reprogramação mantém o término da versão vigente ou usa o novo término de um registro de ajuste de prazo aprovado e ainda não aplicado. Outra mudança do prazo de execução depende de aditivo, que ainda não existe nesta versão.');
    END IF;
    RETURN NEW;
END $$;

-- ---------------------------------------------------------------------------------------
-- 11. Diário de obra (0053): o contrato paralisado continua com o diário para registro de
--     execução anterior, datada antes do início da paralisação; serviço executado e foto de
--     serviço com data no intervalo parado da frente são recusados.
CREATE OR REPLACE FUNCTION canteiro.field_diary_first_start(p_tenant UUID, p_work UUID) RETURNS DATE
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT min(o.start_date) FROM canteiro.contract_start_orders o
    JOIN canteiro.contracts c ON c.tenant_id = o.tenant_id AND c.id = o.contract_id
    WHERE o.tenant_id = p_tenant AND o.state = 'authorized' AND c.state = 'formalized'
      AND c.execution_status IN ('in_progress','paused')
      AND o.contract_id = ANY(canteiro.field_diary_contracts(p_tenant, p_work))
$$;

CREATE OR REPLACE FUNCTION canteiro.field_diary_services(p_tenant UUID, p_work UUID,
    OUT id UUID, OUT contract_code TEXT, OUT group_code TEXT, OUT group_title TEXT, OUT code TEXT,
    OUT description TEXT, OUT unit TEXT, OUT available BOOLEAN) RETURNS SETOF record
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT s.id, c.code, s.group_code, s.group_title, s.code, s.description, s.unit,
        (c.state = 'formalized' AND c.execution_status IN ('in_progress','paused'))
    FROM canteiro.contract_services s
    JOIN canteiro.contracts c ON c.tenant_id = s.tenant_id AND c.id = s.contract_id
    WHERE s.tenant_id = p_tenant AND s.kind = 'priced' AND s.work_id = p_work
      AND s.contract_id = ANY(canteiro.field_diary_contracts(p_tenant, p_work))
      AND canteiro.field_diary_can(p_tenant, p_work, 'view')
    ORDER BY c.code, s.position
$$;

-- Serviços da obra em frente parada no dia, para a ficha do diário: serviço, contrato,
-- número da paralisação e início. Só a quem consulta a obra.
CREATE FUNCTION canteiro.field_diary_paused(p_tenant UUID, p_work UUID, p_on DATE,
    OUT service_id UUID, OUT contract_code TEXT, OUT pause_number INTEGER, OUT start_on DATE) RETURNS SETOF record
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT s.id, c.code, p.number, p.start_on
    FROM canteiro.contract_services s
    JOIN canteiro.contracts c ON c.tenant_id = s.tenant_id AND c.id = s.contract_id
    JOIN canteiro.contract_pauses p ON p.tenant_id = s.tenant_id AND p.contract_id = s.contract_id
        AND p.state IN ('paused','resumed') AND (p.group_code IS NULL OR p.group_code = s.group_code)
        AND p_on >= p.start_on AND (p.resumed_on IS NULL OR p_on < p.resumed_on)
    WHERE s.tenant_id = p_tenant AND s.kind = 'priced' AND s.work_id = p_work
      AND canteiro.field_diary_can(p_tenant, p_work, 'view')
$$;
REVOKE ALL ON FUNCTION canteiro.field_diary_paused(UUID, UUID, DATE) FROM PUBLIC;

-- Conteúdo da revisão (0053) com as mudanças da issue 30: contrato Em andamento ou
-- Paralisado, e nunca serviço de frente parada no dia do diário.
CREATE OR REPLACE FUNCTION canteiro.guard_field_diary_content() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE actor UUID := canteiro.contract_actor(); row_tenant UUID; rev_id UUID; r canteiro.field_diary_revisions;
    work UUID; earlier BOOLEAN; doc canteiro.documents; ver canteiro.document_versions; svc canteiro.contract_services;
    other RECORD; service UUID; on_day DATE; paused INTEGER;
BEGIN
    IF TG_OP = 'UPDATE' THEN
        PERFORM canteiro.contract_refuse('O conteúdo da revisão do diário não é alterado no lugar: em rascunho, é substituído; confirmado, é definitivo.');
    END IF;
    IF TG_OP = 'DELETE' THEN
        row_tenant := OLD.tenant_id; rev_id := OLD.revision_id;
    ELSE
        row_tenant := NEW.tenant_id; rev_id := NEW.revision_id;
    END IF;
    IF actor IS NULL OR row_tenant IS DISTINCT FROM NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID THEN
        PERFORM canteiro.contract_refuse('O conteúdo do diário muda só pela pessoa da transação, na empresa da sessão.');
    END IF;
    SELECT * INTO r FROM canteiro.field_diary_revisions WHERE tenant_id = row_tenant AND id = rev_id FOR SHARE;
    work := canteiro.field_diary_revision_work(row_tenant, rev_id);
    IF r.state IS DISTINCT FROM 'draft' THEN
        PERFORM canteiro.contract_refuse('O conteúdo do diário muda só em rascunho. Revisão em conferência volta ao rascunho pela devolução; confirmada é definitiva e muda só por nova revisão.');
    END IF;
    IF NOT canteiro.field_diary_can(row_tenant, work, 'record_execution') OR NOT actor = ANY(r.editors) THEN
        PERFORM canteiro.contract_refuse('Escrever no diário exige Registrar execução vigente na obra, por quem está registrado entre os autores da revisão.');
    END IF;
    IF TG_OP = 'DELETE' THEN
        RETURN OLD;
    END IF;
    service := NULLIF(to_jsonb(NEW)->>'service_id', '')::UUID;
    IF service IS NOT NULL THEN
        SELECT EXISTS (SELECT 1 FROM canteiro.field_diary_services s JOIN canteiro.field_diary_revisions x
                ON x.tenant_id = s.tenant_id AND x.id = s.revision_id
            WHERE s.tenant_id = row_tenant AND x.diary_id = r.diary_id AND x.id <> rev_id AND s.service_id = service)
            OR EXISTS (SELECT 1 FROM canteiro.field_diary_photos p JOIN canteiro.field_diary_revisions x
                ON x.tenant_id = p.tenant_id AND x.id = p.revision_id
            WHERE p.tenant_id = row_tenant AND x.diary_id = r.diary_id AND x.id <> rev_id AND p.service_id = service)
            INTO earlier;
        SELECT * INTO svc FROM canteiro.contract_services s WHERE s.tenant_id = row_tenant AND s.id = service;
        IF NOT earlier AND (svc.kind IS DISTINCT FROM 'priced' OR svc.work_id IS DISTINCT FROM work
            OR NOT svc.contract_id = ANY(canteiro.field_diary_contracts(row_tenant, work))
            OR NOT EXISTS (SELECT 1 FROM canteiro.contracts c WHERE c.tenant_id = row_tenant AND c.id = svc.contract_id
                AND c.state = 'formalized' AND c.execution_status IN ('in_progress','paused'))) THEN
            PERFORM canteiro.contract_refuse('O serviço executado é item com preço de contrato Em andamento desta obra.');
        END IF;
        -- Issue 30: execução no escopo parado não é registrada, nem por cópia de revisão.
        SELECT d.diary_date INTO on_day FROM canteiro.field_diaries d WHERE d.tenant_id = row_tenant AND d.id = r.diary_id;
        paused := canteiro.contract_service_paused(row_tenant, service, on_day);
        IF paused IS NOT NULL THEN
            PERFORM canteiro.contract_refuse('O serviço está em frente paralisada neste dia (paralisação nº ' || paused || '): a execução no escopo parado não é registrada no diário. Registre o fato como ocorrência de execução irregular na paralisação do contrato.');
        END IF;
    END IF;
    IF TG_TABLE_NAME = 'field_diary_responsibles' THEN
        SELECT EXISTS (SELECT 1 FROM canteiro.field_diary_responsibles s JOIN canteiro.field_diary_revisions x
                ON x.tenant_id = s.tenant_id AND x.id = s.revision_id
            WHERE s.tenant_id = row_tenant AND x.diary_id = r.diary_id AND x.id <> rev_id AND s.user_id = NEW.user_id)
            INTO earlier;
        IF NOT earlier AND NOT canteiro.field_diary_linked(row_tenant, work, NEW.user_id) THEN
            PERFORM canteiro.contract_refuse('O responsável pelo registro tem vínculo vigente nesta obra.');
        END IF;
    END IF;
    IF TG_TABLE_NAME = 'field_diary_photos' THEN
        IF NEW.created_by IS DISTINCT FROM actor THEN
            PERFORM canteiro.contract_refuse('A foto é anexada em nome próprio.');
        END IF;
        SELECT * INTO doc FROM canteiro.documents WHERE tenant_id = row_tenant AND id = NEW.document_id;
        SELECT * INTO ver FROM canteiro.document_versions WHERE tenant_id = row_tenant AND id = NEW.document_version_id;
        IF doc.scope_id IS DISTINCT FROM work OR doc.category IS DISTINCT FROM 'fotografia'
           OR ver.document_id IS DISTINCT FROM doc.id OR ver.sha256 IS DISTINCT FROM NEW.sha256
           OR ver.media_type NOT IN ('image/png','image/jpeg') THEN
            PERFORM canteiro.contract_refuse('A foto é documento da categoria Fotografia desta obra, em imagem PNG ou JPEG, na versão e com o resumo informados.');
        END IF;
        SELECT EXISTS (SELECT 1 FROM canteiro.field_diary_photos p JOIN canteiro.field_diary_revisions x
                ON x.tenant_id = p.tenant_id AND x.id = p.revision_id
            WHERE p.tenant_id = row_tenant AND x.diary_id = r.diary_id AND x.id <> rev_id AND p.document_version_id = NEW.document_version_id)
            INTO earlier;
        IF NOT earlier AND (doc.status <> 'active' OR doc.current_version_id <> NEW.document_version_id) THEN
            PERFORM canteiro.contract_refuse('A foto nova usa a versão vigente de documento ativo.');
        END IF;
        SELECT p.latitude, p.longitude, p.coordinate_source INTO other FROM canteiro.field_diary_photos p
            WHERE p.tenant_id = row_tenant AND p.document_version_id = NEW.document_version_id LIMIT 1;
        IF FOUND AND (other.latitude IS DISTINCT FROM NEW.latitude OR other.longitude IS DISTINCT FROM NEW.longitude
            OR other.coordinate_source IS DISTINCT FROM NEW.coordinate_source) THEN
            PERFORM canteiro.contract_refuse('A coordenada de um arquivo é a lida dele e não muda entre revisões.');
        END IF;
        NEW.created_at := clock_timestamp();
    END IF;
    RETURN NEW;
END $$;

-- Enviar ou confirmar revisão com serviço de frente parada no dia é recusado (a paralisação
-- pode ter sido autorizada depois que o rascunho recebeu o serviço).
CREATE FUNCTION canteiro.guard_field_diary_pause() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE on_day DATE; paused INTEGER;
BEGIN
    IF NEW.state IS NOT DISTINCT FROM OLD.state OR NEW.state NOT IN ('in_review','confirmed') THEN
        RETURN NEW;
    END IF;
    SELECT d.diary_date INTO on_day FROM canteiro.field_diaries d WHERE d.tenant_id = NEW.tenant_id AND d.id = NEW.diary_id;
    SELECT min(canteiro.contract_service_paused(NEW.tenant_id, x.service_id, on_day)) INTO paused FROM (
        SELECT s.service_id FROM canteiro.field_diary_services s WHERE s.tenant_id = NEW.tenant_id AND s.revision_id = NEW.id
        UNION SELECT f.service_id FROM canteiro.field_diary_photos f WHERE f.tenant_id = NEW.tenant_id AND f.revision_id = NEW.id
            AND f.service_id IS NOT NULL) x;
    IF paused IS NOT NULL THEN
        PERFORM canteiro.contract_refuse('A revisão tem serviço de frente paralisada neste dia (paralisação nº ' || paused || '): retire o serviço do rascunho e registre o fato como ocorrência de execução irregular na paralisação do contrato.');
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_field_diary_pause() FROM PUBLIC;
CREATE TRIGGER guard_field_diary_pause BEFORE UPDATE ON canteiro.field_diary_revisions
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_field_diary_pause();

-- ---------------------------------------------------------------------------------------
-- 12. Caixa de pendências: paralisação, retomada e registro de ajuste aguardando decisão.
ALTER TABLE canteiro.inbox_items DROP CONSTRAINT inbox_items_source_type_check;
ALTER TABLE canteiro.inbox_items ADD CONSTRAINT inbox_items_source_type_check
    CHECK (source_type IN ('technical_exception', 'technical_record', 'invitation', 'budget_revision', 'quotation_decision', 'contract', 'contract_start_order', 'contract_pause'));
ALTER TABLE canteiro.inbox_items DROP CONSTRAINT inbox_items_required_action_check;
ALTER TABLE canteiro.inbox_items ADD CONSTRAINT inbox_items_required_action_check
    CHECK (required_action IS NULL OR required_action IN ('manage_technical', 'approve_technical_exception', 'approve_budget', 'approve_supplier_selection', 'formalize_contract', 'manage_contract', 'approve_change'));

COMMENT ON TABLE canteiro.contract_pauses IS 'Ordens de paralisação por frente (contrato inteiro ou grupo), com intervalo [início, retomada) sem sobreposição (issue 30).';
COMMENT ON TABLE canteiro.contract_resume_orders IS 'Ordens de retomada: fecham o intervalo uma única vez, com projeção dentro da vigência (issue 30).';
COMMENT ON TABLE canteiro.contract_term_adjustments IS 'Registro privado de ajuste de prazo, equivalente ao apostilamento: aplicado uma vez, nunca altera a vigência (issue 30).';
COMMENT ON TABLE canteiro.contract_pause_photos IS 'Fotos da paralisação: histórica até o início; vistoria da retomada depois dele (issue 30).';
COMMENT ON TABLE canteiro.contract_pause_occurrences IS 'Ocorrências de execução irregular durante a paralisação: não autorizam o fato nem liberam cobrança (issue 30).';
