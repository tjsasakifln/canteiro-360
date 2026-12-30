-- Issue 16: uma edição parcial não pode ser publicada reduzindo a contagem declarada.
CREATE FUNCTION canteiro.cost_catalog_expected_items_guard() RETURNS trigger
LANGUAGE plpgsql SET search_path=pg_catalog AS $$
BEGIN
    IF NEW.expected_items IS DISTINCT FROM OLD.expected_items THEN
        RAISE EXCEPTION USING ERRCODE='23514',
            MESSAGE='A quantidade declarada de linhas da edição é imutável.';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER cost_catalog_edition_expected_items_guard BEFORE UPDATE OF expected_items
    ON canteiro.cost_catalog_editions FOR EACH ROW
    EXECUTE FUNCTION canteiro.cost_catalog_expected_items_guard();

-- NaN é maior que qualquer número finito no PostgreSQL e passava price>=0.
ALTER TABLE canteiro.cost_catalog_items
    ADD CONSTRAINT cost_catalog_price_not_nan CHECK (price <> 'NaN'::NUMERIC);
