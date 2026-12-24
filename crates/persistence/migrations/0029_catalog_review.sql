-- Correção da revisão independente da issue 16 (decisão 0014, itens R1 a R9).
-- Nenhuma regra vem do SICOP ou de norma.
--
-- O banco passa a garantir, também contra SQL direto do papel de execução:
-- - R1: a importação criada por "conferir de novo" guarda a importação de origem e herda
--   quem enviou o arquivo; quem enviou o arquivo, ou qualquer importação da edição com o
--   mesmo arquivo, não disponibiliza;
-- - R2: mensagens de problema por linha têm tamanho limitado (cada uma e o conjunto);
-- - R3: edição disponibilizada exige a importação marcada disponibilizada na mesma
--   transação (restrição adiada), e importação usada por edição disponibilizada não é
--   descartada; a regra de unidade e categoria parte das edições disponibilizadas;
-- - R4: a edição guarda, ao ser disponibilizada, a origem e a licença vigentes;
-- - R5: competência posterior ao mês corrente de São Paulo é recusada;
-- - R6: quem só consulta não lê importações nem linhas que não sejam de edição
--   disponibilizada;
-- - R7: quem alterou o catálogo depois da criação da edição não a disponibiliza.

-- R1: origem e autor do arquivo.
ALTER TABLE canteiro.catalog_imports
    ADD COLUMN source_import_id UUID,
    ADD COLUMN file_uploaded_by UUID REFERENCES canteiro_auth.users(id);
ALTER TABLE canteiro.catalog_imports
    ADD FOREIGN KEY (tenant_id, source_import_id) REFERENCES canteiro.catalog_imports(tenant_id, id);

-- R4: origem e licença congeladas na edição disponibilizada.
ALTER TABLE canteiro.catalog_editions
    ADD COLUMN published_source_name TEXT,
    ADD COLUMN published_license_kind TEXT CHECK (published_license_kind IS NULL OR published_license_kind IN ('own','public_reference','licensed')),
    ADD COLUMN published_license_holder TEXT,
    ADD COLUMN published_license_reference TEXT,
    ADD COLUMN published_license_url TEXT,
    ADD COLUMN published_license_accessed_on DATE,
    ADD COLUMN published_license_valid_until DATE;

-- Cópia dos dados existentes com a segurança por linha e os gatilhos desligados só
-- durante a cópia, como na 0013. O autor do arquivo de uma importação é quem enviou
-- primeiro o mesmo arquivo na mesma edição (as importações de "conferir de novo" da 0026
-- não guardavam a origem). A origem e a licença das edições já disponibilizadas são as
-- do catálogo no momento desta migração; antes disso não ficaram registradas.
ALTER TABLE canteiro.catalog_imports NO FORCE ROW LEVEL SECURITY;
ALTER TABLE canteiro.catalog_editions NO FORCE ROW LEVEL SECURITY;
ALTER TABLE canteiro.cost_catalogs NO FORCE ROW LEVEL SECURITY;
ALTER TABLE canteiro.catalog_imports DISABLE TRIGGER catalog_imports_guard;
ALTER TABLE canteiro.catalog_editions DISABLE TRIGGER catalog_editions_guard;
UPDATE canteiro.catalog_imports i SET file_uploaded_by = (
    SELECT o.created_by FROM canteiro.catalog_imports o
    WHERE o.tenant_id = i.tenant_id AND o.edition_id = i.edition_id AND o.file_sha256 = i.file_sha256
    ORDER BY o.created_at, o.id LIMIT 1);
UPDATE canteiro.catalog_editions e SET published_source_name = c.source_name,
    published_license_kind = c.license_kind, published_license_holder = c.license_holder,
    published_license_reference = c.license_reference, published_license_url = c.license_url,
    published_license_accessed_on = c.license_accessed_on, published_license_valid_until = c.license_valid_until
FROM canteiro.cost_catalogs c
WHERE e.status = 'published' AND c.tenant_id = e.tenant_id AND c.id = e.catalog_id;
ALTER TABLE canteiro.catalog_editions ENABLE TRIGGER catalog_editions_guard;
ALTER TABLE canteiro.catalog_imports ENABLE TRIGGER catalog_imports_guard;
ALTER TABLE canteiro.cost_catalogs FORCE ROW LEVEL SECURITY;
ALTER TABLE canteiro.catalog_editions FORCE ROW LEVEL SECURITY;
ALTER TABLE canteiro.catalog_imports FORCE ROW LEVEL SECURITY;

