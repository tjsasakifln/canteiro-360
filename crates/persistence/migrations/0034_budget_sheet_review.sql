-- Correção da revisão da issue 19 (revisão 019, I3, I4, M6, M8; revisão 019 da correção
-- 018, M2). Decisão 0017, seção "Correção da revisão 019".
--
-- 1. A leitura na fila deixa de ser "qualquer transação sem autor": o lote só muda em
--    nome de quem o enviou. A fila lista os lotes por função própria, lê cada um em nome
--    do autor e só grava linhas e tira da fila com a reserva da leitura vigente, informada
--    na transação (canteiro.sheet_lease). Sem autor, nenhum lote nem linha é visto.
-- 2. As linhas lidas são apagadas quando o lote é decidido (importado, descartado ou
--    recusado), com os títulos das colunas. Lote aberto há mais de 30 dias é encerrado e
--    o nome do arquivo de lote decidido há mais de 30 dias é apagado, pela função de
--    manutenção que o serviço de tarefas chama.
-- 3. Na inclusão, o SHA-256 confere com o conteúdo; cada operação de importação aplica
--    um lote só; o total depois gravado no resumo confere com a soma da revisão.
-- 4. Notas da leitura (linhas e colunas ocultas, formatos que exibem outro valor).
-- 5. Reserva de edição da revisão de orçamento: só gestor com vínculo de edição reserva
--    ou renova, a revisão reservada não muda e a sessão é da própria pessoa.

ALTER TABLE canteiro.budget_sheet_imports
    ADD COLUMN sheet_notes JSONB CHECK (sheet_notes IS NULL OR jsonb_typeof(sheet_notes) = 'object'),
    ADD COLUMN name_purged BOOLEAN NOT NULL DEFAULT false;

CREATE UNIQUE INDEX budget_sheet_imports_operation ON canteiro.budget_sheet_imports (tenant_id, applied_operation_id)
    WHERE applied_operation_id IS NOT NULL;
CREATE INDEX budget_sheet_imports_retention ON canteiro.budget_sheet_imports (created_at) WHERE NOT name_purged;

-- Reserva da leitura informada na transação da fila.
CREATE FUNCTION canteiro.budget_sheet_lease() RETURNS UUID LANGUAGE sql STABLE
    SET search_path = pg_catalog AS $$
    SELECT NULLIF(current_setting('canteiro.sheet_lease', true), '')::UUID
$$;
REVOKE ALL ON FUNCTION canteiro.budget_sheet_lease() FROM PUBLIC;

CREATE OR REPLACE FUNCTION canteiro.guard_budget_sheet_import() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE
    actor UUID := canteiro.budget_actor();
    reading UUID := canteiro.budget_sheet_lease();
    mutable TEXT[] := ARRAY['status','content','sheet_name','header_line','titles','mapping','convention','row_count',
        'failure_code','failure_message','lease','lease_until','attempts','processed_at','applied_operation_id',
        'applied_version','applied_summary','decided_by','decided_at','sheet_notes'];
    total TEXT;
