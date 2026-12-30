//! Qualidade, advertências e ações corretivas (issue 29; OP15 adaptada; decisão 0027,
//! pendente de confirmação).
//!
//! - não conformidade (NC) da obra: vê quem tem Consultar na obra; abre e confere quem tem
//!   Conferir medição na obra; o responsável (Registrar execução na obra) anexa a evidência
//!   da correção e informa a correção; quem confere devolve (motivo e novo prazo) ou
//!   encerra, sem ser o responsável, quem informou a correção ou quem anexou evidência
//!   dela; encerrada é definitiva. Prazo vencido só é destacado;
//! - advertência: só em contrato formalizado de despesa da obra; prepara gestor ativo do
//!   contrato; emite outro gestor ativo, que não escreveu a revisão; o destinatário é pessoa
//!   com vínculo vigente de Fornecedor no contrato; emitida é definitiva e a alteração abre
//!   nova revisão com motivo, preservando a anterior e os comprovantes de envio;
//! - envio: aviso na própria aplicação pela fila de comunicações, deduplicado pela
//!   tentativa; falha aparece como falha de comunicação e permite nova tentativa;
//! - nenhuma multa, desconto ou sanção é calculada ou sugerida.
use super::*;
use crate::files::{DocumentFiles, StoreError};
use canteiro_contracts::parties::Choice;
use canteiro_contracts::quality::*;
use canteiro_domain::CivilDate;
use canteiro_domain::access::AccessAction;
use canteiro_domain::documents::hex;
use canteiro_domain::quality::{self as rules, Attention, Closing, NcState, QualityError};
use canteiro_persistence::catalogs::Saved;
use canteiro_persistence::quality::*;
use std::collections::{BTreeMap, BTreeSet};
use std::str::FromStr;

const NC: &str = "quality_nc";
const WARNING: &str = "quality_warning";

fn err(kind: AuthErrorKind, code: &'static str, message: impl Into<String>) -> AuthError {
    AuthError::new(kind, code, message.into())
}
fn unavailable_work() -> AuthError {
    err(
        AuthErrorKind::Forbidden,
        "quality_unavailable",
        "Obra não encontrada ou fora do seu acesso. Atualize a lista; se precisar dela, peça ao administrador da empresa o acesso Consultar na obra.",
    )
}
fn unavailable_item() -> AuthError {
    err(
        AuthErrorKind::Forbidden,
        "quality_unavailable",
        "Registro de qualidade não encontrado nesta obra ou fora do seu acesso. Atualize a lista da obra.",
    )
}
fn key_required() -> AuthError {
    err(
        AuthErrorKind::InvalidInput,
        "operation_key_required",
        "Atualize a página para gerar a identificação da operação e envie de novo. Nada foi gravado.",
    )
}
/// Na recusa por versão, a tela mantém o que foi digitado e recarrega a ficha (lição da
/// revisão 028, B1).
pub(crate) const VERSION_CONFLICT: &str = "Este registro foi alterado por outra pessoa depois que você abriu a tela. Nada foi gravado. O que você digitou continua no formulário e a ficha mostra agora o que está gravado: confira e envie de novo.";
fn version_conflict() -> AuthError {
    err(
        AuthErrorKind::Conflict,
        "version_conflict",
        VERSION_CONFLICT,
    )
}
fn state(message: &'static str) -> AuthError {
    err(AuthErrorKind::Conflict, "quality_state", message)
}
fn forbidden(code: &'static str, message: &'static str) -> AuthError {
    err(AuthErrorKind::Forbidden, code, message)
}
fn input(message: impl Into<String>) -> AuthError {
    err(
        AuthErrorKind::InvalidInput,
        "invalid_input",
        format!("{} Nada foi gravado.", message.into()),
    )
}
fn rule(e: QualityError) -> AuthError {
    match e {
        QualityError::Segregation => err(
            AuthErrorKind::Forbidden,
            "quality_segregation",
            format!("{e} Nada foi gravado."),
        ),
        QualityError::NoEvidence => err(
            AuthErrorKind::Conflict,
            "quality_evidence_required",
            format!("{e} Nada foi gravado."),
        ),
        other => input(other.to_string()),
    }
}
fn refused() -> AuthError {
    err(
        AuthErrorKind::Conflict,
        "quality_refused",
        "A mudança não foi aceita porque a situação, o vínculo ou o conteúdo mudou agora. Atualize a tela e confira. Nada foi gravado.",
    )
}
fn done(result: Saved) -> Result<(), AuthError> {
    match result {
        Saved::Done => Ok(()),
        Saved::Stale => Err(version_conflict()),
        Saved::Duplicate => Err(err(
            AuthErrorKind::Conflict,
            "quality_duplicate",
            "Este arquivo já está registrado aqui. Atualize a tela para ver o que foi gravado. Nada foi repetido.",
        )),
        Saved::Refused => Err(refused()),
    }
}
fn record_denied() -> AuthError {
    forbidden(
        "quality_record_denied",
        "Só o responsável pela correção, com o ato Registrar execução na obra, anexa a evidência da correção e informa a correção. Nada foi gravado.",
    )
}
fn review_denied() -> AuthError {
    forbidden(
        "quality_review_denied",
        "Abrir, devolver e encerrar não conformidade exige o ato Conferir medição na obra, de um Fiscal ou Responsável técnico. Peça o vínculo ao administrador da empresa. Nada foi gravado.",
    )
}
fn manager_denied() -> AuthError {
    forbidden(
        "quality_manager_denied",
        "A advertência é preparada, emitida e reenviada por gestor ativo do contrato, com o ato Gerir contrato. Nada foi gravado.",
    )
}

fn brasilia(value: DateTime<Utc>) -> String {
    value
        .with_timezone(&chrono_tz::America::Sao_Paulo)
        .format("%d/%m/%Y %H:%M")
        .to_string()
}
fn show_date(value: &str) -> String {
    CivilDate::from_str(value)
        .map(|d| d.as_naive_date().format("%d/%m/%Y").to_string())
        .unwrap_or_default()
}
fn choice(value: impl ToString, label: impl Into<String>) -> Choice {
    Choice {
        value: value.to_string(),
        label: label.into(),
    }
}
fn media(media_type: &str) -> &'static str {
    match media_type {
        "image/png" => "PNG",
        "image/jpeg" => "JPEG",
        _ => "PDF",
    }
}
fn field_view(id: &str, label: &str, kind: &str, required: bool) -> FieldView {
    FieldView {
        id: id.into(),
        label: label.into(),
        kind: kind.into(),
        required,
        ..FieldView::default()
    }
}
fn select(id: &str, label: &str, options: Vec<Choice>, required: bool) -> FieldView {
    FieldView {
        options,
        ..field_view(id, label, "select", required)
    }
}
fn with_value(mut f: FieldView, value: impl Into<String>) -> FieldView {
    f.value = value.into();
    f
}
fn action(
    action: &str,
    label: &str,
    note: &str,
    primary: bool,
    fields: Vec<FieldView>,
) -> ActionView {
    ActionView {
        action: action.into(),
        label: label.into(),
        note: note.into(),
        primary,
        fields,
    }
}
fn nc_title(n: &StoredNc) -> String {
    format!("NC {:04}: {}", n.number, short(&n.requirement))
}
fn warning_title(w: &StoredWarning) -> String {
    format!("Advertência {} nº {}", w.contract_code, w.number)
}
fn short(text: &str) -> String {
    let first = text.lines().next().unwrap_or_default();
    if first.chars().count() > 80 {
        format!("{}...", first.chars().take(80).collect::<String>())
    } else {
        first.to_owned()
    }
}
const NO_SANCTION: &str = "Este registro não calcula multa, desconto nem sanção. Prazo vencido só é destacado; qualquer consequência contratual é decidida fora do sistema, por quem tem a competência.";

/// Filtros vindos do endereço da página.
#[derive(Clone, Debug, Default)]
pub struct QualityQuery {
    pub work: Option<String>,
    pub nc: Option<String>,
    pub warning: Option<String>,
}

fn check_query(q: &QualityQuery) -> Result<(), AuthError> {
    for v in [&q.work, &q.nc, &q.warning].into_iter().flatten() {
        id(v)?;
    }
    if q.nc.is_some() && q.warning.is_some() {
        return Err(invalid(
            "Abra uma não conformidade ou uma advertência por vez.",
        ));
    }
    Ok(())
}

/// Obras visíveis (Consultar na obra exata).
async fn visible_works(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    actor: Uuid,
) -> Result<Vec<(Uuid, String)>, AuthError> {
    let now = tx.now().await?;
    let readable: BTreeSet<Uuid> = access::readable_scopes(tx, tenant, actor, now)
        .await?
        .into_iter()
        .collect();
    Ok(tx
        .access_scopes(tenant)
        .await?
        .into_iter()
        .filter(|s| s.kind == "work" && readable.contains(&s.id))
        .map(|s| (s.id, s.name))
        .collect())
}

/// Gestor ativo do contrato com Gerir contrato agora.
async fn is_manager(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    actor: Uuid,
    contract: Uuid,
) -> Result<bool, AuthError> {
    let now = tx.now().await?;
    if !access::permitted(
        tx,
        tenant,
        actor,
        contract,
        AccessAction::ManageContract,
        now,
    )
    .await?
    {
        return Ok(false);
    }
    Ok(tx
        .contract_managers(tenant, contract)
        .await?
        .iter()
        .any(|m| m.user_id == actor && m.inactivated_at.is_none()))
}

/// Nomes legíveis (decisão 0018, R12; revisão 029, I7): o e-mail aparece só para o
/// administrador com verificação em duas etapas e para a própria pessoa; os demais leem a
/// função de quem agiu. As listas de escolha (responsável, destinatário) mostram o e-mail
/// a quem escolhe, porque a escolha precisa distinguir as pessoas.
struct People {
    emails: BTreeMap<Uuid, String>,
    admin: bool,
    me: Uuid,
}
impl People {
    async fn load(
        tx: &mut AuthTransaction,
        tenant: Uuid,
        actor: &Actor,
    ) -> Result<Self, AuthError> {
        let admin = actor.mfa
            && tx
                .org_member(tenant, actor.id)
                .await?
                .is_some_and(|m| m.effective && m.role == "administrator");
        Ok(Self {
            admin,
            me: actor.id,
            emails: tx
                .inbox_members(tenant)
                .await?
                .into_iter()
                .map(|m| (m.user_id, m.email))
                .collect(),
        })
    }
    /// E-mail para a lista de escolha de quem age.
    fn email(&self, id: Uuid) -> String {
        self.emails
            .get(&id)
            .cloned()
            .unwrap_or_else(|| "pessoa sem vínculo atual".into())
    }
    fn shows(&self, id: Uuid) -> bool {
        self.admin || id == self.me
    }
    fn name(&self, id: Uuid, role: &str) -> String {
        if id == self.me {
            return format!("você ({})", self.email(id));
        }
        if !self.admin {
            return role.to_owned();
        }
        format!("{} ({role})", self.email(id))
    }
}

