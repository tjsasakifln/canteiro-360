-- OP10, OP11 e ATA05. Submeter a ordem reserva o saldo do lote. Uma revisão
-- ajusta só a diferença, e o cancelamento devolve só o que não foi consumido.
CREATE TABLE canteiro.maintenance_order_versions (
    tenant_id UUID NOT NULL,
    work_id UUID NOT NULL,
    request_id UUID NOT NULL,
    contract_id UUID NOT NULL,
    lot_id UUID NOT NULL,
    order_id UUID NOT NULL,
    version BIGINT NOT NULL CHECK (version>0),
    state TEXT NOT NULL CHECK (state IN ('preparing','submitted','returned','issued','cancelled','concluded')),
    -- Conteúdo proposto e conteúdo autorizado são versões distintas.
    content BIGINT NOT NULL CHECK (content>0 AND content<=version),
    authorized BIGINT CHECK (authorized>0 AND authorized<=content),
    total NUMERIC(26,2) NOT NULL CHECK (total>0),
    due_on DATE NOT NULL,
    author_id UUID NOT NULL,
    actor_id UUID NOT NULL,
    operation_key UUID NOT NULL,
    fingerprint BYTEA NOT NULL CHECK (octet_length(fingerprint)=32),
    reason TEXT NOT NULL CHECK (char_length(btrim(reason)) BETWEEN 2 AND 500),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,order_id,version),
    UNIQUE (tenant_id,operation_key),
    FOREIGN KEY (tenant_id,work_id) REFERENCES canteiro.portfolio_works(tenant_id,id),
    FOREIGN KEY (tenant_id,contract_id) REFERENCES canteiro.access_scopes(tenant_id,id),
    FOREIGN KEY (tenant_id,author_id) REFERENCES canteiro.organization_members(tenant_id,user_id),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id),
    CHECK (state<>'issued' OR authorized=content)
);
CREATE INDEX maintenance_orders_lot ON canteiro.maintenance_order_versions(tenant_id,lot_id,order_id,version DESC);
CREATE INDEX maintenance_orders_request ON canteiro.maintenance_order_versions(tenant_id,request_id);

-- Preço, unidade e carga de origem ficam presos à versão da ordem.
CREATE TABLE canteiro.maintenance_order_items (
    tenant_id UUID NOT NULL,
    order_id UUID NOT NULL,
    content BIGINT NOT NULL,
    code TEXT NOT NULL,
    lot_id UUID NOT NULL,
    sequence BIGINT NOT NULL,
    description TEXT NOT NULL,
    unit TEXT NOT NULL,
    unit_price NUMERIC(26,6) NOT NULL,
    quantity NUMERIC(26,6) NOT NULL CHECK (quantity>0),
    amount NUMERIC(26,2) NOT NULL CHECK (amount>=0 AND amount=trunc(quantity*unit_price,2)),
    actor_id UUID NOT NULL,
    PRIMARY KEY (tenant_id,order_id,content,code),
    FOREIGN KEY (tenant_id,lot_id,sequence,code)
        REFERENCES canteiro.maintenance_catalog_items(tenant_id,lot_id,sequence,code)
);

-- Consumo reconhecido. A confirmação técnica é a única origem.
CREATE TABLE canteiro.maintenance_consumptions (
    tenant_id UUID NOT NULL,
    contract_id UUID NOT NULL,
    lot_id UUID NOT NULL,
    order_id UUID NOT NULL,
    report_id UUID NOT NULL,
    code TEXT NOT NULL,
    quantity NUMERIC(26,6) NOT NULL CHECK (quantity>0),
    amount NUMERIC(26,2) NOT NULL CHECK (amount>=0),
    actor_id UUID NOT NULL,
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,report_id,code)
);
CREATE INDEX maintenance_consumptions_order ON canteiro.maintenance_consumptions(tenant_id,order_id,code);
CREATE INDEX maintenance_consumptions_lot ON canteiro.maintenance_consumptions(tenant_id,lot_id,code);
SELECT canteiro.protect_private_history(ARRAY['maintenance_order_versions','maintenance_order_items','maintenance_consumptions']);