BEGIN
    IF TG_OP = 'INSERT' THEN
        IF actor IS NULL OR NEW.created_by IS DISTINCT FROM actor OR NEW.status <> 'queued' OR NEW.attempts <> 0
           OR NEW.lease IS NOT NULL OR NEW.processed_at IS NOT NULL OR NEW.header_line IS NOT NULL
           OR NEW.sheet_notes IS NOT NULL OR NEW.name_purged THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'O lote entra na fila em nome de quem envia.';
        END IF;
        IF NEW.content IS NULL OR NEW.file_sha256 IS DISTINCT FROM encode(sha256(NEW.content), 'hex') THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'O resumo SHA-256 do lote é o do arquivo enviado.';
        END IF;
        IF NOT canteiro.budget_sheet_writable(NEW.revision_id) OR NOT EXISTS (SELECT 1 FROM canteiro.budget_revisions r
            WHERE r.tenant_id = NEW.tenant_id AND r.id = NEW.revision_id AND r.budget_id = NEW.budget_id) THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Importar exige a reserva de edição vigente da revisão.';
        END IF;
        RETURN NEW;
    END IF;
    -- Manutenção (função de prazos, dona do esquema): encerra o lote aberto vencido ou
    -- apaga o nome do arquivo e os títulos do lote decidido. Nada mais.
    IF canteiro.owner_context() THEN
        IF OLD.status IN ('queued','ready') AND NEW.status = 'failed' AND NEW.failure_code = 'expired'
           AND NEW.content IS NULL AND NEW.titles IS NULL AND NEW.lease IS NULL
           AND (to_jsonb(NEW) - ARRAY['status','content','titles','lease','lease_until','failure_code','failure_message','processed_at'])
               = (to_jsonb(OLD) - ARRAY['status','content','titles','lease','lease_until','failure_code','failure_message','processed_at']) THEN
            RETURN NEW;
        END IF;
        IF OLD.status IN ('applied','discarded','failed') AND NEW.titles IS NULL
           AND (to_jsonb(NEW) - ARRAY['file_name','name_purged','titles']) = (to_jsonb(OLD) - ARRAY['file_name','name_purged','titles'])
           AND ((NEW.file_name = OLD.file_name AND NEW.name_purged = OLD.name_purged)
                OR (NEW.name_purged AND NEW.file_name = 'arquivo.' || NEW.file_kind)) THEN
            RETURN NEW;
        END IF;
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'A manutenção só encerra lotes vencidos e apaga nomes de arquivo antigos.';
    END IF;
    IF (to_jsonb(NEW) - mutable) IS DISTINCT FROM (to_jsonb(OLD) - mutable) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Arquivo, revisão e autoria do lote não mudam.';
    END IF;
    IF OLD.status IN ('applied','discarded','failed') AND NOT (OLD.status = 'failed' AND NEW.status = 'discarded') THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Lote já decidido não muda.';
    END IF;
    -- Sem autor, nada muda: a fila age em nome de quem enviou.
    IF actor IS NULL OR actor IS DISTINCT FROM OLD.created_by THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Só quem enviou o lote, ou a leitura em nome dessa pessoa, muda o lote.';
    END IF;
    IF OLD.status = 'queued' AND NEW.status = 'queued' THEN
        -- Reserva da leitura: um leitor por vez, conta a tentativa, prazo de até 1 hora.
        IF NEW.lease IS NULL OR NEW.lease IS NOT DISTINCT FROM OLD.lease
           OR (OLD.lease_until IS NOT NULL AND OLD.lease_until > clock_timestamp())
           OR NEW.lease_until IS NULL OR NEW.lease_until <= clock_timestamp()
           OR NEW.lease_until > clock_timestamp() + interval '1 hour'
           OR NEW.attempts IS DISTINCT FROM least(OLD.attempts + 1, 10)
           OR (to_jsonb(NEW) - ARRAY['lease','lease_until','attempts']) IS DISTINCT FROM (to_jsonb(OLD) - ARRAY['lease','lease_until','attempts']) THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'A reserva da leitura vale para um leitor por vez e só conta a tentativa.';
        END IF;
        RETURN NEW;
    END IF;
    IF OLD.status = 'queued' AND NEW.status IN ('ready','failed') THEN
        -- Fim da leitura: só com a reserva vigente desta transação.
        IF OLD.lease IS NULL OR OLD.lease_until IS NULL OR OLD.lease_until <= clock_timestamp()
           OR reading IS DISTINCT FROM OLD.lease
           OR NEW.lease IS NOT NULL OR NEW.lease_until IS NOT NULL OR NEW.attempts IS DISTINCT FROM OLD.attempts
           OR NEW.content IS NOT NULL OR NEW.processed_at IS NULL OR NEW.decided_by IS NOT NULL
           OR NEW.applied_operation_id IS NOT NULL OR NEW.convention IS DISTINCT FROM OLD.convention THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'A leitura só tira da fila o lote que ela reservou, dentro do prazo.';
        END IF;
        IF NEW.status = 'ready' AND NEW.row_count IS DISTINCT FROM (SELECT count(*)::INTEGER FROM canteiro.budget_sheet_import_rows x
            WHERE x.tenant_id = NEW.tenant_id AND x.import_id = NEW.id) THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'O lote pronto registra quantas linhas foram lidas.';
        END IF;
        RETURN NEW;
    END IF;
    -- Atos da própria pessoa.
    IF NEW.lease IS DISTINCT FROM OLD.lease OR NEW.lease_until IS DISTINCT FROM OLD.lease_until
       OR NEW.attempts IS DISTINCT FROM OLD.attempts OR NEW.processed_at IS DISTINCT FROM OLD.processed_at
       OR NEW.content IS DISTINCT FROM OLD.content AND NEW.status <> 'discarded'
       OR NEW.row_count IS DISTINCT FROM OLD.row_count OR NEW.titles IS DISTINCT FROM OLD.titles
       OR NEW.header_line IS DISTINCT FROM OLD.header_line OR NEW.sheet_name IS DISTINCT FROM OLD.sheet_name
       OR NEW.failure_code IS DISTINCT FROM OLD.failure_code OR NEW.sheet_notes IS DISTINCT FROM OLD.sheet_notes THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'A leitura do arquivo é feita só pela fila.';
    END IF;
    IF NEW.status = 'discarded' THEN
        IF NEW.decided_by IS DISTINCT FROM actor OR NEW.content IS NOT NULL THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'O descarte registra quem descartou.';
        END IF;
        NEW.titles := NULL;
        RETURN NEW;
    END IF;
    IF OLD.status <> 'ready' OR NEW.status NOT IN ('ready','applied') THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Só o lote lido e pronto é ajustado ou aplicado.';
    END IF;
    IF NEW.status = 'applied' THEN
        IF NEW.decided_by IS DISTINCT FROM actor OR NOT canteiro.budget_sheet_writable(OLD.revision_id)
           OR NEW.mapping IS DISTINCT FROM OLD.mapping OR NEW.convention IS DISTINCT FROM OLD.convention
           OR NOT EXISTS (SELECT 1 FROM canteiro.budget_operations o WHERE o.tenant_id = NEW.tenant_id
               AND o.id = NEW.applied_operation_id AND o.revision_id = NEW.revision_id AND o.kind = 'import'
               AND o.actor_id = actor AND o.to_version = NEW.applied_version) THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Aplicar registra a operação de importação de quem enviou, com a reserva de edição vigente.';
        END IF;
        -- Resumo com as chaves conhecidas, contagens inteiras e o total depois igual à
        -- soma dos serviços ativos da revisão, na mesma transação.
        IF (SELECT array_agg(k ORDER BY k) FROM jsonb_object_keys(NEW.applied_summary) k)
               IS DISTINCT FROM ARRAY['niveis','servicos_alterados','servicos_incluidos','total_antes','total_depois']
           OR jsonb_typeof(NEW.applied_summary->'niveis') <> 'number'
           OR jsonb_typeof(NEW.applied_summary->'servicos_alterados') <> 'number'
           OR jsonb_typeof(NEW.applied_summary->'servicos_incluidos') <> 'number'
           OR NEW.applied_summary->>'total_antes' !~ '^[0-9]{1,18}\.[0-9]{2}$'
           OR NEW.applied_summary->>'total_depois' !~ '^[0-9]{1,18}\.[0-9]{2}$' THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'O resumo da importação tem contagens e totais em formato fixo.';
        END IF;
        total := NEW.applied_summary->>'total_depois';
        IF total::NUMERIC IS DISTINCT FROM (SELECT coalesce(sum(i.line_total), 0) FROM canteiro.budget_items i
            WHERE i.tenant_id = NEW.tenant_id AND i.revision_id = NEW.revision_id AND i.removed_at IS NULL) THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'O total depois da importação é a soma dos serviços da revisão.';
        END IF;
        NEW.titles := NULL;
    ELSIF NEW.decided_by IS NOT NULL OR NOT canteiro.budget_sheet_writable(OLD.revision_id) THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Ajustar o lote exige a reserva de edição vigente da revisão.';
    END IF;
    RETURN NEW;
