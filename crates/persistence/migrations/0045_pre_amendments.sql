-- AD-01 a AD-04 e RT-03: histórico próprio, sem efeitos sobre contrato, medição ou caixa.
CREATE TABLE canteiro.pre_amendment_policies (
    tenant_id UUID NOT NULL,
    contract_id UUID NOT NULL,
    version BIGINT NOT NULL CHECK (version>0),
    actor_id UUID NOT NULL,
    operation_key UUID NOT NULL,
    fingerprint BYTEA NOT NULL CHECK (octet_length(fingerprint)=32),
    reason TEXT NOT NULL CHECK (char_length(btrim(reason)) BETWEEN 2 AND 500),
    policy JSONB NOT NULL CHECK (jsonb_typeof(policy)='object' AND octet_length(policy::TEXT)<=16000),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,contract_id,version),
    UNIQUE (tenant_id,operation_key),
    FOREIGN KEY (tenant_id,contract_id) REFERENCES canteiro.access_scopes(tenant_id,id),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id)
);

CREATE TABLE canteiro.pre_amendment_versions (
    tenant_id UUID NOT NULL,
    contract_kind TEXT NOT NULL DEFAULT 'contract' CHECK (contract_kind='contract'),
    scope_id UUID GENERATED ALWAYS AS (contract_id) STORED,
    contract_id UUID NOT NULL,
    contract_version BIGINT NOT NULL CHECK (contract_version>0),
    id UUID NOT NULL,
    root_id UUID NOT NULL,
    prior_id UUID,
    variation BIGINT NOT NULL CHECK (variation>0),
    version BIGINT NOT NULL CHECK (version>0),
    subject_version BIGINT NOT NULL CHECK (subject_version>0 AND subject_version<=version),
    policy_version BIGINT,
    author_id UUID NOT NULL,
    actor_id UUID NOT NULL,
    operation_key UUID NOT NULL,
    fingerprint BYTEA NOT NULL CHECK (octet_length(fingerprint)=32),
    state TEXT NOT NULL CHECK (state IN ('review','pending','released','rejected','inactive')),
    action TEXT NOT NULL CHECK (action IN ('open','edit','vary','submit','approve','reject','deactivate')),
    reason TEXT NOT NULL CHECK (char_length(btrim(reason)) BETWEEN 2 AND 1000),
    payload JSONB NOT NULL CHECK (jsonb_typeof(payload)='object' AND octet_length(payload::TEXT)<=8000000),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,contract_id,id,version),
    UNIQUE (tenant_id,operation_key),
    FOREIGN KEY (tenant_id,contract_kind,scope_id,contract_id,contract_version)
        REFERENCES canteiro.commercial_versions(tenant_id,kind,scope_id,id,version),
    FOREIGN KEY (tenant_id,contract_id,policy_version)
        REFERENCES canteiro.pre_amendment_policies(tenant_id,contract_id,version),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id),
    FOREIGN KEY (tenant_id,author_id) REFERENCES canteiro.organization_members(tenant_id,user_id),
    CHECK ((variation=1 AND id=root_id AND prior_id IS NULL)
        OR (variation>1 AND id<>root_id AND prior_id IS NOT NULL AND id<>prior_id)),
    CHECK ((state='review' AND policy_version IS NULL) OR (state<>'review' AND policy_version IS NOT NULL))
);
CREATE UNIQUE INDEX pre_amendment_variation_once ON canteiro.pre_amendment_versions(tenant_id,contract_id,root_id,variation)
    WHERE version=1;

