-- Correção da revisão independente da issue 15 (docs/validacao/ISSUE-015.md). Nenhuma
-- regra vem do SICOP; decisões em docs/decisoes/0013-pendencias-avisos.md.
--
-- M-2: o que o cabeçalho da 0025 dizia que o banco garante passa a ser conferido:
--   * "essencial" segue a mesma regra do domínio (aprovação, bloqueio de etapa ou prazo de
--     impacto alto), também na inclusão pelo papel de execução;
--   * o item nasce aberto, na versão 1, com uma ocorrência, sem silêncio e sem fechamento;
--     o encaminhamento só é registrado em nome de quem grava (autoria da transação).
-- M-1: a varredura percorre as empresas em páginas pelo identificador.

ALTER TABLE canteiro.inbox_items ADD CONSTRAINT inbox_items_essential_rule
    CHECK (essential = (category = 'approval' OR impact = 'blocking' OR (category = 'deadline' AND impact = 'high')));

CREATE FUNCTION canteiro.check_inbox_item_insert() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE
    actor UUID := NULLIF(current_setting('canteiro.actor_id', true), '')::UUID;
BEGIN
    IF NEW.status <> 'open' OR NEW.version <> 1 OR NEW.occurrences <> 1 OR NEW.muted
       OR NEW.closed_at IS NOT NULL OR NEW.closed_reason IS NOT NULL OR NEW.forwarded_to IS NOT NULL THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'O item nasce aberto, na versão 1, com uma ocorrência e sem silêncio.';
    END IF;
    IF NEW.forwarded_by IS NOT NULL AND NEW.forwarded_by IS DISTINCT FROM actor THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Só quem encaminha registra o próprio encaminhamento.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.check_inbox_item_insert() FROM PUBLIC;
CREATE TRIGGER check_inbox_item_insert BEFORE INSERT ON canteiro.inbox_items
    FOR EACH ROW EXECUTE FUNCTION canteiro.check_inbox_item_insert();

-- Somente identificadores atravessam empresas, como em canteiro.inbox_sweep_tenants.
CREATE FUNCTION canteiro.inbox_sweep_tenants_after(after UUID, maximum INTEGER) RETURNS TABLE(tenant_id UUID)
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT DISTINCT i.tenant_id FROM canteiro.inbox_items i
    WHERE i.status = 'open' AND (after IS NULL OR i.tenant_id > after)
    ORDER BY i.tenant_id
    LIMIT least(greatest(maximum, 1), 1000)
$$;
REVOKE ALL ON FUNCTION canteiro.inbox_sweep_tenants_after(UUID, INTEGER) FROM PUBLIC;
