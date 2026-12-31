-- OP24 e decisões das issues 55 e 57. Um registro por fato do projeto, com
-- versões acrescentadas. Nenhum estado daqui altera contrato, prazo ou custo.
CREATE TABLE canteiro.project_records (
    tenant_id UUID NOT NULL,
    project_id UUID NOT NULL,
    id UUID NOT NULL,
    version BIGINT NOT NULL CHECK (version>0),
    kind TEXT NOT NULL CHECK (kind IN ('design','revision','distribution','grant','rfi','risk','issue','change')),
    sequence BIGINT NOT NULL CHECK (sequence>0),
    state TEXT NOT NULL,
    parent_id UUID,
    author_id UUID NOT NULL,
    -- Pessoa que recebe, responde ou cuida do registro.
    holder_id UUID,
    due_on DATE,
    document_id UUID,
    document_version BIGINT,
    document_sha256 TEXT,
    payload JSONB NOT NULL CHECK (jsonb_typeof(payload)='object' AND octet_length(payload::TEXT)<=60000),
    actor_id UUID NOT NULL,
    operation_key UUID NOT NULL,
    fingerprint BYTEA NOT NULL CHECK (octet_length(fingerprint)=32),
    reason TEXT NOT NULL CHECK (char_length(btrim(reason)) BETWEEN 2 AND 500),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,id,version),
    UNIQUE (tenant_id,project_id,kind,sequence,version),
    -- Um ato pode gravar mais de um registro, como a emissão que substitui a anterior.
    UNIQUE (tenant_id,operation_key,id),
    FOREIGN KEY (tenant_id,project_id) REFERENCES canteiro.projects(tenant_id,id),
    FOREIGN KEY (tenant_id,author_id) REFERENCES canteiro.organization_members(tenant_id,user_id),
    FOREIGN KEY (tenant_id,holder_id) REFERENCES canteiro.organization_members(tenant_id,user_id),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id),
    FOREIGN KEY (tenant_id,document_id,document_version,document_sha256)
        REFERENCES canteiro.document_versions(tenant_id,document_id,version,sha256),
    CHECK ((document_id IS NULL)=(document_version IS NULL) AND (document_id IS NULL)=(document_sha256 IS NULL)),
    CHECK ((kind IN ('revision','distribution'))=(parent_id IS NOT NULL)),
    CHECK (kind<>'revision' OR document_id IS NOT NULL),
    CHECK (kind NOT IN ('distribution','grant','rfi','risk','issue') OR holder_id IS NOT NULL),
    CHECK (kind NOT IN ('rfi','risk','issue') OR due_on IS NOT NULL)
);
CREATE INDEX project_records_kind ON canteiro.project_records(tenant_id,project_id,kind,id,version DESC);
CREATE INDEX project_records_parent ON canteiro.project_records(tenant_id,parent_id) WHERE parent_id IS NOT NULL;
CREATE INDEX project_records_holder ON canteiro.project_records(tenant_id,holder_id) WHERE holder_id IS NOT NULL;
-- Código único por projeto, sem depender de maiúsculas.
CREATE UNIQUE INDEX project_design_code ON canteiro.project_records
    (tenant_id,project_id,lower(btrim(payload->>'code'))) WHERE kind='design' AND version=1;

-- Vínculos da revisão com o que a usa em obra.
CREATE TABLE canteiro.project_revision_links (
    tenant_id UUID NOT NULL,
    revision_id UUID NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('diary','quality','amendment')),
    target_id UUID NOT NULL,
    actor_id UUID NOT NULL,
    operation_key UUID NOT NULL,
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id,revision_id,kind,target_id),
    FOREIGN KEY (tenant_id,actor_id) REFERENCES canteiro.organization_members(tenant_id,user_id)
);
SELECT canteiro.protect_private_history(ARRAY['project_records','project_revision_links']);
CREATE VIEW canteiro.project_items WITH (security_invoker=true) AS
    SELECT DISTINCT ON (tenant_id,id) * FROM canteiro.project_records ORDER BY tenant_id,id,version DESC;
REVOKE ALL ON canteiro.project_items FROM PUBLIC;