/// Referências oferecidas para citar (obra, contrato, serviço, projeto, diário, NC).
struct Refs {
    contracts: Vec<QualityContract>,
    services: Vec<canteiro_persistence::field_diaries::ServiceChoice>,
    projects: Vec<(Uuid, String)>,
    diaries: Vec<(Uuid, String)>,
}
impl Refs {
    async fn load(
        tx: &mut AuthTransaction,
        tenant: Uuid,
        actor: Uuid,
        work: Uuid,
    ) -> Result<Self, AuthError> {
        let now = tx.now().await?;
        let readable: BTreeSet<Uuid> = access::readable_scopes(tx, tenant, actor, now)
            .await?
            .into_iter()
            .collect();
        let projects = tx
            .access_scopes(tenant)
            .await?
            .into_iter()
            .filter(|s| s.kind == "project" && readable.contains(&s.id))
            .map(|s| (s.id, format!("Projeto: {}", s.name)))
            .collect();
        Ok(Self {
            contracts: tx.quality_contracts(tenant, work).await?,
            services: tx.field_diary_service_choices(tenant, work).await?,
            projects,
            diaries: tx
                .field_diaries(tenant, work)
                .await?
                .into_iter()
                .map(|d| (d.id, format!("Diário de {}", show_date(&d.diary_date))))
                .collect(),
        })
    }
    fn contract(&self, id: Uuid) -> String {
        self.contracts
            .iter()
            .find(|c| c.id == id)
            .map(|c| format!("Contrato {}", c.code))
            .unwrap_or_else(|| "Contrato da obra".into())
    }
    fn service(&self, id: Uuid) -> String {
        self.services
            .iter()
            .find(|s| s.id == id)
            .map(|s| {
                format!(
                    "{} {} {}, {}",
                    s.contract_code, s.group_code, s.code, s.description
                )
            })
            .unwrap_or_else(|| "Item de contrato".into())
    }
    fn project(&self, id: Uuid) -> String {
        self.projects
            .iter()
            .find(|p| p.0 == id)
            .map(|p| p.1.clone())
            .unwrap_or_else(|| "Projeto fora do seu acesso".into())
    }
    fn diary(&self, id: Uuid) -> String {
        self.diaries
            .iter()
            .find(|p| p.0 == id)
            .map(|p| p.1.clone())
            .unwrap_or_else(|| "Folha do diário da obra".into())
    }
    fn service_choices(&self, contract_code: Option<&str>) -> Vec<Choice> {
        self.services
            .iter()
            .filter(|s| s.available && contract_code.is_none_or(|c| s.contract_code == c))
            .map(|s| choice(s.id, self.service(s.id)))
            .collect()
    }
}

fn optional(mut options: Vec<Choice>, none: &str) -> Vec<Choice> {
    options.insert(0, choice("", none));
    options
}

fn today_of(value: &str) -> Result<CivilDate, AuthError> {
    CivilDate::from_str(value).map_err(|_| AuthError::unavailable())
}

fn nc_attention(n: &StoredNc, today: CivilDate) -> Attention {
    let state = NcState::parse(&n.state).unwrap_or(NcState::Open);
    CivilDate::from_str(&n.due_date)
        .map(|d| rules::attention(state, d, today))
        .unwrap_or(Attention::OnTime)
}

fn nc_row(n: &StoredNc, today: CivilDate) -> ItemRow {
    let a = nc_attention(n, today);
    ItemRow {
        id: n.id.to_string(),
        kind: "nc".into(),
        work_id: n.work_id.to_string(),
        title: nc_title(n),
        state_label: NcState::parse(&n.state)
            .map(|s| s.label())
            .unwrap_or_default()
            .into(),
        due_label: format!("Prazo {}", show_date(&n.due_date)),
        attention: a.label(),
        urgent: a.urgent(),
    }
}

fn warning_row(w: &StoredWarning, revisions: &[StoredWarningRevision]) -> ItemRow {
    let last = revisions.last();
    let issued = revisions.iter().rfind(|r| r.state == "issued");
    let label = match (last, issued) {
        (Some(l), _) if l.state == "draft" && l.number > 1 => {
            format!(
                "Revisão {} em rascunho (revisão {} emitida)",
                l.number,
                l.number - 1
            )
        }
        (Some(l), _) if l.state == "draft" => "Rascunho".into(),
        (_, Some(i)) => format!("Revisão {} emitida", i.number),
        _ => String::new(),
    };
    ItemRow {
        id: w.id.to_string(),
        kind: "warning".into(),
        work_id: w.work_id.to_string(),
        title: warning_title(w),
        state_label: label,
        ..ItemRow::default()
    }
}

/// Resumo SHA-256 em texto (o banco calcula na emissão).
fn digest(r: &StoredWarningRevision) -> String {
    r.content_sha256.as_deref().map(hex).unwrap_or_default()
}

