-- Issue 30 e issue 29: correção das revisões 030 e 029-fix (decisões 0027 e 0028).
--
-- 1. Recusa do banco marcada (HINT) para a aplicação repassar o motivo (030, I6).
-- 2. Alcance da paralisação: a retomada e o ajuste do contrato inteiro conferem o maior
--    término entre o contrato inteiro e cada grupo (030, B1).
-- 3. Retomada com emissão a partir do início da paralisação; ordem de paralisação com
--    emissão a partir do início da execução (030, I3 e M5).
-- 4. Registro aprovado que sustentou reprogramação não é descartado (030, M1).
-- 5. Diário trava os contratos dos serviços antes de conferir a paralisação (030, I2).
-- 6. Último serviço executado por frente, para a aplicação conferir antes (030, I6).
-- 7. Troca de responsável da NC guarda o anterior e o novo (029-fix, I-2).
-- 8. Versão da codificação do resumo gravada na revisão emitida (029-fix, m-7).
-- 9. Entrega da advertência confere a revisão superada sob trava da advertência (029-fix, m-1).
-- 10. Cópia por e-mail com limite de tentativas repetido no banco (029-fix, I-1).

-- ---------------------------------------------------------------------------------------
-- 1. Recusa marcada. A mensagem é sempre texto próprio em português, sem nome de tabela;
--    a marca separa essa recusa das de privilégio e de segurança por linha, que não são
--    mostradas.
CREATE OR REPLACE FUNCTION canteiro.contract_refuse(p_message TEXT) RETURNS void LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = p_message, HINT = 'canteiro:recusa';
END $$;

-- ---------------------------------------------------------------------------------------
-- 2. Alcance da paralisação (cálculos 9.3). Para um grupo, a própria frente. Para o
--    contrato inteiro, o contrato inteiro e cada grupo do cronograma aprovado vigente ou com
--    paralisação: prazo formal da frente, mais os dias pendentes dela (sem a paralisação
--    informada) quando pedido, mais os dias do ato. Devolve a frente de maior término, nula
--    no contrato inteiro em empate.
CREATE FUNCTION canteiro.contract_front_reach(p_tenant UUID, p_contract UUID, p_group TEXT, p_except UUID, p_days INTEGER,
    p_pending BOOLEAN, OUT front TEXT, OUT reach DATE)
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    WITH fronts AS (
        SELECT p_group AS code
        UNION
        SELECT g.group_code FROM canteiro.contract_schedule_groups g
            WHERE p_group IS NULL AND g.tenant_id = p_tenant AND g.schedule_id = (SELECT s.id FROM canteiro.contract_schedules s
                WHERE s.tenant_id = p_tenant AND s.contract_id = p_contract AND s.state = 'approved' ORDER BY s.number DESC LIMIT 1)
        UNION
        SELECT x.group_code FROM canteiro.contract_pauses x
            WHERE p_group IS NULL AND x.tenant_id = p_tenant AND x.contract_id = p_contract AND x.group_code IS NOT NULL
              AND x.state <> 'discarded')
    SELECT f.code, canteiro.contract_formal_end(p_tenant, p_contract, f.code)
        + CASE WHEN p_pending THEN canteiro.contract_pending_days(p_tenant, p_contract, f.code, p_except) ELSE 0 END + p_days
    FROM fronts f ORDER BY 2 DESC NULLS FIRST, 1 NULLS FIRST LIMIT 1
$$;
REVOKE ALL ON FUNCTION canteiro.contract_front_reach(UUID, UUID, TEXT, UUID, INTEGER, BOOLEAN) FROM PUBLIC;

-- Contenção pela vigência com a frente que passa do fim: sem saída que o sistema recuse.
CREATE FUNCTION canteiro.contract_pause_beyond_front(p_front TEXT, p_end DATE, p_valid_to DATE) RETURNS TEXT
    LANGUAGE sql IMMUTABLE SET search_path = pg_catalog AS $$
    SELECT 'A projeção do término da execução' || CASE WHEN p_front IS NULL THEN '' ELSE ' do grupo ' || p_front END || ', '
        || coalesce(to_char(p_end, 'DD/MM/YYYY'), 'sem data') || ', passa do fim da vigência, '
        || to_char(p_valid_to, 'DD/MM/YYYY') || '. A retomada e a consolidação com esse prazo ficam bloqueadas: ampliar a vigência depende de aditivo, que ainda não existe nesta versão.'
$$;
REVOKE ALL ON FUNCTION canteiro.contract_pause_beyond_front(TEXT, DATE, DATE) FROM PUBLIC;