CREATE VIEW canteiro.maintenance_orders WITH (security_invoker=true) AS
    SELECT DISTINCT ON (tenant_id,order_id) * FROM canteiro.maintenance_order_versions
    ORDER BY tenant_id,order_id,version DESC;

-- Reserva por serviço: protege o autorizado e a proposta em análise, sem somar os dois.
CREATE VIEW canteiro.maintenance_commitments WITH (security_invoker=true) AS
    SELECT o.tenant_id,o.contract_id,o.lot_id,o.order_id,i.code,
        max(i.quantity) AS quantity,max(i.amount) AS amount
    FROM canteiro.maintenance_orders o JOIN canteiro.maintenance_order_items i
      ON (i.tenant_id,i.order_id)=(o.tenant_id,o.order_id)
     AND (i.content=o.authorized OR (i.content=o.content AND o.state IN ('submitted','returned','issued')))
    WHERE o.state NOT IN ('cancelled','concluded')
    GROUP BY 1,2,3,4,5;

CREATE FUNCTION canteiro.maintenance_order_reserved(tenant UUID, wanted UUID) RETURNS NUMERIC
LANGUAGE sql STABLE SET search_path=pg_catalog,pg_temp AS $$
    SELECT COALESCE(SUM(c.amount-COALESCE((SELECT SUM(x.amount) FROM canteiro.maintenance_consumptions x
        WHERE (x.tenant_id,x.order_id,x.code)=(c.tenant_id,c.order_id,c.code)),0)),0)
    FROM canteiro.maintenance_commitments c WHERE (c.tenant_id,c.order_id)=(tenant,wanted)
$$;
CREATE FUNCTION canteiro.maintenance_lot_balance(tenant UUID, wanted UUID,
    OUT credit_limit NUMERIC, OUT consumed NUMERIC, OUT reserved NUMERIC, OUT available NUMERIC)
LANGUAGE sql STABLE SET search_path=pg_catalog,pg_temp AS $$
    SELECT l.credit_limit,k.consumed,r.reserved,l.credit_limit-k.consumed-r.reserved
    FROM canteiro.maintenance_lots l,
      LATERAL (SELECT COALESCE(SUM(x.amount),0) AS consumed FROM canteiro.maintenance_consumptions x
        WHERE (x.tenant_id,x.lot_id)=(l.tenant_id,l.lot_id)) k,
      LATERAL (SELECT COALESCE(SUM(canteiro.maintenance_order_reserved(o.tenant_id,o.order_id)),0) AS reserved
        FROM canteiro.maintenance_orders o WHERE (o.tenant_id,o.lot_id)=(l.tenant_id,l.lot_id)
          AND o.state NOT IN ('cancelled','concluded')) r
    WHERE (l.tenant_id,l.lot_id)=(tenant,wanted)
$$;
-- Quantidade contratada menos consumo e reserva. Nulo no regime por valor,
-- que não simula saldo físico.
CREATE FUNCTION canteiro.maintenance_quantity_available(tenant UUID, wanted UUID, item TEXT) RETURNS NUMERIC
LANGUAGE sql STABLE SET search_path=pg_catalog,pg_temp AS $$
    SELECT CASE WHEN l.regime='quantity' THEN
        COALESCE((SELECT SUM(i.quantity) FROM canteiro.maintenance_catalog_items i
            JOIN canteiro.maintenance_catalog_loads c USING (tenant_id,lot_id,sequence)
            WHERE (i.tenant_id,i.lot_id,i.code,c.terms_version)=(tenant,wanted,item,l.terms_version)),0)
        -COALESCE((SELECT SUM(x.quantity) FROM canteiro.maintenance_consumptions x
            WHERE (x.tenant_id,x.lot_id,x.code)=(tenant,wanted,item)),0)
        -COALESCE((SELECT SUM(c.quantity-COALESCE((SELECT SUM(x.quantity) FROM canteiro.maintenance_consumptions x
                WHERE (x.tenant_id,x.order_id,x.code)=(c.tenant_id,c.order_id,c.code)),0))
            FROM canteiro.maintenance_commitments c WHERE (c.tenant_id,c.lot_id,c.code)=(tenant,wanted,item)),0) END
    FROM canteiro.maintenance_lots l WHERE (l.tenant_id,l.lot_id)=(tenant,wanted)