END $$;

-- Linhas: gravadas só pela leitura em nome de quem enviou, com a reserva vigente da
-- transação; depois só a exclusão explícita muda.
CREATE OR REPLACE FUNCTION canteiro.guard_budget_sheet_import_row() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE parent RECORD;
BEGIN
    SELECT i.status, i.created_by, i.revision_id, i.lease, i.lease_until INTO parent FROM canteiro.budget_sheet_imports i
        WHERE i.tenant_id = NEW.tenant_id AND i.id = NEW.import_id;
    IF TG_OP = 'INSERT' THEN
        IF canteiro.budget_actor() IS NULL OR parent.created_by IS DISTINCT FROM canteiro.budget_actor()
           OR parent.status IS DISTINCT FROM 'queued' OR parent.lease IS NULL
           OR parent.lease IS DISTINCT FROM canteiro.budget_sheet_lease()
           OR parent.lease_until IS NULL OR parent.lease_until <= clock_timestamp() OR NEW.excluded THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'As linhas do lote vêm só da leitura na fila, com a reserva vigente.';
        END IF;
        RETURN NEW;
    END IF;
    IF NEW.cells IS DISTINCT FROM OLD.cells OR NEW.line IS DISTINCT FROM OLD.line OR NEW.import_id IS DISTINCT FROM OLD.import_id
       OR NEW.tenant_id IS DISTINCT FROM OLD.tenant_id
       OR parent.status IS DISTINCT FROM 'ready' OR parent.created_by IS DISTINCT FROM canteiro.budget_actor()
       OR NOT canteiro.budget_sheet_writable(parent.revision_id) THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Só quem enviou exclui ou devolve linhas do lote pronto, com a reserva de edição vigente.';
    END IF;
    RETURN NEW;
