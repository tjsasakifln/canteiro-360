//! Linhas de relatório lidas dos registros de origem, busca, favoritos e fila.
//! Toda consulta recebe os registros que a pessoa pode ver no momento.
use crate::{
    Database,
    auth::{AuthStoreError, AuthTransaction},
};
use canteiro_domain::reports::{REPORT_ROWS, ReportKind};
use time::{Date, OffsetDateTime};
use uuid::Uuid;

#[derive(sqlx::FromRow)]
pub struct StoredReportRow {
    pub scopes: Vec<Uuid>,
    pub cells: String,
    pub link: String,
}
#[derive(sqlx::FromRow)]
pub struct StoredFound {
    pub kind: String,
    pub label: String,
    pub detail: String,
    pub link: String,
}
#[derive(Clone, sqlx::FromRow)]
pub struct StoredSaved {
    pub id: Uuid,
    pub kind: String,
    pub scope_id: Option<Uuid>,
    pub task: Option<String>,
    pub name: Option<String>,
    pub filter: Option<String>,
}
#[derive(Clone, sqlx::FromRow)]
pub struct StoredReportRequest {
    pub id: Uuid,
    pub filter: String,
    pub recorded_at: OffsetDateTime,
    pub finished: bool,
    pub reason: Option<String>,
}
#[derive(sqlx::FromRow)]
pub struct ReportLease {
    pub task_tenant: Uuid,
    pub task_id: Uuid,
    pub task_actor: Uuid,
    pub task_lease: Uuid,
}
pub struct DeskOperation<'a> {
    pub tenant: Uuid,
    pub actor: Uuid,
    pub operation: Uuid,
    pub fingerprint: &'a [u8],
}
pub struct SavedWrite<'a> {
    pub id: Uuid,
    pub kind: &'a str,
    pub scope: Option<Uuid>,
    pub task: Option<&'a str>,
    pub name: Option<&'a str>,
    pub filter: Option<&'a str>,
}
pub struct ReportLimits<'a> {
    pub tenant: Uuid,
    pub scopes: &'a [Uuid],
    pub from: Option<Date>,
    pub to: Option<Date>,
    pub work: Option<Uuid>,
}