async fn quality_state(
    tx: &mut AuthTransaction,
    actor: &Actor,
    query: &QualityQuery,
) -> Result<QualityState, AuthError> {
    let selection = tx.org_selection(actor.session).await?;
    let mut out = QualityState {
        current_user_email: actor.email.clone(),
        organization: None,
        context_version: selection.generation,
        today: String::new(),
        works: vec![],
        work: None,
        received: vec![],
        detail: None,
        ruleset: rules::RULESET.into(),
    };
    let Some(tenant) = selection.tenant_id else {
        return Ok(out);
    };
    tx.org_set_tenant(tenant).await?;
    let Some(own) = tx
        .org_member(tenant, actor.id)
        .await?
        .filter(|m| m.effective)
    else {
        return Ok(out);
    };
    let Some(org) = tx.org_get(tenant, false).await? else {
        return Ok(out);
    };
    out.organization = Some(super::summary(&org, &own)?);
    out.today = tx.contract_today().await?;
    let today = today_of(&out.today)?;
    let works = visible_works(tx, tenant, actor.id).await?;
    out.works = works
        .iter()
        .map(|(id, name)| choice(id, format!("Obra: {name}")))
        .collect();
    let visible: BTreeSet<Uuid> = works.iter().map(|w| w.0).collect();
    // Advertências que o banco mostra (Consultar no contrato).
    let warnings = tx.quality_warnings(tenant).await?;
    // Uma consulta para todas as revisões visíveis (revisão 029, M5).
    let mut by_warning: BTreeMap<Uuid, Vec<StoredWarningRevision>> =
        warnings.iter().map(|w| (w.id, vec![])).collect();
    for r in tx.quality_revisions_all(tenant).await? {
        if let Some(list) = by_warning.get_mut(&r.warning_id) {
            list.push(r);
        }
    }
    out.received = warnings
        .iter()
        .filter(|w| !visible.contains(&w.work_id))
        .map(|w| warning_row(w, &by_warning[&w.id]))
        .collect();
    let target = query.work.as_deref().map(id).transpose()?;
    if let Some(warning) = &query.warning {
        let warning = id(warning)?;
        let w = warnings
            .iter()
            .find(|w| w.id == warning && target.is_none_or(|t| t == w.work_id))
            .ok_or_else(unavailable_item)?;
        out.detail = Some(warning_detail(tx, actor, tenant, w, &by_warning[&w.id]).await?);
    }
    let Some(work) = target else {
        return Ok(out);
    };
    let Some((_, name)) = works.iter().find(|w| w.0 == work).cloned() else {
        if out.detail.is_some() {
            return Ok(out);
        }
        return Err(unavailable_work());
    };
    let now = tx.now().await?;
    let acts = access::actions_on(tx, tenant, actor.id, work, now).await?;
    let review = acts.contains(&AccessAction::ReviewMeasurement);
    let mut ncs = tx.quality_ncs(tenant, work).await?;
    // Quem consulta a obra só como Fornecedor vê as NCs de que é responsável e as que
    // citam contrato que consulta (revisão 029, I3). O banco aplica a mesma regra.
    if access::views_only_as_supplier(tx, tenant, actor.id, work, now).await? {
        let mut kept = vec![];
        for n in ncs {
            let contract_ok = match n.contract_id {
                Some(c) => {
                    access::permitted(tx, tenant, actor.id, c, AccessAction::View, now).await?
                }
                None => false,
            };
            if n.responsible_id == actor.id || contract_ok {
                kept.push(n);
            }
        }
        ncs = kept;
    }
    let mut items: Vec<ItemRow> = ncs.iter().map(|n| nc_row(n, today)).collect();
    // Vencidas e próximas primeiro; depois a ordem de número.
    items.sort_by_key(|i| !i.urgent);
    items.extend(
        warnings
            .iter()
            .filter(|w| w.work_id == work)
            .map(|w| warning_row(w, &by_warning[&w.id])),
    );
    let refs = Refs::load(tx, tenant, actor.id, work).await?;
    let mut actions = vec![];
    if review {
        let holders =
            access::scope_holders(tx, tenant, work, AccessAction::RecordExecution, now).await?;
        let people = People::load(tx, tenant, actor).await?;
        actions.push(action(
            "nc_open",
            "Abrir não conformidade",
            "Registra o requisito não atendido, a constatação, o responsável pela correção e o prazo. Requisito, constatação e responsável não mudam depois.",
            true,
            vec![
                field_view("requirement", "Requisito não atendido", "area", true),
                field_view("finding", "Constatação", "area", true),
                select(
                    "responsible",
                    "Responsável pela correção",
                    holders.iter().map(|p| choice(p, people.email(*p))).collect(),
                    true,
                ),
                FieldView {
                    hint: format!("De hoje até {} dias à frente.", rules::MAX_DUE_DAYS),
                    ..field_view("due", "Prazo da correção", "date", true)
                },
                select(
                    "contract",
                    "Contrato citado",
                    optional(refs.contracts.iter().map(|c| choice(c.id, format!("Contrato {}", c.code))).collect(), "Nenhum"),
                    false,
                ),
                select("service", "Serviço citado", optional(refs.service_choices(None), "Nenhum"), false),
                select(
                    "project",
                    "Projeto citado",
                    optional(refs.projects.iter().map(|p| choice(p.0, p.1.clone())).collect(), "Nenhum"),
                    false,
                ),
                select(
                    "diary",
                    "Folha do diário citada",
                    optional(refs.diaries.iter().map(|p| choice(p.0, p.1.clone())).collect(), "Nenhuma"),
                    false,
                ),
            ],
        ));
    }
    let mut managed = vec![];
    for c in refs.contracts.iter().filter(|c| c.warnable) {
        if is_manager(tx, tenant, actor.id, c.id).await? {
            managed.push(choice(c.id, format!("Contrato {}", c.code)));
        }
    }
    if !managed.is_empty() {
        actions.push(action(
            "warning_create",
            "Preparar advertência",
            "Abre o rascunho da advertência ao fornecedor do contrato. O destinatário, as referências e os anexos são escolhidos no rascunho; outro gestor do contrato emite.",
            false,
            vec![
                select("contract", "Contrato", managed, true),
                field_view("subject", "Assunto", "text", true),
                field_view("facts", "Fatos", "area", true),
            ],
        ));
    }
    let notice = if actions.is_empty() {
        "Você consulta a qualidade desta obra. Abrir não conformidade exige Conferir medição na obra; preparar advertência, ser gestor ativo de contrato formalizado de despesa da obra.".to_owned()
    } else {
        String::new()
    };
    out.work = Some(WorkQuality {
        work_id: work.to_string(),
        work_label: format!("Obra: {name}"),
        notice,
        items,
        actions,
    });
    if let Some(nc) = &query.nc {
        let nc = id(nc)?;
        let n = ncs
            .iter()
            .find(|n| n.id == nc)
            .ok_or_else(unavailable_item)?;
        out.detail = Some(nc_detail(tx, actor, tenant, n, &acts, &refs, today).await?);
    }
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
async fn nc_detail(
    tx: &mut AuthTransaction,
    actor: &Actor,
    tenant: Uuid,
    n: &StoredNc,
    acts: &BTreeSet<AccessAction>,
    refs: &Refs,
    today: CivilDate,
) -> Result<ItemDetail, AuthError> {
    let review = acts.contains(&AccessAction::ReviewMeasurement);
    let record = acts.contains(&AccessAction::RecordExecution);
    let people = People::load(tx, tenant, actor).await?;
    // Revisão 029 (I7): o e-mail só para o administrador e para a própria pessoa.
    let responsible = |id: Uuid, role: &str| people.name(id, role);
    let state = NcState::parse(&n.state).unwrap_or(NcState::Open);
    let evidence = tx.quality_nc_evidence(tenant, n.id).await?;
    let steps = tx.quality_nc_steps(tenant, n.id).await?;
    let a = nc_attention(n, today);
    let mut main = vec![
        format!("Situação: {}.", state.label()),
        format!("Requisito: {}", n.requirement),
        format!("Constatação: {}", n.finding),
        format!(
            "Responsável pela correção: {}.",
            responsible(n.responsible_id, "pessoa indicada por quem confere")
        ),
        format!(
            "Prazo da correção: {} ({}).",
            show_date(&n.due_date),
            a.label()
        ),
        format!("Ciclo de correção: {}.", n.cycle),
    ];
    if let Some(c) = n.contract_id {
        main.push(format!("Referência: {}.", refs.contract(c)));
    }
    if let Some(s) = n.service_id {
        main.push(format!("Serviço: {}.", refs.service(s)));
    }
    if let Some(p) = n.project_id {
        main.push(format!("Referência: {}.", refs.project(p)));
    }
    if let Some(d) = n.diary_id {
        main.push(format!("Referência: {}.", refs.diary(d)));
    }
    if let Some(c) = &n.correction {
        main.push(format!("Correção informada: {c}"));
    }
    if let Some(r) = &n.return_reason {
        main.push(format!("Última devolução: {r}"));
    }
    if let (Some(by), Some(at), Some(note)) = (n.closed_by, n.closed_at, &n.closing_note) {
        main.push(format!(
            "Encerrada por {} em {}: {note}",
            people.name(by, "quem confere"),
            brasilia(at)
        ));
    }
    let files = evidence
        .iter()
        .map(|e| FileRow {
            label: format!(
                "Ciclo {}, {}: {} ({}), por {} em {}",
                e.cycle,
                rules::EvidenceKind::parse(&e.kind)
                    .map(|k| k.label())
                    .unwrap_or_default(),
                e.caption,
                media(&e.media_type),
                people.name(e.created_by, "equipe da obra"),
                brasilia(e.created_at)
            ),
            href: format!("/api/qualidade/arquivo?nc={}&evidencia={}", n.id, e.id),
        })
        .collect();
    let trail = steps
        .iter()
        .map(|s| {
            let what = match s.kind.as_str() {
                "opened" => "Aberta",
                "correction_informed" => "Correção informada",
                "returned" => "Correção devolvida",
                "reassigned" => "Responsável trocado",
                _ => "Encerrada",
            };
            let due = s
                .due_date
                .as_deref()
                .map(|d| format!(" Prazo: {}.", show_date(d)))
                .unwrap_or_default();
            // Revisão 029-fix, I-2: quem respondia pela correção antes e depois da troca.
            let who = match (s.kind.as_str(), s.previous_responsible, s.responsible) {
                ("reassigned", Some(from), Some(to)) => format!(
                    " De {} para {}.",
                    responsible(from, "responsável anterior"),
                    responsible(to, "novo responsável")
                ),
                ("opened", _, Some(to)) => {
                    format!(
                        " Responsável: {}.",
                        responsible(to, "responsável pela correção")
                    )
                }
                _ => String::new(),
            };
            format!(
                "{} {}, ciclo {}, por {}: {}{due}{who}",
                brasilia(s.occurred_at),
                what,
                s.cycle,
                people.name(s.actor_id, "equipe da obra"),
                s.text
            )
        })
        .collect();
    let current: Vec<&StoredEvidence> = evidence
        .iter()
        .filter(|e| e.cycle == n.cycle && e.kind == "correction")
        .collect();
    // Quem anexou e quem enviou o arquivo da correção (revisão 029, I5).
    let authors: Vec<Uuid> = current
        .iter()
        .flat_map(|e| [e.created_by, e.uploaded_by])
        .collect();
    let mut actions = vec![];
    let mut blockers = vec![];
    let used: BTreeSet<Uuid> = evidence.iter().map(|e| e.document_version_id).collect();
    let docs: Vec<_> = tx
        .quality_documents(tenant, &[n.work_id])
        .await?
        .into_iter()
        .filter(|d| !used.contains(&d.version_id))
        .collect();
    let doc_field = || {
        select(
            "document",
            "Arquivo da obra (PNG, JPEG ou PDF)",
            docs.iter()
                .map(|d| choice(d.id, format!("{} ({})", d.title, media(&d.media_type))))
                .collect(),
            true,
        )
    };
    let is_responsible = actor.id == n.responsible_id && record;
    // Quem não tem Anexar documentos na obra não envia o arquivo: a saída é pedir a quem
    // tem e escolher aqui (revisão 029, I5).
    let attach = acts.contains(&AccessAction::AttachDocument);
    let no_docs = if attach {
        "Nenhum arquivo PNG, JPEG ou PDF ativo desta obra ainda fora desta não conformidade. Envie a foto ou o documento em Documentos, na referência desta obra, e volte a esta ficha."
    } else {
        "Nenhum arquivo PNG, JPEG ou PDF ativo desta obra ainda fora desta não conformidade. Seu vínculo não envia arquivos: peça a quem tem Anexar documentos nesta obra que envie a foto ou o documento em Documentos, na referência da obra, e volte a esta ficha para escolher o arquivo."
    };
    let per_kind = |kind: &str| {
        evidence
            .iter()
            .filter(|e| e.cycle == n.cycle && e.kind == kind)
            .count()
    };
    let my_kind = if is_responsible {
        "correction"
    } else {
        "finding"
    };
    if state == NcState::Open && (is_responsible || review) {
        if per_kind(my_kind) >= rules::MAX_EVIDENCE {
            blockers.push(QualityError::TooManyEvidence.to_string());
        } else if docs.is_empty() {
            blockers.push(no_docs.into());
        } else {
            actions.push(action(
                "nc_evidence",
                "Anexar evidência",
                "A evidência fica no ciclo atual e não é retirada. O responsável anexa a da correção; quem confere, a da constatação.",
                false,
                vec![
                    doc_field(),
                    field_view("caption", "Descrição da evidência", "text", true),
                ],
            ));
        }
    }
    if state == NcState::Open && is_responsible {
        if current.is_empty() {
            blockers.push("Para informar a correção, anexe antes ao menos uma evidência da correção deste ciclo.".into());
        } else {
            actions.push(action(
                "nc_correct",
                "Informar correção",
                "Envia a correção para quem confere aceitar ou devolver. O texto fica no histórico da não conformidade.",
                true,
                vec![field_view("correction", "Correção executada", "area", true)],
            ));
        }
    } else if state == NcState::Open && !is_responsible && record {
        blockers.push(
            "Só o responsável indicado informa a correção desta não conformidade. Se a correção passou a ser sua, peça a quem tem Conferir medição na obra que troque o responsável nesta ficha.".into(),
        );
    }
    // Troca do responsável (revisão 029, I4): saída quando o responsável perdeu o vínculo,
    // saiu da obra ou a correção passou a outra pessoa.
    if state == NcState::Open && review {
        let now = tx.now().await?;
        let holders =
            access::scope_holders(tx, tenant, n.work_id, AccessAction::RecordExecution, now)
                .await?;
        if !holders.contains(&n.responsible_id) {
            blockers.push("O responsável indicado não tem mais Registrar execução vigente nesta obra e não consegue informar a correção. Troque o responsável abaixo, com motivo.".into());
        }
        let options: Vec<Choice> = holders
            .iter()
            .filter(|p| **p != n.responsible_id)
            .map(|p| choice(p, people.email(*p)))
            .collect();
        if options.is_empty() {
            blockers.push("Para trocar o responsável, outra pessoa precisa ter Registrar execução vigente nesta obra. Peça o vínculo ao administrador da empresa.".into());
        } else {
            actions.push(action(
                "nc_reassign",
                "Trocar responsável",
                "Indica outra pessoa com Registrar execução na obra para a correção. O motivo e a troca ficam no histórico da não conformidade; prazo, ciclo e evidências não mudam.",
                false,
                vec![
                    select("responsible", "Novo responsável pela correção", options, true),
                    field_view("reason", "Motivo da troca", "area", true),
                ],
            ));
        }
    }
    if state == NcState::CorrectionInformed && review {
        actions.push(action(
            "nc_return",
            "Devolver correção",
            "Reabre a não conformidade com motivo e novo prazo. As evidências anteriores ficam preservadas e não contam para o novo ciclo.",
            false,
            vec![
                field_view("reason", "Motivo da devolução", "area", true),
                field_view("due", "Novo prazo", "date", true),
            ],
        ));
        match rules::closing(&Closing {
            acceptor: actor.id,
            responsible: n.responsible_id,
            corrector: n.corrected_by,
            evidence_authors: &authors,
        }) {
            Ok(()) => actions.push(action(
                "nc_close",
                "Encerrar com aceite",
                "Encerra a não conformidade de forma definitiva. Depois disso nada muda.",
                true,
                vec![field_view("note", "Registro do aceite", "area", true)],
            )),
            Err(e) => blockers.push(e.to_string()),
        }
    }
    Ok(ItemDetail {
        id: n.id.to_string(),
        kind: "nc".into(),
        work_id: n.work_id.to_string(),
        title: nc_title(n),
        state_label: state.label().into(),
        version: n.version,
        sections: vec![
            Section {
                title: "Não conformidade".into(),
                lines: main,
                files: vec![],
            },
            Section {
                title: "Evidências".into(),
                lines: if evidence.is_empty() {
                    vec!["Nenhuma evidência anexada.".into()]
                } else {
                    vec![]
                },
                files,
            },
            Section {
                title: "Histórico da não conformidade".into(),
                lines: trail,
                files: vec![],
            },
            Section {
                title: "Efeitos".into(),
                lines: vec![NO_SANCTION.into()],
                files: vec![],
            },
        ],
        actions,
        blockers,
    })
}

async fn warning_detail(
    tx: &mut AuthTransaction,
    actor: &Actor,
    tenant: Uuid,
    w: &StoredWarning,
    revisions: &[StoredWarningRevision],
) -> Result<ItemDetail, AuthError> {
    let manager = is_manager(tx, tenant, actor.id, w.contract_id).await?;
    // Rascunho só para gestor ativo do contrato (D11). O banco já filtra; a aplicação
    // repete a regra para não depender de uma camada só.
    let revisions: Vec<StoredWarningRevision> = revisions
        .iter()
        .filter(|r| manager || r.state == "issued")
        .cloned()
        .collect();
    let revisions = revisions.as_slice();
    let people = People::load(tx, tenant, actor).await?;
    let sends = tx.quality_sends(tenant, w.id).await?;
    let responses = tx.quality_responses(tenant, w.id).await?;
    let refs = Refs::load(tx, tenant, actor.id, w.work_id).await?;
    let ncs: BTreeMap<Uuid, i32> = if manager {
        tx.quality_ncs(tenant, w.work_id)
            .await?
            .into_iter()
            .map(|n| (n.id, n.number))
            .collect()
    } else {
        BTreeMap::new()
    };
    let mut sections = vec![];
    for r in revisions.iter().rev() {
        let mut lines = vec![
            format!(
                "Situação: {}.",
                if r.state == "issued" {
                    "Emitida, definitiva"
                } else {
                    "Rascunho"
                }
            ),
            format!("Assunto: {}", r.subject),
            format!("Fatos: {}", r.facts),
        ];
        if let Some(reason) = &r.reason {
            lines.push(format!("Motivo desta revisão: {reason}"));
        }
        if let Some(s) = r.service_id {
            lines.push(format!("Serviço: {}.", refs.service(s)));
        }
        if let Some(p) = r.project_id {
            lines.push(format!("Referência: {}.", refs.project(p)));
        }
        if let Some(d) = r.diary_id {
            lines.push(format!("Referência: {}.", refs.diary(d)));
        }
        if let Some(n) = r.nc_id {
            lines.push(match ncs.get(&n) {
                Some(num) => format!("Referência: NC {num:04} da obra."),
                None => "Referência: não conformidade da obra.".into(),
            });
        }
        // O e-mail do destinatário faz parte do comprovante: gestores do contrato, o
        // próprio destinatário e o administrador o leem; os demais, a função.
        let proof = manager || r.recipient_id.is_some_and(|p| people.shows(p));
        match (r.recipient_id, &r.recipient_email) {
            (Some(_), Some(email)) if proof => lines.push(format!("Destinatário: {email}.")),
            (Some(p), _) if manager => lines.push(format!("Destinatário: {}.", people.email(p))),
            (Some(p), _) => lines.push(format!(
                "Destinatário: {}.",
                people.name(p, "fornecedor do contrato")
            )),
            (None, _) => lines.push("Destinatário: ainda não escolhido.".into()),
        }
        lines.push(format!(
            "Escrita por {}.",
            r.editors
                .iter()
                .map(|e| people.name(*e, "gestor do contrato"))
                .collect::<Vec<_>>()
                .join(", ")
        ));
        if let (Some(by), Some(at)) = (r.issued_by, r.issued_at) {
            lines.push(format!(
                "Emitida por {} em {}.",
                people.name(by, "gestor do contrato"),
                brasilia(at)
            ));
            // Revisão 029-fix, m-7: a codificação gravada na emissão, não a vigente.
            lines.push(format!(
                "Resumo do conteúdo emitido (SHA-256, codificação {}): {}",
                r.summary_ruleset.as_deref().unwrap_or(rules::RULESET),
                digest(r)
            ));
        }
        for s in sends.iter().filter(|s| s.revision_id == r.id) {
            // Resultado gravado pelo banco por tentativa (revisão 029, B1).
            let status = match s.status.as_str() {
                "delivered" => format!(
                    "entregue na caixa de avisos do destinatário em {}",
                    s.result_at.map(brasilia).unwrap_or_default()
                ),
                "failed" => format!(
                    "Falha de comunicação em {}. {}",
                    s.result_at.map(brasilia).unwrap_or_default(),
                    rules::failure_label(s.last_error.as_deref().unwrap_or_default())
                ),
                // Falhas temporárias à vista (revisão 029, M6).
                _ if s.retries > 0 => format!(
                    "aguardando entrega; {} tentativa(s) com falha temporária porque o serviço de comunicação estava indisponível. O sistema tenta de novo sozinho",
                    s.retries
                ),
                _ => "aguardando entrega".into(),
            };
            let mail = match s.mail_state.as_str() {
                "sent" => format!(
                    " Cópia por e-mail enviada em {}.",
                    s.mail_at.map(brasilia).unwrap_or_default()
                ),
                "queued" => " Cópia por e-mail na fila de envio.".into(),
                "held" => " Cópia por e-mail sai depois da entrega do aviso.".into(),
                "discarded" => {
                    " Cópia por e-mail não enviada, porque o aviso não foi entregue.".into()
                }
                "unsent" => " O e-mail não pôde ser enviado; o aviso está na caixa de avisos do destinatário.".into(),
                _ => String::new(),
            };
            lines.push(format!(
                "Envio {}: pedido em {} para {}, {}.{mail} Comprovante: conteúdo SHA-256 {}.",
                s.attempt,
                brasilia(s.requested_at),
                if proof {
                    s.recipient_email.clone()
                } else {
                    "o fornecedor do contrato".into()
                },
                status,
                hex(&s.content_sha256)
            ));
        }
        let attachments = tx.quality_attachments(tenant, r.id).await?;
        sections.push(Section {
            title: format!("Revisão {}", r.number),
            lines,
            files: attachments
                .iter()
                .map(|a| FileRow {
                    label: format!(
                        "Anexo {}: {} ({}), SHA-256 {}",
                        a.position,
                        a.caption,
                        media(&a.media_type),
                        hex(&a.sha256)
                    ),
                    href: format!("/api/qualidade/arquivo?advertencia={}&anexo={}", w.id, a.id),
                })
                .collect(),
        });
    }
    if !responses.is_empty() {
        sections.push(Section {
            title: "Respostas do fornecedor".into(),
            lines: responses
                .iter()
                .map(|x| {
                    format!(
                        "Resposta {} à revisão {}, por {} em {}: {}",
                        x.number,
                        x.revision_number,
                        people.name(x.created_by, "fornecedor do contrato"),
                        brasilia(x.created_at),
                        x.body
                    )
                })
                .collect(),
            files: vec![],
        });
    }
    sections.push(Section {
        title: "Efeitos".into(),
        lines: vec![NO_SANCTION.into()],
        files: vec![],
    });
    let mut actions = vec![];
    let mut blockers = vec![];
    let last = revisions.last();
    if manager {
        if let Some(r) = last.filter(|r| r.state == "draft") {
            let recipients = tx.quality_recipients(tenant, w.contract_id).await?;
            let mut people_options: Vec<Choice> = recipients
                .iter()
                .map(|(u, e)| choice(u, e.clone()))
                .collect();
            if let Some(p) = r
                .recipient_id
                .filter(|p| !recipients.iter().any(|x| x.0 == *p))
            {
                people_options.push(choice(p, people.email(p)));
            }
            let code = refs
                .contracts
                .iter()
                .find(|c| c.id == w.contract_id)
                .map(|c| c.code.clone());
            let opt = |v: Option<Uuid>| v.map(|v| v.to_string()).unwrap_or_default();
            actions.push(action(
                "warning_save",
                "Gravar rascunho",
                "Grava o conteúdo do rascunho. Nada é enviado até a emissão.",
                false,
                vec![
                    with_value(
                        field_view("subject", "Assunto", "text", true),
                        r.subject.clone(),
                    ),
                    with_value(field_view("facts", "Fatos", "area", true), r.facts.clone()),
                    with_value(
                        select(
                            "recipient",
                            "Destinatário (fornecedor do contrato)",
                            optional(people_options, "Escolher depois"),
                            false,
                        ),
                        opt(r.recipient_id),
                    ),
                    with_value(
                        select(
                            "service",
                            "Serviço citado",
                            optional(refs.service_choices(code.as_deref()), "Nenhum"),
                            false,
                        ),
                        opt(r.service_id),
                    ),
                    with_value(
                        select(
                            "project",
                            "Projeto citado",
                            optional(
                                refs.projects
                                    .iter()
                                    .map(|p| choice(p.0, p.1.clone()))
                                    .collect(),
                                "Nenhum",
                            ),
                            false,
                        ),
                        opt(r.project_id),
                    ),
                    with_value(
                        select(
                            "diary",
                            "Folha do diário citada",
                            optional(
                                refs.diaries
                                    .iter()
                                    .map(|p| choice(p.0, p.1.clone()))
                                    .collect(),
                                "Nenhuma",
                            ),
                            false,
                        ),
                        opt(r.diary_id),
                    ),
                    with_value(
                        select(
                            "nc",
                            "Não conformidade citada",
                            optional(
                                ncs.iter()
                                    .map(|(id, num)| choice(id, format!("NC {num:04}")))
                                    .collect(),
                                "Nenhuma",
                            ),
                            false,
                        ),
                        opt(r.nc_id),
                    ),
                ],
            ));
            if recipients.is_empty() {
                blockers.push("Nenhuma pessoa tem vínculo vigente de Fornecedor neste contrato. Peça ao administrador da empresa o vínculo de quem responde pelo fornecedor, com Consultar no contrato.".into());
            }
            // Anexo só da obra (revisão 029, I2): documento do contrato não passa a quem
            // consulta a obra por meio da advertência.
            let docs = tx.quality_documents(tenant, &[w.work_id]).await?;
            let attachments = tx.quality_attachments(tenant, r.id).await?;
            if docs.is_empty() {
                blockers.push("Nenhum arquivo PNG, JPEG ou PDF ativo nesta obra para anexar. Envie o arquivo em Documentos, na referência da obra, e volte a esta ficha.".into());
            } else if attachments.len() < rules::MAX_ATTACHMENTS {
                actions.push(action(
                    "warning_attach",
                    "Anexar documento ou foto",
                    "O anexo entra no rascunho; depois da emissão, ele é definitivo.",
                    false,
                    vec![
                        select(
                            "document",
                            "Arquivo da obra",
                            docs.iter()
                                .map(|d| {
                                    choice(d.id, format!("{} ({})", d.title, media(&d.media_type)))
                                })
                                .collect(),
                            true,
                        ),
                        field_view("caption", "Descrição do anexo", "text", true),
                    ],
                ));
            }
            if !attachments.is_empty() {
                actions.push(action(
                    "warning_detach",
                    "Retirar anexo do rascunho",
                    "O arquivo continua nos documentos e nas revisões emitidas.",
                    false,
                    vec![select(
                        "attachment",
                        "Anexo",
                        attachments
                            .iter()
                            .map(|a| choice(a.id, format!("Anexo {}: {}", a.position, a.caption)))
                            .collect(),
                        true,
                    )],
                ));
            }
            if r.editors.contains(&actor.id) || r.created_by == actor.id {
                blockers.push("Quem escreveu esta revisão não a emite. Outro gestor ativo do contrato confere e emite.".into());
            } else if r.recipient_id.is_none() {
                blockers.push("Escolha o destinatário e grave o rascunho antes de emitir.".into());
            } else {
                actions.push(action(
                    "warning_issue",
                    "Emitir e enviar",
                    "A revisão fica definitiva e o aviso vai à caixa de avisos do destinatário. Para alterar depois, abra nova revisão com motivo.",
                    true,
                    vec![],
                ));
            }
        } else if let Some(r) = last {
            if r.number < rules::MAX_REVISIONS {
                actions.push(action(
                    "warning_revise",
                    "Abrir nova revisão",
                    "Copia o conteúdo e os anexos para um rascunho novo. A revisão emitida e seus envios continuam como estão.",
                    false,
                    vec![field_view("reason", "Motivo da nova revisão", "area", true)],
                ));
            }
            let last_send = sends
                .iter()
                .filter(|s| s.revision_id == r.id)
                .max_by_key(|s| s.attempt);
            if last_send.is_some_and(|s| s.status == "failed" && s.attempt >= rules::MAX_ATTEMPTS) {
                blockers.push(ATTEMPTS_EXHAUSTED.into());
            }
            if last_send.is_some_and(|s| s.status == "failed")
                && last_send.is_some_and(|s| s.attempt < rules::MAX_ATTEMPTS)
            {
                actions.push(action(
                    "warning_resend",
                    "Enviar de novo",
                    "Nova tentativa da mesma revisão emitida, ao mesmo destinatário. A tentativa com falha continua registrada.",
                    true,
                    vec![],
                ));
            }
        }
    }
    if let Some(r) = revisions
        .iter()
        .rfind(|r| r.state == "issued" && r.recipient_id == Some(actor.id))
        && responses.len() < rules::MAX_RESPONSES as usize
    {
        actions.push(action(
            "warning_respond",
            "Responder à advertência",
            "A resposta fica registrada com data e não muda a advertência.",
            true,
            vec![field_view(
                "body",
                &format!("Resposta à revisão {}", r.number),
                "area",
                true,
            )],
        ));
    }
    Ok(ItemDetail {
        id: w.id.to_string(),
        kind: "warning".into(),
        work_id: w.work_id.to_string(),
        title: warning_title(w),
        state_label: warning_row(w, revisions).state_label,
        version: w.version,
        sections,
        actions,
        blockers,
    })
}

/// Limite de tentativas: a saída que o sistema aceita é nova revisão (revisão 029, M1).
const ATTEMPTS_EXHAUSTED: &str = "Esta revisão chegou ao limite de 20 tentativas de envio. Comunique o fornecedor por outro meio e registre o fato em nova revisão, com motivo; a nova revisão é emitida e enviada de novo.";

fn act(action: &str) -> Result<&'static str, AuthError> {
    Ok(match action {
        "nc_open" => "quality.nc_open",
        "nc_reassign" => "quality.nc_reassign",
        "nc_evidence" => "quality.nc_evidence",
        "nc_correct" => "quality.nc_correct",
        "nc_return" => "quality.nc_return",
        "nc_close" => "quality.nc_close",
        "warning_create" => "quality.warning_create",
        "warning_save" => "quality.warning_save",
        "warning_attach" => "quality.warning_attach",
        "warning_detach" => "quality.warning_detach",
        "warning_issue" => "quality.warning_issue",
        "warning_resend" => "quality.warning_resend",
        "warning_revise" => "quality.warning_revise",
        "warning_respond" => "quality.warning_respond",
        _ => {
            return Err(invalid(
                "Escolha uma ação oferecida na tela. Atualize a página.",
            ));
        }
    })
}