END $$;

-- Lote decidido: as linhas lidas não têm mais finalidade e são apagadas na mesma
-- transação (o resumo, a operação e a auditoria ficam).
CREATE FUNCTION canteiro.budget_sheet_import_decided() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
BEGIN
    DELETE FROM canteiro.budget_sheet_import_rows WHERE tenant_id = NEW.tenant_id AND import_id = NEW.id;
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION canteiro.budget_sheet_import_decided() FROM PUBLIC;
CREATE TRIGGER budget_sheet_import_decided AFTER UPDATE OF status ON canteiro.budget_sheet_imports
    FOR EACH ROW WHEN (NEW.status IN ('applied','discarded','failed') AND OLD.status IS DISTINCT FROM NEW.status)
    EXECUTE FUNCTION canteiro.budget_sheet_import_decided();

-- Fila justa entre empresas, sem conteúdo, com o autor de cada lote.
DROP FUNCTION canteiro.budget_sheet_imports_ready(INTEGER);
CREATE FUNCTION canteiro.budget_sheet_imports_waiting(maximum INTEGER) RETURNS TABLE(tenant_id UUID, id UUID, created_by UUID)
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT r.tenant_id, r.id, r.created_by FROM (
        SELECT i.tenant_id, i.id, i.created_by, i.created_at,
               row_number() OVER (PARTITION BY i.tenant_id ORDER BY i.created_at, i.id) AS turn
        FROM canteiro.budget_sheet_imports i
        WHERE i.status = 'queued' AND (i.lease_until IS NULL OR i.lease_until <= clock_timestamp())
    ) r
    ORDER BY r.turn, r.created_at, r.id
    LIMIT least(greatest(maximum, 1), 100)