-- ---------------------------------------------------------------------------------------
-- 3. Emissão da ordem de paralisação a partir do início da execução (dispara depois da
--    guarda principal, na ordem dos nomes).
CREATE FUNCTION canteiro.guard_contract_pause_issue() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE started DATE;
BEGIN
    SELECT o.start_date INTO started FROM canteiro.contract_start_orders o
        WHERE o.tenant_id = NEW.tenant_id AND o.contract_id = NEW.contract_id AND o.state = 'authorized';
    IF started IS NULL OR NEW.issued_on < started THEN
        PERFORM canteiro.contract_refuse('A emissão da ordem de paralisação não antecede o início da execução, '
            || coalesce(to_char(started, 'DD/MM/YYYY'), 'ainda não autorizado') || '. Confira a data no termo assinado.');
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_contract_pause_issue() FROM PUBLIC;
CREATE TRIGGER guard_contract_pause_issue BEFORE INSERT ON canteiro.contract_pauses
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_contract_pause_issue();

-- ---------------------------------------------------------------------------------------
-- Guardas da retomada (2 e 3), do registro de ajuste (2 e 4) e do diário (5), substituídas
-- com os mesmos privilégios.
CREATE OR REPLACE FUNCTION canteiro.guard_contract_resume_order() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE actor UUID := canteiro.contract_actor(); c canteiro.contracts; p canteiro.contract_pauses; top INTEGER; why TEXT;
    today DATE := canteiro.contract_today(); last_on DATE; projected DATE; front TEXT; reach DATE;