/// Campos do comando, com limite de tamanho antes de qualquer consulta.
struct Fields<'a>(&'a BTreeMap<String, String>);
impl Fields<'_> {
    fn get(&self, key: &str) -> &str {
        self.0.get(key).map(String::as_str).unwrap_or_default()
    }
    fn id(&self, key: &str, what: &str) -> Result<Option<Uuid>, AuthError> {
        match self.get(key).trim() {
            "" => Ok(None),
            v => Uuid::parse_str(v)
                .ok()
                .filter(|u| !u.is_nil())
                .map(Some)
                .ok_or_else(|| input(format!("Escolha {what} na lista."))),
        }
    }
    fn text(
        &self,
        key: &str,
        label: &'static str,
        bounds: (usize, usize),
        multiline: bool,
    ) -> Result<String, AuthError> {
        rules::text(label, self.get(key), bounds, multiline).map_err(rule)
    }
}

fn check_fields(command: &QualityCommand) -> Result<(), AuthError> {
    if command.fields.len() > 12
        || command
            .fields
            .iter()
            .any(|(k, v)| k.len() > 32 || v.chars().count() > 4_100)
    {
        return Err(input(
            "O formulário enviado tem campos demais ou longos demais. Atualize a página.",
        ));
    }
    Ok(())
}