$$;
REVOKE ALL ON canteiro.maintenance_orders,canteiro.maintenance_commitments FROM PUBLIC;
REVOKE ALL ON FUNCTION canteiro.maintenance_order_reserved(UUID,UUID), canteiro.maintenance_lot_balance(UUID,UUID),
    canteiro.maintenance_quantity_available(UUID,UUID,TEXT) FROM PUBLIC;

CREATE FUNCTION canteiro.maintenance_order_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE prior canteiro.maintenance_order_versions%ROWTYPE;
DECLARE lot canteiro.maintenance_lot_versions%ROWTYPE;
DECLARE edits BOOLEAN;
BEGIN
    PERFORM canteiro.contract_closure_lock(NEW.tenant_id,NEW.contract_id,false);
    PERFORM canteiro.maintenance_lock(NEW.tenant_id,NEW.contract_id);
    PERFORM pg_advisory_xact_lock(hashtextextended(NEW.tenant_id::TEXT||NEW.work_id::TEXT,56));
    SELECT * INTO prior FROM canteiro.maintenance_order_versions v
    WHERE (v.tenant_id,v.order_id)=(NEW.tenant_id,NEW.order_id) ORDER BY v.version DESC LIMIT 1;
    SELECT * INTO lot FROM canteiro.maintenance_lots l WHERE (l.tenant_id,l.lot_id)=(NEW.tenant_id,NEW.lot_id);
    edits := NEW.content=NEW.version;
    IF NEW.version<>COALESCE(prior.version,0)+1
       OR lot.contract_id IS DISTINCT FROM NEW.contract_id OR lot.state<>'active'
       OR (prior.version IS NOT NULL AND (prior.work_id,prior.request_id,prior.contract_id,prior.lot_id)
            IS DISTINCT FROM (NEW.work_id,NEW.request_id,NEW.contract_id,NEW.lot_id))
       OR (NOT edits AND (NEW.content,NEW.total,NEW.due_on,NEW.author_id) IS DISTINCT FROM
            (prior.content,prior.total,prior.due_on,prior.author_id))
       OR (edits AND (NEW.state<>'preparing' OR NEW.author_id<>NEW.actor_id))
       OR (prior.version IS NULL AND NEW.authorized IS NOT NULL)
       OR (NEW.state<>'issued' AND prior.version IS NOT NULL AND NEW.authorized IS DISTINCT FROM prior.authorized)
       OR (NEW.state='issued' AND NEW.authorized IS DISTINCT FROM NEW.content)
       OR (prior.version IS NULL AND NOT edits)
       OR (prior.version IS NOT NULL AND (prior.state,NEW.state) NOT IN (
            ('preparing','preparing'),('preparing','submitted'),('preparing','cancelled'),
            ('submitted','issued'),('submitted','returned'),('submitted','cancelled'),
            ('returned','preparing'),('returned','cancelled'),
            ('issued','preparing'),('issued','cancelled'),('issued','concluded'))) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Confira a versão e a situação da ordem.';
    END IF;
    IF NOT EXISTS (SELECT 1 FROM canteiro.maintenance_requests r
        WHERE (r.tenant_id,r.request_id,r.work_id,r.state)=(NEW.tenant_id,NEW.request_id,NEW.work_id,'approved'))
       OR NOT EXISTS (SELECT 1 FROM canteiro.portfolio_contract_links c
        WHERE (c.tenant_id,c.contract_id,c.work_id)=(NEW.tenant_id,NEW.contract_id,NEW.work_id)) THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='A ordem exige demanda aprovada e contrato vinculado a este ativo.';
    END IF;
    IF prior.version IS NULL AND EXISTS (SELECT 1 FROM canteiro.maintenance_orders o
        WHERE (o.tenant_id,o.request_id)=(NEW.tenant_id,NEW.request_id) AND o.state<>'cancelled') THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Este pedido já tem uma ordem. Revise a ordem existente.';
    END IF;
    IF NOT canteiro.maintenance_role(NEW.tenant_id,NEW.work_id,NEW.actor_id,
        CASE WHEN NEW.state IN ('preparing','submitted','concluded') THEN 'inspector' ELSE 'coordinator' END) THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='A fiscalização prepara e conclui a ordem; a coordenação decide. Confira seu vínculo com o ativo.';
    END IF;
    IF NEW.state IN ('preparing','submitted','issued') AND (
        canteiro.contract_closed_on(NEW.tenant_id,NEW.contract_id) IS NOT NULL
        OR COALESCE(canteiro.contract_valid_until(NEW.tenant_id,NEW.contract_id,(SELECT r.current_version
            FROM canteiro.commercial_records r WHERE (r.tenant_id,r.kind,r.id)=(NEW.tenant_id,'contract',NEW.contract_id))),
            '-infinity')<NEW.due_on) THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='O contrato foi encerrado ou sua vigência termina antes do prazo desta ordem.';
    END IF;
    IF NEW.state='issued' AND (NEW.author_id=NEW.actor_id OR NOT EXISTS (
        SELECT 1 FROM canteiro.maintenance_links l LEFT JOIN canteiro.maintenance_link_ends e
          ON (e.tenant_id,e.link_id)=(l.tenant_id,l.id)
        WHERE (l.tenant_id,l.work_id,l.user_id,l.role)=(NEW.tenant_id,NEW.work_id,NEW.actor_id,'coordinator')
          AND e.link_id IS NULL AND l.approval_limit>=NEW.total
          AND (clock_timestamp() AT TIME ZONE 'America/Sao_Paulo')::DATE BETWEEN l.starts_on AND COALESCE(l.ends_on,'infinity'))) THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='A autorização cabe a uma coordenação com alçada para este valor e que não elaborou a ordem.';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER maintenance_order_guard BEFORE INSERT ON canteiro.maintenance_order_versions
    FOR EACH ROW EXECUTE FUNCTION canteiro.maintenance_order_guard();