$$;
REVOKE ALL ON FUNCTION canteiro.budget_sheet_imports_waiting(INTEGER) FROM PUBLIC;

-- Prazos: lote aberto há mais de 30 dias é encerrado; lote decidido há mais de 30 dias
-- perde o nome do arquivo. Devolve quantos lotes mudaram.
CREATE FUNCTION canteiro.budget_sheet_imports_expire(maximum INTEGER) RETURNS INTEGER
    LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE closed INTEGER; purged INTEGER;
BEGIN
    WITH due AS (
        SELECT i.tenant_id, i.id FROM canteiro.budget_sheet_imports i
        WHERE i.status IN ('queued','ready') AND i.created_at <= clock_timestamp() - interval '30 days'
          AND (i.lease_until IS NULL OR i.lease_until <= clock_timestamp())
        ORDER BY i.created_at LIMIT least(greatest(maximum, 1), 1000)
        FOR UPDATE SKIP LOCKED
    )
    UPDATE canteiro.budget_sheet_imports u SET status = 'failed', content = NULL, titles = NULL, lease = NULL,
        lease_until = NULL, failure_code = 'expired',
        failure_message = 'O lote ficou aberto por mais de 30 dias sem ser importado e foi encerrado. Envie o arquivo de novo para importar.',
        processed_at = coalesce(u.processed_at, clock_timestamp())
    FROM due WHERE u.tenant_id = due.tenant_id AND u.id = due.id;
    GET DIAGNOSTICS closed = ROW_COUNT;
    WITH due AS (
        SELECT i.tenant_id, i.id FROM canteiro.budget_sheet_imports i
        WHERE i.status IN ('applied','discarded','failed') AND NOT i.name_purged
          AND coalesce(i.decided_at, i.processed_at, i.created_at) <= clock_timestamp() - interval '30 days'
        ORDER BY i.created_at LIMIT least(greatest(maximum, 1), 1000)
        FOR UPDATE SKIP LOCKED
    )
    UPDATE canteiro.budget_sheet_imports u SET file_name = 'arquivo.' || u.file_kind, name_purged = true, titles = NULL
    FROM due WHERE u.tenant_id = due.tenant_id AND u.id = due.id;
    GET DIAGNOSTICS purged = ROW_COUNT;
    RETURN closed + purged;
END $$;
REVOKE ALL ON FUNCTION canteiro.budget_sheet_imports_expire(INTEGER) FROM PUBLIC;

-- Leitura: sem autor, nada; cada pessoa vê os próprios lotes na fila e, depois de
-- lidos, só de revisão que ainda lê. A manutenção (dona do esquema) altera e apaga.
DROP POLICY own_import ON canteiro.budget_sheet_imports;
CREATE POLICY own_import ON canteiro.budget_sheet_imports AS RESTRICTIVE
    USING (canteiro.owner_context()
           OR (created_by = canteiro.budget_actor()
               AND (status = 'queued' OR canteiro.budget_revision_visible(tenant_id, revision_id))))
    WITH CHECK (canteiro.owner_context() OR created_by = canteiro.budget_actor());
CREATE POLICY owner_maintenance ON canteiro.budget_sheet_imports FOR UPDATE
    USING (canteiro.owner_context()) WITH CHECK (canteiro.owner_context());
CREATE POLICY owner_maintenance ON canteiro.budget_sheet_import_rows FOR DELETE
    USING (canteiro.owner_context());
CREATE POLICY owner_queue ON canteiro.budget_sheet_import_rows FOR SELECT
    USING (canteiro.owner_context());