CREATE FUNCTION canteiro.project_record_lock(p_tenant UUID, p_project UUID) RETURNS VOID
LANGUAGE sql SET search_path=pg_catalog,pg_temp AS $$
    SELECT pg_advisory_xact_lock(hashtextextended(p_tenant::TEXT||p_project::TEXT,59))
$$;
REVOKE ALL ON FUNCTION canteiro.project_record_lock(UUID,UUID) FROM PUBLIC;

CREATE FUNCTION canteiro.project_record_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE prior canteiro.project_records%ROWTYPE;
DECLARE parent canteiro.project_records%ROWTYPE;
DECLARE step TEXT;
BEGIN
    PERFORM canteiro.project_record_lock(NEW.tenant_id,NEW.project_id);
    SELECT * INTO prior FROM canteiro.project_records r
    WHERE (r.tenant_id,r.id)=(NEW.tenant_id,NEW.id) ORDER BY r.version DESC LIMIT 1;
    IF NEW.version<>COALESCE(prior.version,0)+1
       OR (prior.version IS NOT NULL AND (prior.project_id,prior.kind,prior.sequence,prior.parent_id,prior.author_id)
            IS DISTINCT FROM (NEW.project_id,NEW.kind,NEW.sequence,NEW.parent_id,NEW.author_id))
       OR (prior.version IS NULL AND (NEW.author_id<>NEW.actor_id OR NEW.sequence<>1+COALESCE((
            SELECT max(r.sequence) FROM canteiro.project_records r
            WHERE (r.tenant_id,r.project_id,r.kind)=(NEW.tenant_id,NEW.project_id,NEW.kind)),0))) THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='Confira a versão e a identificação do registro.';
    END IF;
    step := NEW.kind||':'||COALESCE(prior.state,'')||'>'||NEW.state;
    IF step NOT IN (
        'design:>active','design:active>active',
        'revision:>drafting','revision:drafting>drafting','revision:drafting>reviewing','revision:reviewing>returned',
        'revision:reviewing>approved','revision:returned>drafting','revision:approved>issued','revision:issued>superseded',
        'distribution:>sent','distribution:sent>acknowledged',
        'grant:>active','grant:active>revoked',
        'rfi:>open','rfi:open>answered','rfi:answered>open','rfi:answered>closed',
        'risk:>open','risk:open>open','risk:open>occurred','risk:open>closed',
        'issue:>open','issue:open>open','issue:open>resolved','issue:resolved>open',
        'change:>draft','change:draft>draft','change:draft>submitted','change:submitted>returned','change:returned>draft',
        'change:submitted>approved','change:submitted>rejected','change:approved>implemented') THEN
        RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='A situação atual não aceita esta passagem.';
    END IF;
    IF NEW.parent_id IS NOT NULL THEN
        SELECT * INTO parent FROM canteiro.project_records r
        WHERE (r.tenant_id,r.id)=(NEW.tenant_id,NEW.parent_id) ORDER BY r.version DESC LIMIT 1;
        IF (parent.project_id,parent.kind) IS DISTINCT FROM
            (NEW.project_id,CASE NEW.kind WHEN 'revision' THEN 'design' ELSE 'revision' END) THEN
            RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='O registro de origem precisa ser deste projeto.';
        END IF;
    END IF;
    IF NEW.kind='revision' THEN
        -- Aprovação e emissão valem somente para o arquivo analisado.
        IF NEW.state<>'drafting' AND (prior.document_id,prior.document_version,prior.document_sha256,prior.payload)
            IS DISTINCT FROM (NEW.document_id,NEW.document_version,NEW.document_sha256,NEW.payload) THEN
            RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='O arquivo mudou depois do envio para análise. Volte à elaboração e peça nova aprovação.';
        END IF;
        IF NEW.state='approved' AND NEW.actor_id=NEW.author_id THEN
            RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Quem elaborou a revisão não a aprova.';
        END IF;
        IF NEW.state='issued' AND EXISTS (SELECT 1 FROM canteiro.project_items r
            WHERE (r.tenant_id,r.parent_id,r.kind,r.state)=(NEW.tenant_id,NEW.parent_id,'revision','issued') AND r.id<>NEW.id) THEN
            RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Só uma revisão fica vigente por documento.';
        END IF;
        IF NOT EXISTS (SELECT 1 FROM canteiro.documents d WHERE (d.tenant_id,d.id,d.scope_id)=(NEW.tenant_id,NEW.document_id,NEW.project_id)) THEN
            RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Selecione um arquivo guardado neste projeto.';
        END IF;
    ELSIF NEW.kind='distribution' THEN
        IF (prior.version IS NULL AND parent.state<>'issued') OR (NEW.state='acknowledged' AND NEW.actor_id<>NEW.holder_id) THEN
            RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Distribua a revisão emitida. Só quem recebeu confirma o recebimento.';
        END IF;
    ELSIF NEW.kind='issue' AND NEW.state='resolved' AND NEW.document_id IS NULL THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Encerrar o problema exige evidência guardada neste projeto.';
    ELSIF NEW.kind='change' THEN
        IF NEW.state IN ('approved','rejected') AND NEW.actor_id=NEW.author_id THEN
            RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Quem propôs a mudança não a decide.';
        END IF;
        IF NEW.state NOT IN ('draft','implemented') AND prior.payload IS DISTINCT FROM NEW.payload THEN
            RAISE EXCEPTION USING ERRCODE='23514',MESSAGE='A decisão vale para os efeitos enviados.';
        END IF;
    END IF;
    IF NEW.document_id IS NOT NULL AND NEW.kind<>'revision' AND NOT EXISTS (SELECT 1 FROM canteiro.documents d
        WHERE (d.tenant_id,d.id,d.scope_id)=(NEW.tenant_id,NEW.document_id,NEW.project_id)) THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Selecione uma evidência guardada neste projeto.';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER project_record_guard BEFORE INSERT ON canteiro.project_records
    FOR EACH ROW EXECUTE FUNCTION canteiro.project_record_guard();

