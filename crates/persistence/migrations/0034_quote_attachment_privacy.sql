-- O anexo comercial permanece privado mesmo se a pasta original for compartilhada depois.
CREATE TABLE canteiro.quote_attachment_privacy (
    tenant_id UUID NOT NULL,
    document_id UUID NOT NULL,
    owner_id UUID NOT NULL,
    registered_version BIGINT NOT NULL CHECK (registered_version>0),
    registered_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,document_id),
    FOREIGN KEY (tenant_id,document_id,registered_version)
        REFERENCES canteiro.document_versions(tenant_id,document_id,version),
    FOREIGN KEY (tenant_id,owner_id) REFERENCES canteiro.organization_members(tenant_id,user_id)
);
ALTER TABLE canteiro.quote_attachment_privacy ENABLE ROW LEVEL SECURITY;
ALTER TABLE canteiro.quote_attachment_privacy FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON canteiro.quote_attachment_privacy
    USING (tenant_id=NULLIF(current_setting('canteiro.tenant_id',true),'')::UUID)
    WITH CHECK (tenant_id=NULLIF(current_setting('canteiro.tenant_id',true),'')::UUID);
CREATE TRIGGER quote_attachment_immutable BEFORE UPDATE OR DELETE OR TRUNCATE
    ON canteiro.quote_attachment_privacy FOR EACH STATEMENT EXECUTE FUNCTION canteiro.reject_history_rewrite();
REVOKE ALL ON canteiro.quote_attachment_privacy FROM PUBLIC;

CREATE FUNCTION canteiro.quote_attachment_visible(tenant UUID, doc UUID)
RETURNS BOOLEAN LANGUAGE sql STABLE SET search_path=pg_catalog,pg_temp AS $$
    SELECT NOT EXISTS (
        SELECT 1 FROM canteiro.quote_attachment_privacy p
        WHERE (p.tenant_id,p.document_id)=(tenant,doc)
          AND p.owner_id IS DISTINCT FROM NULLIF(current_setting('canteiro.actor_id',true),'')::UUID
    )
$$;
REVOKE ALL ON FUNCTION canteiro.quote_attachment_visible(UUID,UUID) FROM PUBLIC;

-- A permissão temporária de leitura vale para uma única versão e só dentro
-- da função SECURITY DEFINER abaixo. Definir a configuração no papel comum
-- não amplia privilégios, pois ele não é o dono dos objetos de migração.
CREATE FUNCTION canteiro.quote_attachment_buyer_readable(tenant UUID, doc UUID, ver BIGINT)
RETURNS BOOLEAN LANGUAGE sql STABLE SET search_path=pg_catalog,pg_temp AS $$
    SELECT current_user = pg_get_userbyid((SELECT relowner FROM pg_class
              WHERE oid='canteiro.quote_attachment_privacy'::regclass))
       AND split_part(current_setting('canteiro.quote_attachment_read',true),':',1)=tenant::TEXT
       AND split_part(current_setting('canteiro.quote_attachment_read',true),':',2)=doc::TEXT
       AND (ver IS NULL OR split_part(current_setting('canteiro.quote_attachment_read',true),':',3)=ver::TEXT)
$$;
REVOKE ALL ON FUNCTION canteiro.quote_attachment_buyer_readable(UUID,UUID,BIGINT) FROM PUBLIC;

CREATE POLICY quote_attachment_private ON canteiro.documents AS RESTRICTIVE FOR SELECT
    USING (canteiro.quote_attachment_visible(tenant_id,id)
        OR canteiro.quote_attachment_buyer_readable(tenant_id,id,NULL));
CREATE POLICY quote_attachment_private_update ON canteiro.documents AS RESTRICTIVE FOR UPDATE
    USING (canteiro.quote_attachment_visible(tenant_id,id))
    WITH CHECK (canteiro.quote_attachment_visible(tenant_id,id));
CREATE POLICY quote_attachment_private ON canteiro.document_versions AS RESTRICTIVE FOR SELECT
    USING (canteiro.quote_attachment_visible(tenant_id,document_id)
        OR canteiro.quote_attachment_buyer_readable(tenant_id,document_id,version));