BEGIN
    IF TG_OP = 'DELETE' THEN
        PERFORM canteiro.contract_refuse('Ordem de retomada não é apagada: em preparação é descartada com motivo; autorizada fica no histórico.');
    END IF;
    IF actor IS NULL OR NEW.tenant_id IS DISTINCT FROM NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID THEN
        PERFORM canteiro.contract_refuse('A retomada muda só pela pessoa da transação, na empresa da sessão.');
    END IF;
    SELECT * INTO c FROM canteiro.contracts WHERE tenant_id = NEW.tenant_id AND id = NEW.contract_id FOR UPDATE;
    SELECT * INTO p FROM canteiro.contract_pauses WHERE tenant_id = NEW.tenant_id AND id = NEW.pause_id FOR UPDATE;
    IF NOT FOUND OR p.contract_id IS DISTINCT FROM NEW.contract_id OR c.state IS DISTINCT FROM 'formalized' THEN
        PERFORM canteiro.contract_refuse('A retomada aponta uma paralisação deste contrato formalizado.');
    END IF;
    IF TG_OP = 'INSERT' THEN
        IF NOT canteiro.contract_manager(NEW.contract_id) OR NEW.created_by IS DISTINCT FROM actor OR NEW.updated_by IS DISTINCT FROM actor THEN
            PERFORM canteiro.contract_refuse('Só gestor ativo do contrato, em nome próprio, prepara a ordem de retomada.');
        END IF;
        IF NEW.state <> 'draft' OR NEW.authorized_by IS NOT NULL OR NEW.discarded_by IS NOT NULL THEN
            PERFORM canteiro.contract_refuse('A ordem de retomada nasce em preparação.');
        END IF;
        IF p.state <> 'paused' THEN
            PERFORM canteiro.contract_refuse('Só paralisação autorizada e ainda aberta recebe ordem de retomada. Repetir não cria outro intervalo.');
        END IF;
        IF (p.group_code IS NULL AND c.execution_status IS DISTINCT FROM 'paused')
           OR (p.group_code IS NOT NULL AND c.execution_status IS DISTINCT FROM 'in_progress') THEN
            PERFORM canteiro.contract_refuse('A situação do contrato não permite a retomada agora: pendência administrativa aberta é encerrada antes.');
        END IF;
        -- Revisão 030, I3 e M5: a emissão não retrocede antes do início da paralisação.
        IF NEW.issued_on > today OR NEW.issued_on < p.start_on OR NEW.issued_on > NEW.resume_on OR NEW.resume_on <= p.start_on THEN
            PERFORM canteiro.contract_refuse('A emissão da retomada fica entre o início da paralisação, ' || to_char(p.start_on, 'DD/MM/YYYY')
                || ', e hoje, sem passar da data da retomada, e a retomada fica depois do início da paralisação.');
        END IF;
        NEW.days := NEW.resume_on - p.start_on;
        projected := canteiro.contract_formal_end(NEW.tenant_id, NEW.contract_id, p.group_code)
            + canteiro.contract_pending_days(NEW.tenant_id, NEW.contract_id, p.group_code, p.id) + NEW.days;
        -- Revisão 030, B1: o maior término entre as frentes alcançadas (o contrato inteiro
        -- alcança cada grupo, com os ajustes e os dias pendentes do grupo).
        SELECT x.front, x.reach INTO front, reach FROM canteiro.contract_front_reach(NEW.tenant_id, NEW.contract_id, p.group_code, p.id, NEW.days, true) x;
        IF projected IS NULL OR reach IS NULL OR reach > c.valid_to THEN
            PERFORM canteiro.contract_refuse(canteiro.contract_pause_beyond_front(front, coalesce(reach, projected), c.valid_to));
        END IF;
        IF NOT canteiro.contract_document_signed(NEW.tenant_id, NEW.contract_id, NEW.document_id, NEW.document_version_id, NEW.document_sha256)
           OR canteiro.contract_document_taken(NEW.tenant_id, NEW.contract_id, NEW.document_id) THEN
            PERFORM canteiro.contract_refuse('A ordem de retomada usa documento próprio da categoria Contrato, assinado na versão vigente, ainda não usado por outro ato do contrato.');
        END IF;
        SELECT max(number) INTO top FROM canteiro.contract_resume_orders WHERE tenant_id = NEW.tenant_id AND pause_id = NEW.pause_id;
        NEW.number := coalesce(top, 0) + 1;
        IF NEW.number > 99 THEN
            PERFORM canteiro.contract_refuse('A paralisação chegou ao limite de 99 ordens de retomada.');
        END IF;
        NEW.projected_end := projected;
        NEW.valid_to := c.valid_to;
        NEW.contract_version := c.version;
        NEW.version := 1;
        NEW.created_at := clock_timestamp();
        NEW.updated_at := NEW.created_at;
        RETURN NEW;
    END IF;
    IF (to_jsonb(NEW) - ARRAY['state','version','updated_by','updated_at','authorized_by','authorized_at','authorization_grant_id',
            'authorization_grant_version','authorized_txid','discarded_by','discarded_at','discard_reason'])
       IS DISTINCT FROM (to_jsonb(OLD) - ARRAY['state','version','updated_by','updated_at','authorized_by','authorized_at','authorization_grant_id',
            'authorization_grant_version','authorized_txid','discarded_by','discarded_at','discard_reason']) THEN
        PERFORM canteiro.contract_refuse('Datas, dias, projeção, justificativa e documento da retomada são gravados na preparação e não mudam; para mudar, descarte e prepare outra.');
    END IF;
    IF OLD.state <> 'draft' THEN
        PERFORM canteiro.contract_refuse('Ordem de retomada autorizada ou descartada é definitiva: nada muda. Repetir não cria outro intervalo nem soma dias.');
    END IF;
    IF NEW.updated_by IS DISTINCT FROM actor OR NEW.version <> OLD.version + 1 THEN
        PERFORM canteiro.contract_refuse('Cada mudança da retomada é da pessoa da transação e avança a versão.');
    END IF;
    NEW.updated_at := clock_timestamp();
    IF NEW.state = 'discarded' THEN
        IF NOT canteiro.contract_manager(NEW.contract_id) OR NEW.discarded_by IS DISTINCT FROM actor OR NEW.authorized_by IS NOT NULL THEN
            PERFORM canteiro.contract_refuse('Só gestor ativo do contrato descarta a ordem de retomada em preparação, em nome próprio, com motivo.');
        END IF;
        NEW.discarded_at := clock_timestamp();
        RETURN NEW;
    END IF;
    IF NEW.state <> 'authorized' OR NEW.discarded_by IS NOT NULL OR NEW.authorized_by IS DISTINCT FROM actor THEN
        PERFORM canteiro.contract_refuse('A ordem de retomada em preparação só é autorizada ou descartada, em nome próprio.');
    END IF;
    why := canteiro.contract_pause_decider(NEW.tenant_id, NEW.contract_id, NEW.authorization_grant_id, NEW.authorization_grant_version,
        'formalize_contract', ARRAY[OLD.created_by, p.created_by], c.declared_value);
    IF why IS NOT NULL THEN
        PERFORM canteiro.contract_refuse('Autorizar a retomada exige Formalizar contrato com alçada para o valor. ' || why);
    END IF;
    IF p.state <> 'paused' THEN
        PERFORM canteiro.contract_refuse('A paralisação já foi retomada: repetir não cria outro intervalo nem soma dias.');
    END IF;
    IF (p.group_code IS NULL AND c.execution_status IS DISTINCT FROM 'paused')
       OR (p.group_code IS NOT NULL AND c.execution_status IS DISTINCT FROM 'in_progress') OR c.version <> OLD.contract_version THEN
        PERFORM canteiro.contract_refuse('O contrato mudou depois da preparação da retomada ou está em pendência administrativa. Encerre a pendência, descarte esta ordem e prepare outra.');
    END IF;
    IF OLD.resume_on > today THEN
        PERFORM canteiro.contract_refuse('A data de retomada ainda não chegou: a ordem é autorizada a partir desse dia.');
    END IF;
    last_on := canteiro.contract_last_status_on(NEW.tenant_id, NEW.contract_id);
    IF last_on IS NOT NULL AND OLD.resume_on < last_on THEN
        PERFORM canteiro.contract_refuse('A retomada antecede o último registro de situação do contrato. Descarte esta ordem e prepare outra.');
    END IF;
    projected := canteiro.contract_formal_end(NEW.tenant_id, NEW.contract_id, p.group_code)
        + canteiro.contract_pending_days(NEW.tenant_id, NEW.contract_id, p.group_code, p.id) + OLD.days;
    -- Revisão 030, B1: o maior término entre as frentes alcançadas (o contrato inteiro
    -- alcança cada grupo, com os ajustes e os dias pendentes do grupo).
    SELECT x.front, x.reach INTO front, reach FROM canteiro.contract_front_reach(NEW.tenant_id, NEW.contract_id, p.group_code, p.id, OLD.days, true) x;
    IF projected IS NULL OR reach IS NULL OR reach > c.valid_to THEN
        PERFORM canteiro.contract_refuse(canteiro.contract_pause_beyond_front(front, coalesce(reach, projected), c.valid_to));
    END IF;
    IF NOT canteiro.contract_document_signed(NEW.tenant_id, NEW.contract_id, OLD.document_id, OLD.document_version_id, OLD.document_sha256) THEN
        PERFORM canteiro.contract_refuse('O documento da retomada deixou de estar assinado na versão vigente.');
    END IF;
    NEW.authorized_at := clock_timestamp();
    NEW.authorized_txid := txid_current();
    RETURN NEW;
