-- Correção da revisão da issue 20 (revisão 020: I3 e M6 da issue 20; N2 e N6 da
-- correção 019). Decisão 0018, seção "Correção da revisão 020".
--
-- 1. Reserva de edição de revisão de orçamento só para a revisão em conferência e sem
--    contrato (N6): a revisão aprovada ou vinculada não é reservada nem renovada, e a
--    regra "revisão aprovada não muda" passa a ter duas camadas no banco (I3).
-- 2. A revisão em conferência vinculada a contrato não conta como "em preparação": não
--    impede nova revisão da variação (M6). O índice único parcial passa a excluí-la.
-- 3. Guarda dos lotes de importação (N2): o lote aberto encerrado pelo prazo de 30 dias
--    perde o nome do arquivo e o da aba no próprio encerramento (o prazo conta do envio);
--    o lote decidido perde, depois de 30 dias, também o nome da aba.

-- 1. Reserva de edição.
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
    -- Revisão 020, I3 e revisão 019 da correção 018, N6: só a revisão em conferência e
    -- sem contrato é reservada ou renovada; a aprovada ou vinculada fica para consulta.
    IF NOT EXISTS (SELECT 1 FROM canteiro.budget_revisions r WHERE r.tenant_id = NEW.tenant_id
           AND r.id = NEW.entity_id AND r.state = 'in_review' AND NOT r.contract_linked) THEN
        RAISE EXCEPTION USING ERRCODE = '42501',
            MESSAGE = 'Só a revisão em conferência e sem contrato é reservada para edição; a aprovada ou vinculada fica para consulta.';
    END IF;
    RETURN NEW;
END $$;

-- 2. Uma revisão em preparação por variação, sem contar a vinculada a contrato.
DROP INDEX canteiro.budget_revisions_preparing;
CREATE UNIQUE INDEX budget_revisions_preparing ON canteiro.budget_revisions (tenant_id, variation_id)
    WHERE state = 'in_review' AND NOT contract_linked;

-- 3. Guarda dos lotes de importação.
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
        -- Encerramento do lote aberto vencido: o nome do arquivo e o da aba saem junto
        -- (revisão 020, N2: o prazo conta do envio).
        IF OLD.status IN ('queued','ready') AND NEW.status = 'failed' AND NEW.failure_code = 'expired'
           AND NEW.content IS NULL AND NEW.titles IS NULL AND NEW.lease IS NULL
           AND NEW.name_purged AND NEW.file_name = 'arquivo.' || NEW.file_kind AND NEW.sheet_name IS NULL
           AND (to_jsonb(NEW) - ARRAY['status','content','titles','lease','lease_until','failure_code','failure_message','processed_at','file_name','name_purged','sheet_name'])
               = (to_jsonb(OLD) - ARRAY['status','content','titles','lease','lease_until','failure_code','failure_message','processed_at','file_name','name_purged','sheet_name']) THEN
            RETURN NEW;
        END IF;
        IF OLD.status IN ('applied','discarded','failed') AND NEW.titles IS NULL
           AND (to_jsonb(NEW) - ARRAY['file_name','name_purged','titles','sheet_name']) = (to_jsonb(OLD) - ARRAY['file_name','name_purged','titles','sheet_name'])
           AND ((NEW.file_name = OLD.file_name AND NEW.name_purged = OLD.name_purged AND NEW.sheet_name IS NOT DISTINCT FROM OLD.sheet_name)
                OR (NEW.name_purged AND NEW.file_name = 'arquivo.' || NEW.file_kind AND NEW.sheet_name IS NULL)) THEN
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

CREATE OR REPLACE FUNCTION canteiro.budget_sheet_imports_expire(maximum INTEGER) RETURNS INTEGER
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
        processed_at = coalesce(u.processed_at, clock_timestamp()),
        file_name = 'arquivo.' || u.file_kind, name_purged = true, sheet_name = NULL
    FROM due WHERE u.tenant_id = due.tenant_id AND u.id = due.id;
    GET DIAGNOSTICS closed = ROW_COUNT;
    WITH due AS (
        SELECT i.tenant_id, i.id FROM canteiro.budget_sheet_imports i
        WHERE i.status IN ('applied','discarded','failed') AND NOT i.name_purged
          AND coalesce(i.decided_at, i.processed_at, i.created_at) <= clock_timestamp() - interval '30 days'
        ORDER BY i.created_at LIMIT least(greatest(maximum, 1), 1000)
        FOR UPDATE SKIP LOCKED
    )
    UPDATE canteiro.budget_sheet_imports u SET file_name = 'arquivo.' || u.file_kind, name_purged = true,
        titles = NULL, sheet_name = NULL
    FROM due WHERE u.tenant_id = due.tenant_id AND u.id = due.id;
    GET DIAGNOSTICS purged = ROW_COUNT;
    RETURN closed + purged;
END $$;
REVOKE ALL ON FUNCTION canteiro.budget_sheet_imports_expire(INTEGER) FROM PUBLIC;

-- Lotes que já perderam o nome do arquivo antes desta migração: o nome da aba sai agora.
UPDATE canteiro.budget_sheet_imports SET sheet_name = NULL
    WHERE name_purged AND sheet_name IS NOT NULL;
