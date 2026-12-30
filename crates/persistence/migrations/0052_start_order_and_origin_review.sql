-- Correção das revisões 026-fix e 027 (decisões 0021 e 0025). Nenhuma migração anterior é
-- editada; as funções mudam aqui:
-- 1. ordem de início (revisão 027): a pendência administrativa aberta a partir de A iniciar
--    tem motivo e saída próprios na preparação e na autorização (I1); quem tem ou teve
--    Gerir contrato na referência, mesmo sem indicação de gestor, entra entre os impedidos,
--    e com isso também quem está ligado a essa pessoa por delegação (I2); o início não
--    antecede a data de registro de situação já gravado (M4);
-- 2. reprogramação do cronograma (revisão 027): o instrumento não é o documento de ordem
--    de início viva (M2); depois da ordem de início autorizada, a reprogramação mantém o
--    término da versão vigente, na abertura e na aprovação (M3, opção mais restritiva,
--    pendente de confirmação na decisão 0025);
-- 3. aprovação da escolha de fornecedor (revisão 026-fix, m1): a revisão do orçamento de
--    origem é travada antes da conferência, e a devolução ou a desaprovação concorrente
--    espera ou é vista.

-- ---------------------------------------------------------------------------------------
-- 1. Guarda da ordem de início (substitui a da 0051; o gatilho continua o mesmo).
CREATE OR REPLACE FUNCTION canteiro.guard_contract_start_order() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE actor UUID := canteiro.contract_actor(); c canteiro.contracts; cur canteiro.contract_schedules;
    top INTEGER; holder UUID; limit_amount NUMERIC; source_grant UUID; source_limit NUMERIC; involved UUID[]; today DATE := canteiro.contract_today(); last_on DATE;