-- Lotes já decididos antes desta migração: linhas e títulos apagados agora.
DELETE FROM canteiro.budget_sheet_import_rows x USING canteiro.budget_sheet_imports i
    WHERE x.tenant_id = i.tenant_id AND x.import_id = i.id AND i.status IN ('applied','discarded','failed');
UPDATE canteiro.budget_sheet_imports SET titles = NULL
    WHERE status IN ('applied','discarded','failed') AND titles IS NOT NULL;

-- 5. Reserva de edição da revisão de orçamento (revisão 019 da correção 018, M2).
CREATE OR REPLACE FUNCTION canteiro.guard_budget_allocation() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE
    actor UUID := canteiro.budget_actor();
    row_type TEXT;
BEGIN
    IF TG_OP = 'INSERT' THEN row_type := NEW.entity_type; ELSE row_type := OLD.entity_type; END IF;
    IF row_type <> 'budget_revision' OR (TG_OP = 'UPDATE' AND NEW.entity_type <> 'budget_revision') THEN
        IF TG_OP = 'UPDATE' AND NEW.entity_type IS DISTINCT FROM OLD.entity_type THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'A reserva de edição não muda de objeto.';
        END IF;
        IF TG_OP = 'DELETE' THEN RETURN OLD; END IF;
        RETURN NEW;
    END IF;
    -- Vigente de outra pessoa: não muda; só o administrador apaga, e só de quem não é mais
    -- gestor ativo do orçamento da revisão.
    IF TG_OP <> 'INSERT' AND OLD.holder_id IS DISTINCT FROM actor AND OLD.expires_at > clock_timestamp() THEN
        IF TG_OP = 'UPDATE' THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'A reserva de edição vigente de outra pessoa não é tomada antes de vencer.';
        END IF;
        IF NOT canteiro.actor_is_admin() OR EXISTS (
            SELECT 1 FROM canteiro.budget_revisions r
            JOIN canteiro.budget_managers m ON m.tenant_id = r.tenant_id AND m.budget_id = r.budget_id
            WHERE r.tenant_id = OLD.tenant_id AND r.id = OLD.entity_id
              AND m.user_id = OLD.holder_id AND m.inactivated_at IS NULL) THEN
            RAISE EXCEPTION USING ERRCODE = '42501',
                MESSAGE = 'A reserva de edição vigente só é encerrada pelo administrador ao inativar o gestor.';
        END IF;
    END IF;
    IF TG_OP = 'DELETE' THEN RETURN OLD; END IF;
    -- A revisão reservada não muda; quem reserva ou renova é a própria pessoa, gestora
    -- com vínculo de edição do orçamento da revisão, numa sessão dela.
    IF TG_OP = 'UPDATE' AND NEW.entity_id IS DISTINCT FROM OLD.entity_id THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'A reserva de edição não muda de revisão.';
    END IF;
    -- Gravada agora: começa e é renovada no passado imediato e vence em até 300 s.
    IF NEW.acquired_at > clock_timestamp() OR NEW.renewed_at > clock_timestamp()
       OR NEW.expires_at > clock_timestamp() + interval '300 seconds' THEN
        RAISE EXCEPTION USING ERRCODE = '23514',
            MESSAGE = 'A reserva de edição da planilha vence em até 300 segundos a partir de agora.';
    END IF;
    IF actor IS NULL OR NEW.holder_id IS DISTINCT FROM actor
       OR NOT EXISTS (SELECT 1 FROM canteiro_auth.sessions s WHERE s.id = NEW.session_id AND s.user_id = actor)
       OR NOT EXISTS (SELECT 1 FROM canteiro.budget_revisions r WHERE r.tenant_id = NEW.tenant_id
           AND r.id = NEW.entity_id AND canteiro.budget_editor(r.budget_id)) THEN
        RAISE EXCEPTION USING ERRCODE = '42501',
            MESSAGE = 'Só a pessoa gestora com vínculo de edição do orçamento reserva a revisão, em nome próprio.';
    END IF;
    RETURN NEW;
END $$;
