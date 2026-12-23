-- Correção da revisão independente da issue 14 (I-1, I-2, M-1, M-3, M-5) e do menor N-2
-- da correção da issue 13. Defesa em profundidade contra instrução direta do papel de
-- execução; a aplicação continua conferindo as mesmas regras antes de gravar. A 0022 e a
-- 0023 não são editadas: as funções são redefinidas aqui por inteiro.
--
-- Limite: `canteiro.actor_id` é um parâmetro de sessão que a aplicação define e que quem
-- controla a conexão do papel de execução também consegue definir. Estas conferências
-- protegem contra erro da aplicação, não contra uso indevido da credencial.

-- I-2: o número normalizado é sempre o próprio número sem separadores.
ALTER TABLE canteiro.technical_records ADD CONSTRAINT technical_records_number_normalized
    CHECK (number_normalized = regexp_replace(number, '[^0-9A-Z]', '', 'g'));

-- M-5: licença, seguro e garantia têm o número único por emissor (normalizado sem
-- diferença de maiúsculas e de espaços); ART e RRT continuam por conselho e UF; CNO, por
-- tipo.
DROP INDEX canteiro.technical_records_number;
CREATE UNIQUE INDEX technical_records_number ON canteiro.technical_records
    (tenant_id, kind, coalesce(council, ''), coalesce(council_uf, ''),
     (CASE WHEN kind IN ('license','insurance','guarantee')
           THEN lower(regexp_replace(btrim(issuer), '\s+', ' ', 'g')) ELSE '' END),
     number_normalized) WHERE status <> 'invalidated';

-- Data corrente civil de São Paulo, a mesma que a aplicação usa como "hoje".
CREATE FUNCTION canteiro.technical_today() RETURNS DATE LANGUAGE sql STABLE
    SET search_path = pg_catalog AS $$
    SELECT (clock_timestamp() AT TIME ZONE 'America/Sao_Paulo')::date
$$;

-- Registro: igual à 0022, mais data de registro obrigatória para ART e RRT na inclusão
-- (M-3), encerramento a partir de hoje (I-2) e trava pelo resumo do arquivo antes da
-- conferência "um arquivo, um número" (M-1).
CREATE OR REPLACE FUNCTION canteiro.check_technical_record() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE p RECORD; file_hash BYTEA;
BEGIN
    IF TG_OP = 'INSERT' THEN
        IF NEW.status <> 'active' OR NEW.ended_on IS NOT NULL OR NEW.invalidated_reason IS NOT NULL OR NEW.version <> 1
            OR NEW.updated_by <> NEW.created_by THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'O registro técnico nasce em vigor, na primeira versão.';
        END IF;
        IF NEW.kind IN ('art','rrt') AND NEW.registered_on IS NULL THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'ART e RRT trazem a data de registro que consta no documento.';
        END IF;
        IF NEW.professional_id IS NOT NULL THEN
            SELECT council, status INTO p FROM canteiro.professionals
                WHERE tenant_id = NEW.tenant_id AND id = NEW.professional_id;
            IF p.status IS DISTINCT FROM 'active' OR p.council IS DISTINCT FROM NEW.council THEN
                RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'ART e RRT exigem profissional ativo, registrado no conselho correspondente.';
            END IF;
        END IF;
    ELSE
        IF ROW(NEW.tenant_id, NEW.id, NEW.scope_id, NEW.kind, NEW.number, NEW.number_normalized, NEW.council,
               NEW.council_uf, NEW.professional_id, NEW.issuer, NEW.description, NEW.activities, NEW.amount,
               NEW.registered_on, NEW.valid_from, NEW.valid_until, NEW.ruleset_version, NEW.created_by, NEW.created_at)
           IS DISTINCT FROM
           ROW(OLD.tenant_id, OLD.id, OLD.scope_id, OLD.kind, OLD.number, OLD.number_normalized, OLD.council,
               OLD.council_uf, OLD.professional_id, OLD.issuer, OLD.description, OLD.activities, OLD.amount,
               OLD.registered_on, OLD.valid_from, OLD.valid_until, OLD.ruleset_version, OLD.created_by, OLD.created_at) THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Os dados do registro técnico não mudam. Para corrigir, invalide o registro e cadastre outro.';
        END IF;
        IF OLD.document_version_id IS NOT NULL AND NEW.document_version_id IS DISTINCT FROM OLD.document_version_id THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'O documento do registro técnico é vinculado uma única vez.';
        END IF;
        IF OLD.ended_on IS NOT NULL AND (NEW.ended_on IS DISTINCT FROM OLD.ended_on OR NEW.end_reason IS DISTINCT FROM OLD.end_reason) THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'O encerramento do registro técnico não muda.';
        END IF;
        IF OLD.ended_on IS NULL AND NEW.ended_on IS NOT NULL AND NEW.ended_on < canteiro.technical_today() THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'O encerramento do registro técnico vale a partir de hoje; eventos passados continuam com o registro que valia.';
        END IF;
        IF OLD.invalidated_reason IS NOT NULL AND NEW.invalidated_reason IS DISTINCT FROM OLD.invalidated_reason THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'A invalidação do registro técnico não muda.';
        END IF;
        IF NOT ((OLD.status = NEW.status AND OLD.status = 'active')
            OR (OLD.status = 'active' AND NEW.status IN ('ended','invalidated'))
            OR (OLD.status = 'ended' AND NEW.status = 'invalidated')) THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Situação do registro técnico não permitida.';
        END IF;
        IF NEW.version <> OLD.version + 1 THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Cada alteração do registro técnico avança uma versão.';
        END IF;
    END IF;
    IF NEW.document_version_id IS NOT NULL AND (TG_OP = 'INSERT' OR OLD.document_version_id IS NULL) THEN
        IF NOT EXISTS (SELECT 1 FROM canteiro.document_versions v JOIN canteiro.documents d
                ON d.tenant_id = v.tenant_id AND d.id = v.document_id
            WHERE v.tenant_id = NEW.tenant_id AND v.id = NEW.document_version_id
              AND d.scope_id = NEW.scope_id AND d.status = 'active') THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'O registro técnico usa um documento ativo da mesma referência.';
        END IF;
        -- Duas transações com o mesmo arquivo esperam uma pela outra; a consulta seguinte,
        -- em nova instrução, já vê o que a primeira confirmou.
        SELECT sha256 INTO file_hash FROM canteiro.document_versions
            WHERE tenant_id = NEW.tenant_id AND id = NEW.document_version_id;
        PERFORM pg_advisory_xact_lock(hashtextextended('technical_file:' || NEW.tenant_id::text || ':' || encode(file_hash, 'hex'), 0));
        IF EXISTS (SELECT 1 FROM canteiro.technical_records r
                JOIN canteiro.document_versions o ON o.tenant_id = r.tenant_id AND o.id = r.document_version_id
            WHERE r.tenant_id = NEW.tenant_id AND r.id <> NEW.id AND o.sha256 = file_hash
              AND r.number_normalized <> NEW.number_normalized) THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Este arquivo já comprova outro registro com número diferente.';
        END IF;
    END IF;
    RETURN NEW;
