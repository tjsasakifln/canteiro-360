-- ATA01 a ATA04. O acordo é um contrato formalizado, dividido em lotes com
-- limite, fornecedor e base de preços próprios. A vigência é a do contrato.
CREATE FUNCTION canteiro.contract_current_value(tenant UUID, contract UUID) RETURNS NUMERIC
LANGUAGE sql STABLE SET search_path=pg_catalog,pg_temp AS $$
    SELECT COALESCE(
        (SELECT (a.payload#>>'{calculation,proposed_total}')::NUMERIC FROM canteiro.contract_amendments a
         WHERE (a.tenant_id,a.contract_id)=(tenant,contract) ORDER BY a.sequence DESC LIMIT 1),
        (SELECT (v.payload#>>'{contract,draft,declared_value}')::NUMERIC
         FROM canteiro.commercial_records r JOIN canteiro.commercial_versions v
           ON (v.tenant_id,v.kind,v.scope_id,v.id,v.version)=(r.tenant_id,r.kind,r.scope_id,r.id,r.current_version)
         WHERE (r.tenant_id,r.kind,r.id)=(tenant,'contract',contract)
           AND jsonb_typeof(v.payload#>'{contract,formalization}')='object'))
$$;
REVOKE ALL ON FUNCTION canteiro.contract_current_value(UUID,UUID) FROM PUBLIC;

-- Um bloqueio por contrato serializa limites, reservas e consumos dos seus lotes.
CREATE FUNCTION canteiro.maintenance_lock(p_tenant UUID, p_contract UUID) RETURNS VOID
LANGUAGE sql SET search_path=pg_catalog,pg_temp AS $$
    SELECT pg_advisory_xact_lock(hashtextextended(p_tenant::TEXT||p_contract::TEXT,55))
$$;
REVOKE ALL ON FUNCTION canteiro.maintenance_lock(UUID,UUID) FROM PUBLIC;

CREATE TABLE canteiro.maintenance_lot_versions (
    tenant_id UUID NOT NULL,
    contract_id UUID NOT NULL,
    lot_id UUID NOT NULL,
    version BIGINT NOT NULL CHECK (version>0),
    state TEXT NOT NULL CHECK (state IN ('preparing','active')),
    name TEXT NOT NULL CHECK (char_length(btrim(name)) BETWEEN 2 AND 120),
    supplier_id UUID NOT NULL,
    regime TEXT NOT NULL CHECK (regime IN ('value','quantity')),
    credit_limit NUMERIC(26,2) NOT NULL CHECK (credit_limit>0),
    bdi NUMERIC(12,6) NOT NULL CHECK (bdi BETWEEN 0 AND 1000),
    discount NUMERIC(12,6) NOT NULL CHECK (discount BETWEEN 0 AND 100),
    -- Muda somente quando BDI, desconto ou regime muda. A base anterior fica no histórico.
    terms_version BIGINT NOT NULL CHECK (terms_version>0 AND terms_version<=version),
    actor_id UUID NOT NULL,
    operation_key UUID NOT NULL,
    fingerprint BYTEA NOT NULL CHECK (octet_length(fingerprint)=32),
    reason TEXT NOT NULL CHECK (char_length(btrim(reason)) BETWEEN 2 AND 500),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,lot_id,version),
    UNIQUE (tenant_id,contract_id,lot_id,version),
    UNIQUE (tenant_id,operation_key),
    FOREIGN KEY (tenant_id,contract_id) REFERENCES canteiro.access_scopes(tenant_id,id),
    FOREIGN KEY (tenant_id,supplier_id) REFERENCES canteiro.parties(tenant_id,id),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id)
);
CREATE INDEX maintenance_lots_contract ON canteiro.maintenance_lot_versions(tenant_id,contract_id,lot_id,version DESC);

CREATE TABLE canteiro.maintenance_catalog_loads (
    tenant_id UUID NOT NULL,
    lot_id UUID NOT NULL,
    sequence BIGINT NOT NULL CHECK (sequence>0),
    lot_version BIGINT NOT NULL,
    terms_version BIGINT NOT NULL,
    catalog_id TEXT NOT NULL,
    edition INTEGER NOT NULL,
    competence DATE NOT NULL,
    items BIGINT NOT NULL CHECK (items>0),
    actor_id UUID NOT NULL,
    operation_key UUID NOT NULL,
    fingerprint BYTEA NOT NULL CHECK (octet_length(fingerprint)=32),
    reason TEXT NOT NULL CHECK (char_length(btrim(reason)) BETWEEN 2 AND 500),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,lot_id,sequence),
    UNIQUE (tenant_id,operation_key),
    FOREIGN KEY (tenant_id,lot_id,lot_version) REFERENCES canteiro.maintenance_lot_versions(tenant_id,lot_id,version),
    FOREIGN KEY (tenant_id,catalog_id,edition) REFERENCES canteiro.cost_catalog_editions(tenant_id,catalog_id,edition),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id)
);
CREATE TABLE canteiro.maintenance_catalog_items (
    tenant_id UUID NOT NULL,
    lot_id UUID NOT NULL,
    sequence BIGINT NOT NULL,
    code TEXT NOT NULL,
    description TEXT NOT NULL,
    unit TEXT NOT NULL,
    reference_price NUMERIC(26,6) NOT NULL CHECK (reference_price>=0),
    unit_price NUMERIC(26,6) NOT NULL CHECK (unit_price>=0),
    quantity NUMERIC(26,6) CHECK (quantity>0),
    actor_id UUID NOT NULL,
    PRIMARY KEY (tenant_id,lot_id,sequence,code),
    FOREIGN KEY (tenant_id,lot_id,sequence) REFERENCES canteiro.maintenance_catalog_loads(tenant_id,lot_id,sequence)
        DEFERRABLE INITIALLY DEFERRED
);
SELECT canteiro.protect_private_history(ARRAY['maintenance_lot_versions','maintenance_catalog_loads','maintenance_catalog_items']);

CREATE VIEW canteiro.maintenance_lots WITH (security_invoker=true) AS
    SELECT DISTINCT ON (tenant_id,lot_id) * FROM canteiro.maintenance_lot_versions
    ORDER BY tenant_id,lot_id,version DESC;
-- Só a base carregada com o BDI e o desconto vigentes vale para novas ordens.
-- Código presente em mais de uma carga usa a mais recente.
CREATE VIEW canteiro.maintenance_prices WITH (security_invoker=true) AS
    SELECT DISTINCT ON (i.tenant_id,i.lot_id,i.code) i.*,c.catalog_id,c.edition,c.competence
    FROM canteiro.maintenance_catalog_items i
    JOIN canteiro.maintenance_catalog_loads c USING (tenant_id,lot_id,sequence)
    JOIN canteiro.maintenance_lots l ON (l.tenant_id,l.lot_id,l.terms_version)=(c.tenant_id,c.lot_id,c.terms_version)
    ORDER BY i.tenant_id,i.lot_id,i.code,i.sequence DESC;
REVOKE ALL ON canteiro.maintenance_lots,canteiro.maintenance_prices FROM PUBLIC;

CREATE FUNCTION canteiro.maintenance_lot_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE prior canteiro.maintenance_lot_versions%ROWTYPE;
DECLARE total NUMERIC;
DECLARE changed BOOLEAN;
BEGIN
    PERFORM canteiro.contract_closure_lock(NEW.tenant_id,NEW.contract_id,false);
    PERFORM canteiro.maintenance_lock(NEW.tenant_id,NEW.contract_id);
    IF canteiro.contract_closed_on(NEW.tenant_id,NEW.contract_id) IS NOT NULL THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Este contrato foi encerrado e não aceita novos serviços, prazos ou compromissos.';
    END IF;
    SELECT * INTO prior FROM canteiro.maintenance_lot_versions l
    WHERE (l.tenant_id,l.lot_id)=(NEW.tenant_id,NEW.lot_id) ORDER BY l.version DESC LIMIT 1;
    IF NEW.version<>COALESCE(prior.version,0)+1 OR (prior.version IS NOT NULL AND prior.contract_id<>NEW.contract_id)
       OR (prior.version IS NULL AND NEW.state<>'preparing') OR (prior.state='active' AND NEW.state<>'active') THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Confira a versão e a situação do lote.';
    END IF;
    changed := prior.version IS NULL OR (prior.bdi,prior.discount,prior.regime) IS DISTINCT FROM (NEW.bdi,NEW.discount,NEW.regime);
    IF prior.state='active' AND (changed OR prior.supplier_id<>NEW.supplier_id) THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='BDI, desconto, regime e fornecedor não mudam depois que o lote é liberado para pedidos.';
    END IF;
    IF NEW.terms_version<>(CASE WHEN changed THEN NEW.version ELSE prior.terms_version END) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='A base de preços precisa acompanhar o BDI e o desconto do lote.';
    END IF;
    IF NEW.state='active' AND NOT EXISTS (SELECT 1 FROM canteiro.maintenance_catalog_loads c
        WHERE (c.tenant_id,c.lot_id,c.terms_version)=(NEW.tenant_id,NEW.lot_id,NEW.terms_version)) THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Importe a base de preços com o BDI e o desconto atuais antes de liberar o lote.';
    END IF;
    SELECT NEW.credit_limit+COALESCE(SUM(l.credit_limit),0) INTO total FROM canteiro.maintenance_lots l
    WHERE (l.tenant_id,l.contract_id)=(NEW.tenant_id,NEW.contract_id) AND l.lot_id<>NEW.lot_id;
    IF total>COALESCE(canteiro.contract_current_value(NEW.tenant_id,NEW.contract_id),0) THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='A soma dos limites dos lotes ultrapassa o valor vigente do contrato formalizado.';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER maintenance_lot_guard BEFORE INSERT ON canteiro.maintenance_lot_versions
    FOR EACH ROW EXECUTE FUNCTION canteiro.maintenance_lot_guard();

CREATE FUNCTION canteiro.maintenance_load_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE lot canteiro.maintenance_lot_versions%ROWTYPE;
DECLARE total BIGINT;
DECLARE wrong BIGINT;
BEGIN
    SELECT * INTO lot FROM canteiro.maintenance_lots l WHERE (l.tenant_id,l.lot_id)=(NEW.tenant_id,NEW.lot_id);
    PERFORM canteiro.contract_closure_lock(NEW.tenant_id,lot.contract_id,false);
    PERFORM canteiro.maintenance_lock(NEW.tenant_id,lot.contract_id);
    SELECT * INTO lot FROM canteiro.maintenance_lots l WHERE (l.tenant_id,l.lot_id)=(NEW.tenant_id,NEW.lot_id);
    IF canteiro.contract_closed_on(NEW.tenant_id,lot.contract_id) IS NOT NULL THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Este contrato foi encerrado e não aceita novos serviços, prazos ou compromissos.';
    END IF;
    IF (NEW.lot_version,NEW.terms_version) IS DISTINCT FROM (lot.version,lot.terms_version)
       OR NEW.sequence<>1+COALESCE((SELECT max(c.sequence) FROM canteiro.maintenance_catalog_loads c
            WHERE (c.tenant_id,c.lot_id)=(NEW.tenant_id,NEW.lot_id)),0)
       OR NOT EXISTS (SELECT 1 FROM canteiro.cost_catalog_editions e
            WHERE (e.tenant_id,e.catalog_id,e.edition,e.competence,e.state)=
                  (NEW.tenant_id,NEW.catalog_id,NEW.edition,NEW.competence,'published')) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Atualize o lote e escolha uma edição publicada da base.';
    END IF;
    -- Os itens entram antes da carga e precisam repetir a edição, com BDI e desconto do lote.
    SELECT count(*),count(*) FILTER (WHERE s.code IS NULL
        OR (i.description,i.unit,i.reference_price) IS DISTINCT FROM (s.description,s.unit,s.price)
        OR i.unit_price<>round(s.price*(1+lot.bdi/100)*(1-lot.discount/100),6)
        OR (lot.regime='quantity')<>(i.quantity IS NOT NULL))
    INTO total,wrong FROM canteiro.maintenance_catalog_items i LEFT JOIN canteiro.cost_catalog_items s
      ON (s.tenant_id,s.catalog_id,s.edition,s.code)=(i.tenant_id,NEW.catalog_id,NEW.edition,i.code)
    WHERE (i.tenant_id,i.lot_id,i.sequence)=(NEW.tenant_id,NEW.lot_id,NEW.sequence);
    IF total<>NEW.items OR wrong>0 THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='A carga não concilia com a edição e com a política de preço.';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER maintenance_load_guard BEFORE INSERT ON canteiro.maintenance_catalog_loads
    FOR EACH ROW EXECUTE FUNCTION canteiro.maintenance_load_guard();
-- Itens só entram com uma carga nova; a carga gravada não recebe outros.
CREATE FUNCTION canteiro.maintenance_item_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    IF EXISTS (SELECT 1 FROM canteiro.maintenance_catalog_loads c
        WHERE (c.tenant_id,c.lot_id,c.sequence)=(NEW.tenant_id,NEW.lot_id,NEW.sequence)) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Uma carga gravada não recebe outros itens.';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER maintenance_item_guard BEFORE INSERT ON canteiro.maintenance_catalog_items
    FOR EACH ROW EXECUTE FUNCTION canteiro.maintenance_item_guard();
REVOKE ALL ON FUNCTION canteiro.maintenance_lot_guard(), canteiro.maintenance_load_guard(),
    canteiro.maintenance_item_guard() FROM PUBLIC;