-- Itens nascem antes da versão que os propõe e não mudam depois dela.
CREATE FUNCTION canteiro.maintenance_order_item_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    IF EXISTS (SELECT 1 FROM canteiro.maintenance_order_versions v
        WHERE (v.tenant_id,v.order_id,v.version)=(NEW.tenant_id,NEW.order_id,NEW.content))
       OR NOT EXISTS (SELECT 1 FROM canteiro.maintenance_catalog_items i
        WHERE (i.tenant_id,i.lot_id,i.sequence,i.code,i.description,i.unit,i.unit_price)=
              (NEW.tenant_id,NEW.lot_id,NEW.sequence,NEW.code,NEW.description,NEW.unit,NEW.unit_price)) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='O serviço precisa repetir a base do lote e entrar em uma versão nova da ordem.';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER maintenance_order_item_guard BEFORE INSERT ON canteiro.maintenance_order_items
    FOR EACH ROW EXECUTE FUNCTION canteiro.maintenance_order_item_guard();

-- Conferido depois da inclusão, já com a reserva desta versão.
CREATE FUNCTION canteiro.maintenance_order_effect() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE left_over NUMERIC;
BEGIN
    IF NEW.total IS DISTINCT FROM (SELECT SUM(i.amount) FROM canteiro.maintenance_order_items i
        WHERE (i.tenant_id,i.order_id,i.content,i.lot_id)=(NEW.tenant_id,NEW.order_id,NEW.content,NEW.lot_id)) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='O total da ordem não fecha com os serviços.';
    END IF;
    -- Uma revisão não reduz o que já foi reconhecido.
    IF EXISTS (SELECT 1 FROM canteiro.maintenance_consumptions x
        LEFT JOIN canteiro.maintenance_order_items i ON (i.tenant_id,i.order_id,i.content,i.code)=(x.tenant_id,x.order_id,NEW.content,x.code)
        WHERE (x.tenant_id,x.order_id)=(NEW.tenant_id,NEW.order_id)
        GROUP BY x.code,i.quantity,i.unit_price,i.sequence
        HAVING i.quantity IS NULL OR SUM(x.quantity)>i.quantity
            OR i.sequence IS DISTINCT FROM (SELECT o.sequence FROM canteiro.maintenance_order_items o
                WHERE (o.tenant_id,o.order_id,o.content,o.code)=(NEW.tenant_id,NEW.order_id,NEW.authorized,x.code))) THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='A revisão precisa conservar o preço e a quantidade já executados.';
    END IF;
    IF NEW.state IN ('submitted','issued') THEN
        SELECT b.available INTO left_over FROM canteiro.maintenance_lot_balance(NEW.tenant_id,NEW.lot_id) b;
        IF left_over<0 THEN
            RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='O saldo disponível do lote não cobre esta ordem. Reduza as quantidades ou escolha outro lote.';
        END IF;
        IF EXISTS (SELECT 1 FROM canteiro.maintenance_order_items i
            WHERE (i.tenant_id,i.order_id,i.content)=(NEW.tenant_id,NEW.order_id,NEW.content)
              AND canteiro.maintenance_quantity_available(i.tenant_id,i.lot_id,i.code)<0) THEN
            RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='A quantidade contratada de um serviço não cobre esta ordem.';
        END IF;
    END IF;
    RETURN NULL;