CREATE FUNCTION canteiro.project_revision_link_guard() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path=pg_catalog,pg_temp AS $$
DECLARE r canteiro.project_records%ROWTYPE;
DECLARE work UUID;
BEGIN
    SELECT * INTO r FROM canteiro.project_items i WHERE (i.tenant_id,i.id,i.kind)=(NEW.tenant_id,NEW.revision_id,'revision');
    IF r.state IS NULL OR r.state NOT IN ('issued','superseded') THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='Vincule uma revisão já emitida.';
    END IF;
    IF NEW.kind='amendment' THEN
        IF NOT EXISTS (SELECT 1 FROM canteiro.pre_amendment_versions p
            JOIN canteiro.portfolio_contract_links c ON (c.tenant_id,c.contract_id)=(p.tenant_id,p.contract_id)
            JOIN canteiro.project_work_links w ON (w.tenant_id,w.work_id,w.project_id)=(c.tenant_id,c.work_id,r.project_id)
            WHERE (p.tenant_id,p.id)=(NEW.tenant_id,NEW.target_id)) THEN
            RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='A proposta de alteração precisa ser de um contrato das obras deste projeto.';
        END IF;
        RETURN NEW;
    END IF;
    work := CASE NEW.kind
        WHEN 'diary' THEN (SELECT d.work_id FROM canteiro.work_diaries d WHERE (d.tenant_id,d.id)=(NEW.tenant_id,NEW.target_id))
        ELSE (SELECT q.work_id FROM canteiro.work_quality_versions q WHERE (q.tenant_id,q.occurrence_id)=(NEW.tenant_id,NEW.target_id) LIMIT 1) END;
    IF NOT EXISTS (SELECT 1 FROM canteiro.project_work_links w
        WHERE (w.tenant_id,w.project_id,w.work_id)=(NEW.tenant_id,r.project_id,work)) THEN
        RAISE EXCEPTION USING ERRCODE='CT360',MESSAGE='O registro precisa ser de uma obra vinculada a este projeto.';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER project_revision_link_guard BEFORE INSERT ON canteiro.project_revision_links
    FOR EACH ROW EXECUTE FUNCTION canteiro.project_revision_link_guard();
REVOKE ALL ON FUNCTION canteiro.project_record_guard(), canteiro.project_revision_link_guard() FROM PUBLIC;

ALTER TABLE canteiro.user_notices DROP CONSTRAINT user_notices_kind_check;
ALTER TABLE canteiro.user_notices ADD CONSTRAINT user_notices_kind_check CHECK (
    kind IN ('technical_obligation','invitation','approval','deadline','assigned_task','contract_start','maintenance','project_record')
);