BEGIN
    IF TG_OP = 'DELETE' THEN
        PERFORM canteiro.contract_refuse('Ordem de início não é apagada: em preparação é descartada com motivo; autorizada fica no histórico.');
    END IF;
    IF actor IS NULL OR NEW.tenant_id IS DISTINCT FROM NULLIF(current_setting('canteiro.tenant_id', true), '')::UUID THEN
        PERFORM canteiro.contract_refuse('A ordem de início muda só pela pessoa da transação, na empresa da sessão.');
    END IF;
    -- Trava o contrato antes de ler a situação (mesma ordem da aplicação: contrato, ordem).
    SELECT * INTO c FROM canteiro.contracts WHERE tenant_id = NEW.tenant_id AND id = NEW.contract_id FOR UPDATE;
    IF NOT FOUND OR c.state <> 'formalized' THEN
        PERFORM canteiro.contract_refuse('Só o contrato formalizado recebe ordem de início.');
    END IF;
    SELECT * INTO cur FROM canteiro.contract_schedules
        WHERE tenant_id = NEW.tenant_id AND contract_id = NEW.contract_id AND state = 'approved'
        ORDER BY number DESC LIMIT 1;
    IF TG_OP = 'INSERT' THEN
        IF NOT canteiro.contract_manager(NEW.contract_id) OR NEW.created_by IS DISTINCT FROM actor OR NEW.updated_by IS DISTINCT FROM actor THEN
            PERFORM canteiro.contract_refuse('Só gestor ativo do contrato, em nome próprio, prepara a ordem de início.');
        END IF;
        IF NEW.state <> 'draft' OR NEW.authorized_by IS NOT NULL OR NEW.discarded_by IS NOT NULL THEN
            PERFORM canteiro.contract_refuse('A ordem de início nasce em preparação.');
        END IF;
        -- Revisão 027, I1: a pendência administrativa aberta a partir de A iniciar não é
        -- início da execução; o motivo e a saída são próprios.
        IF EXISTS (SELECT 1 FROM canteiro.contract_start_orders o WHERE o.tenant_id = NEW.tenant_id
                   AND o.contract_id = NEW.contract_id AND o.state = 'authorized') THEN
            PERFORM canteiro.contract_refuse('A execução deste contrato já começou: a ordem de início vale uma única vez.');
        ELSIF c.execution_status = 'administrative_pending' THEN
            PERFORM canteiro.contract_refuse('O contrato está em pendência administrativa: a execução não começou, e a ordem de início só é preparada com o contrato A iniciar. Encerre a pendência na seção Situação da execução e prepare a ordem depois.');
        ELSIF c.execution_status IS DISTINCT FROM 'not_started' THEN
            PERFORM canteiro.contract_refuse('A situação do contrato não é A iniciar: a ordem de início não é preparada.');
        END IF;
        IF cur.id IS NULL THEN
            PERFORM canteiro.contract_refuse('A ordem de início exige cronograma contratual aprovado.');
        END IF;
        SELECT max(number) INTO top FROM canteiro.contract_start_orders WHERE tenant_id = NEW.tenant_id AND contract_id = NEW.contract_id;
        NEW.number := coalesce(top, 0) + 1;
        IF NEW.number > 99 THEN
            PERFORM canteiro.contract_refuse('O contrato chegou ao limite de 99 ordens de início.');
        END IF;
        -- Prazo, escopo, partes e valor vêm do contrato formalizado e do cronograma vigente.
        NEW.term_quantity := c.term_quantity;
        NEW.term_unit := c.term_unit;
        NEW.end_date := canteiro.contract_term_end(NEW.start_date, c.term_quantity, c.term_unit);
        NEW.term_days := NEW.end_date - NEW.start_date;
        NEW.contract_code := c.code;
        NEW.contract_version := c.version;
        NEW.perspective := c.perspective;
        NEW.counterparty_id := c.counterparty_id;
        NEW.declared_value := c.declared_value;
        NEW.valid_from := c.valid_from;
        NEW.valid_to := c.valid_to;
        NEW.schedule_id := cur.id;
        NEW.schedule_number := cur.number;
        NEW.schedule_version := cur.version;
        NEW.version := 1;
        NEW.created_at := clock_timestamp();
        NEW.updated_at := NEW.created_at;
        IF NEW.issued_on > today THEN
            PERFORM canteiro.contract_refuse('A emissão da ordem de início não fica no futuro.');
        END IF;
        IF NEW.start_date < NEW.issued_on THEN
            PERFORM canteiro.contract_refuse('O início da execução não antecede a emissão da ordem.');
        END IF;
        -- Revisão 027, M4: o início não antecede a data de registro de situação já gravado,
        -- para o histórico de situação seguir a ordem das datas.
        SELECT max(e.effective_on) INTO last_on FROM canteiro.contract_status_events e
            WHERE e.tenant_id = NEW.tenant_id AND e.contract_id = NEW.contract_id;
        IF last_on IS NOT NULL AND NEW.start_date < last_on THEN
            PERFORM canteiro.contract_refuse('O início da execução não antecede o último registro de situação do contrato, de ' || to_char(last_on, 'DD/MM/YYYY') || '. Informe início a partir dessa data.');
        END IF;
        IF NEW.end_date IS NULL OR NEW.start_date < c.valid_from OR NEW.end_date > c.valid_to THEN
            PERFORM canteiro.contract_refuse('A execução da ordem de início fica inteira na vigência do contrato; a ordem não altera a vigência.');
        END IF;
        IF NEW.start_date < cur.start_date OR NEW.end_date > cur.end_date THEN
            PERFORM canteiro.contract_refuse('A execução da ordem de início fica dentro do cronograma aprovado vigente.');
        END IF;
        IF NOT canteiro.contract_document_signed(NEW.tenant_id, NEW.contract_id, NEW.document_id, NEW.document_version_id, NEW.document_sha256)
           OR canteiro.contract_document_used(NEW.tenant_id, NEW.contract_id, NEW.document_id) THEN
            PERFORM canteiro.contract_refuse('A ordem de início usa documento próprio da categoria Contrato, assinado na versão vigente, diferente do instrumento do contrato e das reprogramações.');
        END IF;
        RETURN NEW;
    END IF;
    -- Atualização: só a situação, a versão e a autoria dos atos mudam.
    IF (to_jsonb(NEW) - ARRAY['state','version','updated_by','updated_at','authorized_by','authorized_at',
            'authorization_grant_id','authorization_grant_version','authorized_txid','discarded_by','discarded_at','discard_reason'])
       IS DISTINCT FROM (to_jsonb(OLD) - ARRAY['state','version','updated_by','updated_at','authorized_by','authorized_at',
            'authorization_grant_id','authorization_grant_version','authorized_txid','discarded_by','discarded_at','discard_reason']) THEN
        PERFORM canteiro.contract_refuse('Número, datas, prazo, escopo, partes, valor e documento da ordem de início são gravados na preparação e não mudam; para mudar, descarte e prepare outra.');
    END IF;
    IF OLD.state <> 'draft' THEN
        PERFORM canteiro.contract_refuse('Ordem de início autorizada ou descartada é definitiva: nada muda. Repetir a autorização não inicia de novo nem duplica o prazo.');
    END IF;
    IF NEW.updated_by IS DISTINCT FROM actor OR NEW.version <> OLD.version + 1 THEN
        PERFORM canteiro.contract_refuse('Cada mudança da ordem de início é da pessoa da transação e avança a versão.');
    END IF;
    NEW.updated_at := clock_timestamp();
    IF NEW.state = 'discarded' THEN
        IF NOT canteiro.contract_manager(NEW.contract_id) OR NEW.discarded_by IS DISTINCT FROM actor OR NEW.authorized_by IS NOT NULL THEN
            PERFORM canteiro.contract_refuse('Só gestor ativo do contrato descarta a ordem em preparação, em nome próprio, com motivo.');
        END IF;
        NEW.discarded_at := clock_timestamp();
        RETURN NEW;
    END IF;
    IF NEW.state <> 'authorized' OR NEW.discarded_by IS NOT NULL THEN
        PERFORM canteiro.contract_refuse('A ordem em preparação só é autorizada ou descartada.');
    END IF;
    -- Autorização: vínculo, alçada e segregação.
    holder := canteiro.decision_grant_holder(NEW.tenant_id, NEW.authorization_grant_id, NEW.authorization_grant_version,
        actor, NEW.contract_id, 'formalize_contract');
    SELECT g.max_amount, g.source_grant_id INTO limit_amount, source_grant FROM canteiro.access_grants g
        WHERE g.tenant_id = NEW.tenant_id AND g.id = NEW.authorization_grant_id;
    IF source_grant IS NOT NULL THEN
        SELECT s.max_amount INTO source_limit FROM canteiro.access_grants s
            WHERE s.tenant_id = NEW.tenant_id AND s.id = source_grant;
        limit_amount := CASE WHEN source_limit IS NULL THEN NULL ELSE least(limit_amount, source_limit) END;
    END IF;
    -- Revisão 027, I2: quem tem ou teve Gerir contrato na referência, mesmo sem indicação de
    -- gestor e por vínculo revogado ou delegado, também conta como quem gere ou geriu.
    involved := ARRAY[OLD.created_by] || ARRAY(SELECT g.user_id FROM canteiro.contract_managers g
        WHERE g.tenant_id = NEW.tenant_id AND g.contract_id = NEW.contract_id)
        || ARRAY(SELECT a.user_id FROM canteiro.access_grants a
        WHERE a.tenant_id = NEW.tenant_id AND a.scope_id = NEW.contract_id AND 'manage_contract' = ANY(a.actions));
    IF holder IS NULL OR NEW.authorized_by IS DISTINCT FROM actor OR limit_amount IS NULL OR limit_amount < OLD.declared_value THEN
        PERFORM canteiro.contract_refuse('Autorizar o início exige Formalizar contrato vigente neste contrato, no vínculo da própria pessoa, com alçada (e a da origem, quando delegado) para o valor.');
    END IF;
    IF actor = ANY(involved) OR holder = ANY(involved) OR canteiro.budget_grant(NEW.contract_id, 'manage_contract')
       OR actor = ANY(canteiro.delegation_peers(NEW.tenant_id, NEW.contract_id, involved, ARRAY['manage_contract','formalize_contract'])) THEN
        PERFORM canteiro.contract_refuse('Quem preparou a ordem, quem gere ou geriu o contrato e quem está ligado a essas pessoas por delegação não autorizam o início.');
    END IF;
    -- Revisão 027, I1: pendência administrativa, início e mudança do contrato, cada um com
    -- o motivo e a saída próprios.
    IF c.execution_status = 'administrative_pending' THEN
        PERFORM canteiro.contract_refuse('O contrato está em pendência administrativa: a execução não começa enquanto ela estiver aberta. Encerre a pendência na seção Situação da execução; depois descarte esta ordem, porque o contrato mudou, e prepare outra.');
    ELSIF c.execution_status IS DISTINCT FROM 'not_started' THEN
        PERFORM canteiro.contract_refuse('A execução deste contrato já começou: a ordem de início vale uma única vez.');
    ELSIF c.version <> OLD.contract_version THEN
        PERFORM canteiro.contract_refuse('O contrato mudou depois da preparação. Descarte esta ordem e prepare outra.');
    END IF;
    SELECT max(e.effective_on) INTO last_on FROM canteiro.contract_status_events e
        WHERE e.tenant_id = NEW.tenant_id AND e.contract_id = NEW.contract_id;
    IF last_on IS NOT NULL AND OLD.start_date < last_on THEN
        PERFORM canteiro.contract_refuse('O início desta ordem antecede o último registro de situação do contrato, de ' || to_char(last_on, 'DD/MM/YYYY') || '. Descarte esta ordem e prepare outra com início a partir dessa data.');
    END IF;
    IF cur.id IS DISTINCT FROM OLD.schedule_id OR cur.version <> OLD.schedule_version THEN
        PERFORM canteiro.contract_refuse('O cronograma aprovado mudou depois da preparação. Descarte esta ordem e prepare outra.');
    END IF;
    IF OLD.start_date > today THEN
        PERFORM canteiro.contract_refuse('O início da execução ainda não chegou: a ordem é autorizada a partir do dia de início.');
    END IF;
    IF NOT canteiro.contract_document_signed(NEW.tenant_id, NEW.contract_id, OLD.document_id, OLD.document_version_id, OLD.document_sha256) THEN
        PERFORM canteiro.contract_refuse('O documento da ordem de início deixou de estar assinado na versão vigente.');
    END IF;
    -- Gestor ativo: indicação aberta, vínculo da empresa vigente e Gerir contrato vigente na
    -- referência exata (com a origem vigente, quando delegado), como em budget_grant.
    IF NOT EXISTS (SELECT 1 FROM canteiro.contract_managers g
        JOIN canteiro.access_grants a ON a.tenant_id = g.tenant_id AND a.user_id = g.user_id AND a.scope_id = g.contract_id
        JOIN canteiro.organization_members m ON m.tenant_id = g.tenant_id AND m.user_id = g.user_id
        LEFT JOIN canteiro.access_grants s ON s.tenant_id = a.tenant_id AND s.id = a.source_grant_id
        WHERE g.tenant_id = NEW.tenant_id AND g.contract_id = NEW.contract_id AND g.inactivated_at IS NULL
          AND m.active AND (m.valid_until IS NULL OR m.valid_until > clock_timestamp())
          AND a.revoked_at IS NULL AND 'manage_contract' = ANY(a.actions) AND a.valid_from <= clock_timestamp()
          AND (a.valid_until IS NULL OR a.valid_until > clock_timestamp())
          AND (a.source_grant_id IS NULL OR (s.revoked_at IS NULL AND s.valid_from <= clock_timestamp()
               AND (s.valid_until IS NULL OR s.valid_until > clock_timestamp()) AND 'manage_contract' = ANY(s.actions)))) THEN
        PERFORM canteiro.contract_refuse('O contrato precisa de gestor ativo, com Gerir contrato vigente, para iniciar a execução.');
    END IF;
    IF NOT canteiro.contract_start_technical_ok(NEW.tenant_id, NEW.contract_id, OLD.start_date)
       OR NOT canteiro.contract_start_technical_ok(NEW.tenant_id, NEW.contract_id, today) THEN
        PERFORM canteiro.contract_refuse('Há exigência técnica do início da execução sem registro válido (ART, RRT, licença ou atuação) no início ou hoje.');
    END IF;
    NEW.authorized_at := clock_timestamp();
    NEW.authorized_txid := txid_current();
    RETURN NEW;
