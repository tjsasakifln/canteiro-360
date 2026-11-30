-- Issue #19: a convenção decimal é parte da identidade da prévia.
-- O mesmo arquivo pode ser conferido em outra convenção sem alterar a anterior.
-- A revisão-base e o recibo do lote ainda impedem duas aplicações concorrentes.
DROP INDEX canteiro.budget_import_active_preview_unique;
CREATE UNIQUE INDEX budget_import_active_preview_unique
    ON canteiro.budget_import_batches
       (tenant_id,scope_id,actor_id,session_id,base_version,sha256,format,locale)
    NULLS NOT DISTINCT
    WHERE status <> 'cancelled';
