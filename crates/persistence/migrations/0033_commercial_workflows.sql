-- Revisões comerciais preservam a fonte e a autoria. Cada versão é imutável.
CREATE TABLE canteiro.commercial_records (
    tenant_id UUID NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('quote','contract')),
    scope_id UUID NOT NULL,
    id UUID NOT NULL,
    current_version BIGINT NOT NULL CHECK (current_version>0),
    contract_year INTEGER,
    contract_sequence BIGINT,
    PRIMARY KEY (tenant_id,kind,scope_id,id),
    UNIQUE (tenant_id,kind,id),
    UNIQUE (tenant_id,contract_year,contract_sequence),
    FOREIGN KEY (tenant_id,scope_id) REFERENCES canteiro.access_scopes(tenant_id,id),
    CHECK (
        (kind='quote' AND contract_year IS NULL AND contract_sequence IS NULL)
        OR (kind='contract' AND id=scope_id
            AND contract_year IS NOT NULL AND contract_year BETWEEN 1 AND 9999
            AND contract_sequence IS NOT NULL AND contract_sequence BETWEEN 1 AND 4294967295)
    )
);
CREATE TABLE canteiro.commercial_versions (
    tenant_id UUID NOT NULL,
    kind TEXT NOT NULL,
    scope_id UUID NOT NULL,
    id UUID NOT NULL,
    version BIGINT NOT NULL CHECK (version>0),
    actor_id UUID NOT NULL,
    operation_key UUID NOT NULL,
    fingerprint BYTEA NOT NULL CHECK (octet_length(fingerprint)=32),
    reason TEXT NOT NULL CHECK (char_length(btrim(reason)) BETWEEN 2 AND 500),
    action TEXT NOT NULL,
    payload JSONB NOT NULL CHECK (
        jsonb_typeof(payload)='object' AND octet_length(payload::TEXT)<=80000000
    ),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,kind,scope_id,id,version),
    UNIQUE (tenant_id,kind,operation_key),
    FOREIGN KEY (tenant_id,kind,scope_id,id)
        REFERENCES canteiro.commercial_records(tenant_id,kind,scope_id,id),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id),
    CHECK (
        (kind='quote' AND action IN ('create_quote','submit_proposal','propose_supplier','select_supplier','reconfirm_quote'))
        OR (kind='contract' AND action IN (
            'create_contract','update_contract','bind_budget','formalize','record_pending'
        ))
    )
);
ALTER TABLE canteiro.commercial_records ADD CONSTRAINT commercial_current_version
    FOREIGN KEY (tenant_id,kind,scope_id,id,current_version)
    REFERENCES canteiro.commercial_versions(tenant_id,kind,scope_id,id,version)
    DEFERRABLE INITIALLY DEFERRED;
CREATE UNIQUE INDEX commercial_formalized_once
    ON canteiro.commercial_versions(tenant_id,scope_id,id) WHERE action='formalize';

CREATE TABLE canteiro.contract_budget_bindings (
    tenant_id UUID NOT NULL,
    contract_kind TEXT NOT NULL DEFAULT 'contract' CHECK (contract_kind='contract'),
    contract_scope_id UUID NOT NULL,
    contract_id UUID NOT NULL,
    contract_version BIGINT NOT NULL,
    work_id UUID NOT NULL,
    budget_scope_id UUID NOT NULL,
    budget_version BIGINT NOT NULL,
    variation TEXT NOT NULL CHECK (char_length(btrim(variation)) BETWEEN 1 AND 120),
    approval_id UUID NOT NULL,
    approved_hash TEXT NOT NULL CHECK (approved_hash~'^[0-9a-f]{64}$'),
    PRIMARY KEY (tenant_id,contract_scope_id,contract_id,contract_version),
    FOREIGN KEY (tenant_id,contract_kind,contract_scope_id,contract_id,contract_version)
        REFERENCES canteiro.commercial_versions(tenant_id,kind,scope_id,id,version),
    FOREIGN KEY (tenant_id,work_id,contract_scope_id)
        REFERENCES canteiro.portfolio_contract_links(tenant_id,work_id,contract_id),
    FOREIGN KEY (tenant_id,budget_scope_id,budget_version)
        REFERENCES canteiro.budget_versions(tenant_id,scope_id,version)
);
CREATE INDEX contract_binding_budget_version
    ON canteiro.contract_budget_bindings(tenant_id,budget_scope_id,budget_version);