ALTER TABLE canteiro.catalog_imports ALTER COLUMN file_uploaded_by SET NOT NULL;
ALTER TABLE canteiro.catalog_editions ADD CONSTRAINT catalog_editions_published_origin
    CHECK ((status = 'published') = (published_source_name IS NOT NULL AND published_license_kind IS NOT NULL));
CREATE INDEX catalog_editions_published_import ON canteiro.catalog_editions(tenant_id, published_import_id)
    WHERE published_import_id IS NOT NULL;
CREATE INDEX catalog_imports_file ON canteiro.catalog_imports(tenant_id, edition_id, file_sha256);

-- R2: cada mensagem com 1 a 500 caracteres e o conjunto da linha com até 4.000.
CREATE FUNCTION canteiro.catalog_problems_fit(problems TEXT[]) RETURNS boolean LANGUAGE sql IMMUTABLE
    SET search_path = pg_catalog AS $$
    SELECT coalesce(bool_and(char_length(p) BETWEEN 1 AND 500), true)
        AND coalesce(sum(char_length(p)), 0) <= 4000
    FROM unnest(problems) AS p
$$;
REVOKE ALL ON FUNCTION canteiro.catalog_problems_fit(TEXT[]) FROM PUBLIC;
ALTER TABLE canteiro.catalog_import_rows ADD CONSTRAINT catalog_import_rows_problems_size
    CHECK (canteiro.catalog_problems_fit(problems));

-- R6: importações e linhas fora de edição disponibilizada só para quem prepara ou revisa.
CREATE FUNCTION canteiro.catalog_preparer() RETURNS boolean LANGUAGE sql STABLE
    SET search_path = pg_catalog AS $$
    SELECT canteiro.actor_has('catalog_manage') OR canteiro.actor_has('catalog_review')
$$;
REVOKE ALL ON FUNCTION canteiro.catalog_preparer() FROM PUBLIC;
CREATE POLICY catalog_import_read ON canteiro.catalog_imports AS RESTRICTIVE FOR SELECT
    USING (canteiro.catalog_preparer());
CREATE POLICY catalog_row_read ON canteiro.catalog_import_rows AS RESTRICTIVE FOR SELECT
    USING (canteiro.catalog_preparer() OR EXISTS (
        SELECT 1 FROM canteiro.catalog_editions e
        WHERE e.tenant_id = catalog_import_rows.tenant_id AND e.published_import_id = catalog_import_rows.import_id
          AND e.status = 'published'));

-- Edição: R1, R3, R4, R5 e R7 somados às regras da 0026.
CREATE OR REPLACE FUNCTION canteiro.protect_catalog_edition() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE
    actor UUID := NULLIF(current_setting('canteiro.actor_id', true), '')::UUID;
    imp RECORD;
    cat RECORD;