END $$;

-- Revisão 030, M1: o registro aprovado e ainda não aplicado pode ser descartado (decisão
-- 0028, P14), salvo quando já sustentou a reprogramação (gatilho abaixo). A restrição da 0057
-- exigia aprovação vazia no descartado e, com o gatilho, impedia todo descarte do aprovado.
DO $$
DECLARE n TEXT;
BEGIN
    SELECT c.conname INTO STRICT n FROM pg_constraint c WHERE c.conrelid = 'canteiro.contract_term_adjustments'::regclass
        AND c.contype = 'c' AND pg_get_constraintdef(c.oid) LIKE '%approved_by IS NOT NULL%approval_grant_version IS NULL%';
    EXECUTE format('ALTER TABLE canteiro.contract_term_adjustments DROP CONSTRAINT %I', n);
END $$;
ALTER TABLE canteiro.contract_term_adjustments ADD CONSTRAINT contract_term_adjustments_approval
    CHECK ((state = 'draft' AND approved_by IS NULL) OR (state IN ('approved','applied') AND approved_by IS NOT NULL) OR state = 'discarded'),
    ADD CONSTRAINT contract_term_adjustments_approval_fields
    CHECK ((approved_by IS NULL) = (approved_at IS NULL) AND (approved_by IS NULL) = (approval_grant_id IS NULL)
        AND (approval_grant_id IS NULL) = (approval_grant_version IS NULL));

CREATE OR REPLACE FUNCTION canteiro.guard_contract_term_adjustment() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE actor UUID := canteiro.contract_actor(); c canteiro.contracts; p canteiro.contract_pauses; so canteiro.contract_start_orders;
    cur canteiro.contract_schedules; top INTEGER; why TEXT; formal DATE; front TEXT; reach DATE; used INTEGER;