END $$;
CREATE TRIGGER maintenance_order_effect AFTER INSERT ON canteiro.maintenance_order_versions
    FOR EACH ROW EXECUTE FUNCTION canteiro.maintenance_order_effect();

-- O limite do lote também não pode ficar abaixo do que já foi comprometido.
CREATE FUNCTION canteiro.maintenance_limit_effect() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    IF (SELECT b.available FROM canteiro.maintenance_lot_balance(NEW.tenant_id,NEW.lot_id) b)<0 THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='O novo limite é menor que o valor já reservado e executado neste lote.';
    END IF;
    RETURN NULL;
END $$;
CREATE TRIGGER maintenance_limit_effect AFTER INSERT ON canteiro.maintenance_lot_versions
    FOR EACH ROW EXECUTE FUNCTION canteiro.maintenance_limit_effect();

-- Demanda com ordem ativa não é cancelada por fora dela.
CREATE FUNCTION canteiro.maintenance_request_with_order() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    IF NEW.state='cancelled' AND EXISTS (SELECT 1 FROM canteiro.maintenance_orders o
        WHERE (o.tenant_id,o.request_id)=(NEW.tenant_id,NEW.request_id) AND o.state<>'cancelled') THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Cancele a ordem deste pedido antes de cancelar a demanda.';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER maintenance_request_with_order BEFORE INSERT ON canteiro.maintenance_request_versions
    FOR EACH ROW EXECUTE FUNCTION canteiro.maintenance_request_with_order();
REVOKE ALL ON FUNCTION canteiro.maintenance_order_guard(), canteiro.maintenance_order_item_guard(),
    canteiro.maintenance_order_effect(), canteiro.maintenance_limit_effect(), canteiro.maintenance_request_with_order() FROM PUBLIC;
