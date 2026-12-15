-- Revisão da issue 10: integridade entre documento, versão ativa e envio garantida pelo
-- banco; título e categoria permanentes (decisão D5); arquivo em quarentena identificado
-- pela transferência que o entregou.

-- A conferência das chaves novas sobre os dados existentes roda como proprietário; com
-- RLS forçada ela não enxergaria as linhas das empresas e seria vazia ou acusaria falta.
-- A força é retirada só dentro desta migração, que roda em transação, e volta em seguida.
ALTER TABLE canteiro.documents NO FORCE ROW LEVEL SECURITY;
ALTER TABLE canteiro.document_versions NO FORCE ROW LEVEL SECURITY;
ALTER TABLE canteiro.document_uploads NO FORCE ROW LEVEL SECURITY;

-- A versão ativa pertence ao próprio documento e tem o número registrado nele.
ALTER TABLE canteiro.document_versions
    ADD CONSTRAINT document_versions_document_number_key UNIQUE (tenant_id, document_id, id, number),
    ADD CONSTRAINT document_versions_upload_key UNIQUE (tenant_id, id, upload_id);
ALTER TABLE canteiro.documents DROP CONSTRAINT documents_current_version_fk;
ALTER TABLE canteiro.documents ADD CONSTRAINT documents_current_version_fk
    FOREIGN KEY (tenant_id, id, current_version_id, current_number)
    REFERENCES canteiro.document_versions(tenant_id, document_id, id, number)
    DEFERRABLE INITIALLY DEFERRED;

-- Envio aceito aponta para a versão criada a partir dele.
ALTER TABLE canteiro.document_uploads ADD CONSTRAINT document_uploads_version_fk
    FOREIGN KEY (tenant_id, version_id, id)
    REFERENCES canteiro.document_versions(tenant_id, id, upload_id);

ALTER TABLE canteiro.documents FORCE ROW LEVEL SECURITY;
ALTER TABLE canteiro.document_versions FORCE ROW LEVEL SECURITY;
ALTER TABLE canteiro.document_uploads FORCE ROW LEVEL SECURITY;

-- Transferência cujo arquivo ficou guardado. Envios anteriores a esta migração ficam
-- sem valor e usam o caminho antigo da quarentena.
ALTER TABLE canteiro.document_uploads ADD COLUMN content_lease UUID;
ALTER TABLE canteiro.document_uploads ADD CONSTRAINT document_uploads_content_lease_check
    CHECK (content_lease IS NULL OR sha256 IS NOT NULL);

-- Documento nasce ativo, na versão 1 do registro e com a versão 1 como ativa.
CREATE FUNCTION canteiro.document_insert_rules() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    IF NEW.current_number IS DISTINCT FROM 1 OR NEW.version IS DISTINCT FROM 1
       OR NEW.status IS DISTINCT FROM 'active' OR NEW.withdrawn_reason IS NOT NULL THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Documento novo nasce ativo, com a primeira versão.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.document_insert_rules() FROM PUBLIC;
CREATE TRIGGER document_insert_rules BEFORE INSERT ON canteiro.documents
    FOR EACH ROW EXECUTE FUNCTION canteiro.document_insert_rules();

-- Envio de criação só produz a versão 1; envio de substituição só produz versão seguinte
-- do documento indicado nele.
CREATE OR REPLACE FUNCTION canteiro.document_version_matches_upload() RETURNS trigger LANGUAGE plpgsql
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
       OR (u.document_id IS NULL) IS DISTINCT FROM (NEW.number = 1)
       OR (u.document_id IS NOT NULL AND u.document_id IS DISTINCT FROM NEW.document_id)
       OR NEW.number IS DISTINCT FROM coalesce(last_number, 0) + 1
       OR (NEW.number = 1 AND d.created_by IS DISTINCT FROM NEW.created_by)
       OR NEW.storage_key IS DISTINCT FROM 'objects/' || NEW.tenant_id::text || '/' || encode(NEW.sha256, 'hex') THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A versão precisa corresponder ao envio verificado.';
    END IF;
    RETURN NEW;
END $$;

-- Título e categoria também são permanentes nesta etapa (decisão D5).
CREATE OR REPLACE FUNCTION canteiro.protect_document() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    IF TG_OP = 'DELETE' THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Documentos não são removidos; registre a retirada com motivo.';
    END IF;
    IF NEW.tenant_id IS DISTINCT FROM OLD.tenant_id OR NEW.id IS DISTINCT FROM OLD.id
       OR NEW.scope_id IS DISTINCT FROM OLD.scope_id OR NEW.created_by IS DISTINCT FROM OLD.created_by
       OR NEW.created_at IS DISTINCT FROM OLD.created_at OR OLD.status = 'withdrawn'
       OR NEW.title IS DISTINCT FROM OLD.title OR NEW.category IS DISTINCT FROM OLD.category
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

-- A transferência dona do conteúdo é registrada uma única vez.
CREATE OR REPLACE FUNCTION canteiro.protect_document_upload() RETURNS trigger LANGUAGE plpgsql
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
       OR (OLD.content_lease IS NOT NULL AND NEW.content_lease IS DISTINCT FROM OLD.content_lease)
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