BEGIN
    IF TG_OP = 'DELETE' THEN
        PERFORM canteiro.contract_refuse('Registro de ajuste de prazo não é apagado: antes da aplicação é descartado com motivo; aplicado fica no histórico.');
    END IF;
    IF actor IS NULL OR NEW.tenant_id IS DISTINCT FROM NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID THEN
        PERFORM canteiro.contract_refuse('O registro de ajuste muda só pela pessoa da transação, na empresa da sessão.');
    END IF;
    SELECT * INTO c FROM canteiro.contracts WHERE tenant_id = NEW.tenant_id AND id = NEW.contract_id FOR UPDATE;
    SELECT * INTO p FROM canteiro.contract_pauses WHERE tenant_id = NEW.tenant_id AND id = NEW.pause_id;
    IF NOT FOUND OR p.contract_id IS DISTINCT FROM NEW.contract_id OR c.state IS DISTINCT FROM 'formalized' THEN
        PERFORM canteiro.contract_refuse('O registro de ajuste aponta uma paralisação deste contrato formalizado.');
    END IF;
    formal := canteiro.contract_formal_end(NEW.tenant_id, NEW.contract_id, p.group_code);
    IF TG_OP = 'INSERT' THEN
        IF NOT canteiro.contract_manager(NEW.contract_id) OR NEW.created_by IS DISTINCT FROM actor OR NEW.updated_by IS DISTINCT FROM actor THEN
            PERFORM canteiro.contract_refuse('Só gestor ativo do contrato, em nome próprio, prepara o registro de ajuste de prazo.');
        END IF;
        IF NEW.state <> 'draft' OR NEW.approved_by IS NOT NULL OR NEW.applied_by IS NOT NULL OR NEW.discarded_by IS NOT NULL THEN
            PERFORM canteiro.contract_refuse('O registro de ajuste nasce em preparação.');
        END IF;
        IF p.state <> 'resumed' THEN
            PERFORM canteiro.contract_refuse('O registro de ajuste consolida paralisação já retomada por ordem autorizada.');
        END IF;
        SELECT * INTO so FROM canteiro.contract_start_orders WHERE tenant_id = NEW.tenant_id AND contract_id = NEW.contract_id AND state = 'authorized';
        NEW.group_code := p.group_code;
        NEW.days := p.resumed_on - p.start_on;
        NEW.original_days := so.term_days;
        NEW.accumulated_before := (formal - so.end_date);
        NEW.previous_end := formal;
        NEW.new_end := formal + NEW.days;
        NEW.valid_to := c.valid_to;
        IF NEW.new_end > c.valid_to THEN
            PERFORM canteiro.contract_refuse(canteiro.contract_pause_beyond(NEW.new_end, c.valid_to));
        END IF;
        -- Revisão 030, B1: o novo término de cada frente alcançada cabe na vigência.
        SELECT x.front, x.reach INTO front, reach FROM canteiro.contract_front_reach(NEW.tenant_id, NEW.contract_id, p.group_code, p.id, NEW.days, false) x;
        IF reach IS NULL OR reach > c.valid_to THEN
            PERFORM canteiro.contract_refuse(canteiro.contract_pause_beyond_front(front, reach, c.valid_to));
        END IF;
        IF NOT canteiro.contract_document_signed(NEW.tenant_id, NEW.contract_id, NEW.document_id, NEW.document_version_id, NEW.document_sha256)
           OR canteiro.contract_document_taken(NEW.tenant_id, NEW.contract_id, NEW.document_id) THEN
            PERFORM canteiro.contract_refuse('O registro de ajuste usa documento próprio da categoria Contrato, assinado na versão vigente, ainda não usado por outro ato do contrato.');
        END IF;
        SELECT max(number) INTO top FROM canteiro.contract_term_adjustments WHERE tenant_id = NEW.tenant_id AND contract_id = NEW.contract_id;
        NEW.number := coalesce(top, 0) + 1;
        IF NEW.number > 99 THEN
            PERFORM canteiro.contract_refuse('O contrato chegou ao limite de 99 registros de ajuste de prazo.');
        END IF;
        NEW.version := 1;
        NEW.created_at := clock_timestamp();
        NEW.updated_at := NEW.created_at;
        RETURN NEW;
    END IF;
    IF (to_jsonb(NEW) - ARRAY['state','version','updated_by','updated_at','approved_by','approved_at','approval_grant_id',
            'approval_grant_version','applied_by','applied_at','schedule_id','schedule_number','schedule_version',
            'discarded_by','discarded_at','discard_reason'])
       IS DISTINCT FROM (to_jsonb(OLD) - ARRAY['state','version','updated_by','updated_at','approved_by','approved_at','approval_grant_id',
            'approval_grant_version','applied_by','applied_at','schedule_id','schedule_number','schedule_version',
            'discarded_by','discarded_at','discard_reason']) THEN
        PERFORM canteiro.contract_refuse('Dias, datas, memória, justificativa e documento do registro de ajuste são gravados na preparação e não mudam; para mudar, descarte e prepare outro.');
    END IF;
    IF OLD.state IN ('applied','discarded') THEN
        PERFORM canteiro.contract_refuse('Registro de ajuste aplicado ou descartado é definitivo: aplicar de novo não soma os dias.');
    END IF;
    IF NEW.updated_by IS DISTINCT FROM actor OR NEW.version <> OLD.version + 1 THEN
        PERFORM canteiro.contract_refuse('Cada mudança do registro de ajuste é da pessoa da transação e avança a versão.');
    END IF;
    NEW.updated_at := clock_timestamp();
    IF NEW.state = 'discarded' THEN
        IF NOT canteiro.contract_manager(NEW.contract_id) OR NEW.discarded_by IS DISTINCT FROM actor OR NEW.applied_by IS NOT NULL
           OR NEW.approved_by IS DISTINCT FROM OLD.approved_by THEN
            PERFORM canteiro.contract_refuse('Só gestor ativo descarta o registro de ajuste ainda não aplicado, em nome próprio, com motivo.');
        END IF;
        -- Revisão 030, M1: o registro aprovado que já sustentou a reprogramação do cronograma
        -- com o novo término não é descartado; a saída é aplicá-lo.
        SELECT s.number INTO used FROM canteiro.contract_schedules s WHERE s.tenant_id = NEW.tenant_id AND s.contract_id = NEW.contract_id
            AND s.state = 'approved' AND OLD.state = 'approved' AND s.end_date = OLD.new_end AND s.approved_at >= OLD.approved_at
            ORDER BY s.number DESC LIMIT 1;
        IF used IS NOT NULL THEN
            PERFORM canteiro.contract_refuse('O registro aprovado já sustenta a reprogramação nº ' || used || ' do cronograma, aprovada com o novo término, '
                || to_char(OLD.new_end, 'DD/MM/YYYY') || ': não é descartado. Aplique o registro ao prazo formal.');
        END IF;
        NEW.discarded_at := clock_timestamp();
        RETURN NEW;
    END IF;
    IF NEW.discarded_by IS NOT NULL THEN
        PERFORM canteiro.contract_refuse('O descarte é ato próprio.');
    END IF;
    IF formal IS DISTINCT FROM OLD.previous_end THEN
        PERFORM canteiro.contract_refuse('O prazo formal da frente mudou depois da preparação. Descarte este registro e prepare outro.');
    END IF;
    IF OLD.new_end > c.valid_to THEN
        PERFORM canteiro.contract_refuse(canteiro.contract_pause_beyond(OLD.new_end, c.valid_to));
    END IF;
    -- Revisão 030, B1: o novo término de cada frente alcançada cabe na vigência.
    SELECT x.front, x.reach INTO front, reach FROM canteiro.contract_front_reach(NEW.tenant_id, NEW.contract_id, p.group_code, p.id, OLD.days, false) x;
    IF reach IS NULL OR reach > c.valid_to THEN
        PERFORM canteiro.contract_refuse(canteiro.contract_pause_beyond_front(front, reach, c.valid_to));
    END IF;
    IF OLD.state = 'draft' AND NEW.state = 'approved' THEN
        IF NEW.approved_by IS DISTINCT FROM actor OR NEW.applied_by IS NOT NULL THEN
            PERFORM canteiro.contract_refuse('A aprovação é da pessoa da transação e não aplica o registro.');
        END IF;
        why := canteiro.contract_pause_decider(NEW.tenant_id, NEW.contract_id, NEW.approval_grant_id, NEW.approval_grant_version,
            'approve_change', ARRAY[OLD.created_by], NULL);
        IF why IS NOT NULL THEN
            PERFORM canteiro.contract_refuse('Aprovar o registro de ajuste exige Aprovar alteração neste contrato. ' || why);
        END IF;
        IF NOT canteiro.contract_document_signed(NEW.tenant_id, NEW.contract_id, OLD.document_id, OLD.document_version_id, OLD.document_sha256) THEN
            PERFORM canteiro.contract_refuse('O documento do registro de ajuste deixou de estar assinado na versão vigente.');
        END IF;
        NEW.approved_at := clock_timestamp();
        RETURN NEW;
    END IF;
    IF OLD.state = 'approved' AND NEW.state = 'applied' THEN
        IF NOT canteiro.contract_manager(NEW.contract_id) OR NEW.applied_by IS DISTINCT FROM actor
           OR NEW.approved_by IS DISTINCT FROM OLD.approved_by OR NEW.approval_grant_id IS DISTINCT FROM OLD.approval_grant_id THEN
            PERFORM canteiro.contract_refuse('Só gestor ativo do contrato aplica o registro aprovado, em nome próprio.');
        END IF;
        -- Cronograma compatível: a versão aprovada vigente cobre o novo término.
        SELECT * INTO cur FROM canteiro.contract_schedules WHERE tenant_id = NEW.tenant_id AND contract_id = NEW.contract_id
            AND state = 'approved' ORDER BY number DESC LIMIT 1;
        IF cur.id IS NULL OR cur.end_date < OLD.new_end THEN
            PERFORM canteiro.contract_refuse('O cronograma aprovado termina em ' || coalesce(to_char(cur.end_date, 'DD/MM/YYYY'), 'data nenhuma')
                || ', antes do novo término, ' || to_char(OLD.new_end, 'DD/MM/YYYY') || '. Aprove antes a reprogramação do cronograma com esse término e o instrumento assinado.');
        END IF;
        NEW.schedule_id := cur.id;
        NEW.schedule_number := cur.number;
        NEW.schedule_version := cur.version;
        NEW.applied_at := clock_timestamp();
        RETURN NEW;
    END IF;
    PERFORM canteiro.contract_refuse('O registro de ajuste segue Em preparação, Aprovado e Aplicado, uma única vez.');
    RETURN NEW;