END $$;

-- Atuação: igual à 0022, mais fim a partir de hoje (I-2).
CREATE OR REPLACE FUNCTION canteiro.check_technical_designation() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
BEGIN
    IF TG_OP = 'INSERT' THEN
        IF NEW.ends_on IS NOT NULL OR NEW.version <> 1 OR NEW.updated_by <> NEW.created_by OR NOT EXISTS (
            SELECT 1 FROM canteiro.professionals WHERE tenant_id = NEW.tenant_id AND id = NEW.professional_id AND status = 'active') THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A atuação nasce aberta, para profissional ativo.';
        END IF;
        RETURN NEW;
    END IF;
    IF ROW(NEW.tenant_id, NEW.id, NEW.scope_id, NEW.professional_id, NEW.activity, NEW.position, NEW.party_id,
           NEW.starts_on, NEW.created_by, NEW.created_at)
       IS DISTINCT FROM ROW(OLD.tenant_id, OLD.id, OLD.scope_id, OLD.professional_id, OLD.activity, OLD.position,
           OLD.party_id, OLD.starts_on, OLD.created_by, OLD.created_at)
       OR OLD.ends_on IS NOT NULL OR NEW.ends_on IS NULL OR NEW.version <> OLD.version + 1 THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'A atuação só recebe o fim uma vez; para voltar a atuar, crie outra.';
    END IF;
    IF NEW.ends_on < canteiro.technical_today() THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'O fim da atuação vale a partir de hoje; eventos passados continuam com a atuação que valia.';
    END IF;
    RETURN NEW;
END $$;

