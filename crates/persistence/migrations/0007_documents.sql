-- Issue 10: documentos privados, envios em quarentena, versões imutáveis e assinaturas
-- referenciando versão e hash exatos. Tudo isolado por empresa.

-- Ato próprio para anexar documentos, distinto de consultar e dos atos de decisão.
ALTER TABLE canteiro.access_grants DROP CONSTRAINT access_grants_actions_check;
ALTER TABLE canteiro.access_grants ADD CONSTRAINT access_grants_actions_check CHECK (
    cardinality(actions) BETWEEN 1 AND 12
    AND actions <@ ARRAY['view','edit_budget','review_budget','record_execution','review_measurement',
        'propose_change','approve_budget','approve_change','authorize_payment','record_payment',
        'technical_accept','attach_document']::TEXT[]);

-- Envio: existe antes do conteúdo. Nenhum documento ou versão nasce sem conteúdo verificado.
CREATE TABLE canteiro.document_uploads (
    tenant_id UUID NOT NULL REFERENCES canteiro.organizations(tenant_id),
    id UUID NOT NULL,
    scope_id UUID NOT NULL,
    document_id UUID,
    expected_document_version BIGINT CHECK (expected_document_version > 0),
    title TEXT CHECK (title IS NULL OR (char_length(btrim(title)) BETWEEN 2 AND 160 AND title !~ '[[:cntrl:]]')),
    category TEXT CHECK (category IS NULL OR category IN ('memorial','projeto','especificacao','contrato','fotografia','comprovante','outro')),
    description TEXT NOT NULL CHECK (char_length(btrim(description)) BETWEEN 2 AND 500),
    original_name TEXT NOT NULL CHECK (char_length(original_name) BETWEEN 1 AND 180 AND original_name !~ '[/\\[:cntrl:]]'),
    declared_size BIGINT NOT NULL CHECK (declared_size BETWEEN 1 AND 26214400),
    status TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open','receiving','quarantined','accepted','rejected','conflict','expired','abandoned')),
    receive_lease UUID,
    receive_until TIMESTAMPTZ,
    receive_attempts INTEGER NOT NULL DEFAULT 0 CHECK (receive_attempts BETWEEN 0 AND 20),
    received_size BIGINT CHECK (received_size BETWEEN 1 AND 26214400),
    sha256 BYTEA CHECK (sha256 IS NULL OR octet_length(sha256) = 32),
    media_type TEXT CHECK (media_type IS NULL OR media_type IN ('application/pdf','image/png','image/jpeg')),
    rejection TEXT CHECK (rejection IS NULL OR rejection IN ('format_mismatch','unsupported_format','forbidden_content',
        'active_content','encrypted','uninspectable','truncated','trailing_data','dimensions','too_large','empty',
        'malware','scan_unavailable','access_revoked','identical')),
    scanner TEXT CHECK (scanner IS NULL OR scanner ~ '^[a-z0-9_.-]{2,40}$'),
    scan_attempts INTEGER NOT NULL DEFAULT 0 CHECK (scan_attempts BETWEEN 0 AND 20),
    scan_lease UUID,
    scan_until TIMESTAMPTZ,
    scan_available_at TIMESTAMPTZ,
    version_id UUID,
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    expires_at TIMESTAMPTZ NOT NULL,
    finished_at TIMESTAMPTZ,
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, scope_id) REFERENCES canteiro.access_scopes(tenant_id, id),
    CHECK ((document_id IS NULL) = (expected_document_version IS NULL)),
    CHECK (document_id IS NOT NULL OR (title IS NOT NULL AND category IS NOT NULL)),
    CHECK ((receive_lease IS NULL) = (receive_until IS NULL)),
    CHECK ((receive_lease IS NOT NULL) = (status = 'receiving')),
    CHECK ((scan_lease IS NULL) = (scan_until IS NULL)),
    CHECK (status NOT IN ('quarantined','accepted','conflict') OR (sha256 IS NOT NULL AND received_size IS NOT NULL AND media_type IS NOT NULL)),
    CHECK ((status = 'quarantined') = (scan_available_at IS NOT NULL)),
    CHECK ((status = 'accepted') = (version_id IS NOT NULL)),
    CHECK ((status = 'rejected') = (rejection IS NOT NULL)),
    CHECK ((status IN ('accepted','rejected','expired','abandoned')) = (finished_at IS NOT NULL)),
    CHECK (expires_at > created_at)
);
CREATE INDEX document_uploads_scan_ready ON canteiro.document_uploads(scan_available_at) WHERE status = 'quarantined';
CREATE INDEX document_uploads_open ON canteiro.document_uploads(expires_at) WHERE status IN ('open','receiving');
CREATE INDEX document_uploads_author ON canteiro.document_uploads(tenant_id, created_by, created_at DESC);

