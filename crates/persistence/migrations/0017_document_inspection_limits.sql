-- Rodada 6 da issue 10 (revisão 010-fix5): limites da inspeção de PDF.

-- I1: falha do servidor na inspeção (leitor isolado ausente, de outra versão, encerrado
-- pelo sistema, pelo filtro ou que abortou) não conta contra o arquivo, mas tem limite
-- de voltas próprio. Passado o limite, o envio fica suspenso para a operação: continua
-- em quarentena (nunca é liberado), sai da fila (scan_available_at infinito), não conta
-- nos envios em andamento da pessoa e volta para a fila quando o serviço de tarefas
-- inicia com o leitor conferido.
ALTER TABLE canteiro.document_uploads
    ADD COLUMN inspection_failures INTEGER NOT NULL DEFAULT 0
        CHECK (inspection_failures BETWEEN 0 AND 10),
    ADD COLUMN inspection_held_at TIMESTAMPTZ,
    ADD CONSTRAINT document_uploads_inspection_held
        CHECK (inspection_held_at IS NULL OR status = 'quarantined');

-- m6: contagens da cota de PDF por empresa e por pessoa em todas as empresas sem
-- percorrer o histórico inteiro.
CREATE INDEX document_uploads_company_recent ON canteiro.document_uploads(tenant_id, created_at);
CREATE INDEX document_uploads_author_recent ON canteiro.document_uploads(created_by, created_at);

-- I3: no máximo uma inspeção de PDF por pessoa de cada vez, somando todas as empresas e
-- todos os processos. A pessoa é a autora do envio, lida do próprio envio na empresa da
-- sessão. Só as funções abaixo tocam a tabela.
CREATE TABLE canteiro.document_inspection_person_slots (
    person_id UUID PRIMARY KEY REFERENCES canteiro_auth.users(id),
    tenant_id UUID NOT NULL REFERENCES canteiro.organizations(tenant_id),
    holder UUID NOT NULL,
    held_until TIMESTAMPTZ NOT NULL
);
ALTER TABLE canteiro.document_inspection_person_slots ENABLE ROW LEVEL SECURITY;
ALTER TABLE canteiro.document_inspection_person_slots FORCE ROW LEVEL SECURITY;
CREATE POLICY owner_only ON canteiro.document_inspection_person_slots
    USING (canteiro.owner_context()) WITH CHECK (canteiro.owner_context());
REVOKE ALL ON canteiro.document_inspection_person_slots FROM PUBLIC;

-- m5: as funções da rodada 5 aceitavam qualquer empresa e prazo de até 600 s. As novas
-- usam só a empresa da sessão (`canteiro.tenant_id`, definida pela transação da
-- aplicação, como na segurança por linha), têm prazo fixo de 90 s e podem ser renovadas
-- por quem pegou a vaga.
DROP FUNCTION canteiro.document_inspection_acquire(UUID, UUID, INTEGER);
DROP FUNCTION canteiro.document_inspection_release(UUID, UUID);

-- Pega as vagas da empresa e da autora do envio, as duas ou nenhuma. Verdadeiro quando
-- as duas estavam livres, vencidas ou já eram deste identificador.
CREATE FUNCTION canteiro.document_inspection_acquire(slot_upload UUID, slot_holder UUID)
    RETURNS BOOLEAN LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE
    slot_tenant UUID := NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID;
    slot_person UUID;
    changed INTEGER;
BEGIN
    IF slot_tenant IS NULL THEN
        RETURN false;
    END IF;
    SELECT u.created_by INTO slot_person FROM canteiro.document_uploads u
    WHERE u.tenant_id = slot_tenant AND u.id = slot_upload;
    IF slot_person IS NULL THEN
        RETURN false;
    END IF;
    INSERT INTO canteiro.document_inspection_slots AS s (tenant_id, holder, held_until)
    VALUES (slot_tenant, slot_holder, clock_timestamp() + interval '90 seconds')
    ON CONFLICT (tenant_id) DO UPDATE
        SET holder = EXCLUDED.holder, held_until = EXCLUDED.held_until
        WHERE s.held_until <= clock_timestamp() OR s.holder = EXCLUDED.holder;
    GET DIAGNOSTICS changed = ROW_COUNT;
    IF changed = 0 THEN
        RETURN false;
    END IF;
    INSERT INTO canteiro.document_inspection_person_slots AS p (person_id, tenant_id, holder, held_until)
    VALUES (slot_person, slot_tenant, slot_holder, clock_timestamp() + interval '90 seconds')
    ON CONFLICT (person_id) DO UPDATE
        SET tenant_id = EXCLUDED.tenant_id, holder = EXCLUDED.holder, held_until = EXCLUDED.held_until
        WHERE p.held_until <= clock_timestamp() OR p.holder = EXCLUDED.holder;
    GET DIAGNOSTICS changed = ROW_COUNT;
    IF changed = 0 THEN
        DELETE FROM canteiro.document_inspection_slots s
        WHERE s.tenant_id = slot_tenant AND s.holder = slot_holder;
        RETURN false;
    END IF;
    RETURN true;
