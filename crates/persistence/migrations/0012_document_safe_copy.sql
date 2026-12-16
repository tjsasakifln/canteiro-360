-- Revisão 3 da issue 10 (decisão 0007): todo PDF aceito é entregue como cópia segura,
-- regravada no servidor a partir de uma lista de permissão. A versão guarda os dois
-- arquivos: o original enviado (sha256, size_bytes, storage_key, sem rota de entrega) e a
-- cópia entregue (served_*). Imagens são entregues como enviadas e não têm cópia.

ALTER TABLE canteiro.document_versions
    ADD COLUMN served_sha256 BYTEA,
    ADD COLUMN served_size BIGINT,
    ADD COLUMN served_storage_key TEXT;

-- Os três campos existem juntos, com o caminho derivado do hash da cópia na mesma empresa.
-- O limite de tamanho da cópia é o dobro do original (dados gravados com outra compactação).
ALTER TABLE canteiro.document_versions ADD CONSTRAINT document_versions_served_copy_check CHECK (
    (served_sha256 IS NULL AND served_size IS NULL AND served_storage_key IS NULL)
    OR (served_sha256 IS NOT NULL AND served_size IS NOT NULL AND served_storage_key IS NOT NULL
        AND octet_length(served_sha256) = 32
        AND served_size BETWEEN 1 AND 52428800
        AND served_storage_key = 'objects/' || tenant_id::text || '/' || encode(served_sha256, 'hex')
        AND media_type = 'application/pdf'));

-- PDF novo sempre tem cópia. Versões anteriores a esta migração continuam como estão
-- (NOT VALID) e não podem ser baixadas: a aplicação pede novo envio.
ALTER TABLE canteiro.document_versions ADD CONSTRAINT document_versions_pdf_copy_check
    CHECK (media_type <> 'application/pdf' OR served_sha256 IS NOT NULL) NOT VALID;