/// Contratos com o conteúdo vigente e as obras que ele atende.
const CONTRACTS: &str = "WITH c AS (
    SELECT r.id,r.contract_year,r.contract_sequence,v.payload#>'{contract}' AS p,
        COALESCE(NULLIF(v.payload#>>'{contract,draft,object}',''),s.name) AS name,
        CASE v.payload#>>'{contract,draft,perspective}' WHEN 'revenue' THEN 'Receita' ELSE 'Custo' END AS nature,
        jsonb_typeof(v.payload#>'{contract,formalization}')='object' AS formal,
        ARRAY(SELECT (w#>>'{work,id}')::UUID FROM jsonb_array_elements(
            COALESCE(v.payload#>'{contract,draft,work_allocations}','[]')) w) AS works,
        r.current_version AS version
    FROM canteiro.commercial_records r JOIN canteiro.commercial_versions v
      ON (v.tenant_id,v.kind,v.scope_id,v.id,v.version)=(r.tenant_id,r.kind,r.scope_id,r.id,r.current_version)
    JOIN canteiro.access_scopes s ON (s.tenant_id,s.id)=(r.tenant_id,r.id)
    WHERE r.tenant_id=$1 AND r.kind='contract' AND r.id=ANY($2)),
  n AS (SELECT id,name FROM canteiro.access_scopes WHERE tenant_id=$1 AND id=ANY($2)) ";

/// Monta as células na ordem das colunas. Valor ausente vira texto vazio.
fn cells(items: &[(&str, &str)]) -> String {
    let items = items
        .iter()
        .map(|(kind, expr)| {
            format!(
                "CASE WHEN ({expr}) IS NULL THEN '{{\"text\":\"\"}}'::JSONB ELSE jsonb_build_object('{kind}',({expr})::TEXT) END"
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    format!("jsonb_build_array({items})")
}

const LOCAL: &str = "AT TIME ZONE 'America/Sao_Paulo')::DATE";

/// Cada consulta devolve: registros exigidos, obras, data, ordem, células e página.
#[allow(clippy::too_many_lines)]
fn source(kind: ReportKind) -> Option<String> {
    let recorded = |alias: &str| format!("({alias}.recorded_at {LOCAL}");
    Some(match kind {
        ReportKind::Consistency | ReportKind::Portfolio | ReportKind::Municipality => return None,
        ReportKind::Contracts => format!(
            "SELECT ARRAY[c.id] AS scopes,c.works,o.starts_on AS day,
                lpad(COALESCE(c.contract_year,0)::TEXT,4,'0')||lpad(COALESCE(c.contract_sequence,0)::TEXT,9,'0') AS ord,
                {} AS cells,'/privado/inicio?contrato='||c.id AS link
             FROM c LEFT JOIN canteiro.contract_start_orders o ON (o.tenant_id,o.contract_id)=($1,c.id)",
            cells(&[
                ("text", "c.contract_sequence||'/'||c.contract_year"),
                ("text", "c.name"),
                ("text", "c.nature"),
                ("date", "o.starts_on"),
                ("date", "(SELECT max(canteiro.execution_window_end($1,c.id,w)) FROM unnest(c.works) w)"),
                ("money", "canteiro.contract_current_value($1,c.id)"),
                ("number", "(SELECT count(*) FROM canteiro.contract_amendments a WHERE (a.tenant_id,a.contract_id)=($1,c.id))"),
                ("text", "CASE WHEN canteiro.contract_closed_on($1,c.id) IS NOT NULL THEN 'Encerrado em '||to_char(canteiro.contract_closed_on($1,c.id),'DD/MM/YYYY')
                    WHEN o.contract_id IS NOT NULL THEN 'Iniciado' WHEN c.formal THEN 'Formalizado, sem início' ELSE 'Em elaboração' END"),
            ])
        ),
        ReportKind::Services => format!(
            "SELECT ARRAY[c.id,b.work_id] AS scopes,ARRAY[b.work_id] AS works,NULL::DATE AS day,
                c.name||c.id||b.work_id||lpad(l.ord::TEXT,6,'0') AS ord,{} AS cells,
                '/privado/contratacao' AS link
             FROM c JOIN canteiro.contract_budget_bindings b ON (b.tenant_id,b.contract_id,b.contract_version)=
                    ($1,c.id,(SELECT max(x.contract_version) FROM canteiro.contract_budget_bindings x
                        WHERE (x.tenant_id,x.contract_id,x.work_id)=($1,c.id,b.work_id)))
             JOIN n w ON w.id=b.work_id
             JOIN canteiro.budget_versions v ON (v.tenant_id,v.scope_id,v.version)=(b.tenant_id,b.budget_scope_id,b.budget_version)
             CROSS JOIN LATERAL jsonb_array_elements(v.payload->'lines') WITH ORDINALITY l(item,ord)
             WHERE l.item->>'variation_id'=b.variation",
            cells(&[
                ("text", "c.name"),
                ("text", "w.name"),
                ("text", "c.nature"),
                ("text", "l.item->>'code'"),
                ("text", "l.item->>'description'"),
                ("text", "l.item->>'unit'"),
                ("number", "l.item->>'quantity'"),
                ("number", "l.item->>'price'"),
                ("money", "round((l.item->>'quantity')::NUMERIC*(l.item->>'price')::NUMERIC,2)"),
            ])
        ),
        ReportKind::Budgets => format!(
            "SELECT ARRAY[r.scope_id] AS scopes,ARRAY(SELECT (x->>'work_id')::UUID
                    FROM jsonb_array_elements(v.payload->'variations') x) AS works,NULL::DATE AS day,
                n.name AS ord,{} AS cells,'/orcamentos' AS link
             FROM canteiro.budget_records r JOIN n ON n.id=r.scope_id
             JOIN canteiro.budget_versions v ON (v.tenant_id,v.scope_id,v.version)=(r.tenant_id,r.scope_id,r.current_version)
             WHERE r.tenant_id=$1",
            cells(&[
                ("text", "n.name"),
                ("number", "v.version"),
                ("text", "CASE v.state WHEN 'draft' THEN 'Em edição' WHEN 'review' THEN 'Em revisão' WHEN 'finalized' THEN 'Finalizado' ELSE 'Aprovado' END"),
                ("number", "jsonb_array_length(v.payload->'lines')"),
                ("money", "(SELECT COALESCE(sum(round((l->>'quantity')::NUMERIC*(l->>'price')::NUMERIC,2)),0)::NUMERIC(38,2)
                    FROM jsonb_array_elements(v.payload->'lines') l)"),
                ("date", &format!("(v.created_at {LOCAL}")),
            ])
        ),
        ReportKind::Schedules => format!(
            "SELECT ARRAY[c.id] AS scopes,c.works,s.effective_on AS day,c.name||c.id||lpad(s.version::TEXT,9,'0') AS ord,
                {} AS cells,'/privado/planejamento?contract='||c.id||'&revision='||s.version AS link
             FROM c JOIN canteiro.contract_execution_schedules s ON (s.tenant_id,s.contract_id)=($1,c.id)",
            cells(&[
                ("text", "c.name"),
                ("number", "s.version"),
                ("date", "s.effective_on"),
                ("date", "s.starts_on"),
                ("date", "s.ends_on"),
                ("text", "s.reason"),
            ])
        ),
        ReportKind::Measurements => format!(
            "SELECT ARRAY[c.id,w.id] AS scopes,ARRAY[w.id] AS works,{day} AS day,
                c.name||c.id||w.name||w.id||lpad(h.sequence::TEXT,9,'0') AS ord,{} AS cells,
                '/privado/medicoes/definitiva?obra='||w.id||'&contrato='||c.id||'&medicao='||h.id||'&versao='||f.definitive_version AS link
             FROM c JOIN canteiro.measurement_records h ON (h.tenant_id,h.contract_id)=($1,c.id)
             JOIN n w ON w.id=h.work_id
             JOIN canteiro.measurement_finalizations f ON (f.tenant_id,f.contract_id,f.work_id,f.measurement_id,f.definitive_version)=
                (h.tenant_id,h.contract_id,h.work_id,h.id,h.current_version)",
            cells(&[
                ("text", "c.name"),
                ("text", "w.name"),
                ("text", "c.nature"),
                ("number", "h.sequence"),
                ("date", &recorded("f")),
                ("money", "f.base_amount"),
                ("money", "f.total_amount"),
            ]),
            day = recorded("f"),
        ),
        ReportKind::Receivables | ReportKind::Payables => format!(
            "SELECT ARRAY[t.scope_id] AS scopes,CASE WHEN c.id IS NULL THEN ARRAY[t.scope_id] ELSE c.works END AS works,
                e.due_on AS day,e.due_on::TEXT||t.id AS ord,{} AS cells,
                '/privado/financeiro?registro='||t.scope_id||'&titulo='||t.id AS link
             FROM canteiro.financial_titles t JOIN n ON n.id=t.scope_id LEFT JOIN c ON c.id=t.contract_id
             CROSS JOIN LATERAL (SELECT x.due_on FROM canteiro.financial_title_events x
                WHERE (x.tenant_id,x.title_id,x.kind)=(t.tenant_id,t.id,'due') ORDER BY x.version DESC LIMIT 1) e
             CROSS JOIN LATERAL (SELECT canteiro.title_settled(t.tenant_id,t.id) AS settled) z
             WHERE t.tenant_id=$1 AND t.direction='{}' AND canteiro.title_active(t.tenant_id,t.id)",
            cells(&[
                ("text", "COALESCE(c.name,n.name)"),
                ("text", "t.description"),
                ("text", "(SELECT p.name FROM canteiro.parties p WHERE (p.tenant_id,p.id)=(t.tenant_id,t.party_id))"),
                ("date", "e.due_on"),
                ("money", "t.gross"),
                ("money", "t.net"),
                ("money", "z.settled"),
                ("money", "t.net-z.settled"),
            ]),
            if kind == ReportKind::Receivables {
                "receivable"
            } else {
                "payable"
            }
        ),
        ReportKind::PreAmendments => format!(
            "SELECT ARRAY[c.id]||c.works AS scopes,c.works,{day} AS day,c.name||c.id||lpad(v.variation::TEXT,9,'0') AS ord,
                {} AS cells,'/privado/pre-aditivos?contrato='||c.id||'&proposta='||v.id AS link
             FROM c JOIN (SELECT DISTINCT ON (x.id) x.* FROM canteiro.pre_amendment_versions x WHERE x.tenant_id=$1
                ORDER BY x.id,x.version DESC) v ON v.contract_id=c.id",
            cells(&[
                ("text", "c.name"),
                ("text", "v.payload#>>'{input,title}'"),
                ("number", "v.variation"),
                ("text", "CASE WHEN EXISTS (SELECT 1 FROM canteiro.contract_amendments a WHERE (a.tenant_id,a.proposal_id)=(v.tenant_id,v.id)) THEN 'Incorporada'
                    WHEN v.state='review' THEN 'Em conferência' WHEN v.state='pending' THEN 'Em aprovação'
                    WHEN v.state='released' THEN 'Proposta liberada' WHEN v.state='rejected' THEN 'Rejeitada' ELSE 'Inativa' END"),
                ("date", &recorded("v")),
            ]),
            day = recorded("v"),
        ),
        ReportKind::Amendments => format!(
            "SELECT ARRAY[c.id]||c.works AS scopes,c.works,a.effective_on AS day,c.name||c.id||lpad(a.sequence::TEXT,9,'0') AS ord,
                {} AS cells,'/privado/aditivos?contrato='||c.id AS link
             FROM c JOIN canteiro.contract_amendments a ON (a.tenant_id,a.contract_id)=($1,c.id)",
            cells(&[
                ("text", "c.name"),
                ("number", "a.sequence"),
                ("date", "a.effective_on"),
                ("money", "a.payload#>>'{calculation,proposed_total}'"),
                ("text", "a.reason"),
            ])
        ),
        ReportKind::Pauses => format!(
            "SELECT ARRAY[c.id]||CASE WHEN p.work_id IS NULL THEN c.works ELSE ARRAY[p.work_id] END AS scopes,
                CASE WHEN p.work_id IS NULL THEN c.works ELSE ARRAY[p.work_id] END AS works,
                p.starts_on AS day,p.starts_on::TEXT||p.pause_id AS ord,{} AS cells,'/privado/paralisacoes?contrato='||c.id AS link
             FROM c JOIN (SELECT DISTINCT ON (x.pause_id) x.* FROM canteiro.execution_pause_events x WHERE x.tenant_id=$1
                ORDER BY x.pause_id,x.version DESC) p ON p.contract_id=c.id LEFT JOIN n w ON w.id=p.work_id",
            cells(&[
                ("text", "c.name"),
                ("text", "COALESCE(w.name,'Todas as obras do contrato')"),
                ("date", "p.starts_on"),
                ("date", "p.restarts_on"),
                ("text", "CASE p.action WHEN 'pause' THEN 'Paralisada' WHEN 'resume' THEN 'Reiniciada' WHEN 'propose' THEN 'Prorrogação em análise'
                    WHEN 'approve' THEN 'Prorrogação aprovada' ELSE 'Prorrogação aplicada' END"),
            ])
        ),
        ReportKind::Diary => format!(
            "SELECT ARRAY[c.id,w.id] AS scopes,ARRAY[w.id] AS works,d.record_day AS day,d.record_day::TEXT||w.name||w.id||c.id AS ord,
                {} AS cells,'/privado/diario?work_id='||w.id||'&day='||d.record_day AS link
             FROM canteiro.work_diaries d JOIN c ON c.id=d.contract_id JOIN n w ON w.id=d.work_id
             CROSS JOIN LATERAL (SELECT x.* FROM canteiro.work_diary_versions x WHERE (x.tenant_id,x.diary_id,x.state)=
                (d.tenant_id,d.id,'confirmed') ORDER BY x.version DESC LIMIT 1) v JOIN canteiro_auth.users u ON u.id=v.actor_id
             WHERE d.tenant_id=$1",
            cells(&[
                ("text", "w.name"),
                ("text", "c.name"),
                ("date", "d.record_day"),
                ("number", "v.version"),
                ("text", "u.email"),
                ("number", "(SELECT count(*) FROM canteiro.work_diary_photo_links l WHERE (l.tenant_id,l.diary_id,l.version)=(v.tenant_id,v.diary_id,v.version))"),
            ])
        ),
        ReportKind::Quality => format!(
            "SELECT ARRAY[w.id,c.id] AS scopes,ARRAY[w.id] AS works,(v.payload::JSONB#>>'{{draft,occurred_on}}')::DATE AS day,
                (v.payload::JSONB#>>'{{draft,occurred_on}}')||v.occurrence_id AS ord,{} AS cells,
                '/privado/qualidade?obra='||w.id||'&contrato='||c.id||'&ocorrencia='||v.occurrence_id AS link
             FROM (SELECT DISTINCT ON (x.occurrence_id) x.* FROM canteiro.work_quality_versions x WHERE x.tenant_id=$1
                ORDER BY x.occurrence_id,x.version DESC) v JOIN c ON c.id=v.contract_id JOIN n w ON w.id=v.work_id",
            cells(&[
                ("text", "w.name"),
                ("text", "c.name"),
                ("text", "CASE v.payload::JSONB#>>'{draft,kind}' WHEN 'warning' THEN 'Advertência' ELSE 'Não conformidade' END"),
                ("text", "v.payload::JSONB#>>'{draft,title}'"),
                ("date", "v.payload::JSONB#>>'{draft,occurred_on}'"),
                ("date", "v.payload::JSONB#>>'{draft,due_on}'"),
                ("text", &format!("CASE WHEN jsonb_typeof(v.payload::JSONB->'acceptance')='object' THEN 'Aceita'
                    WHEN jsonb_typeof(v.payload::JSONB->'correction')='object' THEN 'Correção em análise'
                    WHEN (v.payload::JSONB#>>'{{draft,due_on}}')::DATE<(clock_timestamp() {LOCAL} THEN 'Vencida' ELSE 'Aberta' END")),
            ])
        ),
        ReportKind::Receptions => format!(
            "SELECT ARRAY[c.id,w.id] AS scopes,ARRAY[w.id] AS works,r.day,r.day::TEXT||r.id AS ord,{} AS cells,
                '/privado/entrega?registro='||c.id||':'||w.id AS link
             FROM (SELECT x.id,x.contract_id,x.work_id,x.received_on AS day,x.reason,
                    CASE x.kind WHEN 'provisional' THEN 'Recebimento provisório' ELSE 'Recebimento definitivo' END AS act
                FROM canteiro.work_receptions x WHERE x.tenant_id=$1
                UNION ALL SELECT x.id,x.contract_id,x.work_id,x.completed_on,x.reason,'Conclusão técnica'
                FROM canteiro.work_technical_closures x WHERE x.tenant_id=$1) r
             JOIN c ON c.id=r.contract_id JOIN n w ON w.id=r.work_id",
            cells(&[
                ("text", "c.name"),
                ("text", "w.name"),
                ("text", "r.act"),
                ("date", "r.day"),
                ("text", "r.reason"),
            ])
        ),
        ReportKind::Maintenance => format!(
            "SELECT ARRAY[w.id] AS scopes,ARRAY[w.id] AS works,q.observed_on AS day,w.name||w.id||lpad(q.sequence::TEXT,9,'0') AS ord,
                {} AS cells,'/privado/manutencao?ativo='||w.id||'&pedido='||q.request_id AS link
             FROM canteiro.maintenance_requests q JOIN n w ON w.id=q.work_id
             WHERE q.tenant_id=$1 AND q.state NOT IN ('draft','discarded')",
            cells(&[
                ("text", "w.name"),
                ("number", "q.sequence"),
                ("text", "q.kind"),
                ("text", "q.priority"),
                ("text", "COALESCE((SELECT o.state FROM canteiro.maintenance_orders o WHERE (o.tenant_id,o.request_id)=(q.tenant_id,q.request_id)
                    AND o.state<>'cancelled' ORDER BY o.recorded_at DESC LIMIT 1),q.state)"),
                ("date", "q.observed_on"),
                ("money", "(SELECT COALESCE(sum(o.total),0)::NUMERIC(38,2) FROM canteiro.maintenance_orders o
                    WHERE (o.tenant_id,o.request_id)=(q.tenant_id,q.request_id) AND o.state IN ('issued','concluded'))"),
                ("money", "(SELECT COALESCE(sum(m.amount),0)::NUMERIC(38,2) FROM canteiro.maintenance_consumptions m JOIN canteiro.maintenance_orders o
                    ON (o.tenant_id,o.order_id)=(m.tenant_id,m.order_id) WHERE (o.tenant_id,o.request_id)=(q.tenant_id,q.request_id)
                    AND EXISTS (SELECT 1 FROM canteiro.maintenance_measurement_reports z JOIN canteiro.maintenance_measurements y
                        ON (y.tenant_id,y.measurement_id)=(z.tenant_id,z.measurement_id)
                        WHERE (z.tenant_id,z.report_id)=(m.tenant_id,m.report_id) AND y.state<>'cancelled'))"),
            ])
        ),
        ReportKind::Documents => format!(
            "SELECT ARRAY[n.id] AS scopes,ARRAY[n.id]||COALESCE((SELECT c.works FROM c WHERE c.id=n.id),'{{}}') AS works,
                (f.created_at {LOCAL} AS day,n.name||n.id||f.file_name||f.document_id||lpad(f.version::TEXT,9,'0') AS ord,
                {} AS cells,'/documentos' AS link
             FROM canteiro.documents d JOIN n ON n.id=d.scope_id
             JOIN canteiro.document_versions f ON (f.tenant_id,f.document_id)=(d.tenant_id,d.id)
             WHERE d.tenant_id=$1 AND NOT EXISTS (SELECT 1 FROM canteiro.quote_attachment_privacy p
                WHERE (p.tenant_id,p.document_id)=(d.tenant_id,d.id))",
            cells(&[
                ("text", "n.name"),
                ("text", "f.file_name"),
                ("text", "f.description"),
                ("text", "CASE f.category WHEN 'technical' THEN 'Técnico' WHEN 'contractual' THEN 'Contratual' WHEN 'budget' THEN 'Orçamento'
                    WHEN 'evidence' THEN 'Evidência' WHEN 'field_photo' THEN 'Foto de campo' ELSE 'Outro' END"),
                ("number", "f.version"),
                ("date", &format!("(f.created_at {LOCAL}")),
                ("text", "f.sha256"),
            ])
        ),
        ReportKind::History => format!(
            "SELECT ARRAY[h.scope] AS scopes,ARRAY[h.scope]||COALESCE((SELECT c.works FROM c WHERE c.id=h.scope),'{{}}') AS works,
                (h.at {LOCAL} AS day,h.at::TEXT||h.scope||h.version AS ord,{} AS cells,h.link
             FROM (SELECT x.work_id AS scope,x.version,CASE WHEN x.version=1 THEN 'Obra cadastrada' ELSE 'Cadastro da obra revisado' END AS act,
                    x.actor_id,x.reason,x.recorded_at AS at,'/carteira' AS link FROM canteiro.portfolio_history x WHERE x.tenant_id=$1
                UNION ALL SELECT x.id,x.version,CASE x.action WHEN 'create_contract' THEN 'Contrato criado' WHEN 'formalize' THEN 'Contrato formalizado'
                    WHEN 'bind_budget' THEN 'Orçamento vinculado' ELSE 'Contrato atualizado' END,x.actor_id,x.reason,x.created_at,'/privado/contratacao'
                FROM canteiro.commercial_versions x WHERE x.tenant_id=$1 AND x.kind='contract'
                UNION ALL SELECT x.contract_id,x.version,CASE x.kind WHEN 'reinstatement' THEN 'Contrato restabelecido' ELSE 'Contrato encerrado' END,
                    x.actor_id,x.reason,x.recorded_at,'/privado/encerramento?contrato='||x.contract_id FROM canteiro.contract_closures x WHERE x.tenant_id=$1
                UNION ALL SELECT x.contract_id,x.sequence,'Aditivo formalizado',x.actor_id,x.reason,x.recorded_at,'/privado/aditivos?contrato='||x.contract_id
                FROM canteiro.contract_amendments x WHERE x.tenant_id=$1
                UNION ALL SELECT b.contract_id,x.version,CASE x.action WHEN 'load' THEN 'Implantação carregada' WHEN 'simulate' THEN 'Implantação conferida'
                    WHEN 'approve_difference' THEN 'Diferença de implantação aprovada' WHEN 'accept' THEN 'Implantação aceita'
                    WHEN 'revert' THEN 'Implantação revertida' ELSE 'Implantação descartada' END,x.actor_id,x.reason,x.recorded_at,
                    '/privado/implantacao?contrato='||b.contract_id||'&obra='||b.work_id||'&lote='||b.id
                FROM canteiro.implantation_events x JOIN canteiro.implantation_batches b ON (b.tenant_id,b.id)=(x.tenant_id,x.batch_id)
                WHERE x.tenant_id=$1) h
             JOIN n ON n.id=h.scope JOIN canteiro_auth.users u ON u.id=h.actor_id",
            cells(&[
                ("text", "n.name"),
                ("text", "h.act"),
                ("text", "u.email"),
                ("text", "h.reason"),
                ("date", &format!("(h.at {LOCAL}")),
            ])
        ),
    })
}

/// Conferências que não dependem de valores. Uma linha por registro e regra.
fn consistency() -> String {
    let check = |expr: &str, bad: &str| format!("CASE WHEN {expr} THEN 'correct' ELSE '{bad}' END");
    let rule = |scopes: &str,
                works: &str,
                name: &str,
                state: String,
                title: &str,
                detail: &str,
                link: &str,
                from: &str| {
        format!(
            "SELECT {scopes} AS scopes,{works} AS works,NULL::DATE AS day,{name}||'{title}' AS ord,
                jsonb_build_array(jsonb_build_object('text',{state}),jsonb_build_object('text',{name}),
                    jsonb_build_object('text','{title}'),jsonb_build_object('text',CASE WHEN {state}='correct' THEN 'Registrado' ELSE '{detail}' END)) AS cells,
                {link} AS link FROM {from}"
        )
    };
    let work = "canteiro.portfolio_works w JOIN n ON n.id=w.id WHERE w.tenant_id=$1";
    let formal = "c WHERE c.formal AND canteiro.contract_closed_on($1,c.id) IS NULL";
    [
        rule("ARRAY[w.id]", "ARRAY[w.id]", "w.title",
            check("w.data::JSONB->>'latitude' IS NOT NULL", "optional"), "Localização da obra",
            "Sem coordenadas, a obra não aparece no mapa", "'/carteira'", work),
        rule("ARRAY[w.id]", "ARRAY[w.id]", "w.title",
            check("COALESCE(btrim(w.data::JSONB->>'cost_center'),'')<>''", "optional"), "Centro de custo",
            "Obra sem centro de custo", "'/carteira'", work),
        rule("ARRAY[w.id]", "ARRAY[w.id]", "w.title",
            check("w.status<>'active' OR EXISTS (SELECT 1 FROM canteiro.contract_start_order_works o WHERE (o.tenant_id,o.work_id)=($1,w.id))", "inconsistent"),
            "Situação da obra", "Obra em execução sem ordem de início registrada", "'/privado/inicio'", work),
        rule("ARRAY[c.id]", "c.works", "c.name",
            check("EXISTS (SELECT 1 FROM canteiro.contract_budget_bindings b WHERE (b.tenant_id,b.contract_id)=($1,c.id))", "missing"),
            "Orçamento vinculado", "Contrato formalizado sem orçamento vinculado", "'/privado/contratacao'", formal),
        rule("ARRAY[c.id]", "c.works", "c.name",
            check("EXISTS (SELECT 1 FROM canteiro.contract_execution_schedules s WHERE (s.tenant_id,s.contract_id)=($1,c.id))", "missing"),
            "Cronograma contratual", "Contrato formalizado sem cronograma", "'/privado/planejamento?contract='||c.id", formal),
        rule("ARRAY[c.id]", "c.works", "c.name",
            check("EXISTS (SELECT 1 FROM canteiro.contract_start_orders s WHERE (s.tenant_id,s.contract_id)=($1,c.id))", "missing"),
            "Ordem de início", "Contrato formalizado sem ordem de início", "'/privado/inicio?contrato='||c.id", formal),
        rule("ARRAY[c.id,w.id]", "ARRAY[w.id]", "c.name||' · '||w.name",
            check(&format!("canteiro.execution_window_end($1,c.id,w.id)>=(clock_timestamp() {LOCAL}
                OR EXISTS (SELECT 1 FROM canteiro.work_technical_closures t WHERE (t.tenant_id,t.contract_id,t.work_id)=($1,c.id,w.id))"), "inconsistent"),
            "Prazo de execução", "O prazo terminou sem conclusão nem prorrogação", "'/privado/paralisacoes?contrato='||c.id",
            "c JOIN canteiro.contract_start_order_works s ON (s.tenant_id,s.contract_id)=($1,c.id) JOIN n w ON w.id=s.work_id
             WHERE canteiro.contract_closed_on($1,c.id) IS NULL"),
    ]
    .join(" UNION ALL ")
}

impl AuthTransaction {
    /// Vazio nos relatórios montados pelo quadro econômico.
    pub async fn report_rows(
        &mut self,
        kind: ReportKind,
        l: &ReportLimits<'_>,
    ) -> Result<Vec<StoredReportRow>, AuthStoreError> {
        let inner = if kind == ReportKind::Consistency {
            consistency()
        } else {
            match source(kind) {
                Some(sql) => sql,
                None => return Ok(vec![]),
            }
        };
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "{CONTRACTS} SELECT q.scopes,q.cells::TEXT AS cells,q.link FROM ({inner}) q
             WHERE q.scopes<@$2 AND ($3::DATE IS NULL OR q.day>=$3) AND ($4::DATE IS NULL OR q.day<=$4)
               AND ($5::UUID IS NULL OR $5=ANY(q.works)) ORDER BY q.ord LIMIT {}",
            REPORT_ROWS + 1
        )))
        .bind(l.tenant)
        .bind(l.scopes)
        .bind(l.from)
        .bind(l.to)
        .bind(l.work)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    /// Arquivos e títulos com todas as palavras, só nos registros recebidos.
    pub async fn find_details(
        &mut self,
        tenant: Uuid,
        view: &[Uuid],
        finance: &[Uuid],
        words: &[String],
        limit: i64,
    ) -> Result<Vec<StoredFound>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT kind,label,detail,link FROM (
                SELECT 'Documento' AS kind,f.file_name AS label,s.name||' · '||f.description AS detail,'/documentos' AS link,f.created_at AS at
                FROM canteiro.documents d JOIN canteiro.document_versions f
                  ON (f.tenant_id,f.document_id,f.version)=(d.tenant_id,d.id,d.active_version)
                JOIN canteiro.access_scopes s ON (s.tenant_id,s.id)=(d.tenant_id,d.scope_id)
                WHERE d.tenant_id=$1 AND d.scope_id=ANY($2) AND NOT EXISTS (SELECT 1 FROM canteiro.quote_attachment_privacy p
                    WHERE (p.tenant_id,p.document_id)=(d.tenant_id,d.id))
                UNION ALL SELECT CASE t.direction WHEN 'payable' THEN 'Título a pagar' ELSE 'Título a receber' END,t.description,s.name,
                    '/privado/financeiro?registro='||t.scope_id||'&titulo='||t.id,t.recorded_at
                FROM canteiro.financial_titles t JOIN canteiro.access_scopes s ON (s.tenant_id,s.id)=(t.tenant_id,t.scope_id)
                WHERE t.tenant_id=$1 AND t.scope_id=ANY($3)) q
             WHERE NOT EXISTS (SELECT 1 FROM unnest($4::TEXT[]) w WHERE strpos(canteiro.folded(q.label||' '||q.detail),w)=0)
             ORDER BY at DESC LIMIT $5",
        )
        .bind(tenant)
        .bind(view)
        .bind(finance)
        .bind(words)
        .bind(limit)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn desk_operation(
        &mut self,
        tenant: Uuid,
        operation: Uuid,
    ) -> Result<Option<(Vec<u8>, Uuid)>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT fingerprint,id FROM canteiro.saved_items WHERE (tenant_id,operation_key)=($1,$2)
             UNION ALL SELECT fingerprint,item_id FROM canteiro.saved_item_removals WHERE (tenant_id,operation_key)=($1,$2)
             UNION ALL SELECT fingerprint,id FROM canteiro.report_requests WHERE (tenant_id,operation_key)=($1,$2) LIMIT 1",
        )
        .bind(tenant)
        .bind(operation)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn saved_items(&mut self, tenant: Uuid) -> Result<Vec<StoredSaved>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT i.id,i.kind,i.scope_id,i.task,i.name,i.filter::TEXT AS filter FROM canteiro.saved_items i
             WHERE i.tenant_id=$1 AND NOT EXISTS (SELECT 1 FROM canteiro.saved_item_removals r
                WHERE (r.tenant_id,r.item_id)=(i.tenant_id,i.id)) ORDER BY i.recorded_at DESC,i.id LIMIT 200",
        )
        .bind(tenant)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn saved_insert(
        &mut self,
        w: &SavedWrite<'_>,
        o: &DeskOperation<'_>,
    ) -> Result<(), AuthStoreError> {
        sqlx::query(
            "INSERT INTO canteiro.saved_items(tenant_id,id,kind,scope_id,task,name,filter,actor_id,operation_key,fingerprint)
             VALUES($1,$2,$3,$4,$5,$6,$7::JSONB,$8,$9,$10)",
        )
        .bind(o.tenant)
        .bind(w.id)
        .bind(w.kind)
        .bind(w.scope)
        .bind(w.task)
        .bind(w.name)
        .bind(w.filter)
        .bind(o.actor)
        .bind(o.operation)
        .bind(o.fingerprint)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    pub async fn saved_remove(
        &mut self,
        item: Uuid,
        o: &DeskOperation<'_>,
    ) -> Result<(), AuthStoreError> {
        sqlx::query(
            "INSERT INTO canteiro.saved_item_removals(tenant_id,item_id,actor_id,operation_key,fingerprint) VALUES($1,$2,$3,$4,$5)",
        )
        .bind(o.tenant)
        .bind(item)
        .bind(o.actor)
        .bind(o.operation)
        .bind(o.fingerprint)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    pub async fn report_request_insert(
        &mut self,
        id: Uuid,
        kind: &str,
        filter: &str,
        o: &DeskOperation<'_>,
    ) -> Result<(), AuthStoreError> {
        sqlx::query(
            "INSERT INTO canteiro.report_requests(tenant_id,id,kind,filter,actor_id,operation_key,fingerprint)
             VALUES($1,$2,$3,$4::JSONB,$5,$6,$7)",
        )
        .bind(o.tenant)
        .bind(id)
        .bind(kind)
        .bind(filter)
        .bind(o.actor)
        .bind(o.operation)
        .bind(o.fingerprint)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    /// Só os pedidos da pessoa: a política da tabela confere o ator.
    pub async fn report_requests(
        &mut self,
        tenant: Uuid,
    ) -> Result<Vec<StoredReportRequest>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT q.id,q.filter::TEXT AS filter,q.recorded_at,r.request_id IS NOT NULL AS finished,r.reason
             FROM canteiro.report_requests q LEFT JOIN canteiro.report_results r ON (r.tenant_id,r.request_id)=(q.tenant_id,q.id)
             WHERE q.tenant_id=$1 ORDER BY q.recorded_at DESC,q.id LIMIT 30",
        )
        .bind(tenant)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn report_filter(
        &mut self,
        tenant: Uuid,
        id: Uuid,
    ) -> Result<Option<String>, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT filter::TEXT FROM canteiro.report_requests WHERE (tenant_id,id)=($1,$2)",
        )
        .bind(tenant)
        .bind(id)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn report_document(
        &mut self,
        tenant: Uuid,
        id: Uuid,
    ) -> Result<Option<String>, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT document FROM canteiro.report_results WHERE (tenant_id,request_id)=($1,$2) AND document IS NOT NULL",
        )
        .bind(tenant)
        .bind(id)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn report_file(
        &mut self,
        tenant: Uuid,
        id: Uuid,
        pdf: bool,
    ) -> Result<Option<Vec<u8>>, AuthStoreError> {
        Ok(sqlx::query_scalar(
            "SELECT CASE WHEN $3 THEN pdf ELSE xlsx END FROM canteiro.report_results
             WHERE (tenant_id,request_id)=($1,$2) AND document IS NOT NULL",
        )
        .bind(tenant)
        .bind(id)
        .bind(pdf)
        .fetch_optional(&mut *self.tx)
        .await?)
    }
}

impl Database {
    pub async fn report_claim(&self) -> Result<Option<ReportLease>, AuthStoreError> {
        Ok(sqlx::query_as(
            "SELECT task_tenant,task_id,task_actor,task_lease FROM canteiro_meta.claim_report()",
        )
        .fetch_optional(&self.pool)
        .await?)
    }

    pub async fn report_finish(
        &self,
        lease: &ReportLease,
        files: Option<(String, Vec<u8>, Vec<u8>)>,
        reason: Option<&str>,
    ) -> Result<bool, AuthStoreError> {
        let (document, pdf, xlsx) =
            files.map_or((None, None, None), |(d, p, x)| (Some(d), Some(p), Some(x)));
        Ok(
            sqlx::query_scalar("SELECT canteiro_meta.finish_report($1,$2,$3,$4,$5,$6,$7)")
                .bind(lease.task_tenant)
                .bind(lease.task_id)
                .bind(lease.task_lease)
                .bind(document)
                .bind(pdf)
                .bind(xlsx)
                .bind(reason)
                .fetch_one(&self.pool)
                .await?,
        )
    }
}
