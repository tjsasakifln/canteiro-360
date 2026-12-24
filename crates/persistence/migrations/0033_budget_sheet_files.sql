-- Importação e exportação da planilha orçamentária em CSV e XLSX (issue 19; decisão 0017).
--
-- 1. O arquivo enviado fica guardado só até a leitura na fila; depois o conteúdo é
--    apagado e permanecem o resumo criptográfico, o tamanho e as linhas lidas.
-- 2. A leitura roda no serviço de tarefas, no contexto da empresa e sem autor pessoal:
--    só lê o arquivo e grava as células como texto. Nenhuma fórmula é avaliada.
-- 3. A prévia e a confirmação rodam como a pessoa que enviou, com a reserva de edição
--    vigente da revisão; a gravação da planilha passa pelas mesmas conferências da
--    migração 0031 (autor, gestor com vínculo de edição, reserva, versão, estrutura).
-- 4. Cada lote é decidido uma vez: aplicado, descartado ou recusado pela leitura.

CREATE TABLE canteiro.budget_sheet_imports (
    tenant_id UUID NOT NULL,
    id UUID NOT NULL,
    budget_id UUID NOT NULL,
    revision_id UUID NOT NULL,
    file_name TEXT NOT NULL CHECK (char_length(btrim(file_name)) BETWEEN 1 AND 200 AND file_name !~ '[[:cntrl:]]'),
    file_kind TEXT NOT NULL CHECK (file_kind IN ('xlsx','csv')),
    file_size INTEGER NOT NULL CHECK (file_size BETWEEN 1 AND 10485760),
    file_sha256 TEXT NOT NULL CHECK (file_sha256 ~ '^[0-9a-f]{64}$'),
    content BYTEA,
    convention TEXT NOT NULL CHECK (convention IN ('pt_br','canonical')),
    status TEXT NOT NULL DEFAULT 'queued' CHECK (status IN ('queued','ready','failed','applied','discarded')),
    sheet_name TEXT CHECK (sheet_name IS NULL OR char_length(sheet_name) <= 200),
    header_line INTEGER CHECK (header_line IS NULL OR header_line BETWEEN 0 AND 100),
    titles JSONB CHECK (titles IS NULL OR jsonb_typeof(titles) = 'array'),
    mapping JSONB CHECK (mapping IS NULL OR jsonb_typeof(mapping) = 'object'),
    row_count INTEGER CHECK (row_count IS NULL OR row_count BETWEEN 0 AND 13000),
    failure_code TEXT CHECK (failure_code IS NULL OR failure_code ~ '^[a-z_]{2,40}$'),
    failure_message TEXT CHECK (failure_message IS NULL OR char_length(failure_message) BETWEEN 2 AND 500),
    lease UUID,
    lease_until TIMESTAMPTZ,
    attempts INTEGER NOT NULL DEFAULT 0 CHECK (attempts BETWEEN 0 AND 10),
    processed_at TIMESTAMPTZ,
    applied_operation_id UUID,
    applied_version BIGINT CHECK (applied_version IS NULL OR applied_version > 1),
    applied_summary JSONB CHECK (applied_summary IS NULL OR jsonb_typeof(applied_summary) = 'object'),
    decided_by UUID REFERENCES canteiro_auth.users(id),
    decided_at TIMESTAMPTZ,
    created_by UUID NOT NULL REFERENCES canteiro_auth.users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, budget_id) REFERENCES canteiro.budgets(tenant_id, id),
    FOREIGN KEY (tenant_id, revision_id) REFERENCES canteiro.budget_revisions(tenant_id, id),
    FOREIGN KEY (tenant_id, applied_operation_id) REFERENCES canteiro.budget_operations(tenant_id, id),
    CHECK ((status = 'queued') = (content IS NOT NULL)),
    CHECK (content IS NULL OR octet_length(content) = file_size),
    CHECK ((status = 'applied') = (applied_operation_id IS NOT NULL AND applied_version IS NOT NULL AND applied_summary IS NOT NULL)),
    CHECK ((status IN ('applied','discarded')) = (decided_by IS NOT NULL AND decided_at IS NOT NULL)),
    CHECK ((status = 'failed') = (failure_code IS NOT NULL AND failure_message IS NOT NULL)),
    CHECK (status <> 'ready' OR (header_line IS NOT NULL AND titles IS NOT NULL AND mapping IS NOT NULL AND row_count IS NOT NULL))
);
-- O mesmo arquivo da mesma pessoa para a mesma revisão abre o lote que já está em aberto.
CREATE UNIQUE INDEX budget_sheet_imports_open ON canteiro.budget_sheet_imports (tenant_id, revision_id, created_by, file_sha256)
    WHERE status IN ('queued','ready');