END $$;

CREATE OR REPLACE FUNCTION canteiro.guard_field_diary_pause() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE on_day DATE; paused INTEGER;
BEGIN
    IF NEW.state IS NOT DISTINCT FROM OLD.state OR NEW.state NOT IN ('in_review','confirmed') THEN
        RETURN NEW;
    END IF;
    SELECT d.diary_date INTO on_day FROM canteiro.field_diaries d WHERE d.tenant_id = NEW.tenant_id AND d.id = NEW.diary_id;
    -- Revisão 030, I2: trava, em ordem, os contratos dos serviços da revisão antes de ler as
    -- paralisações. A autorização trava o contrato para atualização: as duas se serializam,
    -- e a segunda vê o que a primeira confirmou.
    PERFORM 1 FROM canteiro.contracts c WHERE c.tenant_id = NEW.tenant_id AND c.id IN (
        SELECT v.contract_id FROM canteiro.contract_services v WHERE v.tenant_id = NEW.tenant_id AND v.id IN (
            SELECT s.service_id FROM canteiro.field_diary_services s WHERE s.tenant_id = NEW.tenant_id AND s.revision_id = NEW.id
            UNION SELECT f.service_id FROM canteiro.field_diary_photos f WHERE f.tenant_id = NEW.tenant_id AND f.revision_id = NEW.id
                AND f.service_id IS NOT NULL))
        ORDER BY c.id FOR SHARE;
    SELECT min(canteiro.contract_service_paused(NEW.tenant_id, x.service_id, on_day)) INTO paused FROM (
        SELECT s.service_id FROM canteiro.field_diary_services s WHERE s.tenant_id = NEW.tenant_id AND s.revision_id = NEW.id
        UNION SELECT f.service_id FROM canteiro.field_diary_photos f WHERE f.tenant_id = NEW.tenant_id AND f.revision_id = NEW.id
            AND f.service_id IS NOT NULL) x;
    IF paused IS NOT NULL THEN
        PERFORM canteiro.contract_refuse('A revisão tem serviço de frente paralisada neste dia (paralisação nº ' || paused || '): retire o serviço do rascunho e registre o fato como ocorrência de execução irregular na paralisação do contrato.');
    END IF;
    RETURN NEW;