END $$;

-- ---------------------------------------------------------------------------------------
-- 2. Reprogramação e ordem de início. Roda depois da guarda do cronograma (nome posterior
--    na ordem dos gatilhos), que já travou o contrato e gravou as datas da versão.
CREATE FUNCTION canteiro.guard_contract_schedule_start() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE cur canteiro.contract_schedules;
BEGIN
    IF TG_OP = 'UPDATE' AND NOT (OLD.state = 'draft' AND NEW.state = 'approved') THEN
        RETURN NEW;
    END IF;
    -- M2: um documento sustenta um só ato do contrato.
    IF TG_OP = 'INSERT' AND NEW.document_id IS NOT NULL AND EXISTS (SELECT 1 FROM canteiro.contract_start_orders o
        WHERE o.tenant_id = NEW.tenant_id AND o.contract_id = NEW.contract_id AND o.document_id = NEW.document_id
          AND o.state <> 'discarded') THEN
        PERFORM canteiro.contract_refuse('O instrumento de prorrogação não pode ser o documento de uma ordem de início: cada documento sustenta um só ato do contrato. Envie o instrumento próprio em Documentos.');
    END IF;
    -- M3: depois do início, o término da versão vigente fica.
    SELECT * INTO cur FROM canteiro.contract_schedules
        WHERE tenant_id = NEW.tenant_id AND contract_id = NEW.contract_id AND state = 'approved' AND id <> NEW.id
        ORDER BY number DESC LIMIT 1;
    IF cur.id IS NOT NULL AND NEW.end_date IS DISTINCT FROM cur.end_date AND EXISTS (SELECT 1 FROM canteiro.contract_start_orders o
        WHERE o.tenant_id = NEW.tenant_id AND o.contract_id = NEW.contract_id AND o.state = 'authorized') THEN
        PERFORM canteiro.contract_refuse('A execução já começou pela ordem de início: depois do início, a reprogramação mantém o término da versão vigente. A mudança do prazo de execução depende de aditivo, que ainda não existe nesta versão.');
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.guard_contract_schedule_start() FROM PUBLIC;
CREATE TRIGGER guard_contract_schedule_start BEFORE INSERT OR UPDATE ON canteiro.contract_schedules
    FOR EACH ROW EXECUTE FUNCTION canteiro.guard_contract_schedule_start();