CREATE INDEX budget_sheet_imports_queue ON canteiro.budget_sheet_imports (created_at) WHERE status = 'queued';
CREATE INDEX budget_sheet_imports_revision ON canteiro.budget_sheet_imports (tenant_id, revision_id, created_by, created_at DESC);

CREATE TABLE canteiro.budget_sheet_import_rows (
    tenant_id UUID NOT NULL,
    import_id UUID NOT NULL,
    line INTEGER NOT NULL CHECK (line BETWEEN 1 AND 1048576),
    cells JSONB NOT NULL CHECK (jsonb_typeof(cells) = 'array' AND jsonb_array_length(cells) <= 40),
    excluded BOOLEAN NOT NULL DEFAULT false,
    PRIMARY KEY (tenant_id, import_id, line),
    FOREIGN KEY (tenant_id, import_id) REFERENCES canteiro.budget_sheet_imports(tenant_id, id)
);

-- Lote enviado pela própria pessoa, gestor com reserva de edição da revisão, na fila.
-- A leitura (sem autor) só sai da fila para pronto ou recusado e apaga o conteúdo.
-- A pessoa que enviou ajusta o mapeamento enquanto pronto, aplica com a reserva
-- vigente ou descarta. Nenhuma outra mudança vale, e o que foi decidido não muda.
CREATE FUNCTION canteiro.guard_budget_sheet_import() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE actor UUID := canteiro.budget_actor();
BEGIN
    IF TG_OP = 'INSERT' THEN
        IF actor IS NULL OR NEW.created_by IS DISTINCT FROM actor OR NEW.status <> 'queued' OR NEW.attempts <> 0
           OR NEW.lease IS NOT NULL OR NEW.processed_at IS NOT NULL OR NEW.header_line IS NOT NULL THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'O lote entra na fila em nome de quem envia.';
        END IF;
        IF NOT canteiro.budget_sheet_writable(NEW.revision_id) OR NOT EXISTS (SELECT 1 FROM canteiro.budget_revisions r
            WHERE r.tenant_id = NEW.tenant_id AND r.id = NEW.revision_id AND r.budget_id = NEW.budget_id) THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Importar exige a reserva de edição vigente da revisão.';
        END IF;
        RETURN NEW;
    END IF;
    IF (to_jsonb(NEW) - ARRAY['status','content','sheet_name','header_line','titles','mapping','convention','row_count',
            'failure_code','failure_message','lease','lease_until','attempts','processed_at','applied_operation_id',
            'applied_version','applied_summary','decided_by','decided_at'])
       IS DISTINCT FROM (to_jsonb(OLD) - ARRAY['status','content','sheet_name','header_line','titles','mapping','convention','row_count',
            'failure_code','failure_message','lease','lease_until','attempts','processed_at','applied_operation_id',
            'applied_version','applied_summary','decided_by','decided_at']) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Arquivo, revisão e autoria do lote não mudam.';
    END IF;
    IF OLD.status IN ('applied','discarded','failed') AND NOT (OLD.status = 'failed' AND NEW.status = 'discarded') THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Lote já decidido não muda.';
    END IF;
    IF actor IS NULL THEN
        -- Serviço de tarefas: reserva e leitura do lote na fila.
        IF OLD.status <> 'queued' OR NEW.status NOT IN ('queued','ready','failed')
           OR NEW.decided_by IS NOT NULL OR NEW.applied_operation_id IS NOT NULL
           OR NEW.convention IS DISTINCT FROM OLD.convention
           OR (NEW.status = 'queued' AND NEW.content IS DISTINCT FROM OLD.content)
           OR (NEW.status <> 'queued' AND NEW.processed_at IS NULL) THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'A leitura só tira da fila o lote reservado.';
        END IF;
        RETURN NEW;
    END IF;
    IF actor IS DISTINCT FROM OLD.created_by THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Só quem enviou o lote decide sobre ele.';
    END IF;
    IF NEW.lease IS DISTINCT FROM OLD.lease OR NEW.lease_until IS DISTINCT FROM OLD.lease_until
       OR NEW.attempts IS DISTINCT FROM OLD.attempts OR NEW.processed_at IS DISTINCT FROM OLD.processed_at
       OR NEW.content IS DISTINCT FROM OLD.content AND NEW.status <> 'discarded'
       OR NEW.row_count IS DISTINCT FROM OLD.row_count OR NEW.titles IS DISTINCT FROM OLD.titles
       OR NEW.header_line IS DISTINCT FROM OLD.header_line OR NEW.sheet_name IS DISTINCT FROM OLD.sheet_name
       OR NEW.failure_code IS DISTINCT FROM OLD.failure_code THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'A leitura do arquivo é feita só pela fila.';
    END IF;
    IF NEW.status = 'discarded' THEN
        IF NEW.decided_by IS DISTINCT FROM actor OR NEW.content IS NOT NULL THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'O descarte registra quem descartou.';
        END IF;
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
    ELSIF NEW.decided_by IS NOT NULL OR NOT canteiro.budget_sheet_writable(OLD.revision_id) THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Ajustar o lote exige a reserva de edição vigente da revisão.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_budget_sheet_import() FROM PUBLIC;
