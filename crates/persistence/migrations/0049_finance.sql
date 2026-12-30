-- OP26, OP28, BR15 a BR17. Origem, título, documento fiscal, baixa e
-- conciliação são fatos próprios. Nada aqui altera medição ou execução.
CREATE FUNCTION canteiro.financial_lock(p_tenant UUID) RETURNS VOID
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    IF p_tenant IS DISTINCT FROM NULLIF(current_setting('canteiro.tenant_id',true),'')::UUID THEN
        RAISE EXCEPTION USING ERRCODE='42501',MESSAGE='Selecione a empresa antes de continuar.';
    END IF;
    PERFORM pg_advisory_xact_lock(hashtextextended(p_tenant::TEXT,49));
END $$;
REVOKE ALL ON FUNCTION canteiro.financial_lock(UUID) FROM PUBLIC;

CREATE TABLE canteiro.financial_origins (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('measurement','adjustment','commitment','advance','retention_release')),
    source_id UUID NOT NULL,
    scope_id UUID NOT NULL,
    contract_id UUID,
    direction TEXT NOT NULL CHECK (direction IN ('payable','receivable')),
    party_id UUID,
    amount NUMERIC(26,2) NOT NULL CHECK (amount>0 AND amount<'Infinity'::NUMERIC),
    occurred_on DATE NOT NULL,
    label TEXT NOT NULL CHECK (char_length(btrim(label)) BETWEEN 2 AND 400),
    cost_centre TEXT,
    covered_by_contract BOOLEAN NOT NULL DEFAULT false,
    shares JSONB NOT NULL CHECK (jsonb_typeof(shares)='array' AND jsonb_array_length(shares) BETWEEN 1 AND 500),
    actor_id UUID NOT NULL,
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,id),
    UNIQUE (tenant_id,kind,source_id),
    FOREIGN KEY (tenant_id,scope_id) REFERENCES canteiro.access_scopes(tenant_id,id),
    FOREIGN KEY (tenant_id,party_id) REFERENCES canteiro.parties(tenant_id,id),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id)
);
CREATE INDEX financial_origins_scope ON canteiro.financial_origins(tenant_id,scope_id);

-- Correção a favor de quem pagou. Não é título negativo nem caixa.
CREATE TABLE canteiro.financial_credits (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    request_id UUID NOT NULL,
    contract_id UUID NOT NULL,
    direction TEXT NOT NULL CHECK (direction IN ('payable','receivable')),
    amount NUMERIC(26,2) NOT NULL CHECK (amount>0 AND amount<'Infinity'::NUMERIC),
    label TEXT NOT NULL CHECK (char_length(btrim(label)) BETWEEN 2 AND 400),
    actor_id UUID NOT NULL,
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,id),
    UNIQUE (tenant_id,request_id),
    FOREIGN KEY (tenant_id,request_id) REFERENCES canteiro.authorized_requests(tenant_id,id),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id)
);

CREATE TABLE canteiro.financial_titles (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    scope_id UUID NOT NULL,
    contract_id UUID,
    direction TEXT NOT NULL CHECK (direction IN ('payable','receivable')),
    party_id UUID,
    description TEXT NOT NULL CHECK (char_length(btrim(description)) BETWEEN 2 AND 300),
    gross NUMERIC(26,2) NOT NULL CHECK (gross>0),
    net NUMERIC(26,2) NOT NULL CHECK (net>=0 AND net<=gross),
    actor_id UUID NOT NULL,
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,id),
    FOREIGN KEY (tenant_id,scope_id) REFERENCES canteiro.access_scopes(tenant_id,id),
    FOREIGN KEY (tenant_id,party_id) REFERENCES canteiro.parties(tenant_id,id),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id)
);
CREATE INDEX financial_titles_scope ON canteiro.financial_titles(tenant_id,scope_id,recorded_at DESC);