impl AuthService {
    pub async fn quality_context(
        &self,
        token: &str,
        query: &QualityQuery,
    ) -> Result<QualityResponse, AuthError> {
        self.limit("quality-context", token, 120, 60).await?;
        check_query(query)?;
        let (mut tx, actor) = self.organization_transaction(token).await?;
        let state = quality_state(&mut tx, &actor, query).await?;
        tx.commit().await?;
        Ok(QualityResponse {
            state,
            csrf: self.csrf(token),
            message: String::new(),
            replayed: false,
            subject: None,
        })
    }

    pub async fn quality_execute(
        &self,
        token: &str,
        command: QualityCommand,
        operation_key: Option<Uuid>,
    ) -> Result<QualityResponse, AuthError> {
        self.limit("quality-command", token, 120, 60).await?;
        let operation_key = operation_key.ok_or_else(key_required)?;
        let act = act(&command.action)?;
        check_fields(&command)?;
        let (mut tx, actor) = self.organization_transaction(token).await?;
        let tenant = id(&command.context.organization_id)?;
        let selection = tx.org_selection(actor.session).await?;
        if selection.tenant_id != Some(tenant)
            || selection.generation != command.context.context_version
        {
            return Err(context_changed());
        }
        membership_before_lock(&mut tx, &actor, tenant).await?;
        if !tx.org_lock_shared(tenant).await? {
            return Err(denied());
        }
        tx.org_set_tenant(tenant).await?;
        tx.org_member(tenant, actor.id)
            .await?
            .filter(|m| m.effective)
            .ok_or_else(denied)?;
        let work = id(&command.work_id)?;
        let is_warning =
            command.action.starts_with("warning_") && command.action != "warning_create";
        // Obra inexistente, de outra empresa ou fora do acesso: a mesma resposta. Na
        // advertência já criada, o acesso vem do contrato (o fornecedor pode não ver a obra).
        if !is_warning
            && !visible_works(&mut tx, tenant, actor.id)
                .await?
                .iter()
                .any(|(w, _)| *w == work)
        {
            return Err(unavailable_work());
        }
        let hash = protection::request_hash(act, tenant, actor.id, &command)?;
        let operation =
            protection::begin_operation(&mut tx, tenant, act, Some(operation_key), actor.id, &hash)
                .await?;
        let (message, subject, scope) = match &operation {
            protection::Operation::Replay(result) => (
                result.replay_text(),
                result
                    .subject
                    .as_deref()
                    .and_then(|s| Uuid::parse_str(s).ok()),
                result.scope_id,
            ),
            _ => {
                let (m, s, scope) = self
                    .quality_apply(&mut tx, &actor, tenant, work, &command)
                    .await?;
                let entity = if command.action.starts_with("nc_") {
                    NC
                } else {
                    WARNING
                };
                let result = protection::OperationResult {
                    message: m.clone(),
                    subject: Some(s.to_string()),
                    replay_message: None,
                    scope_id: scope,
                };
                protection::finish_operation(
                    &mut tx,
                    tenant,
                    &operation,
                    &result,
                    scope,
                    Some(entity),
                    Some(s),
                )
                .await?;
                (m, Some(s), scope)
            }
        };
        let _ = scope;
        let nc = command.action.starts_with("nc_");
        let query = QualityQuery {
            work: Some(work.to_string()),
            nc: if nc {
                subject.map(|s| s.to_string())
            } else {
                None
            },
            warning: if nc {
                None
            } else {
                subject.map(|s| s.to_string())
            },
        };
        let state = quality_state(&mut tx, &actor, &query).await?;
        tx.commit().await?;
        Ok(QualityResponse {
            state,
            csrf: self.csrf(token),
            message,
            replayed: matches!(operation, protection::Operation::Replay(_)),
            subject: subject.map(|s| s.to_string()),
        })
    }