CREATE TABLE canteiro.documents (
    tenant_id UUID NOT NULL REFERENCES canteiro.organizations(tenant_id),
    id UUID NOT NULL,
    scope_id UUID NOT NULL,
    title TEXT NOT NULL CHECK (char_length(btrim(title)) BETWEEN 2 AND 160 AND title !~ '[[:cntrl:]]'),
    category TEXT NOT NULL CHECK (category IN ('memorial','projeto','especificacao','contrato','fotografia','comprovante','outro')),
    current_version_id UUID NOT NULL,
    current_number INTEGER NOT NULL CHECK (current_number > 0),
    status TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active','withdrawn')),
    withdrawn_reason TEXT CHECK (withdrawn_reason IS NULL OR char_length(btrim(withdrawn_reason)) BETWEEN 3 AND 500),
    version BIGINT NOT NULL DEFAULT 1 CHECK (version > 0),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, scope_id) REFERENCES canteiro.access_scopes(tenant_id, id),
    CHECK ((status = 'withdrawn') = (withdrawn_reason IS NOT NULL))
);
CREATE INDEX documents_scope ON canteiro.documents(tenant_id, scope_id, updated_at DESC, id);

CREATE TABLE canteiro.document_versions (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    document_id UUID NOT NULL,
    number INTEGER NOT NULL CHECK (number > 0),
    upload_id UUID NOT NULL,
    sha256 BYTEA NOT NULL CHECK (octet_length(sha256) = 32),
    size_bytes BIGINT NOT NULL CHECK (size_bytes BETWEEN 1 AND 26214400),
    media_type TEXT NOT NULL CHECK (media_type IN ('application/pdf','image/png','image/jpeg')),
    original_name TEXT NOT NULL CHECK (char_length(original_name) BETWEEN 1 AND 180 AND original_name !~ '[/\\[:cntrl:]]'),
    description TEXT NOT NULL CHECK (char_length(btrim(description)) BETWEEN 2 AND 500),
    storage_key TEXT NOT NULL CHECK (storage_key ~ '^objects/[0-9a-f-]{36}/[0-9a-f]{64}$'),
    scanner TEXT NOT NULL CHECK (scanner ~ '^[a-z0-9_.-]{2,40}$'),
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    received_at TIMESTAMPTZ NOT NULL,
    accepted_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    UNIQUE (tenant_id, document_id, number),
    UNIQUE (tenant_id, upload_id),
    UNIQUE (tenant_id, document_id, id, sha256),
    FOREIGN KEY (tenant_id, document_id) REFERENCES canteiro.documents(tenant_id, id),
    FOREIGN KEY (tenant_id, upload_id) REFERENCES canteiro.document_uploads(tenant_id, id)
);
-- O documento nasce na mesma transação da primeira versão.
ALTER TABLE canteiro.documents ADD CONSTRAINT documents_current_version_fk
    FOREIGN KEY (tenant_id, current_version_id) REFERENCES canteiro.document_versions(tenant_id, id)
    DEFERRABLE INITIALLY DEFERRED;