-- ---------------------------------------------------------------------------------------
-- 3. Aprovação da escolha com a origem travada (substitui a da 0050). A devolução e a
--    desaprovação travam a revisão FOR UPDATE (0048); com a trava compartilhada aqui, uma
--    espera a outra, e a conferência seguinte, em instrução nova, vê o ato confirmado.
CREATE OR REPLACE FUNCTION canteiro.guard_quotation_decision_origin() RETURNS trigger LANGUAGE plpgsql
    SECURITY DEFINER SET search_path = pg_catalog AS $$
DECLARE prev TEXT;
BEGIN
    IF OLD.state = 'pending' AND NEW.state = 'approved' THEN
        prev := current_setting('canteiro.owner_reads_budget', true);
        PERFORM set_config('canteiro.owner_reads_budget', 'on', true);
        PERFORM 1 FROM canteiro.budget_revisions r
            JOIN canteiro.quotation_requests q ON q.tenant_id = r.tenant_id AND q.revision_id = r.id
            WHERE q.tenant_id = NEW.tenant_id AND q.id = NEW.request_id FOR SHARE OF r;
        PERFORM set_config('canteiro.owner_reads_budget', coalesce(prev, ''), true);
        IF NOT canteiro.quotation_origin_intact(NEW.tenant_id, NEW.id) THEN
            PERFORM canteiro.quotation_refuse('A revisão do orçamento cotada voltou para conferência ou foi desaprovada depois da cotação: a escolha não é aprovada. Recuse a escolha e faça nova cotação a partir da revisão atual.');
        END IF;
    END IF;
    RETURN NEW;
END $$;