CREATE INDEX contract_binding_latest_work
    ON canteiro.contract_budget_bindings(tenant_id,contract_scope_id,contract_id,work_id,contract_version DESC);

DO $$ DECLARE table_name TEXT; BEGIN
    FOREACH table_name IN ARRAY ARRAY['commercial_records','commercial_versions','contract_budget_bindings'] LOOP
        EXECUTE format('ALTER TABLE canteiro.%I ENABLE ROW LEVEL SECURITY',table_name);
        EXECUTE format('ALTER TABLE canteiro.%I FORCE ROW LEVEL SECURITY',table_name);
        EXECUTE format('CREATE POLICY tenant_read ON canteiro.%I FOR SELECT USING
            (tenant_id=NULLIF(current_setting(''canteiro.tenant_id'',true),'''')::UUID)',table_name);
        EXECUTE format('REVOKE ALL ON canteiro.%I FROM PUBLIC',table_name);
    END LOOP;
END $$;
CREATE POLICY commercial_record_insert ON canteiro.commercial_records FOR INSERT
    WITH CHECK (tenant_id=NULLIF(current_setting('canteiro.tenant_id',true),'')::UUID);
CREATE POLICY commercial_record_update ON canteiro.commercial_records FOR UPDATE
    USING (tenant_id=NULLIF(current_setting('canteiro.tenant_id',true),'')::UUID)
    WITH CHECK (tenant_id=NULLIF(current_setting('canteiro.tenant_id',true),'')::UUID);
CREATE POLICY commercial_version_insert ON canteiro.commercial_versions FOR INSERT
    WITH CHECK (
        tenant_id=NULLIF(current_setting('canteiro.tenant_id',true),'')::UUID
        AND actor_id=NULLIF(current_setting('canteiro.actor_id',true),'')::UUID
    );
-- Somente a função abaixo pode incluir vínculo pelo papel de execução.
CREATE POLICY contract_binding_insert ON canteiro.contract_budget_bindings FOR INSERT
    WITH CHECK (tenant_id=NULLIF(current_setting('canteiro.tenant_id',true),'')::UUID);

CREATE FUNCTION canteiro.commercial_record_guard() RETURNS trigger
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    IF TG_OP='INSERT' THEN
        IF NEW.current_version<>1 OR NOT EXISTS (
            SELECT 1 FROM canteiro.access_scopes s
            WHERE s.tenant_id=NEW.tenant_id AND s.id=NEW.scope_id
              AND s.kind=CASE NEW.kind WHEN 'quote' THEN 'budget' ELSE 'contract' END
        ) THEN
            RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Selecione a referência da operação na empresa.';
        END IF;
    ELSIF (NEW.tenant_id,NEW.kind,NEW.scope_id,NEW.id,NEW.contract_year,NEW.contract_sequence)
          IS DISTINCT FROM
          (OLD.tenant_id,OLD.kind,OLD.scope_id,OLD.id,OLD.contract_year,OLD.contract_sequence)
          OR NEW.current_version<>OLD.current_version+1 THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='A identificação é definitiva e a revisão deve ser sequencial.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.commercial_record_guard() FROM PUBLIC;
CREATE TRIGGER commercial_record_guard BEFORE INSERT OR UPDATE ON canteiro.commercial_records
    FOR EACH ROW EXECUTE FUNCTION canteiro.commercial_record_guard();

CREATE FUNCTION canteiro.commercial_version_guard() RETURNS trigger
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE formalized BOOLEAN;
DECLARE prior_payload JSONB;
BEGIN
    IF NOT EXISTS (SELECT 1 FROM canteiro.commercial_records r
        WHERE (r.tenant_id,r.kind,r.scope_id,r.id,r.current_version)=
              (NEW.tenant_id,NEW.kind,NEW.scope_id,NEW.id,NEW.version))
        OR (NEW.version=1) IS DISTINCT FROM (NEW.action IN ('create_quote','create_contract'))
        OR (NEW.version>1 AND NOT EXISTS (
            SELECT 1 FROM canteiro.commercial_versions prior
            WHERE (prior.tenant_id,prior.kind,prior.scope_id,prior.id,prior.version)=
                  (NEW.tenant_id,NEW.kind,NEW.scope_id,NEW.id,NEW.version-1)
        )) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='A operação requer uma revisão anterior ou inicial coerente.';
    END IF;
    IF NEW.kind='contract' THEN
        IF NEW.action='create_contract' AND NOT EXISTS (
            SELECT 1 FROM canteiro.access_requirements r
            WHERE (r.tenant_id,r.scope_id,r.role,r.action)=
                  (NEW.tenant_id,NEW.scope_id,'manager','edit_contract_record')
        ) THEN
            RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Mantenha um gestor permanente para o contrato.';
        END IF;
        SELECT EXISTS (SELECT 1 FROM canteiro.commercial_versions v
            WHERE (v.tenant_id,v.kind,v.scope_id,v.id)=
                  (NEW.tenant_id,NEW.kind,NEW.scope_id,NEW.id) AND v.action='formalize')
          INTO formalized;
        IF formalized AND NEW.action<>'record_pending' THEN
            RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='O instrumento formalizado não admite alteração direta.';
        END IF;
        IF NEW.action IN ('update_contract','formalize','record_pending') THEN
            SELECT v.payload INTO prior_payload FROM canteiro.commercial_versions v
            WHERE (v.tenant_id,v.kind,v.scope_id,v.id,v.version)=
                  (NEW.tenant_id,NEW.kind,NEW.scope_id,NEW.id,NEW.version-1);
            IF NEW.action='update_contract' AND (
                (NEW.payload #- '{contract,draft}' #- '{contract,managers}')
                    IS DISTINCT FROM (prior_payload #- '{contract,draft}' #- '{contract,managers}')
            ) THEN
                RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Use um vínculo explícito para atualizar serviços.';
            END IF;
            IF NEW.action='formalize' AND (
                ((NEW.payload #- '{contract,formalization}' #- '{contract,managers}') - 'formalization_policy')
                    IS DISTINCT FROM
                    ((prior_payload #- '{contract,formalization}' #- '{contract,managers}') - 'formalization_policy')
                OR NEW.payload#>>'{contract,formalization,actor}' IS DISTINCT FROM NEW.actor_id::TEXT
                OR NOT EXISTS (SELECT 1 FROM canteiro.access_policies p
                    WHERE (p.tenant_id,p.scope_id,p.action)=(NEW.tenant_id,NEW.scope_id,'approve_change')
                      AND p.version::TEXT=NEW.payload#>>'{formalization_policy,version}')
            ) THEN
                RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='A formalização deve preservar o instrumento conferido.';
            END IF;
            IF NEW.action='record_pending' AND (
                NOT formalized
                OR (NEW.payload #- '{contract,pending_events}' #- '{contract,managers}')
                    IS DISTINCT FROM (prior_payload #- '{contract,pending_events}' #- '{contract,managers}')
                OR ((NEW.payload#>'{contract,pending_events}') - (-1))
                    IS DISTINCT FROM (prior_payload#>'{contract,pending_events}')
                OR NEW.payload#>>'{contract,pending_events,-1,actor}' IS DISTINCT FROM NEW.actor_id::TEXT
            ) THEN
                RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='A pendência preserva o contrato e seu histórico.';
            END IF;
        END IF;
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.commercial_version_guard() FROM PUBLIC;
CREATE TRIGGER commercial_version_guard BEFORE INSERT ON canteiro.commercial_versions
    FOR EACH ROW EXECUTE FUNCTION canteiro.commercial_version_guard();
CREATE TRIGGER immutable_commercial_versions BEFORE UPDATE OR DELETE OR TRUNCATE
    ON canteiro.commercial_versions FOR EACH STATEMENT EXECUTE FUNCTION canteiro.reject_history_rewrite();
CREATE TRIGGER immutable_contract_budget_bindings BEFORE UPDATE OR DELETE OR TRUNCATE
    ON canteiro.contract_budget_bindings FOR EACH STATEMENT EXECUTE FUNCTION canteiro.reject_history_rewrite();

ALTER TABLE canteiro.budget_versions DROP CONSTRAINT budget_versions_state_check;
ALTER TABLE canteiro.budget_versions ADD CONSTRAINT budget_versions_state_check
    CHECK (state IN ('draft','review','finalized','approved'));
ALTER TABLE canteiro.budget_versions ADD COLUMN lifecycle_action TEXT NOT NULL DEFAULT 'legacy'
    CHECK (lifecycle_action IN ('legacy','duplicate','refresh','index','create_variation','start_review',
        'return_to_review','finalize','approve','deapprove'));
ALTER TABLE canteiro.budget_versions ADD COLUMN lifecycle_evidence JSONB NOT NULL DEFAULT '{}'
    CHECK (jsonb_typeof(lifecycle_evidence)='object'
        AND octet_length(lifecycle_evidence::TEXT)<=8000000);
CREATE UNIQUE INDEX budget_approval_identity
    ON canteiro.budget_versions(tenant_id,(lifecycle_evidence->>'approval_id'))
    WHERE lifecycle_action='approve';

CREATE FUNCTION canteiro.budget_record_sequence_guard() RETURNS trigger
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    IF (TG_OP='INSERT' AND NEW.current_version<>1)
        OR (TG_OP='UPDATE' AND ((NEW.tenant_id,NEW.scope_id) IS DISTINCT FROM (OLD.tenant_id,OLD.scope_id)
            OR NEW.current_version<>OLD.current_version+1)) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='A revisão de orçamento deve ser sequencial.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.budget_record_sequence_guard() FROM PUBLIC;
CREATE TRIGGER budget_record_sequence_guard BEFORE INSERT OR UPDATE ON canteiro.budget_records
    FOR EACH ROW EXECUTE FUNCTION canteiro.budget_record_sequence_guard();

CREATE OR REPLACE FUNCTION canteiro.budget_revision_guard() RETURNS trigger
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE prior canteiro.budget_versions%ROWTYPE;
DECLARE same_content BOOLEAN;
DECLARE transition_is_valid BOOLEAN;
BEGIN
    IF NOT EXISTS (SELECT 1 FROM canteiro.budget_records r
        WHERE (r.tenant_id,r.scope_id,r.current_version)=(NEW.tenant_id,NEW.scope_id,NEW.version)) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='A revisão precisa coincidir com a versão esperada.';
    END IF;
    IF NEW.version>1 THEN
        SELECT * INTO prior FROM canteiro.budget_versions v
        WHERE (v.tenant_id,v.scope_id,v.version)=(NEW.tenant_id,NEW.scope_id,NEW.version-1);
        IF NOT FOUND THEN
            RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='A revisão anterior do orçamento não existe.';
        END IF;
    END IF;
    same_content := (NEW.payload - 'status' - 'revision') =
                    (prior.payload - 'status' - 'revision');
    IF NEW.lifecycle_action<>'legacy' AND (
        NEW.actor_id IS DISTINCT FROM NULLIF(current_setting('canteiro.actor_id',true),'')::UUID
        OR NEW.payload->>'budget_id' IS DISTINCT FROM NEW.scope_id::TEXT
        OR NEW.payload->>'status' IS DISTINCT FROM NEW.state
        OR NEW.payload->>'revision' IS DISTINCT FROM NEW.version::TEXT
    ) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Confira a autoria e a identidade da revisão.';
    END IF;
    transition_is_valid := CASE NEW.lifecycle_action
        WHEN 'legacy' THEN NEW.state IN ('draft','review')
             AND (prior.state IS NULL OR prior.state IN ('draft','review'))
        WHEN 'duplicate' THEN NEW.state='draft' AND prior.version IS NOT NULL AND same_content
        WHEN 'refresh' THEN NEW.state='draft' AND prior.version IS NOT NULL
        WHEN 'index' THEN NEW.state='draft' AND prior.state IN ('draft','review')
        WHEN 'create_variation' THEN NEW.state='draft' AND prior.state IN ('draft','review')
        WHEN 'start_review' THEN NEW.state='review' AND prior.state='draft' AND same_content
        WHEN 'return_to_review' THEN NEW.state='review' AND prior.state='finalized' AND same_content
        WHEN 'finalize' THEN NEW.state='finalized' AND prior.state='review' AND same_content
             AND COALESCE(NEW.lifecycle_evidence->>'proposer_id','') ~
                 '^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$'
        WHEN 'approve' THEN NEW.state='approved' AND prior.state='finalized' AND same_content
             AND NEW.actor_id::TEXT <> prior.lifecycle_evidence->>'proposer_id'
             AND COALESCE(NEW.lifecycle_evidence->>'approval_id','') ~
                 '^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$'
             AND COALESCE(NEW.lifecycle_evidence->>'approved_hash','') ~ '^[0-9a-f]{64}$'
        WHEN 'deapprove' THEN NEW.state='review' AND prior.state='approved' AND same_content
             AND NOT EXISTS (SELECT 1 FROM canteiro.contract_budget_bindings l
                 WHERE (l.tenant_id,l.budget_scope_id,l.budget_version)=
                       (prior.tenant_id,prior.scope_id,prior.version))
        ELSE FALSE
    END;
    IF transition_is_valid IS DISTINCT FROM TRUE THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='O orçamento não está em estado que permite esta operação.';
    END IF;
    RETURN NEW;
END $$;

REVOKE ALL ON FUNCTION canteiro.budget_revision_guard() FROM PUBLIC;

CREATE FUNCTION canteiro.add_contract_budget_binding(
    tenant UUID, contract_scope UUID, contract UUID, contract_revision BIGINT, work UUID,
    budget_scope UUID, budget_revision BIGINT, source_variation TEXT, approval UUID, hash TEXT
) RETURNS BOOLEAN LANGUAGE plpgsql SECURITY DEFINER
SET search_path=pg_catalog,pg_temp SET row_security=on AS $$
DECLARE active_actor UUID := NULLIF(current_setting('canteiro.actor_id',true),'')::UUID;
DECLARE active_revision BIGINT;
DECLARE binding_payload JSONB;
DECLARE prior_payload JSONB;
DECLARE saved_budget_link JSONB;
DECLARE inserted INTEGER;
BEGIN
    IF tenant IS DISTINCT FROM NULLIF(current_setting('canteiro.tenant_id',true),'')::UUID
        OR active_actor IS NULL OR contract<>contract_scope THEN
        RAISE EXCEPTION USING ERRCODE='42501',MESSAGE='A fonte e o contrato devem pertencer à empresa selecionada.';
    END IF;

    -- Mesmo bloqueio utilizado por qualquer mudança de estado do orçamento.
    SELECT b.current_version INTO active_revision FROM canteiro.budget_records b
    WHERE (b.tenant_id,b.scope_id)=(tenant,budget_scope) FOR UPDATE;
    IF active_revision IS DISTINCT FROM budget_revision OR NOT EXISTS (
        SELECT 1 FROM canteiro.budget_versions b
        WHERE (b.tenant_id,b.scope_id,b.version)=(tenant,budget_scope,budget_revision)
          AND b.state='approved' AND b.lifecycle_evidence->>'approval_id'=approval::TEXT
          AND b.lifecycle_evidence->>'approved_hash'=hash
          AND EXISTS (SELECT 1 FROM jsonb_array_elements(b.payload->'variations') v(value)
            WHERE v.value->>'id'=source_variation AND v.value->>'work_id'=work::TEXT)
    ) THEN
        RETURN FALSE;
    END IF;

    PERFORM 1 FROM canteiro.commercial_records r
    WHERE (r.tenant_id,r.kind,r.scope_id,r.id,r.current_version)=
          (tenant,'contract',contract_scope,contract,contract_revision) FOR UPDATE;
    IF NOT FOUND THEN
        RETURN FALSE;
    END IF;
    SELECT v.payload,p.payload INTO binding_payload,prior_payload
    FROM canteiro.commercial_versions v
    JOIN canteiro.commercial_versions p
      ON (p.tenant_id,p.kind,p.scope_id,p.id,p.version)=(v.tenant_id,v.kind,v.scope_id,v.id,v.version-1)
    WHERE (v.tenant_id,v.kind,v.scope_id,v.id,v.version)=
          (tenant,'contract',contract_scope,contract,contract_revision)
      AND v.action='bind_budget' AND v.actor_id=active_actor;
    saved_budget_link := binding_payload#>ARRAY['contract','works',work::TEXT,'budget_link'];
    IF (binding_payload #- '{contract,works}' #- '{contract,managers}')
        IS DISTINCT FROM (prior_payload #- '{contract,works}' #- '{contract,managers}')
        OR ((binding_payload#>'{contract,works}') - work::TEXT)
            IS DISTINCT FROM ((prior_payload#>'{contract,works}') - work::TEXT)
        OR saved_budget_link->>'scope' IS DISTINCT FROM budget_scope::TEXT
        OR saved_budget_link->>'revision' IS DISTINCT FROM budget_revision::TEXT
        OR saved_budget_link->>'variation_id' IS DISTINCT FROM source_variation
        OR saved_budget_link->>'approval_id' IS DISTINCT FROM approval::TEXT
        OR saved_budget_link->>'approved_hash' IS DISTINCT FROM hash
        OR NOT EXISTS (
            SELECT 1 FROM canteiro.portfolio_contract_links w
            WHERE (w.tenant_id,w.work_id,w.contract_id)=(tenant,work,contract_scope)
        ) THEN
        RETURN FALSE;
    END IF;
    INSERT INTO canteiro.contract_budget_bindings(
        tenant_id,contract_scope_id,contract_id,contract_version,work_id,
        budget_scope_id,budget_version,variation,approval_id,approved_hash
    ) VALUES (tenant,contract_scope,contract,contract_revision,work,budget_scope,
              budget_revision,source_variation,approval,hash)
    ON CONFLICT DO NOTHING;
    GET DIAGNOSTICS inserted=ROW_COUNT;
    RETURN inserted=1;
END $$;
REVOKE ALL ON FUNCTION canteiro.add_contract_budget_binding(
    UUID,UUID,UUID,BIGINT,UUID,UUID,BIGINT,TEXT,UUID,TEXT) FROM PUBLIC;

CREATE FUNCTION canteiro.contract_budget_binding_required() RETURNS trigger
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM canteiro.contract_budget_bindings l
        WHERE (l.tenant_id,l.contract_scope_id,l.contract_id)=(NEW.tenant_id,NEW.scope_id,NEW.id)
          AND ((NEW.action='bind_budget' AND l.contract_version=NEW.version)
            OR (NEW.action='formalize' AND l.contract_version<NEW.version))
    ) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Vincule a revisão aprovada antes de confirmar a operação.';
    END IF;
    IF NEW.action='formalize' THEN
        IF jsonb_typeof(NEW.payload#>'{contract,works}') IS DISTINCT FROM 'object'
            OR NEW.payload#>'{contract,works}'='{}'::JSONB THEN
            RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='A formalização exige serviços vinculados.';
        END IF;
        IF EXISTS (
            SELECT 1 FROM jsonb_each(NEW.payload#>'{contract,works}') work(id,snapshot)
            LEFT JOIN LATERAL (
                SELECT l.budget_scope_id,l.budget_version,l.variation,l.approval_id,l.approved_hash
                FROM canteiro.contract_budget_bindings l
                WHERE (l.tenant_id,l.contract_scope_id,l.contract_id,l.work_id::TEXT)=
                      (NEW.tenant_id,NEW.scope_id,NEW.id,work.id) AND l.contract_version<NEW.version
                ORDER BY l.contract_version DESC LIMIT 1
            ) link ON TRUE
            WHERE link.approval_id IS NULL
                OR work.snapshot#>>'{budget_link,scope}' IS DISTINCT FROM link.budget_scope_id::TEXT
                OR work.snapshot#>>'{budget_link,revision}' IS DISTINCT FROM link.budget_version::TEXT
                OR work.snapshot#>>'{budget_link,variation_id}' IS DISTINCT FROM link.variation
                OR work.snapshot#>>'{budget_link,approval_id}' IS DISTINCT FROM link.approval_id::TEXT
                OR work.snapshot#>>'{budget_link,approved_hash}' IS DISTINCT FROM link.approved_hash
        ) THEN
            RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Uma obra não corresponde à sua revisão aprovada.';
        END IF;
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.contract_budget_binding_required() FROM PUBLIC;
CREATE CONSTRAINT TRIGGER contract_budget_binding_required
    AFTER INSERT ON canteiro.commercial_versions DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW WHEN (NEW.kind='contract' AND NEW.action IN ('bind_budget','formalize'))
    EXECUTE FUNCTION canteiro.contract_budget_binding_required();

-- Os leitores v1 seguem aceitos; v2 transporta a linhagem do índice com fidelidade.
ALTER TABLE canteiro.budget_import_batches DROP CONSTRAINT budget_import_batches_format_check;
ALTER TABLE canteiro.budget_import_batches ADD CONSTRAINT budget_import_batches_format_check
    CHECK (format IN ('CANTEIRO-ORCAMENTO-CSV-1','CANTEIRO-ORCAMENTO-XLSX-1',
                      'CANTEIRO-ORCAMENTO-CSV-2','CANTEIRO-ORCAMENTO-XLSX-2'));


-- A solicitação de alçada aponta para a versão finalizada exata e não se duplica na repetição.
ALTER TABLE canteiro.operation_receipts DROP CONSTRAINT operation_receipts_act_check;
ALTER TABLE canteiro.operation_receipts ADD CONSTRAINT operation_receipts_act_check
    CHECK (act IN ('contract_reference_rename','authority_propose','authority_revise','authority_decide',
                   'budget_authority_request'));


-- Um gestor só é substituto válido se ainda puder consultar e editar o contrato.
CREATE OR REPLACE FUNCTION canteiro.protect_required_authority() RETURNS trigger
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE tenant UUID;
BEGIN
    tenant := OLD.tenant_id;
    UPDATE canteiro.organizations SET version=version WHERE tenant_id=tenant;
    IF EXISTS (
        SELECT 1 FROM canteiro.access_requirements r WHERE r.tenant_id=tenant
        AND NOT EXISTS (
            SELECT 1 FROM canteiro.access_grants g JOIN canteiro.organization_members m
            ON m.tenant_id=g.tenant_id AND m.user_id=g.user_id
            WHERE g.tenant_id=r.tenant_id AND g.scope_id=r.scope_id AND g.role=r.role
              AND r.action=ANY(g.actions) AND g.max_amount>=r.min_amount
              AND (r.action<>'edit_contract_record' OR 'view'=ANY(g.actions))
              AND g.source_grant_id IS NULL AND g.revoked_at IS NULL
              AND g.valid_from<=clock_timestamp() AND g.valid_until IS NULL
              AND m.active AND m.valid_until IS NULL)) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Transfira a responsabilidade obrigatória antes de encerrar o vínculo.';
    END IF;
    RETURN NULL;
END $$;