-- Assinatura externa: referencia documento, versão e hash exatos. Não é aprovação interna.
CREATE TABLE canteiro.document_signatures (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    document_id UUID NOT NULL,
    version_id UUID NOT NULL,
    version_sha256 BYTEA NOT NULL CHECK (octet_length(version_sha256) = 32),
    kind TEXT NOT NULL CHECK (kind IN ('external_electronic','digitized_handwritten')),
    signer_name TEXT NOT NULL CHECK (char_length(btrim(signer_name)) BETWEEN 2 AND 160 AND signer_name !~ '[[:cntrl:]]'),
    signer_role TEXT NOT NULL CHECK (char_length(btrim(signer_role)) BETWEEN 2 AND 120 AND signer_role !~ '[[:cntrl:]]'),
    signed_at TIMESTAMPTZ NOT NULL,
    verification TEXT NOT NULL DEFAULT 'not_verified' CHECK (verification IN ('not_verified')),
    recorded_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, document_id, version_id, version_sha256)
        REFERENCES canteiro.document_versions(tenant_id, document_id, id, sha256),
    CHECK (signed_at <= recorded_at + interval '5 minutes')
);
CREATE INDEX document_signatures_document ON canteiro.document_signatures(tenant_id, document_id, version_id);

-- Isolamento por empresa. Autor do envio e da assinatura é sempre o ator da transação.
ALTER TABLE canteiro.document_uploads ENABLE ROW LEVEL SECURITY;
ALTER TABLE canteiro.document_uploads FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON canteiro.document_uploads
    USING (tenant_id = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID)
    WITH CHECK (tenant_id = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID);
CREATE POLICY author_insert ON canteiro.document_uploads AS RESTRICTIVE FOR INSERT
    WITH CHECK (created_by = NULLIF(current_setting('canteiro.actor_id', true), '')::UUID);
CREATE POLICY owner_maintenance ON canteiro.document_uploads
    USING (canteiro.owner_context()) WITH CHECK (canteiro.owner_context());
ALTER TABLE canteiro.documents ENABLE ROW LEVEL SECURITY;
ALTER TABLE canteiro.documents FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON canteiro.documents
    USING (tenant_id = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID)
    WITH CHECK (tenant_id = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID);
ALTER TABLE canteiro.document_versions ENABLE ROW LEVEL SECURITY;
ALTER TABLE canteiro.document_versions FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON canteiro.document_versions
    USING (tenant_id = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID)
    WITH CHECK (tenant_id = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID);
ALTER TABLE canteiro.document_signatures ENABLE ROW LEVEL SECURITY;
ALTER TABLE canteiro.document_signatures FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON canteiro.document_signatures
    USING (tenant_id = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID)
    WITH CHECK (tenant_id = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID
        AND recorded_by = NULLIF(current_setting('canteiro.actor_id', true), '')::UUID);

-- Versões e assinaturas são definitivas, inclusive para o proprietário do esquema.
CREATE FUNCTION canteiro.reject_document_change() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Versões e assinaturas de documentos são permanentes.';
END $$;
REVOKE ALL ON FUNCTION canteiro.reject_document_change() FROM PUBLIC;
CREATE TRIGGER document_versions_immutable BEFORE UPDATE OR DELETE ON canteiro.document_versions
    FOR EACH ROW EXECUTE FUNCTION canteiro.reject_document_change();
CREATE TRIGGER document_versions_no_truncate BEFORE TRUNCATE ON canteiro.document_versions
    FOR EACH STATEMENT EXECUTE FUNCTION canteiro.reject_document_change();
CREATE TRIGGER document_signatures_immutable BEFORE UPDATE OR DELETE ON canteiro.document_signatures
    FOR EACH ROW EXECUTE FUNCTION canteiro.reject_document_change();
CREATE TRIGGER document_signatures_no_truncate BEFORE TRUNCATE ON canteiro.document_signatures
    FOR EACH STATEMENT EXECUTE FUNCTION canteiro.reject_document_change();
CREATE TRIGGER documents_no_truncate BEFORE TRUNCATE ON canteiro.documents
    FOR EACH STATEMENT EXECUTE FUNCTION canteiro.reject_document_change();
CREATE TRIGGER document_uploads_no_truncate BEFORE TRUNCATE ON canteiro.document_uploads
    FOR EACH STATEMENT EXECUTE FUNCTION canteiro.reject_document_change();