BEGIN
    IF TG_OP = 'INSERT' THEN
        IF NEW.status <> 'draft' OR NEW.published_at IS NOT NULL OR NEW.withdrawn_at IS NOT NULL OR NEW.version <> 1
           OR NEW.published_source_name IS NOT NULL OR NEW.published_license_kind IS NOT NULL THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Edição nova começa em preparação.';
        END IF;
        IF NEW.competence > date_trunc('month', canteiro.catalog_today())::date THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A competência não pode ser posterior ao mês corrente.';
        END IF;
        RETURN NEW;
    END IF;
    IF NEW.tenant_id IS DISTINCT FROM OLD.tenant_id OR NEW.id IS DISTINCT FROM OLD.id
       OR NEW.catalog_id IS DISTINCT FROM OLD.catalog_id OR NEW.competence IS DISTINCT FROM OLD.competence
       OR NEW.uf IS DISTINCT FROM OLD.uf OR NEW.municipality_code IS DISTINCT FROM OLD.municipality_code
       OR NEW.locality_label IS DISTINCT FROM OLD.locality_label OR NEW.regime IS DISTINCT FROM OLD.regime
       OR NEW.revision IS DISTINCT FROM OLD.revision OR NEW.source_published_on IS DISTINCT FROM OLD.source_published_on
       OR NEW.created_by IS DISTINCT FROM OLD.created_by OR NEW.created_at IS DISTINCT FROM OLD.created_at
       OR NEW.version IS DISTINCT FROM OLD.version + 1 OR NEW.updated_by IS DISTINCT FROM actor THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'A identidade da edição não muda.';
    END IF;
    IF OLD.status = 'published' THEN
        IF NEW.status <> 'published' OR NEW.published_at IS DISTINCT FROM OLD.published_at
           OR NEW.published_by IS DISTINCT FROM OLD.published_by
           OR NEW.published_import_id IS DISTINCT FROM OLD.published_import_id
           OR NEW.item_count IS DISTINCT FROM OLD.item_count OR NEW.content_hash IS DISTINCT FROM OLD.content_hash
           OR (NEW.published_source_name, NEW.published_license_kind, NEW.published_license_holder,
               NEW.published_license_reference, NEW.published_license_url, NEW.published_license_accessed_on,
               NEW.published_license_valid_until) IS DISTINCT FROM
              (OLD.published_source_name, OLD.published_license_kind, OLD.published_license_holder,
               OLD.published_license_reference, OLD.published_license_url, OLD.published_license_accessed_on,
               OLD.published_license_valid_until)
           OR OLD.withdrawn_at IS NOT NULL OR NEW.withdrawn_at IS NULL OR NEW.withdrawn_by IS DISTINCT FROM actor THEN
            RAISE EXCEPTION USING ERRCODE = '42501',
                MESSAGE = 'Edição disponibilizada não muda; ela só pode ser retirada de novas escolhas, uma vez.';
        END IF;
        RETURN NEW;
    END IF;
    -- Preparação para disponibilizada.
    IF NEW.status <> 'published' OR NEW.withdrawn_at IS NOT NULL OR NEW.published_by IS DISTINCT FROM actor THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Edição em preparação só muda ao ser disponibilizada.';
    END IF;
    -- Serializa as disponibilizações do mesmo catálogo.
    SELECT * INTO cat FROM canteiro.cost_catalogs
        WHERE tenant_id = NEW.tenant_id AND id = NEW.catalog_id FOR UPDATE;
    IF cat.license_valid_until IS NOT NULL AND cat.license_valid_until < canteiro.catalog_today() THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A licença de uso da base venceu; nova edição não é disponibilizada.';
    END IF;
    SELECT * INTO imp FROM canteiro.catalog_imports
        WHERE tenant_id = NEW.tenant_id AND id = NEW.published_import_id FOR UPDATE;
    IF NOT FOUND OR imp.edition_id <> NEW.id OR imp.status <> 'ready'
       OR imp.row_count IS DISTINCT FROM NEW.item_count OR imp.content_hash IS DISTINCT FROM NEW.content_hash THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A edição só é disponibilizada a partir da importação pronta, com o mesmo conteúdo conferido.';
    END IF;
    IF actor IN (OLD.created_by, imp.created_by, imp.file_uploaded_by) OR EXISTS (
        SELECT 1 FROM canteiro.catalog_imports o
        WHERE o.tenant_id = NEW.tenant_id AND o.edition_id = NEW.id AND o.file_sha256 = imp.file_sha256
          AND actor IN (o.created_by, o.file_uploaded_by)) THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Quem preparou a edição ou enviou o arquivo não a disponibiliza.';
    END IF;
    IF cat.updated_by = actor AND cat.updated_at > OLD.created_at THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Quem alterou o catálogo depois da criação da edição não a disponibiliza.';
    END IF;
    -- Mesmo código não muda de categoria, nem de unidade sem conversão registrada, em
    -- relação a qualquer edição já disponibilizada do catálogo.
    IF EXISTS (
        SELECT 1 FROM canteiro.catalog_import_rows r
        JOIN canteiro.catalog_editions pe ON pe.tenant_id = r.tenant_id AND pe.catalog_id = r.catalog_id
            AND pe.status = 'published' AND pe.id <> NEW.id
        JOIN canteiro.catalog_import_rows q ON q.tenant_id = pe.tenant_id AND q.import_id = pe.published_import_id AND q.code = r.code
        WHERE r.tenant_id = NEW.tenant_id AND r.import_id = imp.id
          AND (q.category <> r.category OR (q.unit <> r.unit AND NOT EXISTS (
              SELECT 1 FROM canteiro.catalog_unit_conversions c
              WHERE c.tenant_id = r.tenant_id AND c.catalog_id = r.catalog_id AND c.code = r.code
                AND LEAST(c.from_unit, c.to_unit) = LEAST(q.unit, r.unit)
                AND GREATEST(c.from_unit, c.to_unit) = GREATEST(q.unit, r.unit))))) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Há código que muda de categoria ou de unidade sem conversão registrada.';
    END IF;
    -- Quem registrou conversão usada por esta edição também não a disponibiliza.
    IF EXISTS (
        SELECT 1 FROM canteiro.catalog_import_rows r
        JOIN canteiro.catalog_editions pe ON pe.tenant_id = r.tenant_id AND pe.catalog_id = r.catalog_id
            AND pe.status = 'published' AND pe.id <> NEW.id
        JOIN canteiro.catalog_import_rows q ON q.tenant_id = pe.tenant_id AND q.import_id = pe.published_import_id
            AND q.code = r.code AND q.unit <> r.unit
        JOIN canteiro.catalog_unit_conversions c ON c.tenant_id = r.tenant_id AND c.catalog_id = r.catalog_id AND c.code = r.code
            AND LEAST(c.from_unit, c.to_unit) = LEAST(q.unit, r.unit) AND GREATEST(c.from_unit, c.to_unit) = GREATEST(q.unit, r.unit)
        WHERE r.tenant_id = NEW.tenant_id AND r.import_id = imp.id AND c.created_by = actor) THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Quem registrou uma conversão usada pela edição não a disponibiliza.';
    END IF;
    -- R4: a origem e a licença vigentes ficam na edição.
    NEW.published_source_name := cat.source_name;
    NEW.published_license_kind := cat.license_kind;
    NEW.published_license_holder := cat.license_holder;
    NEW.published_license_reference := cat.license_reference;
    NEW.published_license_url := cat.license_url;
    NEW.published_license_accessed_on := cat.license_accessed_on;
    NEW.published_license_valid_until := cat.license_valid_until;
    RETURN NEW;