    async fn quality_apply(
        &self,
        tx: &mut AuthTransaction,
        actor: &Actor,
        tenant: Uuid,
        work: Uuid,
        command: &QualityCommand,
    ) -> Result<(String, Uuid, Option<Uuid>), AuthError> {
        let f = Fields(&command.fields);
        let now = tx.now().await?;
        let today = today_of(&tx.contract_today().await?)?;
        if let Some(rest) = command.action.strip_prefix("nc_") {
            let acts = access::actions_on(tx, tenant, actor.id, work, now).await?;
            let review = acts.contains(&AccessAction::ReviewMeasurement);
            let record = acts.contains(&AccessAction::RecordExecution);
            let audit = |name: &'static str, nc: Uuid| {
                AuditDraft::new(name, NC, Some(nc))
                    .scope(Some(work))
                    .after("regras", rules::RULESET)
            };
            if rest == "open" {
                if !review {
                    return Err(review_denied());
                }
                let requirement = f.text("requirement", "Requisito", rules::REQUIREMENT, false)?;
                let finding = f.text("finding", "Constatação", rules::FINDING, true)?;
                let holders =
                    access::scope_holders(tx, tenant, work, AccessAction::RecordExecution, now)
                        .await?;
                let responsible = f
                    .id("responsible", "o responsável")?
                    .filter(|p| holders.contains(p))
                    .ok_or_else(|| input("Escolha o responsável entre as pessoas com Registrar execução vigente nesta obra."))?;
                let due = CivilDate::from_str(f.get("due").trim())
                    .map_err(|_| rule(QualityError::Due(rules::MAX_DUE_DAYS)))?;
                rules::due(due, today).map_err(rule)?;
                let refs = Refs::load(tx, tenant, actor.id, work).await?;
                let contract = f.id("contract", "o contrato")?;
                let contract_code = match contract {
                    None => None,
                    Some(c) => Some(
                        refs.contracts
                            .iter()
                            .find(|x| x.id == c)
                            .map(|x| x.code.clone())
                            .ok_or_else(|| input("Escolha um contrato desta obra."))?,
                    ),
                };
                let service = f.id("service", "o serviço")?;
                if let Some(s) = service
                    && !refs
                        .service_choices(contract_code.as_deref())
                        .iter()
                        .any(|c| c.value == s.to_string())
                {
                    return Err(input(
                        "Escolha um serviço com preço de contrato desta obra (do contrato citado, se houver).",
                    ));
                }
                let project = f.id("project", "o projeto")?;
                if project.is_some_and(|p| !refs.projects.iter().any(|x| x.0 == p)) {
                    return Err(input("Escolha um projeto que você consulta."));
                }
                let diary = f.id("diary", "a folha do diário")?;
                if diary.is_some_and(|d| !refs.diaries.iter().any(|x| x.0 == d)) {
                    return Err(input("Escolha uma folha do diário desta obra."));
                }
                let nc = Uuid::new_v4();
                done(
                    tx.quality_nc_insert(
                        tenant,
                        nc,
                        work,
                        &requirement,
                        &finding,
                        [contract, service, project, diary],
                        responsible,
                        &due.to_string(),
                        actor.id,
                    )
                    .await?,
                )?;
                let n = tx
                    .quality_nc(tenant, nc, false)
                    .await?
                    .ok_or_else(AuthError::unavailable)?;
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("quality_nc_opened", nc)
                        .versions(None, 1)
                        .after("numero_nc", n.number)
                        .after("prazo_correcao", due.to_string()),
                )
                .await?;
                return Ok((
                    format!(
                        "Não conformidade {:04} aberta. O responsável anexa a evidência da correção e informa a correção até {}.",
                        n.number,
                        show_date(&n.due_date)
                    ),
                    nc,
                    Some(work),
                ));
            }
            let nc = id(&command.target_id)?;
            let n = tx
                .quality_nc(tenant, nc, true)
                .await?
                .filter(|n| n.work_id == work)
                .ok_or_else(unavailable_item)?;
            if n.version != command.expected_version {
                return Err(version_conflict());
            }
            let state_now = NcState::parse(&n.state).ok_or_else(AuthError::unavailable)?;
            if state_now == NcState::Closed {
                return Err(state(
                    "Esta não conformidade está encerrada e é definitiva. Nada foi gravado.",
                ));
            }
            let evidence = tx.quality_nc_evidence(tenant, nc).await?;
            // Quem anexou e quem enviou o arquivo da correção (revisão 029, I5).
            let authors: Vec<Uuid> = evidence
                .iter()
                .filter(|e| e.cycle == n.cycle && e.kind == "correction")
                .flat_map(|e| [e.created_by, e.uploaded_by])
                .collect();
            let next = n.version + 1;
            let (message, draft) = match rest {
                "reassign" => {
                    if !review {
                        return Err(review_denied());
                    }
                    if state_now != NcState::Open {
                        return Err(state(
                            "O responsável é trocado só com a não conformidade aberta. Com a correção informada, encerre ou devolva; a devolução reabre e permite a troca. Nada foi gravado.",
                        ));
                    }
                    let holders =
                        access::scope_holders(tx, tenant, work, AccessAction::RecordExecution, now)
                            .await?;
                    let to = f
                        .id("responsible", "o novo responsável")?
                        .filter(|p| holders.contains(p) && *p != n.responsible_id)
                        .ok_or_else(|| input("Escolha o novo responsável entre as pessoas com Registrar execução vigente nesta obra, diferente do atual."))?;
                    let reason = f.text("reason", "Motivo da troca", rules::REASON, false)?;
                    done(
                        tx.quality_nc_update(
                            tenant,
                            nc,
                            n.version,
                            NcStep::Reassign {
                                to,
                                reason: &reason,
                            },
                            actor.id,
                        )
                        .await?,
                    )?;
                    (
                        "Responsável trocado. A nova pessoa anexa a evidência da correção e informa a correção no prazo que já valia. A troca e o motivo ficam no histórico.".to_owned(),
                        audit("quality_nc_reassigned", nc)
                            .before("responsavel", n.responsible_id.to_string())
                            .after("responsavel", to.to_string())
                            .after("ciclo", n.cycle)
                            .reason(&reason)
                            .after("motivo_qualidade", reason.clone()),
                    )
                }
                "evidence" => {
                    if state_now != NcState::Open {
                        return Err(state(
                            "Evidência entra só na não conformidade aberta. Com a correção informada, quem confere encerra ou devolve. Nada foi gravado.",
                        ));
                    }
                    let kind = if actor.id == n.responsible_id && record {
                        "correction"
                    } else if review {
                        "finding"
                    } else {
                        return Err(record_denied());
                    };
                    if evidence
                        .iter()
                        .filter(|e| e.cycle == n.cycle && e.kind == kind)
                        .count()
                        >= rules::MAX_EVIDENCE
                    {
                        return Err(rule(QualityError::TooManyEvidence));
                    }
                    let caption =
                        f.text("caption", "Descrição da evidência", rules::CAPTION, false)?;
                    let document = f.id("document", "o arquivo")?;
                    let doc = tx
                        .quality_documents(tenant, &[work])
                        .await?
                        .into_iter()
                        .find(|d| Some(d.id) == document)
                        .ok_or_else(|| {
                            input("Escolha um arquivo PNG, JPEG ou PDF ativo desta obra.")
                        })?;
                    if evidence
                        .iter()
                        .any(|e| e.document_version_id == doc.version_id || e.sha256 == doc.sha256)
                    {
                        return Err(err(
                            AuthErrorKind::Conflict,
                            "quality_evidence_repeated",
                            format!("{} Nada foi gravado.", QualityError::EvidenceRepeated),
                        ));
                    }
                    done(
                        tx.quality_nc_update(tenant, nc, n.version, NcStep::Touch, actor.id)
                            .await?,
                    )?;
                    done(
                        tx.quality_nc_evidence_insert(
                            tenant,
                            Uuid::new_v4(),
                            nc,
                            kind,
                            &doc,
                            &caption,
                            actor.id,
                        )
                        .await?,
                    )?;
                    (
                        if kind == "correction" {
                            "Evidência da correção anexada. Informe a correção quando estiver concluída.".to_owned()
                        } else {
                            "Evidência da constatação anexada.".to_owned()
                        },
                        audit("quality_nc_evidence_added", nc)
                            .after("tipo_evidencia", kind)
                            .after("ciclo", n.cycle)
                            .after("hash", hex(&doc.sha256)),
                    )
                }
                "correct" => {
                    if actor.id != n.responsible_id || !record {
                        return Err(record_denied());
                    }
                    if state_now != NcState::Open {
                        return Err(state(
                            "A correção já foi informada e aguarda quem confere. Nada foi gravado.",
                        ));
                    }
                    if authors.is_empty() {
                        return Err(rule(QualityError::NoEvidence));
                    }
                    let text =
                        f.text("correction", "Correção executada", rules::CORRECTION, true)?;
                    done(
                        tx.quality_nc_update(
                            tenant,
                            nc,
                            n.version,
                            NcStep::Correct(&text),
                            actor.id,
                        )
                        .await?,
                    )?;
                    (
                        "Correção informada. Quem tem Conferir medição na obra, e não participou da correção, encerra ou devolve.".to_owned(),
                        audit("quality_nc_correction_informed", nc).after("ciclo", n.cycle),
                    )
                }
                "return" => {
                    if !review {
                        return Err(review_denied());
                    }
                    if state_now != NcState::CorrectionInformed {
                        return Err(state(
                            "Só a correção informada pode ser devolvida. Atualize a tela. Nada foi gravado.",
                        ));
                    }
                    let reason = f.text("reason", "Motivo da devolução", rules::REASON, false)?;
                    let due = CivilDate::from_str(f.get("due").trim())
                        .map_err(|_| rule(QualityError::Due(rules::MAX_DUE_DAYS)))?;
                    rules::due(due, today).map_err(rule)?;
                    let due = due.to_string();
                    done(
                        tx.quality_nc_update(
                            tenant,
                            nc,
                            n.version,
                            NcStep::Return {
                                reason: &reason,
                                due: &due,
                            },
                            actor.id,
                        )
                        .await?,
                    )?;
                    (
                        format!(
                            "Correção devolvida. A não conformidade voltou a ficar aberta, no ciclo {}, com prazo até {}.",
                            n.cycle + 1,
                            show_date(&due)
                        ),
                        audit("quality_nc_returned", nc)
                            .after("ciclo", n.cycle)
                            .after("prazo_correcao", due.clone())
                            .reason(&reason)
                            .after("motivo_qualidade", reason.clone()),
                    )
                }
                "close" => {
                    if !review {
                        return Err(review_denied());
                    }
                    if state_now != NcState::CorrectionInformed {
                        return Err(state(
                            "Só a não conformidade com correção informada pode ser encerrada. Atualize a tela. Nada foi gravado.",
                        ));
                    }
                    rules::closing(&Closing {
                        acceptor: actor.id,
                        responsible: n.responsible_id,
                        corrector: n.corrected_by,
                        evidence_authors: &authors,
                    })
                    .map_err(rule)?;
                    let note = f.text("note", "Registro do aceite", rules::REASON, false)?;
                    done(
                        tx.quality_nc_update(tenant, nc, n.version, NcStep::Close(&note), actor.id)
                            .await?,
                    )?;
                    (
                        format!(
                            "Não conformidade {:04} encerrada com aceite. Ela é definitiva.",
                            n.number
                        ),
                        audit("quality_nc_closed", nc)
                            .after("ciclo", n.cycle)
                            .after("evidencias_correcao", authors.len()),
                    )
                }
                _ => {
                    return Err(invalid(
                        "Escolha uma ação oferecida na tela. Atualize a página.",
                    ));
                }
            };
            protection::record(tx, tenant, actor.id, draft.versions(Some(n.version), next)).await?;
            return Ok((message, nc, Some(work)));
        }
        // Advertências.
        if command.action == "warning_create" {
            let contract = f
                .id("contract", "o contrato")?
                .ok_or_else(|| input("Escolha o contrato da advertência."))?;
            let warnable = tx
                .quality_contracts(tenant, work)
                .await?
                .into_iter()
                .any(|c| c.id == contract && c.warnable);
            if !warnable {
                return Err(input(
                    "Advertência só em contrato formalizado desta obra em que a empresa é contratante. Escolha o contrato na lista.",
                ));
            }
            if !is_manager(tx, tenant, actor.id, contract).await? {
                return Err(manager_denied());
            }
            let subject = f.text("subject", "Assunto", rules::SUBJECT, false)?;
            let facts = f.text("facts", "Fatos", rules::FACTS, true)?;
            let warning = Uuid::new_v4();
            done(
                tx.quality_warning_insert(tenant, warning, work, contract, actor.id)
                    .await?,
            )?;
            let content = WarningContent {
                subject: &subject,
                facts: &facts,
                ..WarningContent::default()
            };
            done(
                tx.quality_revision_insert(
                    tenant,
                    Uuid::new_v4(),
                    warning,
                    1,
                    None,
                    &content,
                    actor.id,
                )
                .await?,
            )?;
            let w = tx
                .quality_warning(tenant, warning, false)
                .await?
                .ok_or_else(AuthError::unavailable)?;
            // Preparação fica fora do histórico de quem só consulta o contrato.
            protection::record(
                tx,
                tenant,
                actor.id,
                AuditDraft::new("quality_warning_created", WARNING, Some(warning))
                    .versions(None, 1)
                    .after("numero_advertencia", w.number)
                    .after("regras", rules::RULESET),
            )
            .await?;
            return Ok((
                format!(
                    "{} preparada em rascunho. Escolha o destinatário e os anexos; outro gestor do contrato emite.",
                    warning_title(&w)
                ),
                warning,
                None,
            ));
        }
        let warning = id(&command.target_id)?;
        // O banco esconde a advertência de quem não consulta o contrato.
        let w = tx
            .quality_warning(tenant, warning, true)
            .await?
            .filter(|w| w.work_id == work)
            .ok_or_else(unavailable_item)?;
        if w.version != command.expected_version {
            return Err(version_conflict());
        }
        let revisions = tx.quality_revisions(tenant, warning).await?;
        if command.action == "warning_respond" {
            let r = revisions
                .iter()
                .rfind(|r| r.state == "issued" && r.recipient_id == Some(actor.id))
                .ok_or_else(|| forbidden("quality_recipient_denied", "Responde só o destinatário de revisão emitida desta advertência. Nada foi gravado."))?;
            if !tx.quality_recipient_self(tenant, w.contract_id).await? {
                return Err(forbidden(
                    "quality_recipient_denied",
                    "Seu vínculo de Fornecedor neste contrato não está vigente. Peça ao administrador da empresa que o renove. Nada foi gravado.",
                ));
            }
            let body = f.text("body", "Resposta", rules::RESPONSE, true)?;
            if tx.quality_responses(tenant, warning).await?.len() >= rules::MAX_RESPONSES as usize {
                return Err(state(
                    "Esta advertência chegou ao limite de 50 respostas. Trate o assunto com o gestor do contrato. Nada foi gravado.",
                ));
            }
            done(
                tx.quality_response_insert(tenant, Uuid::new_v4(), warning, r.id, &body, actor.id)
                    .await?,
            )?;
            protection::record(
                tx,
                tenant,
                actor.id,
                AuditDraft::new("quality_warning_responded", WARNING, Some(warning))
                    .scope(Some(w.contract_id))
                    .after("revisao_advertencia", r.number),
            )
            .await?;
            return Ok((
                "Resposta registrada. O gestor do contrato vê a resposta na ficha da advertência."
                    .into(),
                warning,
                Some(w.contract_id),
            ));
        }
        if !is_manager(tx, tenant, actor.id, w.contract_id).await? {
            return Err(manager_denied());
        }
        let last = revisions
            .last()
            .cloned()
            .ok_or_else(AuthError::unavailable)?;
        let draft_only = || {
            if last.state == "draft" {
                Ok(())
            } else {
                Err(state(
                    "A revisão emitida é definitiva. Para alterar, abra nova revisão com motivo; a anterior e seus comprovantes ficam preservados. Nada foi gravado.",
                ))
            }
        };
        let audit = |name: &'static str| {
            AuditDraft::new(name, WARNING, Some(warning)).after("revisao_advertencia", last.number)
        };
        let (message, draft, scope, next_number) = match command.action.as_str() {
            "warning_save" => {
                draft_only()?;
                let subject = f.text("subject", "Assunto", rules::SUBJECT, false)?;
                let facts = f.text("facts", "Fatos", rules::FACTS, true)?;
                let refs = Refs::load(tx, tenant, actor.id, work).await?;
                let earlier = |pick: fn(&StoredWarningRevision) -> Option<Uuid>, v: Uuid| {
                    revisions
                        .iter()
                        .any(|r| r.id != last.id && pick(r) == Some(v))
                };
                let code = refs
                    .contracts
                    .iter()
                    .find(|c| c.id == w.contract_id)
                    .map(|c| c.code.clone());
                let service = f.id("service", "o serviço")?;
                if let Some(s) = service
                    && !refs
                        .service_choices(code.as_deref())
                        .iter()
                        .any(|c| c.value == s.to_string())
                    && !earlier(|r| r.service_id, s)
                {
                    return Err(input(
                        "Escolha um serviço com preço deste contrato na obra.",
                    ));
                }
                let project = f.id("project", "o projeto")?;
                if let Some(p) = project
                    && !refs.projects.iter().any(|x| x.0 == p)
                    && !earlier(|r| r.project_id, p)
                {
                    return Err(input("Escolha um projeto que você consulta."));
                }
                let diary = f.id("diary", "a folha do diário")?;
                if diary.is_some_and(|d| !refs.diaries.iter().any(|x| x.0 == d)) {
                    return Err(input("Escolha uma folha do diário desta obra."));
                }
                let nc = f.id("nc", "a não conformidade")?;
                if let Some(n) = nc
                    && !tx
                        .quality_ncs(tenant, work)
                        .await?
                        .iter()
                        .any(|x| x.id == n)
                {
                    return Err(input("Escolha uma não conformidade desta obra."));
                }
                let recipient = f.id("recipient", "o destinatário")?;
                if let Some(p) = recipient
                    && !tx
                        .quality_recipients(tenant, w.contract_id)
                        .await?
                        .iter()
                        .any(|x| x.0 == p)
                    && !earlier(|r| r.recipient_id, p)
                {
                    return Err(input(
                        "Escolha o destinatário entre as pessoas com vínculo vigente de Fornecedor neste contrato.",
                    ));
                }
                let content = WarningContent {
                    subject: &subject,
                    facts: &facts,
                    service_id: service,
                    project_id: project,
                    diary_id: diary,
                    nc_id: nc,
                    recipient_id: recipient,
                };
                done(
                    tx.quality_revision_save(tenant, last.id, last.version, &content, actor.id)
                        .await?,
                )?;
                (
                    "Rascunho gravado. Nada foi enviado; outro gestor do contrato emite."
                        .to_owned(),
                    audit("quality_warning_saved"),
                    None,
                    None,
                )
            }
            "warning_attach" => {
                draft_only()?;
                let attachments = tx.quality_attachments(tenant, last.id).await?;
                if attachments.len() >= rules::MAX_ATTACHMENTS {
                    return Err(rule(QualityError::TooManyAttachments));
                }
                let caption = f.text("caption", "Descrição do anexo", rules::CAPTION, false)?;
                let document = f.id("document", "o arquivo")?;
                let doc = tx
                    .quality_documents(tenant, &[w.work_id])
                    .await?
                    .into_iter()
                    .find(|d| Some(d.id) == document)
                    .ok_or_else(|| {
                        input("Escolha um arquivo PNG, JPEG ou PDF ativo desta obra.")
                    })?;
                let position = attachments.iter().map(|a| a.position).max().unwrap_or(0) + 1;
                done(
                    tx.quality_revision_touch(tenant, last.id, last.version, actor.id)
                        .await?,
                )?;
                done(
                    tx.quality_attachment_insert(
                        tenant,
                        Uuid::new_v4(),
                        last.id,
                        position,
                        &doc,
                        &caption,
                        actor.id,
                    )
                    .await?,
                )?;
                (
                    "Anexo incluído no rascunho.".to_owned(),
                    audit("quality_warning_attachment_added").after("hash", hex(&doc.sha256)),
                    None,
                    None,
                )
            }
            "warning_detach" => {
                draft_only()?;
                let attachment = f
                    .id("attachment", "o anexo")?
                    .ok_or_else(|| input("Escolha o anexo na lista do rascunho."))?;
                if !tx
                    .quality_attachments(tenant, last.id)
                    .await?
                    .iter()
                    .any(|a| a.id == attachment)
                {
                    return Err(input("Este anexo não está no rascunho. Atualize a tela."));
                }
                done(
                    tx.quality_revision_touch(tenant, last.id, last.version, actor.id)
                        .await?,
                )?;
                done(
                    tx.quality_attachment_delete(tenant, last.id, attachment)
                        .await?,
                )?;
                ("Anexo retirado do rascunho. O arquivo continua nos documentos e nas revisões emitidas.".to_owned(), audit("quality_warning_attachment_removed"), None, None)
            }
            "warning_issue" => {
                draft_only()?;
                if last.editors.contains(&actor.id) || last.created_by == actor.id {
                    return Err(forbidden(
                        "quality_segregation",
                        "Quem escreveu esta revisão não a emite. Outro gestor ativo do contrato confere e emite. Nada foi gravado.",
                    ));
                }
                let recipient = last
                    .recipient_id
                    .ok_or_else(|| state("Escolha o destinatário e grave o rascunho antes de emitir. Nada foi gravado."))?;
                if !tx
                    .quality_recipients(tenant, w.contract_id)
                    .await?
                    .iter()
                    .any(|x| x.0 == recipient)
                {
                    return Err(state(
                        "O destinatário escolhido não tem mais vínculo vigente de Fornecedor neste contrato. Escolha outro destinatário no rascunho ou peça ao administrador que renove o vínculo. Nada foi gravado.",
                    ));
                }
                done(
                    tx.quality_revision_issue(tenant, last.id, last.version, actor.id)
                        .await?,
                )?;
                let issued = tx
                    .quality_revisions(tenant, warning)
                    .await?
                    .into_iter()
                    .find(|r| r.id == last.id)
                    .ok_or_else(AuthError::unavailable)?;
                self.quality_send(tx, tenant, &w, &issued, actor.id).await?;
                (
                    format!(
                        "Revisão {} emitida e enviada à caixa de avisos do destinatário; depois da entrega, sai uma cópia por e-mail sem o conteúdo. A entrega aparece na ficha; se falhar, a ficha mostra Falha de comunicação e permite enviar de novo.",
                        last.number
                    ),
                    audit("quality_warning_issued").after("hash_conteudo", digest(&issued)),
                    Some(w.contract_id),
                    None,
                )
            }
            "warning_resend" => {
                if last.state != "issued" {
                    return Err(state(
                        "Esta advertência tem revisão em rascunho; envia-se só a revisão emitida mais recente, depois de falha da tentativa anterior. Nada foi gravado.",
                    ));
                }
                let sends = tx.quality_sends(tenant, warning).await?;
                let previous = sends
                    .iter()
                    .filter(|s| s.revision_id == last.id)
                    .max_by_key(|s| s.attempt);
                if !previous.is_some_and(|s| s.status == "failed") {
                    return Err(state(
                        "Nova tentativa só depois de falha de comunicação da tentativa anterior. Confira a situação do envio na ficha. Nada foi gravado.",
                    ));
                }
                if previous.is_some_and(|s| s.attempt >= rules::MAX_ATTEMPTS) {
                    return Err(err(
                        AuthErrorKind::Conflict,
                        "quality_state",
                        format!("{ATTEMPTS_EXHAUSTED} Nada foi gravado."),
                    ));
                }
                if !tx
                    .quality_recipients(tenant, w.contract_id)
                    .await?
                    .iter()
                    .any(|x| Some(x.0) == last.recipient_id)
                {
                    return Err(state(
                        "O destinatário não tem mais vínculo vigente de Fornecedor neste contrato. Abra nova revisão com outro destinatário ou peça ao administrador que renove o vínculo. Nada foi gravado.",
                    ));
                }
                self.quality_send(tx, tenant, &w, &last, actor.id).await?;
                (
                    "Nova tentativa de envio registrada. A tentativa com falha continua na ficha."
                        .to_owned(),
                    audit("quality_warning_resent").after("hash_conteudo", digest(&last)),
                    Some(w.contract_id),
                    None,
                )
            }
            "warning_revise" => {
                if last.state != "issued" {
                    return Err(state(
                        "Já existe revisão em rascunho nesta advertência. Continue nela. Nada foi gravado.",
                    ));
                }
                if last.number >= rules::MAX_REVISIONS {
                    return Err(state(
                        "Esta advertência chegou ao limite de 99 revisões. Prepare nova advertência. Nada foi gravado.",
                    ));
                }
                let reason = f.text("reason", "Motivo da nova revisão", rules::REASON, false)?;
                let next = last.number + 1;
                let content = WarningContent {
                    subject: &last.subject,
                    facts: &last.facts,
                    service_id: last.service_id,
                    project_id: last.project_id,
                    diary_id: last.diary_id,
                    nc_id: last.nc_id,
                    recipient_id: last.recipient_id,
                };
                done(
                    tx.quality_warning_touch(tenant, warning, w.version, Some(next), actor.id)
                        .await?,
                )?;
                let revision = Uuid::new_v4();
                done(
                    tx.quality_revision_insert(
                        tenant,
                        revision,
                        warning,
                        next,
                        Some(&reason),
                        &content,
                        actor.id,
                    )
                    .await?,
                )?;
                done(
                    tx.quality_attachments_copy(tenant, last.id, revision, actor.id)
                        .await?,
                )?;
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    AuditDraft::new("quality_warning_revised", WARNING, Some(warning))
                        .after("revisao_advertencia", next)
                        .versions(Some(w.version), w.version + 1)
                        .reason(&reason)
                        .after("motivo_qualidade", reason.clone()),
                )
                .await?;
                return Ok((
                    format!(
                        "Revisão {next} aberta em rascunho com o conteúdo e os anexos da revisão {}. A revisão {} e seus envios continuam como estão.",
                        last.number, last.number
                    ),
                    warning,
                    None,
                ));
            }
            _ => {
                return Err(invalid(
                    "Escolha uma ação oferecida na tela. Atualize a página.",
                ));
            }
        };
        done(
            tx.quality_warning_touch(tenant, warning, w.version, next_number, actor.id)
                .await?,
        )?;
        protection::record(
            tx,
            tenant,
            actor.id,
            draft.scope(scope).versions(Some(w.version), w.version + 1),
        )
        .await?;
        Ok((message, warning, scope))
    }

    /// Tentativa de envio: mensagem da fila deduplicada pela tentativa, comprovante e cópia
    /// por e-mail retida até a entrega do aviso (revisão 029, I1), uma por tentativa.
    async fn quality_send(
        &self,
        tx: &mut AuthTransaction,
        tenant: Uuid,
        w: &StoredWarning,
        revision: &StoredWarningRevision,
        actor: Uuid,
    ) -> Result<(), AuthError> {
        let send = Uuid::new_v4();
        let outbox = Uuid::new_v4();
        done(tx.quality_outbox_insert(tenant, outbox, send, None).await?)?;
        done(
            tx.quality_send_insert(tenant, send, w.id, revision, outbox, actor)
                .await?,
        )?;
        let email = revision
            .recipient_email
            .clone()
            .ok_or_else(AuthError::unavailable)?;
        let organization = tx
            .org_get(tenant, false)
            .await?
            .map(|o| o.name)
            .ok_or_else(AuthError::unavailable)?;
        let code = tx
            .quality_contracts(tenant, w.work_id)
            .await?
            .into_iter()
            .find(|c| c.id == w.contract_id)
            .map(|c| c.code)
            .ok_or_else(AuthError::unavailable)?;
        let (subject, body) =
            crate::jobs::quality_notice_text(&organization, &code, w.number, revision.number);
        let mail = Uuid::new_v4();
        let sealed = self.seal_notice_mail(mail, &email, &subject, &body)?;
        tx.enqueue_source_mail(mail, tenant, outbox, &sealed)
            .await?;
        Ok(())
    }

    /// Arquivo de evidência ou anexo, para quem vê a NC ou a revisão. Imagens saem sem
    /// metadados de localização; PDF sai como guardado.
    pub async fn quality_file(
        &self,
        token: &str,
        files: &DocumentFiles,
        target: QualityFileTarget,
    ) -> Result<SheetExportFile, AuthError> {
        self.limit("quality-file", token, 60, 60).await?;
        let (mut tx, actor) = self.organization_transaction(token).await?;
        let selection = tx.org_selection(actor.session).await?;
        let tenant = selection.tenant_id.ok_or_else(unavailable_item)?;
        tx.org_set_tenant(tenant).await?;
        tx.org_member(tenant, actor.id)
            .await?
            .filter(|m| m.effective)
            .ok_or_else(denied)?;
        let file = match target {
            QualityFileTarget::Evidence { nc, evidence } => {
                let n = tx
                    .quality_nc(tenant, nc, false)
                    .await?
                    .ok_or_else(unavailable_item)?;
                let now = tx.now().await?;
                if !access::permitted(
                    &mut tx,
                    tenant,
                    actor.id,
                    n.work_id,
                    AccessAction::View,
                    now,
                )
                .await?
                {
                    return Err(unavailable_item());
                }
                tx.quality_evidence_file(tenant, nc, evidence).await?
            }
            QualityFileTarget::Attachment {
                warning,
                attachment,
            } => {
                tx.quality_attachment_file(tenant, warning, attachment)
                    .await?
            }
        }
        .ok_or_else(unavailable_item)?;
        tx.commit().await?;
        let (Some(key), Some(sha)) = (&file.storage_key, &file.sha256) else {
            return Err(err(
                AuthErrorKind::Unavailable,
                "quality_file_unreadable",
                "Este PDF ainda não tem a cópia segura de entrega e não foi entregue. Envie uma nova versão do arquivo em Documentos.",
            ));
        };
        let bytes = files.store.read(key, sha).await.map_err(|e| match e {
            StoreError::Integrity => err(
                AuthErrorKind::Unavailable,
                "document_integrity",
                "O arquivo guardado não confere com o registro e não foi entregue. Avise o administrador da empresa.",
            ),
            _ => err(
                AuthErrorKind::Unavailable,
                "document_storage_unavailable",
                "O armazenamento de arquivos não está disponível agora. Tente novamente mais tarde.",
            ),
        })?;
        let (bytes, media_type, ext): (Vec<u8>, &'static str, &str) = match file.media_type.as_str()
        {
            "image/png" | "image/jpeg" => {
                let clean = rules::without_location(&bytes).ok_or_else(|| {
                    err(
                        AuthErrorKind::Unavailable,
                        "quality_file_unreadable",
                        "Esta imagem não pôde ser preparada sem os dados de localização e não foi entregue. Envie uma nova versão do arquivo em Documentos.",
                    )
                })?;
                if file.media_type == "image/png" {
                    (clean, "image/png", "png")
                } else {
                    (clean, "image/jpeg", "jpg")
                }
            }
            _ => (bytes, "application/pdf", "pdf"),
        };
        Ok(SheetExportFile {
            file_name: format!(
                "qualidade-{}.{ext}",
                hex(sha).chars().take(12).collect::<String>()
            ),
            media_type,
            bytes,
        })
    }
}

/// Arquivo pedido: evidência de NC ou anexo de advertência.
#[derive(Clone, Copy, Debug)]
pub enum QualityFileTarget {
    Evidence { nc: Uuid, evidence: Uuid },
    Attachment { warning: Uuid, attachment: Uuid },
}

#[cfg(test)]
mod tests {
    #[test]
    fn messages_have_consequence_and_no_internals() {
        for m in [super::VERSION_CONFLICT, super::NO_SANCTION] {
            assert!(!m.contains('\u{2014}') && !m.contains('\u{2013}'), "{m}");
            assert!(!m.contains("banco") && !m.contains("tabela"), "{m}");
        }
        let e = super::refused();
        assert_eq!(e.code(), "quality_refused");
        assert!(e.message().contains("Nada foi gravado"));
    }
}