CREATE TABLE canteiro.financial_title_events (
    tenant_id UUID NOT NULL,
    title_id UUID NOT NULL,
    version BIGINT NOT NULL CHECK (version>0),
    kind TEXT NOT NULL CHECK (kind IN ('due','cancel')),
    due_on DATE,
    reason TEXT NOT NULL CHECK (char_length(btrim(reason)) BETWEEN 2 AND 500),
    actor_id UUID NOT NULL,
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,title_id,version),
    FOREIGN KEY (tenant_id,title_id) REFERENCES canteiro.financial_titles(tenant_id,id),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id),
    CHECK ((kind='due')=(due_on IS NOT NULL))
);

CREATE TABLE canteiro.financial_title_allocations (
    tenant_id UUID NOT NULL,
    title_id UUID NOT NULL,
    origin_id UUID NOT NULL,
    amount NUMERIC(26,2) NOT NULL CHECK (amount>0),
    actor_id UUID NOT NULL,
    PRIMARY KEY (tenant_id,title_id,origin_id),
    FOREIGN KEY (tenant_id,title_id) REFERENCES canteiro.financial_titles(tenant_id,id),
    FOREIGN KEY (tenant_id,origin_id) REFERENCES canteiro.financial_origins(tenant_id,id)
);
CREATE INDEX financial_allocations_origin ON canteiro.financial_title_allocations(tenant_id,origin_id);

CREATE TABLE canteiro.financial_title_deductions (
    tenant_id UUID NOT NULL,
    title_id UUID NOT NULL,
    position SMALLINT NOT NULL CHECK (position BETWEEN 1 AND 60),
    kind TEXT NOT NULL CHECK (kind IN ('tax','retention','credit','advance')),
    nature TEXT NOT NULL CHECK (char_length(btrim(nature)) BETWEEN 2 AND 120),
    base NUMERIC(26,2),
    rate NUMERIC(12,6),
    source_id UUID,
    amount NUMERIC(26,2) NOT NULL CHECK (amount>0),
    actor_id UUID NOT NULL,
    PRIMARY KEY (tenant_id,title_id,position),
    FOREIGN KEY (tenant_id,title_id) REFERENCES canteiro.financial_titles(tenant_id,id),
    CHECK ((kind IN ('credit','advance'))=(source_id IS NOT NULL)),
    CHECK ((kind IN ('tax','retention'))=(base IS NOT NULL AND rate IS NOT NULL)),
    CHECK (rate IS NULL OR (rate>0 AND rate<=100 AND amount=trunc(base*rate/100,2)))
);
CREATE INDEX financial_deductions_source ON canteiro.financial_title_deductions(tenant_id,source_id);

-- Registro de documento emitido fora do sistema. Não é emissão fiscal.
CREATE TABLE canteiro.financial_documents (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    scope_id UUID NOT NULL,
    issuer_id UUID NOT NULL,
    nature TEXT NOT NULL CHECK (nature IN ('service_invoice','goods_invoice','receipt','other')),
    series TEXT NOT NULL CHECK (char_length(series) BETWEEN 0 AND 20),
    number TEXT NOT NULL CHECK (number~'^[0-9A-Z./-]{1,60}$'),
    revision INTEGER NOT NULL CHECK (revision>0),
    issued_on DATE NOT NULL,
    amount NUMERIC(26,2) NOT NULL CHECK (amount>0),
    external_reference TEXT CHECK (char_length(external_reference)<=300),
    document_id UUID,
    document_version BIGINT,
    document_sha256 TEXT,
    actor_id UUID NOT NULL,
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,id),
    UNIQUE (tenant_id,issuer_id,nature,series,number,revision),
    FOREIGN KEY (tenant_id,scope_id) REFERENCES canteiro.access_scopes(tenant_id,id),
    FOREIGN KEY (tenant_id,issuer_id) REFERENCES canteiro.parties(tenant_id,id),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id),
    FOREIGN KEY (tenant_id,document_id,document_version,document_sha256)
        REFERENCES canteiro.document_versions(tenant_id,document_id,version,sha256)
);
CREATE TABLE canteiro.financial_document_titles (
    tenant_id UUID NOT NULL,
    document_id UUID NOT NULL,
    title_id UUID NOT NULL,
    amount NUMERIC(26,2) NOT NULL CHECK (amount>0),
    actor_id UUID NOT NULL,
    PRIMARY KEY (tenant_id,document_id,title_id),
    FOREIGN KEY (tenant_id,document_id) REFERENCES canteiro.financial_documents(tenant_id,id),
    FOREIGN KEY (tenant_id,title_id) REFERENCES canteiro.financial_titles(tenant_id,id)
);
CREATE TABLE canteiro.financial_document_annulments (
    tenant_id UUID NOT NULL,
    document_id UUID NOT NULL,
    reason TEXT NOT NULL CHECK (char_length(btrim(reason)) BETWEEN 2 AND 500),
    actor_id UUID NOT NULL,
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,document_id),
    FOREIGN KEY (tenant_id,document_id) REFERENCES canteiro.financial_documents(tenant_id,id)
);

