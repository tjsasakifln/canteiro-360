-- Rodada 8 da issue 10 (revisão 010-fix7, m2): as colunas da suspensão da inspeção de
-- PDF só mudam pela regra. O papel de execução, comum à API e ao serviço de tarefas,
-- precisa gravar a suspensão, o descarte e o encerramento, então o privilégio por coluna
-- continua; o gatilho recusa o que a aplicação nunca faz:
--
-- - retomar um suspenso (tirar a marca sem descartar nem encerrar): só o operador, com a
--   credencial de operação (dona do esquema, `canteiro.owner_context()`);
-- - descartar um suspenso fora da sessão da pessoa autora (`canteiro.actor_id`);
-- - encerrar um suspenso antes do prazo;
-- - mudar o prazo depois de definido, ou defini-lo sem a marca de suspensão, no passado
--   próximo ou além de 30 dias;
-- - marcar a suspensão sem as falhas seguidas do servidor que a justificam (mais de 3,
--   o mesmo limite de `SERVER_RETRIES` na aplicação) e sem prazo.
--
-- O restante da função é igual ao da 0020.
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
    IF NOT canteiro.owner_context() AND (
           -- Retomada fora do comando do operador, descarte por outra pessoa ou
           -- encerramento antes do prazo.
           (OLD.inspection_held_at IS NOT NULL AND NEW.inspection_held_at IS NULL
            AND NOT ((NEW.status = 'abandoned'
                      AND NULLIF(current_setting('canteiro.actor_id', true), '')::UUID IS NOT DISTINCT FROM OLD.created_by)
                     OR (NEW.status = 'expired' AND OLD.inspection_hold_deadline <= clock_timestamp())))
           -- Prazo fixo: não muda depois de definido.
           OR (OLD.inspection_hold_deadline IS NOT NULL
               AND NEW.inspection_hold_deadline IS DISTINCT FROM OLD.inspection_hold_deadline)
           -- Prazo novo só junto da suspensão, entre 1 minuto e 30 dias à frente.
           OR (OLD.inspection_hold_deadline IS NULL AND NEW.inspection_hold_deadline IS NOT NULL
               AND (NEW.inspection_held_at IS NULL
                    OR NEW.inspection_hold_deadline < clock_timestamp() + interval '1 minute'
                    OR NEW.inspection_hold_deadline > clock_timestamp() + interval '30 days'))
           -- Suspensão só depois das falhas seguidas do servidor e sempre com prazo.
           OR (OLD.inspection_held_at IS NULL AND NEW.inspection_held_at IS NOT NULL
               AND (NEW.inspection_failures <= 3 OR NEW.inspection_hold_deadline IS NULL))) THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Alteração da suspensão da inspeção não permitida.';
    END IF;
    RETURN NEW;
END $$;