-- Uma versão só nasce do envio verificado com o mesmo conteúdo, autor e referência,
-- com numeração sequencial sem lacunas.
CREATE FUNCTION canteiro.document_version_matches_upload() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE u canteiro.document_uploads; d canteiro.documents; last_number INTEGER;
BEGIN
    SELECT * INTO u FROM canteiro.document_uploads WHERE tenant_id = NEW.tenant_id AND id = NEW.upload_id;
    SELECT * INTO d FROM canteiro.documents WHERE tenant_id = NEW.tenant_id AND id = NEW.document_id;
    SELECT max(number) INTO last_number FROM canteiro.document_versions
        WHERE tenant_id = NEW.tenant_id AND document_id = NEW.document_id;
    IF u.id IS NULL OR d.id IS NULL OR u.status NOT IN ('receiving','quarantined','conflict')
       OR u.sha256 IS DISTINCT FROM NEW.sha256 OR u.received_size IS DISTINCT FROM NEW.size_bytes
       OR u.media_type IS DISTINCT FROM NEW.media_type OR u.created_by IS DISTINCT FROM NEW.created_by
       OR u.original_name IS DISTINCT FROM NEW.original_name OR u.description IS DISTINCT FROM NEW.description
       OR u.scope_id IS DISTINCT FROM d.scope_id
       OR (u.document_id IS NOT NULL AND u.document_id IS DISTINCT FROM NEW.document_id)
       OR NEW.number IS DISTINCT FROM coalesce(last_number, 0) + 1
       OR (NEW.number = 1 AND d.created_by IS DISTINCT FROM NEW.created_by)
       OR NEW.storage_key IS DISTINCT FROM 'objects/' || NEW.tenant_id::text || '/' || encode(NEW.sha256, 'hex') THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A versão precisa corresponder ao envio verificado.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.document_version_matches_upload() FROM PUBLIC;
CREATE TRIGGER document_version_matches_upload BEFORE INSERT ON canteiro.document_versions
    FOR EACH ROW EXECUTE FUNCTION canteiro.document_version_matches_upload();

-- Documento: sem remoção; referência e autoria permanentes; versão do registro +1;
-- versão ativa só avança para a próxima; retirada é definitiva.
CREATE FUNCTION canteiro.protect_document() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    IF TG_OP = 'DELETE' THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Documentos não são removidos; registre a retirada com motivo.';
    END IF;
    IF NEW.tenant_id IS DISTINCT FROM OLD.tenant_id OR NEW.id IS DISTINCT FROM OLD.id
       OR NEW.scope_id IS DISTINCT FROM OLD.scope_id OR NEW.created_by IS DISTINCT FROM OLD.created_by
       OR NEW.created_at IS DISTINCT FROM OLD.created_at OR OLD.status = 'withdrawn'
       OR NEW.version IS DISTINCT FROM OLD.version + 1
       OR NEW.current_number NOT IN (OLD.current_number, OLD.current_number + 1)
       OR (NEW.current_number = OLD.current_number AND NEW.current_version_id IS DISTINCT FROM OLD.current_version_id)
       OR (NEW.current_number <> OLD.current_number AND NOT EXISTS (SELECT 1 FROM canteiro.document_versions v
            WHERE v.tenant_id = NEW.tenant_id AND v.id = NEW.current_version_id
              AND v.document_id = NEW.id AND v.number = NEW.current_number)) THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Alteração de documento fora das regras de versão.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.protect_document() FROM PUBLIC;
CREATE TRIGGER protect_document BEFORE UPDATE OR DELETE ON canteiro.documents
    FOR EACH ROW EXECUTE FUNCTION canteiro.protect_document();