END $$;

-- ---------------------------------------------------------------------------------------
-- 6. Último dia com serviço executado em diário confirmado, por grupo, para quem consulta o
--    contrato: a aplicação confere antes de preparar e de autorizar a paralisação.
CREATE FUNCTION canteiro.contract_front_executions(p_tenant UUID, p_contract UUID,
    OUT group_code TEXT, OUT last_on DATE) RETURNS SETOF record
    LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
    SELECT s.group_code, max(d.diary_date) FROM canteiro.contract_services s
    JOIN canteiro.field_diary_services x ON x.tenant_id = s.tenant_id AND x.service_id = s.id
    JOIN canteiro.field_diary_revisions r ON r.tenant_id = x.tenant_id AND r.id = x.revision_id AND r.state = 'confirmed'
    JOIN canteiro.field_diaries d ON d.tenant_id = r.tenant_id AND d.id = r.diary_id
    WHERE s.tenant_id = p_tenant AND s.contract_id = p_contract
      AND p_tenant = NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID
      AND canteiro.budget_grant(p_contract, 'view')
    GROUP BY s.group_code
$$;
REVOKE ALL ON FUNCTION canteiro.contract_front_executions(UUID, UUID) FROM PUBLIC;

-- ---------------------------------------------------------------------------------------
-- 7. Troca de responsável da NC: o passo guarda o responsável anterior e o novo; a abertura
--    guarda o primeiro. Passos anteriores a esta migração ficam sem o dado (não há como
--    reconstruí-lo) e as restrições valem para os novos.
ALTER TABLE canteiro.quality_nc_steps ADD COLUMN previous_responsible UUID REFERENCES canteiro_auth.users(id);
ALTER TABLE canteiro.quality_nc_steps ADD COLUMN responsible UUID REFERENCES canteiro_auth.users(id);
ALTER TABLE canteiro.quality_nc_steps ADD CONSTRAINT quality_nc_steps_responsible
    CHECK ((kind = 'opened' AND responsible IS NOT NULL AND previous_responsible IS NULL)
        OR (kind = 'reassigned' AND responsible IS NOT NULL AND previous_responsible IS NOT NULL AND responsible <> previous_responsible)
        OR (kind NOT IN ('opened','reassigned') AND responsible IS NULL AND previous_responsible IS NULL)) NOT VALID;