-- Identificação interna da conta, sem agência ou número bancário.
CREATE TABLE canteiro.financial_accounts (
    tenant_id UUID NOT NULL REFERENCES canteiro.organizations(tenant_id),
    id UUID NOT NULL,
    name TEXT NOT NULL CHECK (char_length(btrim(name)) BETWEEN 2 AND 120),
    actor_id UUID NOT NULL,
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,id),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id)
);
CREATE UNIQUE INDEX financial_account_name ON canteiro.financial_accounts(tenant_id,lower(btrim(name)));

CREATE TABLE canteiro.financial_statement_entries (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    account_id UUID NOT NULL,
    external_id TEXT NOT NULL CHECK (char_length(external_id) BETWEEN 1 AND 120),
    happened_on DATE NOT NULL,
    description TEXT NOT NULL CHECK (char_length(description) BETWEEN 1 AND 300),
    amount NUMERIC(26,2) NOT NULL CHECK (amount<>0),
    actor_id UUID NOT NULL,
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,id),
    UNIQUE (tenant_id,account_id,external_id),
    FOREIGN KEY (tenant_id,account_id) REFERENCES canteiro.financial_accounts(tenant_id,id),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id)
);

CREATE TABLE canteiro.financial_settlements (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    title_id UUID NOT NULL,
    account_id UUID NOT NULL,
    reverses_id UUID,
    settled_on DATE NOT NULL,
    amount NUMERIC(26,2) NOT NULL CHECK (amount>0),
    reason TEXT NOT NULL CHECK (char_length(btrim(reason)) BETWEEN 2 AND 500),
    document_id UUID,
    document_version BIGINT,
    document_sha256 TEXT,
    actor_id UUID NOT NULL,
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,id),
    UNIQUE (tenant_id,reverses_id),
    FOREIGN KEY (tenant_id,title_id) REFERENCES canteiro.financial_titles(tenant_id,id),
    FOREIGN KEY (tenant_id,account_id) REFERENCES canteiro.financial_accounts(tenant_id,id),
    FOREIGN KEY (tenant_id,reverses_id) REFERENCES canteiro.financial_settlements(tenant_id,id),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id),
    FOREIGN KEY (tenant_id,document_id,document_version,document_sha256)
        REFERENCES canteiro.document_versions(tenant_id,document_id,version,sha256)
);
CREATE INDEX financial_settlements_title ON canteiro.financial_settlements(tenant_id,title_id);

CREATE TABLE canteiro.financial_reconciliations (
    tenant_id UUID NOT NULL,
    settlement_id UUID NOT NULL,
    entry_id UUID,
    reason TEXT NOT NULL CHECK (char_length(btrim(reason)) BETWEEN 2 AND 500),
    actor_id UUID NOT NULL,
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,settlement_id),
    UNIQUE (tenant_id,entry_id),
    FOREIGN KEY (tenant_id,settlement_id) REFERENCES canteiro.financial_settlements(tenant_id,id),
    FOREIGN KEY (tenant_id,entry_id) REFERENCES canteiro.financial_statement_entries(tenant_id,id),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id)
);

-- Estimativa do que ainda será contratado, por obra e revisão.
CREATE TABLE canteiro.work_cost_estimates (
    tenant_id UUID NOT NULL,
    work_id UUID NOT NULL,
    version BIGINT NOT NULL CHECK (version>0),
    amount NUMERIC(26,2) NOT NULL CHECK (amount>=0),
    reason TEXT NOT NULL CHECK (char_length(btrim(reason)) BETWEEN 2 AND 500),
    actor_id UUID NOT NULL,
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,work_id,version),
    FOREIGN KEY (tenant_id,work_id) REFERENCES canteiro.access_scopes(tenant_id,id),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id)
);

