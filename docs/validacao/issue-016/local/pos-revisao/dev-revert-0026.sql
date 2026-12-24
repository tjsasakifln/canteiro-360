BEGIN;
DROP TABLE canteiro.catalog_import_rows, canteiro.catalog_unit_conversions, canteiro.catalog_editions, canteiro.catalog_imports, canteiro.cost_catalogs CASCADE;
DROP TRIGGER organization_capabilities_catalog ON canteiro.organization_capabilities;
DROP FUNCTION canteiro.guard_catalog_capability(), canteiro.catalog_reader(), canteiro.actor_is_admin(),
  canteiro.catalog_unit_allowed(text,text), canteiro.catalog_today(), canteiro.reject_catalog_change(),
  canteiro.protect_cost_catalog(), canteiro.protect_catalog_edition(), canteiro.protect_catalog_import(),
  canteiro.guard_catalog_import_row();
ALTER TABLE canteiro.organization_capabilities DROP CONSTRAINT organization_capabilities_capability_check;
ALTER TABLE canteiro.organization_capabilities ADD CONSTRAINT organization_capabilities_capability_check
    CHECK (capability IN ('parties_view','parties_manage','personal_data_view','bank_view','bank_manage'));
DELETE FROM _sqlx_migrations WHERE version = 26;
COMMIT;