-- Exigência: retirada conforme a origem (I-1, decisão 0011, T14).
-- - Norma ou contrato: só com exceção aprovada, sem prazo, com fundamento em norma ou
--   contrato, para a versão vigente, decidida por outra pessoa que não quem retira e que
--   não esteja ligada a quem retira por delegação de Gerir obrigações técnicas ou de
--   Aprovar exceção técnica.
-- - Política própria: motivo de ao menos 40 caracteres; quem tem pedido de exceção
--   aberto para ela não a retira.
CREATE OR REPLACE FUNCTION canteiro.check_technical_obligation() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE peers UUID[];
BEGIN
    IF TG_OP = 'INSERT' THEN
        IF NOT NEW.active OR NEW.version <> 1 OR NEW.updated_by <> NEW.created_by THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'A exigência nasce ativa, na primeira versão.';
        END IF;
        RETURN NEW;
    END IF;
    IF ROW(NEW.tenant_id, NEW.id, NEW.scope_id, NEW.requirement, NEW.activity, NEW.gate, NEW.origin, NEW.source_code,
           NEW.source_location, NEW.note, NEW.ruleset_version, NEW.created_by, NEW.created_at)
       IS DISTINCT FROM ROW(OLD.tenant_id, OLD.id, OLD.scope_id, OLD.requirement, OLD.activity, OLD.gate, OLD.origin,
           OLD.source_code, OLD.source_location, OLD.note, OLD.ruleset_version, OLD.created_by, OLD.created_at)
       OR NOT OLD.active OR NEW.active OR NEW.version <> OLD.version + 1 THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'A exigência não muda; só pode ser retirada, uma vez, com o motivo.';
    END IF;
    IF char_length(btrim(NEW.retire_reason)) < 40 THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A retirada da exigência tem motivo de ao menos 40 caracteres.';
    END IF;
    IF OLD.origin IN ('legal_reference','contract') THEN
        peers := canteiro.delegation_peers(NEW.tenant_id, NEW.scope_id, ARRAY[NEW.updated_by],
            ARRAY['manage_technical','approve_technical_exception']);
        IF NOT EXISTS (SELECT 1 FROM canteiro.technical_exceptions e
                WHERE e.tenant_id = NEW.tenant_id AND e.obligation_id = NEW.id AND e.obligation_version = OLD.version
                  AND e.status = 'approved' AND e.valid_until IS NULL AND e.basis_kind <> 'private_exception'
                  AND e.decided_by <> NEW.updated_by AND NOT (e.decided_by = ANY(peers))
                  AND NOT (canteiro.decision_grant_holder(e.tenant_id, e.decision_grant_id, e.decision_grant_version,
                       e.decided_by, e.scope_id, 'approve_technical_exception') IS NOT DISTINCT FROM NEW.updated_by)) THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Exigência de norma ou contrato só é retirada com exceção sem prazo, com fundamento, decidida por outra pessoa fora de delegação de quem retira.';
        END IF;
    ELSIF EXISTS (SELECT 1 FROM canteiro.technical_exceptions e WHERE e.tenant_id = NEW.tenant_id
            AND e.obligation_id = NEW.id AND e.status = 'requested' AND e.created_by = NEW.updated_by) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Quem tem pedido de exceção aberto para a exigência não a retira.';
    END IF;
    RETURN NEW;
END $$;