END $$;

-- R3: ao fim da transação, edição disponibilizada aponta para importação disponibilizada.
CREATE FUNCTION canteiro.check_catalog_edition_import() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM canteiro.catalog_imports i
                   WHERE i.tenant_id = NEW.tenant_id AND i.id = NEW.published_import_id
                     AND i.edition_id = NEW.id AND i.status = 'published') THEN
        RAISE EXCEPTION USING ERRCODE = '23514',
            MESSAGE = 'A edição disponibilizada precisa da importação marcada disponibilizada na mesma transação.';
    END IF;
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION canteiro.check_catalog_edition_import() FROM PUBLIC;
CREATE CONSTRAINT TRIGGER catalog_editions_import_published AFTER UPDATE ON canteiro.catalog_editions
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW WHEN (NEW.status = 'published')
    EXECUTE FUNCTION canteiro.check_catalog_edition_import();

-- Importação: R1 e R3 somados às regras da 0026.
CREATE OR REPLACE FUNCTION canteiro.protect_catalog_import() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE
    actor UUID := NULLIF(current_setting('canteiro.actor_id', true), '')::UUID;
    ed RECORD;
    src RECORD;
    counted INTEGER;
    errors INTEGER;
    digest BYTEA;
BEGIN
    IF TG_OP = 'INSERT' THEN
        SELECT * INTO ed FROM canteiro.catalog_editions WHERE tenant_id = NEW.tenant_id AND id = NEW.edition_id FOR SHARE;
        IF NOT FOUND OR ed.status <> 'draft' OR ed.catalog_id <> NEW.catalog_id OR NEW.status <> 'validating'
           OR NEW.row_count IS NOT NULL OR NEW.error_count IS NOT NULL OR NEW.content_hash IS NOT NULL
           OR NEW.discarded_at IS NOT NULL OR NEW.version <> 1
           OR NEW.file_sha256 IS DISTINCT FROM sha256(NEW.file_content) THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'A importação começa em conferência, numa edição em preparação.';
        END IF;
        IF NEW.source_import_id IS NULL THEN
            NEW.file_uploaded_by := coalesce(NEW.file_uploaded_by, NEW.created_by);
            IF NEW.file_uploaded_by IS DISTINCT FROM NEW.created_by THEN
                RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Arquivo novo é enviado em nome de quem o envia.';
            END IF;
        ELSE
            SELECT * INTO src FROM canteiro.catalog_imports
                WHERE tenant_id = NEW.tenant_id AND id = NEW.source_import_id FOR SHARE;
            NEW.file_uploaded_by := coalesce(NEW.file_uploaded_by, src.file_uploaded_by);
            IF NOT FOUND OR src.edition_id <> NEW.edition_id OR src.status <> 'discarded'
               OR src.file_sha256 IS DISTINCT FROM NEW.file_sha256
               OR NEW.file_uploaded_by IS DISTINCT FROM src.file_uploaded_by THEN
                RAISE EXCEPTION USING ERRCODE = '42501',
                    MESSAGE = 'A nova conferência usa o mesmo arquivo da importação descartada e mantém quem o enviou.';
            END IF;
        END IF;
        RETURN NEW;
    END IF;
    IF NEW.tenant_id IS DISTINCT FROM OLD.tenant_id OR NEW.id IS DISTINCT FROM OLD.id
       OR NEW.edition_id IS DISTINCT FROM OLD.edition_id OR NEW.catalog_id IS DISTINCT FROM OLD.catalog_id
       OR NEW.file_format IS DISTINCT FROM OLD.file_format OR NEW.numeric_convention IS DISTINCT FROM OLD.numeric_convention
       OR NEW.file_name IS DISTINCT FROM OLD.file_name OR NEW.file_size IS DISTINCT FROM OLD.file_size
       OR NEW.file_sha256 IS DISTINCT FROM OLD.file_sha256 OR NEW.file_content IS DISTINCT FROM OLD.file_content
       OR NEW.source_import_id IS DISTINCT FROM OLD.source_import_id
       OR NEW.file_uploaded_by IS DISTINCT FROM OLD.file_uploaded_by
       OR NEW.created_by IS DISTINCT FROM OLD.created_by OR NEW.created_at IS DISTINCT FROM OLD.created_at
       OR NEW.version IS DISTINCT FROM OLD.version + 1 THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'O arquivo e a autoria da importação não mudam.';
    END IF;
    IF NOT ((OLD.status = 'validating' AND NEW.status IN ('ready','invalid','failed'))
            OR (OLD.status = 'ready' AND NEW.status IN ('published','discarded'))
            OR (OLD.status IN ('invalid','failed') AND NEW.status = 'discarded')) THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Mudança de situação da importação não permitida.';
    END IF;
    IF OLD.status = 'validating' THEN
        IF NEW.created_by IS DISTINCT FROM actor THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'A conferência é concluída por quem enviou o arquivo.';
        END IF;
        SELECT count(*), count(*) FILTER (WHERE cardinality(problems) > 0) INTO counted, errors
            FROM canteiro.catalog_import_rows WHERE tenant_id = NEW.tenant_id AND import_id = NEW.id;
        IF NEW.row_count IS DISTINCT FROM counted OR NEW.error_count IS DISTINCT FROM errors
           OR (NEW.status = 'failed' AND counted <> 0) THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'As contagens da importação não conferem com as linhas gravadas.';
        END IF;
        IF NEW.status = 'ready' THEN
            SELECT sha256(convert_to(string_agg(code || '|' || description || '|' || category || '|' || unit || '|'
                    || coalesce(unit_price::text, ''), E'\n' ORDER BY code COLLATE "C"), 'UTF8'))
                INTO digest FROM canteiro.catalog_import_rows WHERE tenant_id = NEW.tenant_id AND import_id = NEW.id;
            IF NEW.content_hash IS DISTINCT FROM digest THEN
                RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'O hash do conteúdo não confere com as linhas gravadas.';
            END IF;
        ELSIF NEW.content_hash IS NOT NULL THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Importação com problema não tem hash de conteúdo para revisão.';
        END IF;
    ELSIF NEW.row_count IS DISTINCT FROM OLD.row_count OR NEW.error_count IS DISTINCT FROM OLD.error_count
          OR NEW.content_hash IS DISTINCT FROM OLD.content_hash OR NEW.failure IS DISTINCT FROM OLD.failure THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'O resultado da conferência não muda.';
    END IF;
    IF NEW.status = 'published' THEN
        SELECT * INTO ed FROM canteiro.catalog_editions WHERE tenant_id = NEW.tenant_id AND id = NEW.edition_id;
        IF ed.status <> 'published' OR ed.published_import_id <> NEW.id THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'A importação só é marcada disponibilizada junto com a edição.';
        END IF;
    END IF;
    IF NEW.status = 'discarded' THEN
        IF NEW.discarded_by IS DISTINCT FROM actor THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'O descarte é registrado em nome de quem descarta.';
        END IF;
        IF EXISTS (SELECT 1 FROM canteiro.catalog_editions e
                   WHERE e.tenant_id = NEW.tenant_id AND e.published_import_id = NEW.id) THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Importação usada por edição disponibilizada não é descartada.';
        END IF;
    END IF;
    RETURN NEW;
END $$;