CREATE POLICY quote_attachment_private_insert ON canteiro.document_versions AS RESTRICTIVE FOR INSERT
    WITH CHECK (canteiro.quote_attachment_visible(tenant_id,document_id));

DO $$ DECLARE table_name TEXT; BEGIN
    FOREACH table_name IN ARRAY ARRAY['document_signatures','document_download_tickets','document_history'] LOOP
        EXECUTE format('CREATE POLICY quote_attachment_private ON canteiro.%I AS RESTRICTIVE FOR SELECT
            USING (canteiro.quote_attachment_visible(tenant_id,document_id))',table_name);
        EXECUTE format('CREATE POLICY quote_attachment_private_insert ON canteiro.%I AS RESTRICTIVE FOR INSERT
            WITH CHECK (canteiro.quote_attachment_visible(tenant_id,document_id))',table_name);
    END LOOP;
END $$;
CREATE POLICY quote_attachment_private ON canteiro.document_uploads AS RESTRICTIVE
    USING (canteiro.quote_attachment_visible(tenant_id,target_document)
       AND canteiro.quote_attachment_visible(tenant_id,result_document))
    WITH CHECK (canteiro.quote_attachment_visible(tenant_id,target_document)
       AND canteiro.quote_attachment_visible(tenant_id,result_document));

CREATE FUNCTION canteiro.protect_quote_attachment(tenant UUID, doc UUID, ver BIGINT, owner UUID)
RETURNS BOOLEAN LANGUAGE plpgsql SECURITY DEFINER
SET search_path=pg_catalog,pg_temp SET row_security=on AS $$
BEGIN
    IF tenant IS DISTINCT FROM NULLIF(current_setting('canteiro.tenant_id',true),'')::UUID
        OR owner IS NULL
        OR owner IS DISTINCT FROM NULLIF(current_setting('canteiro.actor_id',true),'')::UUID THEN
        RETURN FALSE;
    END IF;
    -- Não apropriar o histórico de um documento compartilhado criado por terceiro.
    PERFORM 1 FROM canteiro.documents d
    JOIN canteiro.document_versions v ON (v.tenant_id,v.document_id)=(d.tenant_id,d.id)
    WHERE (d.tenant_id,d.id,v.version)=(tenant,doc,ver)
      AND d.created_by=owner AND v.created_by=owner FOR UPDATE OF d;
    IF NOT FOUND THEN
        RETURN FALSE;
    END IF;
    INSERT INTO canteiro.quote_attachment_privacy(tenant_id,document_id,owner_id,registered_version)
        VALUES (tenant,doc,owner,ver) ON CONFLICT DO NOTHING;
    RETURN EXISTS (SELECT 1 FROM canteiro.quote_attachment_privacy p
                   WHERE (p.tenant_id,p.document_id,p.owner_id)=(tenant,doc,owner));
END $$;
REVOKE ALL ON FUNCTION canteiro.protect_quote_attachment(UUID,UUID,BIGINT,UUID) FROM PUBLIC;

CREATE FUNCTION canteiro.read_quote_attachment_for_buyer(tenant UUID, scope UUID, quote UUID, doc UUID, ver BIGINT)
RETURNS TABLE(document_id UUID,scope_id UUID,version BIGINT,active_version BIGINT,sha256 TEXT,
              content BYTEA,content_type TEXT,file_name TEXT,description TEXT,category TEXT,
              created_by UUID,created_at TIMESTAMPTZ)
LANGUAGE plpgsql SECURITY DEFINER
SET search_path=pg_catalog,pg_temp SET row_security=on AS $$
DECLARE actor UUID := NULLIF(current_setting('canteiro.actor_id',true),'')::UUID;
DECLARE author UUID;
DECLARE checked_at TIMESTAMPTZ := clock_timestamp();
DECLARE previous_read TEXT := COALESCE(current_setting('canteiro.quote_attachment_read',true),'');
BEGIN
    IF actor IS NULL OR tenant IS DISTINCT FROM NULLIF(current_setting('canteiro.tenant_id',true),'')::UUID THEN
        RETURN;
    END IF;
    -- A aplicação revalida a sessão e a política completa de delegação. A
    -- consulta exige também vínculo de equipe ativo no escopo exato no banco.
    IF NOT EXISTS (
        SELECT 1 FROM canteiro.access_grants g
        JOIN canteiro.organization_members m ON (m.tenant_id,m.user_id)=(g.tenant_id,g.user_id)
        LEFT JOIN canteiro.access_grants source ON (source.tenant_id,source.id)=(g.tenant_id,g.source_grant_id)
        LEFT JOIN canteiro.organization_members holder
          ON (holder.tenant_id,holder.user_id)=(source.tenant_id,source.user_id)
        WHERE (g.tenant_id,g.scope_id,g.user_id)=(tenant,scope,actor)
          AND g.role IN ('manager','budgeter','approver','inspector','technical_responsible','finance')
          AND 'view'=ANY(g.actions) AND g.revoked_at IS NULL
          AND g.valid_from<=checked_at AND (g.valid_until IS NULL OR g.valid_until>checked_at)
          AND m.active AND (m.valid_until IS NULL OR m.valid_until>checked_at)
          AND (g.source_grant_id IS NULL OR (
              source.scope_id=g.scope_id AND source.source_grant_id IS NULL
              AND 'view'=ANY(source.actions) AND source.revoked_at IS NULL
              AND source.valid_from<=checked_at AND (source.valid_until IS NULL OR source.valid_until>checked_at)
              AND holder.active AND (holder.valid_until IS NULL OR holder.valid_until>checked_at)
          ))
    ) THEN
        RETURN;
    END IF;
    -- Cada anexo precisa pertencer à versão vigente desta cotação e ao autor.
    SELECT privacy.owner_id INTO author
    FROM canteiro.commercial_records r
    JOIN canteiro.commercial_versions q
      ON (q.tenant_id,q.kind,q.scope_id,q.id,q.version)=(r.tenant_id,r.kind,r.scope_id,r.id,r.current_version)
    JOIN canteiro.quote_attachment_privacy privacy ON (privacy.tenant_id,privacy.document_id)=(r.tenant_id,doc)
    WHERE (r.tenant_id,r.kind,r.scope_id,r.id)=(tenant,'quote',scope,quote)
      AND actor<>privacy.owner_id
      AND NOT EXISTS (SELECT 1 FROM jsonb_array_elements(q.payload->'request'->'invitations') i(data)
                      WHERE i.data->>'actor_id'=actor::TEXT)
      AND EXISTS (
          SELECT 1 FROM jsonb_array_elements(q.payload->'proposals') p(data)
          CROSS JOIN LATERAL jsonb_array_elements(p.data->'terms'->'attachments') a(data)
          WHERE p.data->'supplier'->>'actor_id'=privacy.owner_id::TEXT
            AND a.data->>'document_id'=doc::TEXT AND a.data->>'version'=ver::TEXT
      );
    IF NOT FOUND THEN
        RETURN;
    END IF;
    BEGIN
        PERFORM set_config('canteiro.quote_attachment_read',format('%s:%s:%s',tenant,doc,ver),true);
        RETURN QUERY SELECT v.document_id,d.scope_id,v.version,d.active_version,v.sha256,v.content,
            v.content_type,v.file_name,v.description,v.category,v.created_by,v.created_at
            FROM canteiro.document_versions v
            JOIN canteiro.documents d ON (d.tenant_id,d.id)=(v.tenant_id,v.document_id)
            WHERE (v.tenant_id,v.document_id,v.version,v.created_by)=(tenant,doc,ver,author);
        PERFORM set_config('canteiro.quote_attachment_read',previous_read,true);
    EXCEPTION WHEN OTHERS THEN
        PERFORM set_config('canteiro.quote_attachment_read',previous_read,true);
        RAISE;
    END;
END $$;
REVOKE ALL ON FUNCTION canteiro.read_quote_attachment_for_buyer(UUID,UUID,UUID,UUID,BIGINT) FROM PUBLIC;