CREATE TRIGGER guard_budget_sheet_import BEFORE INSERT OR UPDATE ON canteiro.budget_sheet_imports
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_budget_sheet_import();

-- Linhas: gravadas só pela leitura do lote reservado; depois só a exclusão explícita
-- muda, pela pessoa que enviou, com o lote pronto e a reserva vigente.
CREATE FUNCTION canteiro.guard_budget_sheet_import_row() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE parent RECORD;
BEGIN
    SELECT i.status, i.created_by, i.revision_id, i.lease_until INTO parent FROM canteiro.budget_sheet_imports i
        WHERE i.tenant_id = NEW.tenant_id AND i.id = NEW.import_id;
    IF TG_OP = 'INSERT' THEN
        IF canteiro.budget_actor() IS NOT NULL OR parent.status IS DISTINCT FROM 'queued'
           OR parent.lease_until IS NULL OR parent.lease_until <= clock_timestamp() OR NEW.excluded THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'As linhas do lote vêm só da leitura na fila.';
        END IF;
        RETURN NEW;
    END IF;
    IF NEW.cells IS DISTINCT FROM OLD.cells OR NEW.line IS DISTINCT FROM OLD.line OR NEW.import_id IS DISTINCT FROM OLD.import_id
       OR parent.status IS DISTINCT FROM 'ready' OR parent.created_by IS DISTINCT FROM canteiro.budget_actor()
       OR NOT canteiro.budget_sheet_writable(parent.revision_id) THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Só quem enviou exclui ou devolve linhas do lote pronto, com a reserva de edição vigente.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_budget_sheet_import_row() FROM PUBLIC;
CREATE TRIGGER guard_budget_sheet_import_row BEFORE INSERT OR UPDATE ON canteiro.budget_sheet_import_rows
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_budget_sheet_import_row();

