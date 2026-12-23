-- Revisão 010-fix4 (I1): inspeção de PDF justa entre empresas.
--
-- No máximo uma inspeção de PDF por empresa de cada vez, entre todos os processos
-- (servidor e serviço de tarefas). A vaga é uma linha por empresa com prazo: quem a pega
-- grava o próprio identificador e o fim do prazo; outra inspeção da mesma empresa só a
-- pega depois que ela é devolvida ou que o prazo vence (processo que caiu no meio da
-- inspeção não prende a empresa). Nenhuma conexão fica emprestada durante a inspeção:
-- pegar e devolver são comandos curtos.
CREATE TABLE canteiro.document_inspection_slots (
    tenant_id UUID PRIMARY KEY REFERENCES canteiro.organizations(tenant_id),
    holder UUID NOT NULL,
    held_until TIMESTAMPTZ NOT NULL
);
ALTER TABLE canteiro.document_inspection_slots ENABLE ROW LEVEL SECURITY;
ALTER TABLE canteiro.document_inspection_slots FORCE ROW LEVEL SECURITY;
-- Só a empresa da transação. As funções abaixo definem a empresa na própria transação
-- curta; o servidor não tem nenhum privilégio direto sobre a tabela.
CREATE POLICY tenant_isolation ON canteiro.document_inspection_slots
    USING (tenant_id = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID)
    WITH CHECK (tenant_id = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID);
REVOKE ALL ON canteiro.document_inspection_slots FROM PUBLIC;

-- Pega a vaga da empresa por até `seconds` segundos (de 5 a 600). Verdadeiro quando a
-- vaga estava livre, vencida ou já era deste identificador.
CREATE FUNCTION canteiro.document_inspection_acquire(slot_tenant UUID, slot_holder UUID, seconds INTEGER)
    RETURNS BOOLEAN LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE changed INTEGER;
BEGIN
    PERFORM set_config('canteiro.tenant_id', slot_tenant::text, true);
    INSERT INTO canteiro.document_inspection_slots AS s (tenant_id, holder, held_until)
    VALUES (slot_tenant, slot_holder, clock_timestamp() + least(greatest(seconds, 5), 600) * interval '1 second')
    ON CONFLICT (tenant_id) DO UPDATE
        SET holder = EXCLUDED.holder, held_until = EXCLUDED.held_until
        WHERE s.held_until <= clock_timestamp() OR s.holder = EXCLUDED.holder;
    GET DIAGNOSTICS changed = ROW_COUNT;
    RETURN changed > 0;
END
$$;
REVOKE ALL ON FUNCTION canteiro.document_inspection_acquire(UUID, UUID, INTEGER) FROM PUBLIC;

-- Devolve a vaga, só se ainda for deste identificador.
CREATE FUNCTION canteiro.document_inspection_release(slot_tenant UUID, slot_holder UUID)
    RETURNS BOOLEAN LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE changed INTEGER;
BEGIN
    PERFORM set_config('canteiro.tenant_id', slot_tenant::text, true);
    DELETE FROM canteiro.document_inspection_slots s
    WHERE s.tenant_id = slot_tenant AND s.holder = slot_holder;
    GET DIAGNOSTICS changed = ROW_COUNT;
    RETURN changed > 0;
END
$$;
REVOKE ALL ON FUNCTION canteiro.document_inspection_release(UUID, UUID) FROM PUBLIC;

-- Fila de verificação justa entre empresas: a primeira de cada empresa vem antes da
-- segunda de qualquer empresa, e dentro da empresa vale a ordem de chegada. Antes, os
-- envios de uma empresa com muitos arquivos em quarentena ocupavam a fila inteira.
CREATE OR REPLACE FUNCTION canteiro.document_scans_ready(maximum INTEGER) RETURNS TABLE(tenant_id UUID, id UUID)
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT r.tenant_id, r.id FROM (
        SELECT u.tenant_id, u.id, u.scan_available_at, u.created_at,
               row_number() OVER (PARTITION BY u.tenant_id ORDER BY u.scan_available_at, u.created_at, u.id) AS turn
        FROM canteiro.document_uploads u
        WHERE u.status = 'quarantined' AND u.scan_available_at <= clock_timestamp()
          AND (u.scan_until IS NULL OR u.scan_until <= clock_timestamp())
    ) r
    ORDER BY r.turn, r.scan_available_at, r.created_at, r.id
    LIMIT least(greatest(maximum, 1), 100)
$$;
REVOKE ALL ON FUNCTION canteiro.document_scans_ready(INTEGER) FROM PUBLIC;
