-- Rodada 7 da issue 10 (revisão 010-fix6): suspensão da inspeção de PDF definitiva até
-- ação do operador, com prazo fixo.

-- I1: o envio suspenso por falha do servidor tem prazo fixo de 7 dias contado da primeira
-- suspensão. Retomado pelo operador, o prazo não recomeça. Enquanto suspenso, o envio fica
-- fora da inspeção até o prazo (scan_available_at = prazo): o serviço de tarefas o pega
-- só para encerrá-lo, sem inspecionar, como "não foi possível inspecionar" (situação
-- expired com o conteúdo descrito), nunca como recusa por defeito do arquivo.
ALTER TABLE canteiro.document_uploads ADD COLUMN inspection_hold_deadline TIMESTAMPTZ;

-- Envios suspensos antes desta migração: prazo contado da suspensão registrada. O
-- preenchimento vem antes da restrição, que é validada contra as linhas existentes
-- (rodada 8, revisão 010-fix7, I1; decisão 0012).
UPDATE canteiro.document_uploads
SET inspection_hold_deadline = inspection_held_at + interval '7 days',
    scan_available_at = inspection_held_at + interval '7 days'
WHERE inspection_held_at IS NOT NULL;

ALTER TABLE canteiro.document_uploads
    ADD CONSTRAINT document_uploads_inspection_hold_deadline
        CHECK (inspection_held_at IS NULL OR inspection_hold_deadline IS NOT NULL);

-- I1 e m7: a retomada deixou de ser feita pelo serviço de tarefas ao iniciar. Ela é um
-- comando do operador, com a credencial de operação (a mesma das migrações), que o papel
-- de execução comum à API e ao serviço de tarefas não tem. A lista de suspensos de todas
-- as empresas deixa de existir para o papel de execução.
DROP FUNCTION canteiro.document_inspections_held(INTEGER);

-- m5: a vaga devolve o motivo da espera. 'person' quando outra inspeção da mesma pessoa
-- (em qualquer empresa) está com a vaga: o envio entra na fila da pessoa, sem ser
-- tratado como servidor ocupado. 'company' quando a vaga da empresa está ocupada.
-- 'unavailable' quando a sessão não tem empresa ou o envio não é da empresa da sessão.
DROP FUNCTION canteiro.document_inspection_acquire(UUID, UUID);
CREATE FUNCTION canteiro.document_inspection_acquire(slot_upload UUID, slot_holder UUID)
    RETURNS TEXT LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE
    slot_tenant UUID := NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID;
    slot_person UUID;
    changed INTEGER;
BEGIN
    IF slot_tenant IS NULL THEN
        RETURN 'unavailable';
    END IF;
    SELECT u.created_by INTO slot_person FROM canteiro.document_uploads u
    WHERE u.tenant_id = slot_tenant AND u.id = slot_upload;
    IF slot_person IS NULL THEN
        RETURN 'unavailable';
    END IF;
    -- Só para dizer o motivo: a decisão continua nas inserções abaixo, na mesma ordem
    -- (empresa, depois pessoa) da rodada 6.
    IF EXISTS (SELECT 1 FROM canteiro.document_inspection_person_slots p
               WHERE p.person_id = slot_person AND p.holder <> slot_holder
                 AND p.held_until > clock_timestamp()) THEN
        RETURN 'person';
    END IF;
    INSERT INTO canteiro.document_inspection_slots AS s (tenant_id, holder, held_until)
    VALUES (slot_tenant, slot_holder, clock_timestamp() + interval '90 seconds')
    ON CONFLICT (tenant_id) DO UPDATE
        SET holder = EXCLUDED.holder, held_until = EXCLUDED.held_until
        WHERE s.held_until <= clock_timestamp() OR s.holder = EXCLUDED.holder;
    GET DIAGNOSTICS changed = ROW_COUNT;
    IF changed = 0 THEN
        RETURN 'company';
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
        RETURN 'person';
    END IF;
    RETURN 'ok';
END
$$;
REVOKE ALL ON FUNCTION canteiro.document_inspection_acquire(UUID, UUID) FROM PUBLIC;

-- m2: a renovação só é verdadeira quando as duas vagas (empresa e pessoa) continuam deste
-- identificador. Perdida a da pessoa (renovação atrasada além do prazo e vaga tomada por
-- outra inspeção dela), o chamador fica sabendo.
CREATE OR REPLACE FUNCTION canteiro.document_inspection_renew(slot_holder UUID)
    RETURNS BOOLEAN LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE
    slot_tenant UUID := NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID;
    company INTEGER;
    person INTEGER;
BEGIN
    UPDATE canteiro.document_inspection_slots s SET held_until = clock_timestamp() + interval '90 seconds'
    WHERE s.tenant_id = slot_tenant AND s.holder = slot_holder;
    GET DIAGNOSTICS company = ROW_COUNT;
    UPDATE canteiro.document_inspection_person_slots p SET held_until = clock_timestamp() + interval '90 seconds'
    WHERE p.tenant_id = slot_tenant AND p.holder = slot_holder;
    GET DIAGNOSTICS person = ROW_COUNT;
    RETURN company > 0 AND person > 0;
END
$$;
REVOKE ALL ON FUNCTION canteiro.document_inspection_renew(UUID) FROM PUBLIC;

-- I1: o envio suspenso sai da quarentena sem inspeção em dois casos: descartado pela pessoa
-- (abandoned) ou encerrado no fim do prazo (expired). Só a quarentena suspensa tem essas
-- saídas; a quarentena comum continua só com aceite, recusa ou conflito.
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
            OR (OLD.status = 'quarantined' AND OLD.inspection_held_at IS NOT NULL
                AND NEW.status IN ('expired','abandoned'))
            OR (OLD.status = 'conflict' AND NEW.status IN ('conflict','accepted','rejected','abandoned'))) THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Transição de envio de documento não permitida.';
    END IF;
    RETURN NEW;
END $$;