-- Envio: sem remoção; dados declarados permanentes; conteúdo registrado uma única vez;
-- transições de situação restritas; estados finais não mudam.
CREATE FUNCTION canteiro.protect_document_upload() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    IF TG_OP = 'DELETE' THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Envios de documentos não são removidos.';
    END IF;
    IF NEW.tenant_id IS DISTINCT FROM OLD.tenant_id OR NEW.id IS DISTINCT FROM OLD.id
       OR NEW.scope_id IS DISTINCT FROM OLD.scope_id OR NEW.document_id IS DISTINCT FROM OLD.document_id
       OR NEW.title IS DISTINCT FROM OLD.title OR NEW.category IS DISTINCT FROM OLD.category
       OR NEW.description IS DISTINCT FROM OLD.description OR NEW.original_name IS DISTINCT FROM OLD.original_name
       OR NEW.declared_size IS DISTINCT FROM OLD.declared_size OR NEW.created_by IS DISTINCT FROM OLD.created_by
       OR NEW.created_at IS DISTINCT FROM OLD.created_at OR NEW.expires_at IS DISTINCT FROM OLD.expires_at
       OR (OLD.sha256 IS NOT NULL AND NEW.sha256 IS DISTINCT FROM OLD.sha256)
       OR (OLD.received_size IS NOT NULL AND NEW.received_size IS DISTINCT FROM OLD.received_size)
       OR (OLD.media_type IS NOT NULL AND NEW.media_type IS DISTINCT FROM OLD.media_type)
       OR (NEW.expected_document_version IS DISTINCT FROM OLD.expected_document_version AND OLD.status <> 'conflict')
       OR OLD.status IN ('accepted','rejected','expired','abandoned')
       OR NOT ((OLD.status = 'open' AND NEW.status IN ('open','receiving','expired','abandoned'))
            OR (OLD.status = 'receiving' AND NEW.status IN ('open','receiving','quarantined','accepted','rejected','conflict','expired'))
            OR (OLD.status = 'quarantined' AND NEW.status IN ('quarantined','accepted','rejected','conflict'))
            OR (OLD.status = 'conflict' AND NEW.status IN ('conflict','accepted','rejected','abandoned'))) THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Transição de envio de documento não permitida.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.protect_document_upload() FROM PUBLIC;
CREATE TRIGGER protect_document_upload BEFORE UPDATE OR DELETE ON canteiro.document_uploads
    FOR EACH ROW EXECUTE FUNCTION canteiro.protect_document_upload();

-- Fila de verificação: somente identificadores atravessam empresas.
CREATE FUNCTION canteiro.document_scans_ready(maximum INTEGER) RETURNS TABLE(tenant_id UUID, id UUID)
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT u.tenant_id, u.id FROM canteiro.document_uploads u
    WHERE u.status = 'quarantined' AND u.scan_available_at <= clock_timestamp()
      AND (u.scan_until IS NULL OR u.scan_until <= clock_timestamp())
    ORDER BY u.scan_available_at, u.created_at, u.id
    LIMIT least(greatest(maximum, 1), 100)
$$;
REVOKE ALL ON FUNCTION canteiro.document_scans_ready(INTEGER) FROM PUBLIC;

-- Envios sem conteúdo dentro do prazo deixam de aceitar arquivo.
CREATE FUNCTION canteiro.document_uploads_expire(maximum INTEGER) RETURNS BIGINT
    LANGUAGE sql SECURITY DEFINER SET search_path = pg_catalog AS $$
    WITH due AS (
        SELECT tenant_id, id FROM canteiro.document_uploads
        WHERE status IN ('open','receiving') AND expires_at <= clock_timestamp()
          AND (receive_until IS NULL OR receive_until <= clock_timestamp())
        ORDER BY expires_at LIMIT least(greatest(maximum, 1), 1000)
        FOR UPDATE SKIP LOCKED
    ), expired AS (
        UPDATE canteiro.document_uploads u SET status = 'expired', receive_lease = NULL,
            receive_until = NULL, finished_at = clock_timestamp()
        FROM due WHERE u.tenant_id = due.tenant_id AND u.id = due.id
        RETURNING 1
    )
    SELECT count(*) FROM expired
$$;
REVOKE ALL ON FUNCTION canteiro.document_uploads_expire(INTEGER) FROM PUBLIC;

REVOKE ALL ON canteiro.document_uploads, canteiro.documents, canteiro.document_versions,
    canteiro.document_signatures FROM PUBLIC;