CREATE OR REPLACE FUNCTION canteiro.record_quality_nc_step() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE kind TEXT; body TEXT; next INTEGER; before_id UUID; after_id UUID;
BEGIN
    IF TG_OP = 'INSERT' THEN
        kind := 'opened'; body := NEW.finding; after_id := NEW.responsible_id;
    ELSIF NEW.responsible_id <> OLD.responsible_id THEN
        kind := 'reassigned'; body := NEW.reassign_reason; before_id := OLD.responsible_id; after_id := NEW.responsible_id;
    ELSIF NEW.state = OLD.state THEN
        RETURN NULL;
    ELSIF NEW.state = 'correction_informed' THEN
        kind := 'correction_informed'; body := NEW.correction;
    ELSIF NEW.state = 'open' THEN
        kind := 'returned'; body := NEW.return_reason;
    ELSE
        kind := 'closed'; body := NEW.closing_note;
    END IF;
    SELECT coalesce(max(sequence), 0) + 1 INTO next FROM canteiro.quality_nc_steps WHERE tenant_id = NEW.tenant_id AND nc_id = NEW.id;
    INSERT INTO canteiro.quality_nc_steps(tenant_id, nc_id, sequence, cycle, kind, text, due_date, actor_id, previous_responsible, responsible)
        VALUES (NEW.tenant_id, NEW.id, next, CASE WHEN kind = 'returned' THEN OLD.cycle ELSE NEW.cycle END, kind, body,
                CASE WHEN kind IN ('opened','returned') THEN NEW.due_date END, NEW.updated_by, before_id, after_id);
    RETURN NULL;
END $$;

-- ---------------------------------------------------------------------------------------
-- 8. Codificação do resumo: gravada pelo banco na emissão e permanente. As revisões
--    emitidas antes da 0056 guardam o resumo C360-QUALIDADE-1; as demais, C360-QUALIDADE-2.
ALTER TABLE canteiro.quality_warning_revisions ADD COLUMN summary_ruleset TEXT
    CHECK (summary_ruleset IS NULL OR summary_ruleset IN ('C360-QUALIDADE-1','C360-QUALIDADE-2'));
ALTER TABLE canteiro.quality_warning_revisions NO FORCE ROW LEVEL SECURITY;
ALTER TABLE canteiro.quality_warning_revisions DISABLE TRIGGER USER;
UPDATE canteiro.quality_warning_revisions SET summary_ruleset = CASE
    WHEN issued_at < (SELECT m.installed_on FROM public._sqlx_migrations m WHERE m.version = 56) THEN 'C360-QUALIDADE-1'
    ELSE 'C360-QUALIDADE-2' END
    WHERE state = 'issued';
ALTER TABLE canteiro.quality_warning_revisions ENABLE TRIGGER USER;
ALTER TABLE canteiro.quality_warning_revisions FORCE ROW LEVEL SECURITY;
ALTER TABLE canteiro.quality_warning_revisions ADD CONSTRAINT quality_warning_revisions_summary
    CHECK ((state = 'issued') = (summary_ruleset IS NOT NULL));

-- Dispara depois da guarda principal (ordem dos nomes): emissão grava a versão vigente;
-- depois disso, nada muda.
CREATE FUNCTION canteiro.guard_quality_warning_revision_summary() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
BEGIN
    IF TG_OP = 'INSERT' THEN
        NEW.summary_ruleset := NULL;
    ELSIF OLD.state = 'draft' AND NEW.state = 'issued' THEN
        NEW.summary_ruleset := 'C360-QUALIDADE-2';
    ELSE
        NEW.summary_ruleset := OLD.summary_ruleset;
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_quality_warning_revision_summary() FROM PUBLIC;
CREATE TRIGGER guard_quality_warning_revision_summary BEFORE INSERT OR UPDATE ON canteiro.quality_warning_revisions
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_quality_warning_revision_summary();

-- ---------------------------------------------------------------------------------------
-- 9. Entrega da advertência sob trava compartilhada da advertência: a emissão de nova
--    revisão (que trava para atualização) espera a entrega em curso terminar, e a entrega
--    seguinte vê a revisão superada.
CREATE FUNCTION canteiro.quality_warning_delivery_locked(p_tenant UUID, p_send UUID,
    OUT recipient_id UUID, OUT contract_code TEXT, OUT warning_number INTEGER, OUT revision_number INTEGER,
    OUT deliverable BOOLEAN, OUT superseded BOOLEAN) RETURNS SETOF record
    LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog AS $$
BEGIN
    IF canteiro.contract_actor() IS NOT NULL OR p_tenant IS DISTINCT FROM NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID THEN
        RETURN;
    END IF;
    PERFORM 1 FROM canteiro.quality_warnings w JOIN canteiro.quality_warning_sends s ON s.tenant_id = w.tenant_id AND s.warning_id = w.id
        WHERE s.tenant_id = p_tenant AND s.id = p_send FOR SHARE OF w;
    RETURN QUERY SELECT * FROM canteiro.quality_warning_delivery(p_tenant, p_send);
END $$;
REVOKE ALL ON FUNCTION canteiro.quality_warning_delivery_locked(UUID, UUID) FROM PUBLIC;

-- ---------------------------------------------------------------------------------------
-- 10. Cópia por e-mail: no máximo 5 tentativas (a aplicação descarta depois); códigos de
--     acesso seguem o próprio prazo.
ALTER TABLE canteiro_auth.mail_outbox ADD CONSTRAINT mail_outbox_copy_attempts
    CHECK (token_id IS NOT NULL OR attempts <= 5);
