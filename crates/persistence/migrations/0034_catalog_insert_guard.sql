-- Issue 16: toda edição deve passar pela conferência de linhas na publicação.
-- O gatilho original valida UPDATE/DELETE; INSERT não pode nascer publicado.
CREATE FUNCTION canteiro.cost_catalog_edition_insert_guard() RETURNS trigger
LANGUAGE plpgsql SET search_path=pg_catalog AS $$
BEGIN
    IF NEW.state IS DISTINCT FROM 'draft' OR NEW.published_at IS NOT NULL THEN
        RAISE EXCEPTION USING ERRCODE='23514',
            MESSAGE='Uma edição deve iniciar em rascunho e ser publicada após a conferência das linhas.';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER cost_catalog_edition_insert_guard BEFORE INSERT
    ON canteiro.cost_catalog_editions FOR EACH ROW
    EXECUTE FUNCTION canteiro.cost_catalog_edition_insert_guard();