CREATE TABLE canteiro.financial_operations (
    tenant_id UUID NOT NULL,
    operation_key UUID NOT NULL,
    actor_id UUID NOT NULL,
    fingerprint BYTEA NOT NULL CHECK (octet_length(fingerprint)=32),
    result_id UUID NOT NULL,
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,operation_key),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id)
);

DO $$ DECLARE t TEXT; BEGIN
    FOREACH t IN ARRAY ARRAY['financial_origins','financial_credits','financial_titles','financial_title_events','financial_title_allocations','financial_title_deductions','financial_documents','financial_document_titles','financial_document_annulments','financial_accounts','financial_statement_entries','financial_settlements','financial_reconciliations','work_cost_estimates','financial_operations'] LOOP
        EXECUTE format('ALTER TABLE canteiro.%I ENABLE ROW LEVEL SECURITY',t);
        EXECUTE format('ALTER TABLE canteiro.%I FORCE ROW LEVEL SECURITY',t);
        EXECUTE format('REVOKE ALL ON canteiro.%I FROM PUBLIC',t);
        EXECUTE format('CREATE POLICY tenant_read ON canteiro.%I FOR SELECT
            USING(tenant_id=NULLIF(current_setting(''canteiro.tenant_id'',true),'''')::UUID)',t);
        EXECUTE format('CREATE POLICY tenant_write ON canteiro.%I FOR INSERT
            WITH CHECK(tenant_id=NULLIF(current_setting(''canteiro.tenant_id'',true),'''')::UUID
             AND actor_id=NULLIF(current_setting(''canteiro.actor_id'',true),'''')::UUID)',t);
        EXECUTE format('CREATE TRIGGER protect_history BEFORE UPDATE OR DELETE OR TRUNCATE ON canteiro.%I
            FOR EACH STATEMENT EXECUTE FUNCTION canteiro.reject_history_rewrite()',t);
    END LOOP;
END $$;

CREATE FUNCTION canteiro.title_active(tenant UUID, title UUID) RETURNS BOOLEAN
LANGUAGE sql STABLE SET search_path=pg_catalog,pg_temp AS $$
    SELECT NOT EXISTS (SELECT 1 FROM canteiro.financial_title_events e
        WHERE e.tenant_id=tenant AND e.title_id=title AND e.kind='cancel')
$$;
CREATE FUNCTION canteiro.title_settled(tenant UUID, title UUID) RETURNS NUMERIC
LANGUAGE sql STABLE SET search_path=pg_catalog,pg_temp AS $$
    SELECT COALESCE(SUM(CASE WHEN s.reverses_id IS NULL THEN s.amount ELSE -s.amount END),0)
    FROM canteiro.financial_settlements s WHERE s.tenant_id=tenant AND s.title_id=title
$$;
CREATE FUNCTION canteiro.origin_open(tenant UUID, origin UUID) RETURNS NUMERIC
LANGUAGE sql STABLE SET search_path=pg_catalog,pg_temp AS $$
    SELECT o.amount-COALESCE((SELECT SUM(a.amount) FROM canteiro.financial_title_allocations a
        WHERE a.tenant_id=tenant AND a.origin_id=origin AND canteiro.title_active(tenant,a.title_id)),0)
    FROM canteiro.financial_origins o WHERE o.tenant_id=tenant AND o.id=origin
$$;
-- O adiantamento só pode ser amortizado pelo que saiu ou entrou de fato.
CREATE FUNCTION canteiro.credit_open(tenant UUID, source UUID) RETURNS NUMERIC
LANGUAGE sql STABLE SET search_path=pg_catalog,pg_temp AS $$
    SELECT COALESCE(
        (SELECT c.amount FROM canteiro.financial_credits c WHERE c.tenant_id=tenant AND c.id=source),
        (SELECT SUM(canteiro.title_settled(tenant,a.title_id)) FROM canteiro.financial_title_allocations a
         JOIN canteiro.financial_origins o ON (o.tenant_id,o.id)=(a.tenant_id,a.origin_id) AND o.kind='advance'
         WHERE a.tenant_id=tenant AND a.origin_id=source AND canteiro.title_active(tenant,a.title_id)),0)
      -COALESCE((SELECT SUM(d.amount) FROM canteiro.financial_title_deductions d
         WHERE d.tenant_id=tenant AND d.source_id=source AND canteiro.title_active(tenant,d.title_id)),0)
$$;
CREATE FUNCTION canteiro.retention_open(tenant UUID, contract UUID) RETURNS NUMERIC
LANGUAGE sql STABLE SET search_path=pg_catalog,pg_temp AS $$
    SELECT COALESCE((SELECT SUM(d.amount) FROM canteiro.financial_title_deductions d
        JOIN canteiro.financial_titles t ON (t.tenant_id,t.id)=(d.tenant_id,d.title_id)
        WHERE d.tenant_id=tenant AND t.contract_id=contract AND d.kind='retention' AND canteiro.title_active(tenant,t.id)),0)
      -COALESCE((SELECT SUM(r.amount) FROM canteiro.authorized_requests r
        WHERE r.tenant_id=tenant AND r.contract_id=contract AND r.kind='retention_release'
          AND canteiro.request_outcome(tenant,r.id) IN ('pending','approved')),0)
$$;
DO $$ DECLARE f TEXT; BEGIN
    FOREACH f IN ARRAY ARRAY['title_active','title_settled','origin_open','credit_open','retention_open'] LOOP
        EXECUTE format('REVOKE ALL ON FUNCTION canteiro.%I(UUID,UUID) FROM PUBLIC',f);
    END LOOP;
END $$;

CREATE FUNCTION canteiro.financial_origin_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    PERFORM canteiro.financial_lock(NEW.tenant_id);
    IF (SELECT SUM((s->>'percent')::NUMERIC) FROM jsonb_array_elements(NEW.shares) s) IS DISTINCT FROM 100
       OR (NEW.kind='measurement' AND NOT EXISTS (
            SELECT 1 FROM canteiro.measurement_final_releases r
            WHERE (r.tenant_id,r.id,r.contract_id,r.amount)=(NEW.tenant_id,NEW.source_id,NEW.contract_id,NEW.amount)
              AND NEW.shares=jsonb_build_array(jsonb_build_object('work',r.work_id,'percent','100'))))
       OR (NEW.kind<>'measurement' AND NOT EXISTS (
            SELECT 1 FROM canteiro.authorized_requests r
            WHERE (r.tenant_id,r.id)=(NEW.tenant_id,NEW.source_id)
              AND r.contract_id IS NOT DISTINCT FROM NEW.contract_id
              AND r.kind=CASE NEW.kind WHEN 'adjustment' THEN 'adjustment_correction' ELSE NEW.kind END
              AND (r.amount=NEW.amount OR (NEW.kind='adjustment'
                   AND NEW.amount=(r.payload#>>'{difference}')::NUMERIC))
              AND canteiro.request_outcome(r.tenant_id,r.id)='approved')) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='A origem financeira precisa de parcela liberada ou pedido aprovado no mesmo valor.';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER validate_financial_origin BEFORE INSERT ON canteiro.financial_origins
    FOR EACH ROW EXECUTE FUNCTION canteiro.financial_origin_guard();

CREATE FUNCTION canteiro.financial_credit_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    PERFORM canteiro.financial_lock(NEW.tenant_id);
    IF NOT EXISTS (SELECT 1 FROM canteiro.authorized_requests r
        WHERE (r.tenant_id,r.id,r.contract_id)=(NEW.tenant_id,NEW.request_id,NEW.contract_id)
          AND canteiro.request_outcome(r.tenant_id,r.id)='approved'
          AND ((r.kind='credit' AND r.amount=NEW.amount)
            OR (r.kind='adjustment_correction' AND (r.payload#>>'{difference}')::NUMERIC=-NEW.amount))) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='O crédito precisa de correção ou compensação aprovada no mesmo valor.';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER validate_financial_credit BEFORE INSERT ON canteiro.financial_credits
    FOR EACH ROW EXECUTE FUNCTION canteiro.financial_credit_guard();

-- Conferência no fim da transação, quando título, alocações e deduções existem.
CREATE FUNCTION canteiro.financial_title_complete() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    IF NEW.gross IS DISTINCT FROM (SELECT SUM(a.amount) FROM canteiro.financial_title_allocations a
            WHERE (a.tenant_id,a.title_id)=(NEW.tenant_id,NEW.id))
       OR NEW.net IS DISTINCT FROM NEW.gross-COALESCE((SELECT SUM(d.amount) FROM canteiro.financial_title_deductions d
            WHERE (d.tenant_id,d.title_id)=(NEW.tenant_id,NEW.id)),0)
       OR NOT EXISTS (SELECT 1 FROM canteiro.financial_title_events e
            WHERE (e.tenant_id,e.title_id,e.version,e.kind)=(NEW.tenant_id,NEW.id,1,'due'))
       OR EXISTS (SELECT 1 FROM canteiro.financial_title_allocations a
            JOIN canteiro.financial_origins o ON (o.tenant_id,o.id)=(a.tenant_id,a.origin_id)
            WHERE (a.tenant_id,a.title_id)=(NEW.tenant_id,NEW.id)
              AND ((o.direction,o.scope_id) IS DISTINCT FROM (NEW.direction,NEW.scope_id)
                OR o.contract_id IS DISTINCT FROM NEW.contract_id OR o.party_id IS DISTINCT FROM NEW.party_id
                OR canteiro.origin_open(o.tenant_id,o.id)<0
                OR (o.kind='advance' AND (NEW.net<>NEW.gross OR a.amount<>NEW.gross))))
       OR EXISTS (SELECT 1 FROM canteiro.financial_title_deductions d
            WHERE (d.tenant_id,d.title_id)=(NEW.tenant_id,NEW.id) AND d.source_id IS NOT NULL
              AND (canteiro.credit_open(d.tenant_id,d.source_id)<0 OR NOT EXISTS (
                SELECT 1 FROM canteiro.financial_credits c WHERE (c.tenant_id,c.id,c.contract_id,c.direction)=
                    (d.tenant_id,d.source_id,NEW.contract_id,NEW.direction) AND d.kind='credit'
                UNION ALL
                SELECT 1 FROM canteiro.financial_origins o WHERE (o.tenant_id,o.id,o.contract_id,o.direction,o.kind)=
                    (d.tenant_id,d.source_id,NEW.contract_id,NEW.direction,'advance') AND d.kind='advance'))) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='O título não concilia com suas origens, deduções e saldos.';
    END IF;
    RETURN NULL;
END $$;
CREATE CONSTRAINT TRIGGER complete_financial_title AFTER INSERT ON canteiro.financial_titles
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION canteiro.financial_title_complete();

-- Alocações e deduções nascem com o título, na mesma transação.
CREATE FUNCTION canteiro.financial_title_part_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    PERFORM canteiro.financial_lock(NEW.tenant_id);
    IF NOT EXISTS (SELECT 1 FROM canteiro.financial_titles t
        WHERE (t.tenant_id,t.id)=(NEW.tenant_id,NEW.title_id)
          AND t.xmin=pg_current_xact_id()::xid) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='O título emitido conserva suas origens e deduções. Cancele-o para corrigir.';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER financial_allocation_guard BEFORE INSERT ON canteiro.financial_title_allocations
    FOR EACH ROW EXECUTE FUNCTION canteiro.financial_title_part_guard();
CREATE TRIGGER financial_deduction_guard BEFORE INSERT ON canteiro.financial_title_deductions
    FOR EACH ROW EXECUTE FUNCTION canteiro.financial_title_part_guard();

CREATE FUNCTION canteiro.financial_title_event_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    PERFORM canteiro.financial_lock(NEW.tenant_id);
    IF NOT canteiro.title_active(NEW.tenant_id,NEW.title_id)
       OR NEW.version<>1+COALESCE((SELECT max(e.version) FROM canteiro.financial_title_events e
            WHERE (e.tenant_id,e.title_id)=(NEW.tenant_id,NEW.title_id)),0)
       OR (NEW.version=1 AND NEW.kind<>'due') THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Atualize a situação do título antes de continuar.';
    END IF;
    IF NEW.kind='cancel' AND (canteiro.title_settled(NEW.tenant_id,NEW.title_id)<>0
        OR EXISTS (SELECT 1 FROM canteiro.financial_document_titles l
            WHERE (l.tenant_id,l.title_id)=(NEW.tenant_id,NEW.title_id)
              AND NOT EXISTS (SELECT 1 FROM canteiro.financial_document_annulments a
                WHERE (a.tenant_id,a.document_id)=(l.tenant_id,l.document_id)))) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Estorne as baixas e anule o documento vinculado antes de cancelar o título.';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER financial_title_event_guard BEFORE INSERT ON canteiro.financial_title_events
    FOR EACH ROW EXECUTE FUNCTION canteiro.financial_title_event_guard();

CREATE FUNCTION canteiro.financial_document_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    PERFORM canteiro.financial_lock(NEW.tenant_id);
    IF NEW.revision<>1+COALESCE((SELECT max(d.revision) FROM canteiro.financial_documents d
          WHERE (d.tenant_id,d.issuer_id,d.nature,d.series,d.number)=
                (NEW.tenant_id,NEW.issuer_id,NEW.nature,NEW.series,NEW.number)),0)
       OR EXISTS (SELECT 1 FROM canteiro.financial_documents d
          WHERE (d.tenant_id,d.issuer_id,d.nature,d.series,d.number)=
                (NEW.tenant_id,NEW.issuer_id,NEW.nature,NEW.series,NEW.number)
            AND NOT EXISTS (SELECT 1 FROM canteiro.financial_document_annulments a
                WHERE (a.tenant_id,a.document_id)=(d.tenant_id,d.id))) THEN
        RAISE EXCEPTION USING ERRCODE='23505',MESSAGE='Este documento fiscal já está registrado para o mesmo emitente, natureza, série e número.';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER financial_document_guard BEFORE INSERT ON canteiro.financial_documents
    FOR EACH ROW EXECUTE FUNCTION canteiro.financial_document_guard();

CREATE FUNCTION canteiro.financial_document_complete() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    IF NEW.amount IS DISTINCT FROM (SELECT SUM(l.amount) FROM canteiro.financial_document_titles l
            WHERE (l.tenant_id,l.document_id)=(NEW.tenant_id,NEW.id))
       OR EXISTS (SELECT 1 FROM canteiro.financial_document_titles l
            JOIN canteiro.financial_titles t ON (t.tenant_id,t.id)=(l.tenant_id,l.title_id)
            WHERE (l.tenant_id,l.document_id)=(NEW.tenant_id,NEW.id)
              AND (t.scope_id<>NEW.scope_id OR NOT canteiro.title_active(t.tenant_id,t.id)
                OR t.gross<(SELECT SUM(x.amount) FROM canteiro.financial_document_titles x
                    WHERE (x.tenant_id,x.title_id)=(t.tenant_id,t.id)
                      AND NOT EXISTS (SELECT 1 FROM canteiro.financial_document_annulments a
                        WHERE (a.tenant_id,a.document_id)=(x.tenant_id,x.document_id))))) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='O documento precisa fechar com os títulos, sem ultrapassar o bruto de cada um.';
    END IF;
    RETURN NULL;
END $$;
CREATE CONSTRAINT TRIGGER complete_financial_document AFTER INSERT ON canteiro.financial_documents
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION canteiro.financial_document_complete();
CREATE FUNCTION canteiro.financial_document_link_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM canteiro.financial_documents d
        WHERE (d.tenant_id,d.id)=(NEW.tenant_id,NEW.document_id) AND d.xmin=pg_current_xact_id()::xid) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='O documento registrado conserva seus vínculos. Anule-o para corrigir.';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER financial_document_link_guard BEFORE INSERT ON canteiro.financial_document_titles
    FOR EACH ROW EXECUTE FUNCTION canteiro.financial_document_link_guard();

CREATE FUNCTION canteiro.financial_settlement_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE title canteiro.financial_titles%ROWTYPE;
DECLARE original canteiro.financial_settlements%ROWTYPE;
DECLARE settled NUMERIC;
BEGIN
    PERFORM canteiro.financial_lock(NEW.tenant_id);
    SELECT * INTO title FROM canteiro.financial_titles t WHERE (t.tenant_id,t.id)=(NEW.tenant_id,NEW.title_id);
    settled := canteiro.title_settled(NEW.tenant_id,NEW.title_id);
    IF NOT canteiro.title_active(NEW.tenant_id,NEW.title_id)
       OR NEW.settled_on>(clock_timestamp() AT TIME ZONE 'America/Sao_Paulo')::DATE THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='A baixa exige título ativo e data efetiva até hoje.';
    END IF;
    IF NEW.reverses_id IS NULL THEN
        IF NEW.amount>title.net-settled THEN
            RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='A baixa ultrapassa o saldo aberto do título.';
        END IF;
        RETURN NEW;
    END IF;
    SELECT * INTO original FROM canteiro.financial_settlements s
    WHERE (s.tenant_id,s.id)=(NEW.tenant_id,NEW.reverses_id);
    IF original.reverses_id IS NOT NULL
       OR (original.title_id,original.account_id,original.amount) IS DISTINCT FROM (NEW.title_id,NEW.account_id,NEW.amount)
       OR NEW.settled_on<original.settled_on THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='O estorno precisa repetir o valor, a conta e o título da baixa original.';
    END IF;
    IF EXISTS (SELECT 1 FROM canteiro.financial_title_allocations a
        JOIN canteiro.financial_origins o ON (o.tenant_id,o.id)=(a.tenant_id,a.origin_id)
        WHERE (a.tenant_id,a.title_id)=(NEW.tenant_id,NEW.title_id) AND o.kind='advance'
          AND canteiro.credit_open(o.tenant_id,o.id)<NEW.amount) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Este adiantamento já foi amortizado. Cancele os títulos que o utilizaram antes do estorno.';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER financial_settlement_guard BEFORE INSERT ON canteiro.financial_settlements
    FOR EACH ROW EXECUTE FUNCTION canteiro.financial_settlement_guard();

CREATE FUNCTION canteiro.financial_reconciliation_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    PERFORM canteiro.financial_lock(NEW.tenant_id);
    IF NEW.entry_id IS NOT NULL AND NOT EXISTS (
        SELECT 1 FROM canteiro.financial_settlements s
        JOIN canteiro.financial_titles t ON (t.tenant_id,t.id)=(s.tenant_id,s.title_id)
        JOIN canteiro.financial_statement_entries e ON (e.tenant_id,e.id,e.account_id)=(s.tenant_id,NEW.entry_id,s.account_id)
        WHERE (s.tenant_id,s.id)=(NEW.tenant_id,NEW.settlement_id) AND abs(e.amount)=s.amount
          AND (e.amount>0)=((t.direction='receivable')=(s.reverses_id IS NULL))) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='A linha do extrato precisa ter a mesma conta, o mesmo valor e o sentido da baixa.';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER financial_reconciliation_guard BEFORE INSERT ON canteiro.financial_reconciliations
    FOR EACH ROW EXECUTE FUNCTION canteiro.financial_reconciliation_guard();

CREATE FUNCTION canteiro.retention_release_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    PERFORM canteiro.financial_lock(NEW.tenant_id);
    IF NEW.amount>canteiro.retention_open(NEW.tenant_id,NEW.contract_id) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='A liberação ultrapassa a retenção contratual ainda disponível.';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER retention_release_guard BEFORE INSERT ON canteiro.authorized_requests
    FOR EACH ROW WHEN (NEW.kind='retention_release') EXECUTE FUNCTION canteiro.retention_release_guard();

DO $$ DECLARE f TEXT; BEGIN
    FOREACH f IN ARRAY ARRAY['financial_origin_guard','financial_credit_guard','financial_title_complete',
        'financial_title_part_guard','financial_title_event_guard','financial_document_guard','financial_document_complete',
        'financial_document_link_guard','financial_settlement_guard','financial_reconciliation_guard','retention_release_guard'] LOOP
        EXECUTE format('REVOKE ALL ON FUNCTION canteiro.%I() FROM PUBLIC',f);
    END LOOP;
END $$;