-- Fila justa entre empresas, sem conteúdo: a primeira de cada empresa vem antes da
-- segunda de qualquer empresa. Lote com três tentativas interrompidas sai da fila e é
-- encerrado pela leitura como recusado.
CREATE FUNCTION canteiro.budget_sheet_imports_ready(maximum INTEGER) RETURNS TABLE(tenant_id UUID, id UUID)
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT r.tenant_id, r.id FROM (
        SELECT i.tenant_id, i.id, i.created_at,
               row_number() OVER (PARTITION BY i.tenant_id ORDER BY i.created_at, i.id) AS turn
        FROM canteiro.budget_sheet_imports i
        WHERE i.status = 'queued' AND (i.lease_until IS NULL OR i.lease_until <= clock_timestamp())
    ) r
    ORDER BY r.turn, r.created_at, r.id
    LIMIT least(greatest(maximum, 1), 100)
$$;
REVOKE ALL ON FUNCTION canteiro.budget_sheet_imports_ready(INTEGER) FROM PUBLIC;

DO $$
DECLARE t TEXT;
BEGIN
    FOREACH t IN ARRAY ARRAY['budget_sheet_imports','budget_sheet_import_rows'] LOOP
        EXECUTE format('ALTER TABLE canteiro.%I ENABLE ROW LEVEL SECURITY', t);
        EXECUTE format('ALTER TABLE canteiro.%I FORCE ROW LEVEL SECURITY', t);
        EXECUTE format('CREATE POLICY tenant_isolation ON canteiro.%I USING (tenant_id = NULLIF(current_setting(''canteiro.tenant_id'', true), '''')::UUID) WITH CHECK (tenant_id = NULLIF(current_setting(''canteiro.tenant_id'', true), '''')::UUID)', t);
        EXECUTE format('REVOKE ALL ON canteiro.%I FROM PUBLIC', t);
    END LOOP;
END $$;
-- A função da fila (dona do esquema) lista os lotes na fila de todas as empresas, sem
-- conteúdo; só leitura.
CREATE POLICY owner_queue ON canteiro.budget_sheet_imports FOR SELECT USING (canteiro.owner_context());
-- Cada pessoa vê só os próprios lotes, e só de revisão que ainda lê. A leitura na fila
-- (sem autor) vê os lotes da empresa do contexto.
CREATE POLICY own_import ON canteiro.budget_sheet_imports AS RESTRICTIVE
    USING (canteiro.budget_actor() IS NULL
           OR (created_by = canteiro.budget_actor() AND canteiro.budget_revision_visible(tenant_id, revision_id)))
    WITH CHECK (canteiro.budget_actor() IS NULL OR created_by = canteiro.budget_actor());
-- Subconsulta sem correlação: o plano confere a visibilidade dos lotes uma vez, e não a
-- cada uma das até 13.000 linhas do arquivo.
CREATE POLICY own_import ON canteiro.budget_sheet_import_rows AS RESTRICTIVE
    USING ((tenant_id, import_id) IN (SELECT i.tenant_id, i.id FROM canteiro.budget_sheet_imports i));

-- Leitura da planilha em escala (10.000 serviços): a regra de leitura da 0031 chamava a
-- função de visibilidade da revisão a cada linha. A mesma regra, escrita como subconsulta
-- sem correlação, confere as revisões visíveis uma vez por consulta. O resultado é o
-- mesmo: a subconsulta passa pelas mesmas políticas de budget_revisions que a função.
DO $$
DECLARE t TEXT;
BEGIN
    FOREACH t IN ARRAY ARRAY['budget_nodes','budget_items','budget_operations','budget_schedules',
        'budget_schedule_periods','budget_schedule_cells'] LOOP
        EXECUTE format('DROP POLICY budget_reader ON canteiro.%I', t);
        EXECUTE format('CREATE POLICY budget_reader ON canteiro.%I AS RESTRICTIVE FOR SELECT USING ((tenant_id, revision_id) IN (SELECT r.tenant_id, r.id FROM canteiro.budget_revisions r))', t);
    END LOOP;
END $$;