END
$$;
REVOKE ALL ON FUNCTION canteiro.document_inspection_acquire(UUID, UUID) FROM PUBLIC;

-- Estende as duas vagas por mais 90 s, só se ainda forem deste identificador.
CREATE FUNCTION canteiro.document_inspection_renew(slot_holder UUID)
    RETURNS BOOLEAN LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE
    slot_tenant UUID := NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID;
    changed INTEGER;
BEGIN
    UPDATE canteiro.document_inspection_slots s SET held_until = clock_timestamp() + interval '90 seconds'
    WHERE s.tenant_id = slot_tenant AND s.holder = slot_holder;
    GET DIAGNOSTICS changed = ROW_COUNT;
    UPDATE canteiro.document_inspection_person_slots p SET held_until = clock_timestamp() + interval '90 seconds'
    WHERE p.tenant_id = slot_tenant AND p.holder = slot_holder;
    RETURN changed > 0;
END
$$;
REVOKE ALL ON FUNCTION canteiro.document_inspection_renew(UUID) FROM PUBLIC;

-- Devolve as duas vagas, só se ainda forem deste identificador.
CREATE FUNCTION canteiro.document_inspection_release(slot_holder UUID)
    RETURNS BOOLEAN LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE
    slot_tenant UUID := NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID;
    changed INTEGER;
BEGIN
    DELETE FROM canteiro.document_inspection_slots s
    WHERE s.tenant_id = slot_tenant AND s.holder = slot_holder;
    GET DIAGNOSTICS changed = ROW_COUNT;
    DELETE FROM canteiro.document_inspection_person_slots p
    WHERE p.tenant_id = slot_tenant AND p.holder = slot_holder;
    RETURN changed > 0;
END
$$;
REVOKE ALL ON FUNCTION canteiro.document_inspection_release(UUID) FROM PUBLIC;

-- I3: PDFs que a pessoa da sessão começou a enviar na última hora, em todas as empresas,
-- e quando a próxima abertura será aceita com a cota informada. Só a pessoa da sessão
-- (`canteiro.actor_id`); nenhum dado de outra empresa sai além da contagem.
CREATE FUNCTION canteiro.document_pdf_uploads_by_actor(quota INTEGER)
    RETURNS TABLE(used BIGINT, reopens_at TIMESTAMPTZ)
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    WITH recent AS (
        SELECT u.created_at FROM canteiro.document_uploads u
        WHERE u.created_by = NULLIF(current_setting('canteiro.actor_id', true), '')::UUID
          AND u.created_at > clock_timestamp() - interval '1 hour'
          AND lower(u.original_name) LIKE '%.pdf'
    )
    SELECT (SELECT count(*) FROM recent),
           (SELECT r.created_at + interval '1 hour' FROM recent r ORDER BY r.created_at
            OFFSET greatest((SELECT count(*) FROM recent) - greatest(quota, 1), 0) LIMIT 1)
$$;
REVOKE ALL ON FUNCTION canteiro.document_pdf_uploads_by_actor(INTEGER) FROM PUBLIC;

-- I1: envios suspensos para a operação, de todas as empresas (só identificadores), para
-- o serviço de tarefas devolver à fila na inicialização, com o leitor conferido.
CREATE FUNCTION canteiro.document_inspections_held(maximum INTEGER) RETURNS TABLE(tenant_id UUID, id UUID)
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT u.tenant_id, u.id FROM canteiro.document_uploads u
    WHERE u.status = 'quarantined' AND u.inspection_held_at IS NOT NULL
    ORDER BY u.inspection_held_at, u.id
    LIMIT least(greatest(maximum, 1), 1000)
$$;
REVOKE ALL ON FUNCTION canteiro.document_inspections_held(INTEGER) FROM PUBLIC;