-- Exceção: igual à 0022, mais prazo não anterior a hoje no pedido (I-2) e revogação
-- recusada quando a exceção fundamentou a retirada de exigência de norma ou contrato.
CREATE OR REPLACE FUNCTION canteiro.check_technical_exception() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE holder UUID; involved UUID[];
BEGIN
    IF TG_OP = 'INSERT' THEN
        IF NEW.status <> 'requested' OR NEW.decided_by IS NOT NULL OR NEW.version <> 1 OR NEW.updated_by <> NEW.created_by
            OR NOT EXISTS (SELECT 1 FROM canteiro.technical_obligations o WHERE o.tenant_id = NEW.tenant_id
                AND o.id = NEW.obligation_id AND o.version = NEW.obligation_version AND o.active AND o.scope_id = NEW.scope_id) THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A exceção nasce pedida, para a versão vigente de uma exigência ativa da mesma referência.';
        END IF;
        IF NEW.valid_until IS NOT NULL AND NEW.valid_until < canteiro.technical_today() THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'O prazo da exceção não é anterior a hoje.';
        END IF;
        IF NEW.basis_document_version_id IS NOT NULL AND NOT EXISTS (SELECT 1 FROM canteiro.document_versions v
                JOIN canteiro.documents d ON d.tenant_id = v.tenant_id AND d.id = v.document_id
            WHERE v.tenant_id = NEW.tenant_id AND v.id = NEW.basis_document_version_id AND d.scope_id = NEW.scope_id) THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'O documento do fundamento é da mesma referência.';
        END IF;
        RETURN NEW;
    END IF;
    IF ROW(NEW.tenant_id, NEW.id, NEW.scope_id, NEW.obligation_id, NEW.obligation_version, NEW.basis_kind,
           NEW.basis_source_code, NEW.basis_location, NEW.basis_document_version_id, NEW.justification, NEW.valid_until,
           NEW.ruleset_version, NEW.created_by, NEW.created_at)
       IS DISTINCT FROM ROW(OLD.tenant_id, OLD.id, OLD.scope_id, OLD.obligation_id, OLD.obligation_version,
           OLD.basis_kind, OLD.basis_source_code, OLD.basis_location, OLD.basis_document_version_id, OLD.justification,
           OLD.valid_until, OLD.ruleset_version, OLD.created_by, OLD.created_at)
       OR NEW.version <> OLD.version + 1 THEN
        RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'O pedido de exceção não muda depois de gravado.';
    END IF;
    IF OLD.status = 'requested' AND NEW.status IN ('approved','rejected') THEN
        IF NEW.decided_by IS DISTINCT FROM NEW.updated_by THEN
            RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'A decisão da exceção é de quem a grava.';
        END IF;
        IF NOT EXISTS (SELECT 1 FROM canteiro.technical_obligations o WHERE o.tenant_id = NEW.tenant_id
                AND o.id = NEW.obligation_id AND o.version = NEW.obligation_version AND o.active) THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A exigência mudou depois do pedido; o pedido não pode ser decidido.';
        END IF;
        holder := canteiro.decision_grant_holder(NEW.tenant_id, NEW.decision_grant_id, NEW.decision_grant_version,
            NEW.decided_by, NEW.scope_id, 'approve_technical_exception');
        IF holder IS NULL THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A decisão usa um vínculo vigente de quem decide, na referência, com Aprovar exceção técnica.';
        END IF;
        involved := ARRAY[NEW.created_by];
        involved := involved || canteiro.delegation_peers(NEW.tenant_id, NEW.scope_id, involved,
            ARRAY['manage_technical','approve_technical_exception']);
        IF NEW.decided_by = ANY(involved) OR holder = ANY(involved) THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'Quem pediu a exceção, e quem está ligado a essa pessoa por delegação, não decide.';
        END IF;
        RETURN NEW;
    END IF;
    IF OLD.status = 'approved' AND NEW.status = 'revoked'
        AND ROW(NEW.decided_by, NEW.decided_at, NEW.decision_grant_id, NEW.decision_grant_version, NEW.decision_note)
            IS NOT DISTINCT FROM ROW(OLD.decided_by, OLD.decided_at, OLD.decision_grant_id, OLD.decision_grant_version, OLD.decision_note)
        AND NEW.revoked_by = NEW.updated_by THEN
        IF EXISTS (SELECT 1 FROM canteiro.technical_obligations o WHERE o.tenant_id = NEW.tenant_id
                AND o.id = NEW.obligation_id AND NOT o.active AND o.origin IN ('legal_reference','contract')) THEN
            RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A exceção fundamentou a retirada da exigência e não é revogada; para voltar a exigir, defina a exigência de novo.';
        END IF;
        RETURN NEW;
    END IF;
    RAISE EXCEPTION USING ERRCODE = '42501', MESSAGE = 'Situação da exceção não permitida.';
END $$;

-- N-2 (revisão 013): delegação por instrução direta segue a mesma regra da aplicação
-- (`validate_delegation`): um salto só (a origem não é delegada), para outra pessoa, na
-- mesma referência, com atos contidos nos da origem, alçada não maior, dentro do período
-- da origem e com a origem não revogada.
CREATE FUNCTION canteiro.check_grant_delegation() RETURNS trigger LANGUAGE plpgsql
    SET search_path = pg_catalog AS $$
DECLARE s RECORD;
BEGIN
    IF NEW.source_grant_id IS NULL THEN
        RETURN NEW;
    END IF;
    SELECT * INTO s FROM canteiro.access_grants WHERE tenant_id = NEW.tenant_id AND id = NEW.source_grant_id;
    IF NOT FOUND THEN
        -- Origem inexistente ou de outra empresa: a chave estrangeira recusa.
        RETURN NEW;
    END IF;
    IF s.source_grant_id IS NOT NULL OR s.user_id = NEW.user_id OR s.scope_id <> NEW.scope_id
        OR s.revoked_at IS NOT NULL OR NOT (NEW.actions <@ s.actions) OR NEW.max_amount > s.max_amount
        OR NEW.valid_from < s.valid_from OR (s.valid_until IS NOT NULL AND NEW.valid_until > s.valid_until) THEN
        RAISE EXCEPTION USING ERRCODE = '23514', MESSAGE = 'A delegação parte de um vínculo próprio, para outra pessoa, sem ampliar atos, alçada ou período.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.check_grant_delegation() FROM PUBLIC;
CREATE TRIGGER check_grant_delegation BEFORE INSERT ON canteiro.access_grants
    FOR EACH ROW EXECUTE FUNCTION canteiro.check_grant_delegation();