DO $$ DECLARE t TEXT; BEGIN
    FOREACH t IN ARRAY ARRAY['pre_amendment_policies','pre_amendment_versions'] LOOP
        EXECUTE format('ALTER TABLE canteiro.%I ENABLE ROW LEVEL SECURITY', t);
        EXECUTE format('ALTER TABLE canteiro.%I FORCE ROW LEVEL SECURITY', t);
        EXECUTE format('REVOKE ALL ON canteiro.%I FROM PUBLIC', t);
        EXECUTE format('CREATE POLICY tenant_read ON canteiro.%I FOR SELECT
            USING(tenant_id=NULLIF(current_setting(''canteiro.tenant_id'',true),'''')::UUID)',t);
        EXECUTE format('CREATE POLICY tenant_write ON canteiro.%I FOR INSERT
            WITH CHECK(tenant_id=NULLIF(current_setting(''canteiro.tenant_id'',true),'''')::UUID
             AND actor_id=NULLIF(current_setting(''canteiro.actor_id'',true),'''')::UUID)',t);
        EXECUTE format('CREATE TRIGGER protect_history BEFORE UPDATE OR DELETE OR TRUNCATE ON canteiro.%I
            FOR EACH STATEMENT EXECUTE FUNCTION canteiro.reject_history_rewrite()',t);
    END LOOP;
END $$;

CREATE FUNCTION canteiro.pre_amendment_policy_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM canteiro.access_scopes s
        WHERE (s.tenant_id,s.id,s.kind)=(NEW.tenant_id,NEW.contract_id,'contract'))
       OR NEW.version<>1+COALESCE((SELECT max(p.version) FROM canteiro.pre_amendment_policies p
          WHERE (p.tenant_id,p.contract_id)=(NEW.tenant_id,NEW.contract_id)),0) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Atualize a referência da política desta contratação.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.pre_amendment_policy_guard() FROM PUBLIC;
CREATE TRIGGER validate_policy BEFORE INSERT ON canteiro.pre_amendment_policies
    FOR EACH ROW EXECUTE FUNCTION canteiro.pre_amendment_policy_guard();

CREATE FUNCTION canteiro.pre_amendment_version_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE p canteiro.pre_amendment_versions%ROWTYPE;
DECLARE changed_works JSONB := NEW.payload#>'{calculation,works}';
BEGIN
    IF jsonb_typeof(changed_works) IS DISTINCT FROM 'array'
       OR jsonb_typeof(NEW.payload->'decisions') IS DISTINCT FROM 'array'
       OR jsonb_typeof(NEW.payload->'commissions') IS DISTINCT FROM 'array'
       OR jsonb_typeof(NEW.payload->'contributors') IS DISTINCT FROM 'array'
       OR NOT (NEW.payload->'contributors' ? NEW.author_id::TEXT)
       OR jsonb_array_length(changed_works) NOT BETWEEN 1 AND 24
       OR EXISTS (SELECT 1 FROM jsonb_array_elements_text(changed_works) work(id)
           WHERE NOT EXISTS (SELECT 1 FROM canteiro.portfolio_contract_links l
               WHERE (l.tenant_id,l.contract_id,l.work_id)=(NEW.tenant_id,NEW.contract_id,work.id::UUID)))
       OR NOT EXISTS (SELECT 1 FROM canteiro.commercial_versions c
           WHERE (c.tenant_id,c.kind,c.scope_id,c.id,c.version)=(NEW.tenant_id,'contract',NEW.contract_id,NEW.contract_id,NEW.contract_version)
             AND jsonb_typeof(c.payload#>'{contract,formalization}')='object') THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Os efeitos propostos precisam estar vinculados às obras do contrato formalizado.';
    END IF;
    IF NEW.version=1 THEN
        IF NEW.state<>'review' OR NEW.subject_version<>1 OR NEW.author_id<>NEW.actor_id
           OR NEW.payload->'decisions'<>'[]'::JSONB OR NEW.payload->'commissions'<>'[]'::JSONB
           OR (NEW.variation=1 AND NEW.payload->'contributors'<>jsonb_build_array(NEW.author_id))
           OR (NEW.variation=1 AND NEW.action<>'open') OR (NEW.variation>1 AND NEW.action<>'vary') THEN
            RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='A proposta deve começar em conferência.';
        END IF;
        IF NEW.variation>1 AND NOT EXISTS (SELECT 1 FROM canteiro.pre_amendment_versions prior
            WHERE (prior.tenant_id,prior.contract_id,prior.id,prior.root_id,prior.variation)=
                  (NEW.tenant_id,NEW.contract_id,NEW.prior_id,NEW.root_id,NEW.variation-1)
              AND prior.state IN ('inactive','rejected')
              AND (prior.payload->'contributors') <@ (NEW.payload->'contributors')
              AND prior.version=(SELECT max(v.version) FROM canteiro.pre_amendment_versions v
                  WHERE (v.tenant_id,v.contract_id,v.id)=(prior.tenant_id,prior.contract_id,prior.id))) THEN
            RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='A variação anterior precisa estar preservada e sem aprovação ativa.';
        END IF;
        RETURN NEW;
    END IF;
    SELECT * INTO p FROM canteiro.pre_amendment_versions v
    WHERE (v.tenant_id,v.contract_id,v.id)=(NEW.tenant_id,NEW.contract_id,NEW.id)
    ORDER BY v.version DESC LIMIT 1;
    IF NOT FOUND OR NEW.version<>p.version+1
       OR (NEW.root_id,NEW.prior_id,NEW.variation,NEW.author_id) IS DISTINCT FROM (p.root_id,p.prior_id,p.variation,p.author_id)
       OR NEW.payload->'contributors' IS DISTINCT FROM p.payload->'contributors'
       OR (NEW.action='edit' AND (p.state<>'review' OR NEW.state<>'review' OR NEW.subject_version<>NEW.version OR NEW.actor_id<>NEW.author_id
            OR NEW.payload->'decisions'<>'[]'::JSONB OR NEW.payload->'commissions'<>'[]'::JSONB))
       OR (NEW.action='submit' AND (p.state<>'review' OR NEW.state<>'pending' OR NEW.actor_id<>NEW.author_id
            OR NEW.payload->'decisions'<>'[]'::JSONB OR NEW.payload->'calculation' IS DISTINCT FROM p.payload->'calculation'
            OR jsonb_array_length(NEW.payload->'commissions')<>jsonb_array_length(changed_works)))
       OR (NEW.action='approve' AND (p.state<>'pending' OR NEW.state NOT IN ('pending','released') OR NEW.actor_id=NEW.author_id))
       OR (NEW.action='reject' AND (p.state<>'pending' OR NEW.state<>'rejected' OR NEW.actor_id=NEW.author_id))
       OR (NEW.action='deactivate' AND (p.state<>'pending' OR NEW.state<>'inactive' OR NEW.actor_id<>NEW.author_id
            OR NEW.payload IS DISTINCT FROM p.payload))
       OR (NEW.action IN ('approve','reject') AND (
            jsonb_array_length(NEW.payload->'decisions') <> 1+jsonb_array_length(p.payload->'decisions')
            OR (NEW.payload->'decisions') - (-1) IS DISTINCT FROM p.payload->'decisions'
            OR NEW.payload#>>'{decisions,-1,actor}' IS DISTINCT FROM NEW.actor_id::TEXT
            OR NEW.payload#>>'{decisions,-1,subject_version}' IS DISTINCT FROM NEW.subject_version::TEXT
            OR NEW.payload#>>'{decisions,-1,approved}' IS DISTINCT FROM (NEW.action='approve')::TEXT
       ))
       OR NEW.action IN ('open','vary')
       OR (NEW.action<>'edit' AND (
             (NEW.subject_version,NEW.contract_version,NEW.payload->'input',NEW.payload->'documents')
             IS DISTINCT FROM
             (p.subject_version,p.contract_version,p.payload->'input',p.payload->'documents')
             OR (NEW.action<>'submit' AND (
                 (NEW.policy_version,NEW.payload-'decisions') IS DISTINCT FROM (p.policy_version,p.payload-'decisions')
             ))
       )) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='A versão exata e o estado da proposta não permitem este ato.';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION canteiro.pre_amendment_version_guard() FROM PUBLIC;
CREATE TRIGGER validate_amendment BEFORE INSERT ON canteiro.pre_amendment_versions
    FOR EACH ROW EXECUTE FUNCTION canteiro.pre_amendment_version_guard();
