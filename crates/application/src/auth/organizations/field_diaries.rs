//! Diário de obra, fotos e registros de campo (issue 28; OP16 adaptada; decisão 0026,
//! pendente de confirmação).
//!
//! - a folha pertence a uma obra; quem vê: Consultar na obra (sem passe do administrador:
//!   o banco também esconde a folha de quem não tem o vínculo); obra inexistente, de outra
//!   empresa ou fora do acesso recebe a mesma resposta;
//! - escrever, enviar, anexar e retirar fotos e abrir revisão: Registrar execução na obra;
//!   confirmar: Conferir medição na obra, sem ter escrito, aberto ou enviado a revisão;
//!   devolver ao rascunho: quem registra ou confere, com motivo;
//! - confirmada é definitiva; mudança seguinte abre nova revisão com motivo e o conteúdo
//!   anterior copiado; a consulta "como estava em" mostra a revisão confirmada vigente no
//!   instante, e o relatório cita a revisão e o resumo SHA-256 do conteúdo;
//! - a coordenada da foto é lida pelo servidor do arquivo guardado (resumo conferido); sem
//!   coordenada no arquivo, nada é preenchido. O relatório não leva coordenadas.
use super::*;
use crate::files::{DocumentFiles, StoreError};
use canteiro_contracts::field_diary::*;
use canteiro_contracts::parties::Choice;
use canteiro_domain::CivilDate;
use canteiro_domain::access::AccessAction;
use canteiro_domain::documents::hex;
use canteiro_domain::field_diary::{
    self as rules, CoordinateSource, DiaryError, FileCoordinate, Site, State, Weather,
};
use canteiro_persistence::catalogs::Saved;
use canteiro_persistence::field_diaries::*;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::str::FromStr;

const ENTITY: &str = "field_diary";

fn err(kind: AuthErrorKind, code: &'static str, message: impl Into<String>) -> AuthError {
    AuthError::new(kind, code, message.into())
}
fn unavailable_work() -> AuthError {
    err(
        AuthErrorKind::Forbidden,
        "field_diary_unavailable",
        "Obra não encontrada ou fora do seu acesso. Atualize a lista; se precisar dela, peça ao administrador da empresa o acesso Consultar na obra.",
    )
}
fn unavailable_diary() -> AuthError {
    err(
        AuthErrorKind::Forbidden,
        "field_diary_unavailable",
        "Folha do diário não encontrada nesta obra. Atualize a lista de dias da obra.",
    )
}
fn record_denied() -> AuthError {
    err(
        AuthErrorKind::Forbidden,
        "field_diary_record_denied",
        "Sua conta não registra o diário desta obra. Escrever, enviar e anexar fotos exige o ato Registrar execução na obra; peça o vínculo ao administrador da empresa. Nada foi gravado.",
    )
}
fn review_denied() -> AuthError {
    err(
        AuthErrorKind::Forbidden,
        "field_diary_review_denied",
        "Sua conta não confere o diário desta obra. A confirmação exige o ato Conferir medição na obra, de um Fiscal ou Responsável técnico. Nada foi gravado.",
    )
}
fn key_required() -> AuthError {
    err(
        AuthErrorKind::InvalidInput,
        "operation_key_required",
        "Atualize a página para gerar a identificação da operação e envie de novo. Nada foi gravado.",
    )
}
/// Revisão 028, B1: na recusa, a tela recarrega só a folha e mantém o formulário; o
/// conteúdo gravado por outra pessoa aparece à parte. Fora do rascunho não há formulário.
pub(crate) const VERSION_CONFLICT: &str = "A folha do diário foi alterada por outra pessoa depois que você abriu a tela. Nada foi gravado. Enquanto a revisão estiver em rascunho, o que você digitou continua no formulário e o conteúdo gravado agora aparece à parte, em Gravado agora na folha: compare e grave de novo para substituir.";
fn version_conflict() -> AuthError {
    err(
        AuthErrorKind::Conflict,
        "version_conflict",
        VERSION_CONFLICT,
    )
}
/// Revisão 028-fix, m-A: nos comandos sem formulário de conteúdo (enviar, devolver,
/// confirmar, abrir revisão, fotos), a recusa por versão não promete texto mantido.
pub(crate) const ACTION_CONFLICT: &str = "A folha do diário foi alterada por outra pessoa depois que você abriu a tela. Nada foi gravado. A tela mostra agora a situação atual da folha: confira e, se a ação continuar disponível, faça de novo.";
fn action_conflict(command: &DiaryCommand, e: AuthError) -> AuthError {
    if e.code() == "version_conflict" && !matches!(command, DiaryCommand::Save { .. }) {
        err(AuthErrorKind::Conflict, "version_conflict", ACTION_CONFLICT)
    } else {
        e
    }
}
fn state(message: &'static str) -> AuthError {
    err(AuthErrorKind::Conflict, "field_diary_state", message)
}
fn input(message: impl Into<String>) -> AuthError {
    err(
        AuthErrorKind::InvalidInput,
        "invalid_input",
        format!("{} Nada foi gravado.", message.into()),
    )
}
fn rule(e: DiaryError) -> AuthError {
    input(e.to_string())
}
fn refused() -> AuthError {
    err(
        AuthErrorKind::Conflict,
        "field_diary_refused",
        "A mudança do diário não foi aceita porque a situação, o vínculo ou o conteúdo mudou agora. Atualize a tela e confira. Nada foi gravado.",
    )
}
/// Issue 30: serviço em frente paralisada no dia da folha.
fn paused_error(p: &PausedService) -> AuthError {
    AuthError::new(
        AuthErrorKind::Conflict,
        "field_diary_service_paused",
        format!(
            "Este serviço está em frente paralisada neste dia: contrato {}, paralisação nº {}, desde {}. A execução no escopo parado não é registrada no diário. Retire o serviço deste dia; quem gere o contrato registra o fato como ocorrência de execução irregular na paralisação. O que você digitou continua na tela. Nada foi gravado.",
            p.contract_code,
            p.pause_number,
            show_date(&p.start_on)
        ),
    )
}
fn photo_unavailable() -> AuthError {
    err(
        AuthErrorKind::InvalidInput,
        "field_diary_photo_unavailable",
        "Foto não encontrada nesta obra. Envie a imagem pela própria tela do diário, na categoria Fotografia desta obra, e escolha-a na lista. Nada foi gravado.",
    )
}
fn storage_unavailable() -> AuthError {
    err(
        AuthErrorKind::Unavailable,
        "document_storage_unavailable",
        "O armazenamento de arquivos não está disponível agora. Nada foi registrado; tente novamente mais tarde.",
    )
}
fn integrity_failed() -> AuthError {
    err(
        AuthErrorKind::Unavailable,
        "document_integrity",
        "O arquivo guardado da foto não confere com o registro. A foto não foi anexada e o fato ficou no histórico; avise o administrador da empresa. Nada foi gravado no diário.",
    )
}
/// Revisão 028, I2: a mesma imagem (resumo SHA-256) já está na revisão, por outro
/// documento; por exemplo, o reenvio depois de a resposta se perder.
fn same_content() -> AuthError {
    err(
        AuthErrorKind::Conflict,
        "field_diary_photo_same_content",
        "Esta imagem já está nesta revisão do diário, anexada por outro envio com o mesmo conteúdo. Confira a lista de fotos: se o envio anterior pareceu falhar, ele foi concluído. Nada foi repetido.",
    )
}
/// Coordenada lida do arquivo só para quem registra ou confere o diário da obra (revisão
/// 028, I3; mesma regra dos e-mails).
const COORDINATE_HIDDEN: &str = "Coordenada visível só para quem registra ou confere o diário desta obra. Em Documentos, quem só consulta recebe esta imagem sem os dados de localização";
fn done(result: Saved) -> Result<(), AuthError> {
    match result {
        Saved::Done => Ok(()),
        Saved::Stale => Err(version_conflict()),
        Saved::Duplicate => Err(err(
            AuthErrorKind::Conflict,
            "field_diary_duplicate",
            "Este registro já está na folha do diário. Atualize a tela para ver o que foi gravado. Nada foi repetido.",
        )),
        Saved::Refused => Err(refused()),
    }
}

/// Passo da revisão: a recusa própria do banco chega com o motivo dele.
fn stepped(result: (Saved, Option<String>)) -> Result<(), AuthError> {
    match result {
        (Saved::Refused, Some(reason)) => Err(err(
            AuthErrorKind::Conflict,
            "field_diary_refused",
            format!("{reason} Atualize a tela e confira. Nada foi gravado."),
        )),
        (saved, _) => done(saved),
    }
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
fn label<T: Copy>(
    value: Option<&str>,
    parse: fn(&str) -> Option<T>,
    show: fn(T) -> &'static str,
) -> String {
    value
        .and_then(parse)
        .map(show)
        .unwrap_or("Não informado")
        .to_owned()
}

/// Filtros vindos do endereço da página.
#[derive(Clone, Debug, Default)]
pub struct FieldDiaryQuery {
    pub work: Option<String>,
    pub diary: Option<String>,
    pub revision: Option<i32>,
    /// Instante local de Brasília, AAAA-MM-DDTHH:MM.
    pub at: Option<String>,
}

fn check_query(query: &FieldDiaryQuery) -> Result<Option<DateTime<Utc>>, AuthError> {
    for v in [&query.work, &query.diary].into_iter().flatten() {
        id(v)?;
    }
    if query
        .revision
        .is_some_and(|n| !(1..=rules::MAX_REVISIONS).contains(&n))
    {
        return Err(invalid("Confira o número da revisão."));
    }
    let Some(at) = &query.at else {
        return Ok(None);
    };
    let naive = chrono::NaiveDateTime::parse_from_str(at, "%Y-%m-%dT%H:%M:%S")
        .or_else(|_| chrono::NaiveDateTime::parse_from_str(at, "%Y-%m-%dT%H:%M"))
        .map_err(|_| {
            invalid("Confira o instante da consulta: data e hora, como 05/03/2026 14:30.")
        })?;
    use chrono::TimeZone;
    chrono_tz::America::Sao_Paulo
        .from_local_datetime(&naive)
        .earliest()
        .map(|v| Some(v.with_timezone(&Utc)))
        .ok_or_else(|| {
            invalid("Confira o instante da consulta: essa hora não existe no horário de Brasília.")
        })
}

/// Obras visíveis (Consultar na obra exata) e atos na obra escolhida.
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

/// Conteúdo gravado como entrada da tela.
fn content_input(r: &StoredRevision, c: &StoredContent) -> DiaryContent {
    DiaryContent {
        weather_morning: r.weather_morning.clone().unwrap_or_default(),
        weather_afternoon: r.weather_afternoon.clone().unwrap_or_default(),
        site_condition: r.site_condition.clone().unwrap_or_default(),
        notes: r.notes.clone(),
        teams: c
            .teams
            .iter()
            .map(|t| TeamInput {
                role: t.role.clone(),
                quantity: t.quantity.to_string(),
            })
            .collect(),
        services: c
            .services
            .iter()
            .map(|s| ServiceInput {
                service_id: s.service_id.to_string(),
                note: s.note.clone(),
            })
            .collect(),
        impediments: c.impediments.clone(),
        responsibles: c.responsibles.iter().map(Uuid::to_string).collect(),
    }
}

/// Nomes legíveis usados na tela e no relatório.
struct Names {
    services: BTreeMap<Uuid, String>,
    emails: BTreeMap<Uuid, String>,
    /// Quem só consulta não vê e-mails: responsáveis e autores aparecem pela função.
    masked: bool,
}
impl Names {
    fn service(&self, id: Uuid) -> String {
        self.services
            .get(&id)
            .cloned()
            .unwrap_or_else(|| "Item de contrato".into())
    }
    fn person(&self, id: Uuid) -> String {
        if self.masked {
            return "pessoa indicada pela equipe da obra".into();
        }
        self.emails
            .get(&id)
            .cloned()
            .unwrap_or_else(|| "Pessoa sem vínculo atual".into())
    }
}

fn coordinate(p: &StoredPhoto, shown: bool) -> String {
    if !shown {
        return COORDINATE_HIDDEN.into();
    }
    match (
        CoordinateSource::parse(&p.coordinate_source),
        &p.latitude,
        &p.longitude,
    ) {
        (Some(CoordinateSource::File), Some(a), Some(b)) => {
            format!("{}: {a}, {b}", CoordinateSource::File.label())
        }
        (Some(CoordinateSource::Unreadable), ..) => CoordinateSource::Unreadable.label().into(),
        _ => CoordinateSource::Absent.label().into(),
    }
}

/// Linhas legíveis do conteúdo (tela, impressão e relatório; sem coordenadas).
fn summary(r: &StoredRevision, c: &StoredContent, names: &Names) -> Vec<String> {
    let mut out = vec![
        format!(
            "Tempo: manhã {}, tarde {}.",
            label(r.weather_morning.as_deref(), Weather::parse, Weather::label),
            label(
                r.weather_afternoon.as_deref(),
                Weather::parse,
                Weather::label
            )
        ),
        format!(
            "Terreno: {}.",
            label(r.site_condition.as_deref(), Site::parse, Site::label)
        ),
    ];
    if c.teams.is_empty() {
        out.push("Equipes: nenhuma registrada.".into());
    }
    for t in &c.teams {
        out.push(format!("Equipe: {}, {} pessoa(s).", t.role, t.quantity));
    }
    for s in &c.services {
        let note = if s.note.is_empty() {
            String::new()
        } else {
            format!(" ({})", s.note)
        };
        out.push(format!(
            "Serviço executado: {}{note}.",
            names.service(s.service_id)
        ));
    }
    for i in &c.impediments {
        out.push(format!("Impedimento: {i}"));
    }
    for p in &c.responsibles {
        out.push(format!("Responsável: {}.", names.person(*p)));
    }
    if !r.notes.is_empty() {
        out.push(format!("Observações: {}", r.notes));
    }
    out
}

/// Resumo SHA-256 do conteúdo da revisão (linhas gravadas, sem identificação de quem leu).
fn content_hash(r: &StoredRevision, c: &StoredContent) -> String {
    let canonical = serde_json::json!({
        "numero": r.number,
        "tempo": [r.weather_morning, r.weather_afternoon],
        "terreno": r.site_condition,
        "observacoes": r.notes,
        "motivo": r.reason,
        "equipes": c.teams.iter().map(|t| (t.role.as_str(), t.quantity)).collect::<Vec<_>>(),
        "servicos": c.services.iter().map(|s| (s.service_id.to_string(), s.note.as_str())).collect::<Vec<_>>(),
        "impedimentos": c.impediments,
        "responsaveis": c.responsibles.iter().map(Uuid::to_string).collect::<Vec<_>>(),
        "fotos": c.photos.iter().map(|p| (hex(&p.sha256), p.caption.as_str(), p.place.as_str(), p.taken_time.clone(), p.service_id.map(|s| s.to_string()), p.coordinate_source.as_str(), p.latitude.clone(), p.longitude.clone())).collect::<Vec<_>>(),
    });
    hex(&Sha256::digest(canonical.to_string().as_bytes()))
}

/// Quem abriu, enviou e confirmou. Quem só consulta a obra vê a função, não o e-mail
/// (mesma regra do histórico).
fn trail(r: &StoredRevision, names: &Names, emails: bool) -> Vec<String> {
    let who = |id: Uuid, role: &str| {
        if emails {
            names.person(id)
        } else {
            role.to_owned()
        }
    };
    let mut out = vec![format!(
        "Revisão {} aberta por {} em {}.",
        r.number,
        who(r.created_by, "quem registra o diário"),
        brasilia(r.created_at)
    )];
    if let (Some(by), Some(at)) = (r.submitted_by, r.submitted_at) {
        out.push(format!(
            "Enviada para conferência por {} em {}.",
            who(by, "quem registra o diário"),
            brasilia(at)
        ));
    }
    if let (Some(by), Some(at)) = (r.confirmed_by, r.confirmed_at) {
        out.push(format!(
            "Confirmada por {} em {}.",
            who(by, "quem confere o diário"),
            brasilia(at)
        ));
    }
    out
}

/// Situação da obra para o diário: início autorizado e por que não se abre folha.
async fn work_notice(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    work: Uuid,
) -> Result<Option<CivilDate>, AuthError> {
    Ok(tx
        .field_diary_start(tenant, work)
        .await?
        .and_then(|d| CivilDate::from_str(&d).ok()))
}

async fn diary_state(
    tx: &mut AuthTransaction,
    actor: &Actor,
    query: &FieldDiaryQuery,
    at: Option<DateTime<Utc>>,
) -> Result<DiaryState, AuthError> {
    let selection = tx.org_selection(actor.session).await?;
    let choices = |all: &[(&'static str, &'static str)]| {
        all.iter()
            .map(|(v, l)| Choice {
                value: (*v).into(),
                label: (*l).into(),
            })
            .collect()
    };
    let weather: Vec<(&str, &str)> = Weather::ALL
        .iter()
        .map(|w| (w.as_str(), w.label()))
        .collect();
    let sites: Vec<(&str, &str)> = Site::ALL.iter().map(|w| (w.as_str(), w.label())).collect();
    let mut state = DiaryState {
        current_user_email: actor.email.clone(),
        organization: None,
        context_version: selection.generation,
        works: vec![],
        work: None,
        weather: choices(&weather),
        sites: choices(&sites),
        ruleset: rules::RULESET.into(),
        today: String::new(),
    };
    let Some(tenant) = selection.tenant_id else {
        return Ok(state);
    };
    tx.org_set_tenant(tenant).await?;
    let Some(own) = tx
        .org_member(tenant, actor.id)
        .await?
        .filter(|m| m.effective)
    else {
        return Ok(state);
    };
    let Some(org) = tx.org_get(tenant, false).await? else {
        return Ok(state);
    };
    state.organization = Some(super::summary(&org, &own)?);
    state.today = tx.contract_today().await?;
    let works = visible_works(tx, tenant, actor.id).await?;
    state.works = works
        .iter()
        .map(|(id, name)| Choice {
            value: id.to_string(),
            label: format!("Obra: {name}"),
        })
        .collect();
    let Some(target) = &query.work else {
        return Ok(state);
    };
    let target = id(target)?;
    let (work, name) = works
        .iter()
        .find(|(w, _)| *w == target)
        .cloned()
        .ok_or_else(unavailable_work)?;
    state.work = Some(work_diary(tx, actor, tenant, work, name, query, at).await?);
    Ok(state)
}

async fn names(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    services: &[ServiceChoice],
    masked: bool,
) -> Result<Names, AuthError> {
    Ok(Names {
        masked,
        services: services
            .iter()
            .map(|s| {
                (
                    s.id,
                    format!(
                        "{} {} {}, {}",
                        s.contract_code, s.group_code, s.code, s.description
                    ),
                )
            })
            .collect(),
        emails: tx
            .inbox_members(tenant)
            .await?
            .into_iter()
            .map(|m| (m.user_id, m.email))
            .collect(),
    })
}

async fn work_diary(
    tx: &mut AuthTransaction,
    actor: &Actor,
    tenant: Uuid,
    work: Uuid,
    name: String,
    query: &FieldDiaryQuery,
    at: Option<DateTime<Utc>>,
) -> Result<WorkDiary, AuthError> {
    let now = tx.now().await?;
    let acts = access::actions_on(tx, tenant, actor.id, work, now).await?;
    let can_record = acts.contains(&AccessAction::RecordExecution);
    let can_review = acts.contains(&AccessAction::ReviewMeasurement);
    let first = work_notice(tx, tenant, work).await?;
    let notice = if first.is_none() {
        "Esta obra ainda não tem contrato Em andamento. O diário começa no dia do início autorizado pela ordem de início de um contrato da obra.".to_owned()
    } else if can_review && !can_record {
        "Você confere o diário desta obra: confirma ou devolve as revisões em conferência. Abrir folha, escrever e anexar fotos exige o ato Registrar execução na obra.".to_owned()
    } else if !can_record {
        "Você consulta o diário desta obra. Abrir folha, escrever e anexar fotos exige o ato Registrar execução na obra.".to_owned()
    } else {
        String::new()
    };
    let service_rows = tx.field_diary_service_choices(tenant, work).await?;
    let names = names(tx, tenant, &service_rows, !(can_record || can_review)).await?;
    // A lista de pessoas para indicar como responsável só vai a quem registra.
    let people = if can_record {
        access::scope_viewers(tx, tenant, work, now).await?
    } else {
        BTreeSet::new()
    };
    let diaries = tx.field_diaries(tenant, work).await?;
    let mut out = WorkDiary {
        work_id: work.to_string(),
        work_label: format!("Obra: {name}"),
        first_start: first
            .map(|d| d.as_naive_date().format("%d/%m/%Y").to_string())
            .unwrap_or_default(),
        first_start_iso: first.map(|d| d.to_string()).unwrap_or_default(),
        can_record,
        can_review,
        can_upload: acts.contains(&AccessAction::AttachDocument),
        notice,
        diaries: diaries
            .iter()
            .map(|d| DiaryRow {
                id: d.id.to_string(),
                date: d.diary_date.clone(),
                date_label: show_date(&d.diary_date),
                state_label: match (State::parse(&d.last_state), d.confirmed_number) {
                    (Some(State::Confirmed), _) => format!("Revisão {} confirmada", d.last_number),
                    (Some(s), Some(c)) => {
                        format!(
                            "Revisão {} {} (revisão {c} confirmada)",
                            d.last_number,
                            s.label().to_lowercase()
                        )
                    }
                    (Some(s), None) => s.label().to_owned(),
                    (None, _) => String::new(),
                },
            })
            .collect(),
        detail: None,
        services: service_rows
            .iter()
            .filter(|s| s.available)
            .map(|s| Choice {
                value: s.id.to_string(),
                label: names.service(s.id),
            })
            .collect(),
        people: people
            .iter()
            .map(|p| Choice {
                value: p.to_string(),
                label: names.person(*p),
            })
            .collect(),
        photos: vec![],
    };
    let Some(diary) = &query.diary else {
        return Ok(out);
    };
    let diary = id(diary)?;
    let d = diaries
        .iter()
        .find(|d| d.id == diary)
        .ok_or_else(unavailable_diary)?;
    // Issue 30: serviço de frente paralisada no dia não é oferecido.
    let paused: BTreeSet<String> = tx
        .field_diary_paused(tenant, work, d.id)
        .await?
        .into_iter()
        .map(|p| p.service_id.to_string())
        .collect();
    out.services.retain(|c| !paused.contains(&c.value));
    let revisions = tx.field_diary_revisions(tenant, d.id).await?;
    let last = revisions.last().ok_or_else(AuthError::unavailable)?;
    let mut as_of = String::new();
    let shown = if let Some(at) = at {
        let r = revisions
            .iter()
            .rfind(|r| r.confirmed_at.is_some_and(|c| c <= at))
            .ok_or_else(|| {
                invalid("Nesse instante esta folha ainda não tinha revisão confirmada. Escolha um instante depois da primeira confirmação ou consulte a revisão atual.")
            })?;
        as_of = format!(
            "Como estava em {}: revisão {} confirmada em {}.",
            brasilia(at),
            r.number,
            r.confirmed_at.map(brasilia).unwrap_or_default()
        );
        r
    } else if let Some(n) = query.revision {
        revisions
            .iter()
            .find(|r| r.number == n)
            .ok_or_else(|| invalid("Esta folha não tem revisão com esse número."))?
    } else {
        last
    };
    let content = tx.field_diary_content(tenant, shown.id).await?;
    let open = shown.id == last.id && shown.state != State::Confirmed.as_str();
    let mut actions = vec![];
    let mut blockers = vec![];
    match State::parse(&last.state) {
        Some(State::Draft) if open && can_record => {
            actions.extend(["save", "submit", "photo"].map(String::from));
            if !last.return_reason.as_deref().unwrap_or("").is_empty() {
                blockers.push(format!(
                    "Devolvida ao rascunho: {}",
                    last.return_reason.clone().unwrap_or_default()
                ));
            }
        }
        Some(State::InReview) if open => {
            if can_record || can_review {
                actions.push("return".into());
            }
            if can_review && !last.editors.contains(&actor.id) {
                actions.push("confirm".into());
            } else if can_review {
                blockers.push("Você escreveu, abriu ou enviou esta revisão; outra pessoa com Conferir medição na obra confirma.".into());
            } else {
                blockers
                    .push("Aguardando conferência de quem tem Conferir medição na obra.".into());
            }
        }
        Some(State::Confirmed) if can_record && shown.id == last.id => {
            actions.push("open_revision".into());
        }
        _ => {}
    }
    if !open && shown.id != last.id {
        blockers.push(format!(
            "Você está vendo a revisão {}, que é definitiva. A revisão atual é a {}.",
            shown.number, last.number
        ));
    }
    if open && can_record {
        let used: BTreeSet<Uuid> = content.photos.iter().map(|p| p.document_id).collect();
        out.photos = tx
            .field_diary_photo_documents(tenant, work)
            .await?
            .into_iter()
            .filter(|p| p.status == "active" && !used.contains(&p.id))
            .map(|p| Choice {
                value: p.id.to_string(),
                label: format!("{} (versão {})", p.title, p.number),
            })
            .collect();
    }
    let photos = content
        .photos
        .iter()
        .map(|p| PhotoView {
            id: p.id.to_string(),
            caption: p.caption.clone(),
            place: p.place.clone(),
            time: p.taken_time.clone().unwrap_or_default(),
            service: p.service_id.map(|s| names.service(s)).unwrap_or_default(),
            coordinate: coordinate(p, can_record || can_review),
            file: format!("SHA-256 {}", &hex(&p.sha256)[..16]),
        })
        .collect();
    out.detail = Some(DiaryDetail {
        id: d.id.to_string(),
        date: d.diary_date.clone(),
        date_label: show_date(&d.diary_date),
        version: d.version,
        revisions: revisions
            .iter()
            .map(|r| Choice {
                value: r.number.to_string(),
                label: format!(
                    "Revisão {}: {}",
                    r.number,
                    State::parse(&r.state).map(State::label).unwrap_or("")
                ),
            })
            .collect(),
        shown: RevisionView {
            number: shown.number,
            state: shown.state.clone(),
            state_label: State::parse(&shown.state)
                .map(State::label)
                .unwrap_or("")
                .into(),
            reason: shown.reason.clone().unwrap_or_default(),
            return_reason: shown.return_reason.clone().unwrap_or_default(),
            content: content_input(shown, &content),
            summary: summary(shown, &content, &names),
            trail: trail(shown, &names, can_record || can_review),
            photos,
        },
        open,
        actions,
        blockers,
        as_of,
        report: shown.state == State::Confirmed.as_str(),
    });
    Ok(out)
}

fn act(command: &DiaryCommand) -> &'static str {
    match command {
        DiaryCommand::Create { .. } => "field_diary.create",
        DiaryCommand::Save { .. } => "field_diary.save",
        DiaryCommand::Submit { .. } => "field_diary.submit",
        DiaryCommand::Return { .. } => "field_diary.return",
        DiaryCommand::Confirm { .. } => "field_diary.confirm",
        DiaryCommand::OpenRevision { .. } => "field_diary.open_revision",
        DiaryCommand::AttachPhoto { .. } => "field_diary.attach_photo",
        DiaryCommand::RemovePhoto { .. } => "field_diary.remove_photo",
    }
}

fn required(command: &DiaryCommand, acts: &BTreeSet<AccessAction>) -> Result<(), AuthError> {
    let record = acts.contains(&AccessAction::RecordExecution);
    let review = acts.contains(&AccessAction::ReviewMeasurement);
    match command {
        DiaryCommand::Confirm { .. } if !review => Err(review_denied()),
        DiaryCommand::Confirm { .. } => Ok(()),
        DiaryCommand::Return { .. } if record || review => Ok(()),
        DiaryCommand::Return { .. } => Err(review_denied()),
        _ if record => Ok(()),
        _ => Err(record_denied()),
    }
}

fn weather(value: &str) -> Result<Option<&str>, AuthError> {
    match value.trim() {
        "" => Ok(None),
        v => Weather::parse(v)
            .map(|w| Some(w.as_str()))
            .ok_or_else(|| input("Escolha o tempo na lista.")),
    }
}

impl AuthService {
    pub async fn field_diary_context(
        &self,
        token: &str,
        query: &FieldDiaryQuery,
    ) -> Result<DiaryResponse, AuthError> {
        self.limit("field-diary-context", token, 120, 60).await?;
        let at = check_query(query)?;
        let (mut tx, actor) = self.organization_transaction(token).await?;
        let state = diary_state(&mut tx, &actor, query, at).await?;
        tx.commit().await?;
        Ok(DiaryResponse {
            state,
            csrf: self.csrf(token),
            message: String::new(),
            replayed: false,
            subject: None,
        })
    }

    pub async fn field_diary_execute(
        &self,
        token: &str,
        command: DiaryCommand,
        operation_key: Option<Uuid>,
        files: Option<&DocumentFiles>,
    ) -> Result<DiaryResponse, AuthError> {
        self.limit("field-diary-command", token, 120, 60).await?;
        let operation_key = operation_key.ok_or_else(key_required)?;
        let (mut tx, actor) = self.organization_transaction(token).await?;
        let context = command.context();
        let tenant = id(&context.organization_id)?;
        let selection = tx.org_selection(actor.session).await?;
        if selection.tenant_id != Some(tenant) || selection.generation != context.context_version {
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
        let work = id(command.work_id())?;
        // Mesma resposta para obra inexistente, de outra empresa ou fora do acesso.
        if !visible_works(&mut tx, tenant, actor.id)
            .await?
            .iter()
            .any(|(w, _)| *w == work)
        {
            return Err(unavailable_work());
        }
        let now = tx.now().await?;
        let acts = access::actions_on(&mut tx, tenant, actor.id, work, now).await?;
        required(&command, &acts)?;
        let act = act(&command);
        let hash = protection::request_hash(act, tenant, actor.id, &command)?;
        let operation =
            protection::begin_operation(&mut tx, tenant, act, Some(operation_key), actor.id, &hash)
                .await?;
        let replay = if let protection::Operation::Replay(result) = &operation {
            Some(result.clone())
        } else {
            None
        };
        let (message, subject) = match &replay {
            Some(result) => (
                result.replay_text(),
                result
                    .subject
                    .as_deref()
                    .and_then(|s| Uuid::parse_str(s).ok()),
            ),
            None => {
                let mut integrity = None;
                match self
                    .diary_apply(
                        &mut tx,
                        &actor,
                        tenant,
                        work,
                        &command,
                        files,
                        &mut integrity,
                    )
                    .await
                {
                    Ok((m, s)) => (m, Some(s)),
                    Err(e) => {
                        if let Some(fact) = integrity {
                            drop(tx);
                            self.integrity_fact(&actor, tenant, work, fact).await?;
                        }
                        return Err(action_conflict(&command, e));
                    }
                }
            }
        };
        if replay.is_none() {
            let result = protection::OperationResult {
                message: message.clone(),
                subject: subject.map(|s| s.to_string()),
                replay_message: None,
                scope_id: Some(work),
            };
            protection::finish_operation(
                &mut tx,
                tenant,
                &operation,
                &result,
                Some(work),
                Some(ENTITY),
                subject,
            )
            .await?;
        }
        let query = FieldDiaryQuery {
            work: Some(work.to_string()),
            diary: subject.map(|s| s.to_string()),
            ..FieldDiaryQuery::default()
        };
        let state = diary_state(&mut tx, &actor, &query, None).await?;
        tx.commit().await?;
        Ok(DiaryResponse {
            state,
            csrf: self.csrf(token),
            message,
            replayed: replay.is_some(),
            subject: subject.map(|s| s.to_string()),
        })
    }

    /// Revisão 028, I1: arquivo guardado que não confere vai ao histórico em transação
    /// própria, confirmada, enquanto o comando do diário é desfeito.
    async fn integrity_fact(
        &self,
        actor: &Actor,
        tenant: Uuid,
        work: Uuid,
        (document, number, hash): (Uuid, i32, String),
    ) -> Result<(), AuthError> {
        let mut tx = self.store.begin().await?;
        tx.org_set_actor(actor.id).await?;
        tx.org_set_tenant(tenant).await?;
        protection::record(
            &mut tx,
            tenant,
            actor.id,
            AuditDraft::new("document_integrity_failed", "document", Some(document))
                .scope(Some(work))
                .after("numero_versao", number)
                .after("hash", hash),
        )
        .await?;
        tx.commit().await?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    async fn diary_apply(
        &self,
        tx: &mut AuthTransaction,
        actor: &Actor,
        tenant: Uuid,
        work: Uuid,
        command: &DiaryCommand,
        files: Option<&DocumentFiles>,
        integrity: &mut Option<(Uuid, i32, String)>,
    ) -> Result<(String, Uuid), AuthError> {
        let audit = |action: &'static str, diary: Uuid| {
            AuditDraft::new(action, ENTITY, Some(diary))
                .scope(Some(work))
                .after("regras", rules::RULESET)
        };
        if let DiaryCommand::Create { date, .. } = command {
            let date =
                CivilDate::from_str(date.trim()).map_err(|_| input("Informe a data do diário."))?;
            let today = CivilDate::from_str(&tx.contract_today().await?)
                .map_err(|_| AuthError::unavailable())?;
            rules::check_date(date, today, work_notice(tx, tenant, work).await?).map_err(rule)?;
            let diary = Uuid::new_v4();
            match tx
                .field_diary_insert(tenant, diary, work, &date.to_string(), actor.id)
                .await?
            {
                Saved::Duplicate => {
                    return Err(err(
                        AuthErrorKind::Conflict,
                        "field_diary_exists",
                        "Já existe folha do diário desta obra neste dia. Abra a folha na lista de dias da obra. Nada foi gravado.",
                    ));
                }
                other => done(other)?,
            }
            done(
                tx.field_diary_revision_insert(tenant, Uuid::new_v4(), diary, 1, None, actor.id)
                    .await?,
            )?;
            protection::record(
                tx,
                tenant,
                actor.id,
                audit("field_diary_created", diary)
                    .versions(None, 1)
                    .after("data_diario", date.to_string())
                    .after("numero_revisao", 1),
            )
            .await?;
            return Ok((
                format!(
                    "Folha do diário de {} aberta em rascunho. Registre o dia e envie para conferência.",
                    date.as_naive_date().format("%d/%m/%Y")
                ),
                diary,
            ));
        }
        let diary = id(command.diary_id())?;
        tx.field_diary(tenant, diary)
            .await?
            .filter(|d| d.work_id == work)
            .ok_or_else(unavailable_diary)?;
        let expected = match command {
            DiaryCommand::Create { .. } => 0,
            DiaryCommand::Save {
                expected_version, ..
            }
            | DiaryCommand::Submit {
                expected_version, ..
            }
            | DiaryCommand::Return {
                expected_version, ..
            }
            | DiaryCommand::Confirm {
                expected_version, ..
            }
            | DiaryCommand::OpenRevision {
                expected_version, ..
            }
            | DiaryCommand::AttachPhoto {
                expected_version, ..
            }
            | DiaryCommand::RemovePhoto {
                expected_version, ..
            } => *expected_version,
        };
        let version = tx
            .field_diary_lock(tenant, diary)
            .await?
            .ok_or_else(unavailable_diary)?;
        if version != expected {
            return Err(version_conflict());
        }
        let revisions = tx.field_diary_revisions(tenant, diary).await?;
        let last = revisions
            .last()
            .cloned()
            .ok_or_else(AuthError::unavailable)?;
        let current = State::parse(&last.state).ok_or_else(AuthError::unavailable)?;
        let content = tx.field_diary_content(tenant, last.id).await?;
        // O que já esteve em revisões anteriores da folha continua aceito numa cópia.
        let mut earlier_services = BTreeSet::new();
        let mut earlier_people = BTreeSet::new();
        for r in revisions.iter().filter(|r| r.id != last.id) {
            let c = tx.field_diary_content(tenant, r.id).await?;
            earlier_services.extend(c.services.iter().map(|s| s.service_id));
            earlier_services.extend(c.photos.iter().filter_map(|p| p.service_id));
            earlier_people.extend(c.responsibles.iter().copied());
        }
        let now = tx.now().await?;
        let offered: BTreeSet<Uuid> = tx
            .field_diary_service_choices(tenant, work)
            .await?
            .into_iter()
            .filter(|s| s.available)
            .map(|s| s.id)
            .collect();
        let service_ok = |s: Uuid| offered.contains(&s) || earlier_services.contains(&s);
        // Issue 30 (decisão 0028): execução no escopo parado não é registrada, nem por cópia.
        let paused: BTreeMap<Uuid, PausedService> = tx
            .field_diary_paused(tenant, work, diary)
            .await?
            .into_iter()
            .map(|p| (p.service_id, p))
            .collect();
        let paused_check = |s: Uuid| -> Result<(), AuthError> {
            match paused.get(&s) {
                Some(p) => Err(paused_error(p)),
                None => Ok(()),
            }
        };
        let draft = || {
            if current == State::Draft {
                Ok(())
            } else {
                Err(state(
                    "Esta revisão não está em rascunho. Em conferência, ela volta ao rascunho pela devolução; confirmada, muda só por nova revisão com motivo. Nada foi gravado.",
                ))
            }
        };
        let (message, draft_audit) = match command {
            DiaryCommand::Create { .. } => unreachable!("tratado acima"),
            DiaryCommand::Save { content: c, .. } => {
                draft()?;
                let w_m = weather(&c.weather_morning)?;
                let w_a = weather(&c.weather_afternoon)?;
                let site = match c.site_condition.trim() {
                    "" => None,
                    v => Some(
                        Site::parse(v)
                            .map(Site::as_str)
                            .ok_or_else(|| input("Escolha a condição do terreno na lista."))?,
                    ),
                };
                let notes = rules::notes(&c.notes).map_err(rule)?;
                let teams = rules::teams(
                    &c.teams
                        .iter()
                        .map(|t| (t.role.clone(), t.quantity.clone()))
                        .collect::<Vec<_>>(),
                )
                .map_err(rule)?;
                let impediments = rules::impediments(&c.impediments).map_err(rule)?;
                if c.services.len() > rules::MAX_SERVICES {
                    return Err(rule(DiaryError::TooManyServices));
                }
                let mut services = vec![];
                let mut seen = BTreeSet::new();
                for (i, s) in c.services.iter().enumerate() {
                    let sid = Uuid::parse_str(s.service_id.trim())
                        .ok()
                        .filter(|v| service_ok(*v))
                        .ok_or_else(|| {
                            input(format!(
                                "Serviço {}: escolha um item com preço de contrato Em andamento desta obra.",
                                i + 1
                            ))
                        })?;
                    paused_check(sid)?;
                    if !seen.insert(sid) {
                        return Err(rule(DiaryError::DuplicateService));
                    }
                    services.push((sid, rules::service_note(i + 1, &s.note).map_err(rule)?));
                }
                if c.responsibles.len() > rules::MAX_RESPONSIBLES {
                    return Err(rule(DiaryError::TooManyResponsibles));
                }
                let people = access::scope_viewers(tx, tenant, work, now).await?;
                let mut responsibles = vec![];
                for p in &c.responsibles {
                    let pid = Uuid::parse_str(p.trim())
                        .ok()
                        .filter(|v| people.contains(v) || earlier_people.contains(v))
                        .ok_or_else(|| {
                            input("Escolha os responsáveis entre as pessoas com vínculo vigente nesta obra.")
                        })?;
                    if responsibles.contains(&pid) {
                        return Err(rule(DiaryError::DuplicateResponsible));
                    }
                    responsibles.push(pid);
                }
                let rows = ContentRows {
                    weather_morning: w_m,
                    weather_afternoon: w_a,
                    site_condition: site,
                    notes: &notes,
                    teams: teams
                        .iter()
                        .map(|t| (t.role.as_str(), i32::try_from(t.quantity).unwrap_or(0)))
                        .collect(),
                    services: services.iter().map(|(s, n)| (*s, n.as_str())).collect(),
                    impediments: impediments.iter().map(String::as_str).collect(),
                    responsibles: responsibles.clone(),
                };
                done(
                    tx.field_diary_save(tenant, last.id, last.version, &rows, actor.id)
                        .await?,
                )?;
                (
                    "Rascunho do diário gravado. Envie para conferência quando o dia estiver completo.".to_owned(),
                    audit("field_diary_saved", diary)
                        .after("numero_revisao", last.number)
                        .after("equipes", teams.len())
                        .after("servicos", services.len())
                        .after("impedimentos", impediments.len())
                        .after("responsaveis", responsibles.len()),
                )
            }
            DiaryCommand::Submit { .. } => {
                draft()?;
                for sid in content
                    .services
                    .iter()
                    .map(|s| s.service_id)
                    .chain(content.photos.iter().filter_map(|p| p.service_id))
                {
                    paused_check(sid)?;
                }
                rules::ready(rules::Filled {
                    weather_morning: last.weather_morning.is_some(),
                    weather_afternoon: last.weather_afternoon.is_some(),
                    site: last.site_condition.is_some(),
                    teams: content.teams.len(),
                    impediments: content.impediments.len(),
                    responsibles: content.responsibles.len(),
                })
                .map_err(rule)?;
                stepped(
                    tx.field_diary_step(
                        tenant,
                        last.id,
                        last.version,
                        &RevisionStep::Submit,
                        actor.id,
                    )
                    .await?,
                )?;
                (
                    "Revisão enviada para conferência. Quem tem Conferir medição na obra e não escreveu a revisão confirma ou devolve.".to_owned(),
                    audit("field_diary_submitted", diary).after("numero_revisao", last.number),
                )
            }
            DiaryCommand::Return { reason, .. } => {
                if current != State::InReview {
                    return Err(state(
                        "Só a revisão em conferência volta ao rascunho. Atualize a tela. Nada foi gravado.",
                    ));
                }
                let reason = rules::reason(reason).map_err(rule)?;
                stepped(
                    tx.field_diary_step(
                        tenant,
                        last.id,
                        last.version,
                        &RevisionStep::Return(&reason),
                        actor.id,
                    )
                    .await?,
                )?;
                (
                    "Revisão devolvida ao rascunho com o motivo informado. Quem registra corrige e envia de novo.".to_owned(),
                    audit("field_diary_returned", diary)
                        .after("numero_revisao", last.number)
                        .reason(&reason)
                        .after("motivo_diario", reason.clone()),
                )
            }
            DiaryCommand::Confirm { .. } => {
                if current != State::InReview {
                    return Err(state(
                        "Só a revisão em conferência pode ser confirmada. Atualize a tela. Nada foi gravado.",
                    ));
                }
                for sid in content
                    .services
                    .iter()
                    .map(|s| s.service_id)
                    .chain(content.photos.iter().filter_map(|p| p.service_id))
                {
                    paused_check(sid)?;
                }
                if last.editors.contains(&actor.id)
                    || last.created_by == actor.id
                    || last.submitted_by == Some(actor.id)
                {
                    return Err(err(
                        AuthErrorKind::Forbidden,
                        "field_diary_segregation",
                        "Quem escreveu, abriu ou enviou esta revisão não a confirma. Outra pessoa com Conferir medição na obra precisa conferir. Nada foi gravado.",
                    ));
                }
                stepped(
                    tx.field_diary_step(
                        tenant,
                        last.id,
                        last.version,
                        &RevisionStep::Confirm,
                        actor.id,
                    )
                    .await?,
                )?;
                (
                    format!(
                        "Revisão {} confirmada. Ela é definitiva: para corrigir, abra nova revisão com motivo.",
                        last.number
                    ),
                    audit("field_diary_confirmed", diary)
                        .after("numero_revisao", last.number)
                        .after("hash_conteudo", content_hash(&last, &content)),
                )
            }
            DiaryCommand::OpenRevision { reason, .. } => {
                if current != State::Confirmed {
                    return Err(state(
                        "Já existe revisão aberta nesta folha. Continue nela; nova revisão só depois da confirmação. Nada foi gravado.",
                    ));
                }
                if last.number >= rules::MAX_REVISIONS {
                    return Err(state(
                        "Esta folha chegou ao limite de 99 revisões. Registre a correção nas observações de outro dia e avise a fiscalização. Nada foi gravado.",
                    ));
                }
                let reason = rules::reason(reason).map_err(rule)?;
                let next = last.number + 1;
                done(
                    tx.field_diary_touch(tenant, diary, version, Some(next), actor.id)
                        .await?,
                )?;
                let revision = Uuid::new_v4();
                done(
                    tx.field_diary_revision_insert(
                        tenant,
                        revision,
                        diary,
                        next,
                        Some(&reason),
                        actor.id,
                    )
                    .await?,
                )?;
                done(
                    tx.field_diary_copy(tenant, last.id, revision, actor.id)
                        .await?,
                )?;
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("field_diary_revision_opened", diary)
                        .versions(Some(version), version + 1)
                        .after("numero_revisao", next)
                        .after("revisao_anterior", last.number)
                        .reason(&reason)
                        .after("motivo_diario", reason.clone()),
                )
                .await?;
                return Ok((
                    format!(
                        "Revisão {next} aberta em rascunho com o conteúdo da revisão {}, que fica preservada como estava.",
                        last.number
                    ),
                    diary,
                ));
            }
            DiaryCommand::AttachPhoto { photo, .. } => {
                draft()?;
                if content.photos.len() >= rules::MAX_PHOTOS {
                    return Err(rule(DiaryError::TooManyPhotos));
                }
                let caption = rules::caption(&photo.caption).map_err(rule)?;
                let place = rules::place(&photo.place).map_err(rule)?;
                let time = rules::time(&photo.time).map_err(rule)?;
                let service = match photo.service_id.trim() {
                    "" => None,
                    v => Some(
                        Uuid::parse_str(v)
                            .ok()
                            .filter(|s| service_ok(*s))
                            .ok_or_else(|| {
                                input("Escolha o serviço da foto entre os itens com preço de contrato Em andamento desta obra.")
                            })?,
                    ),
                };
                if let Some(sid) = service {
                    paused_check(sid)?;
                }
                // Foto recém-enviada pela tela: o documento vem do envio aceito da própria
                // pessoa nesta empresa; nunca de identificador digitado de outra obra.
                let document = match (photo.document_id.trim(), photo.upload_id.trim()) {
                    ("", upload) => {
                        let upload = Uuid::parse_str(upload).map_err(|_| photo_unavailable())?;
                        tx.field_diary_upload_document(tenant, upload, actor.id)
                            .await?
                            .ok_or_else(photo_unavailable)?
                    }
                    (doc, "") => Uuid::parse_str(doc).map_err(|_| photo_unavailable())?,
                    _ => return Err(photo_unavailable()),
                };
                // Mesma resposta para foto de outra obra, de outra categoria, retirada ou
                // inexistente.
                let (scope, doc) = tx
                    .field_diary_photo_document(tenant, document)
                    .await?
                    .ok_or_else(photo_unavailable)?;
                if scope != work
                    || doc.status != "active"
                    || !matches!(doc.media_type.as_str(), "image/png" | "image/jpeg")
                {
                    return Err(photo_unavailable());
                }
                if content.photos.iter().any(|p| p.document_id == doc.id) {
                    return Err(err(
                        AuthErrorKind::Conflict,
                        "field_diary_photo_exists",
                        "Esta foto já está nesta revisão do diário. Nada foi repetido.",
                    ));
                }
                if content.photos.iter().any(|p| p.sha256 == doc.sha256) {
                    return Err(same_content());
                }
                let files = files.ok_or_else(storage_unavailable)?;
                let bytes = match files.store.read(&doc.storage_key, &doc.sha256).await {
                    Ok(b) => b,
                    Err(StoreError::Integrity | StoreError::Missing) => {
                        // Revisão 028, I1: o comando é desfeito, mas o fato fica no
                        // histórico, gravado em transação própria por quem executa.
                        *integrity = Some((doc.id, doc.number, hex(&doc.sha256)));
                        return Err(integrity_failed());
                    }
                    Err(_) => return Err(storage_unavailable()),
                };
                let found = rules::file_coordinate(&bytes);
                let coordinate = match found {
                    FileCoordinate::Found(p) => {
                        Some((p.latitude.to_string(), p.longitude.to_string()))
                    }
                    FileCoordinate::Absent | FileCoordinate::Unreadable => None,
                };
                let source = found.source();
                // Revisão 028-fix, m-C: foto gravada antes com outra leitura (dados da 0053,
                // em que dado de localização não lido contava como ausente). O banco recusa
                // mudar a leitura; a pessoa recebe o motivo e a saída.
                if tx
                    .field_diary_photo_reading(tenant, doc.version_id)
                    .await?
                    .is_some_and(|stored| stored != source.as_str())
                {
                    return Err(err(
                        AuthErrorKind::Conflict,
                        "field_diary_photo_reading_changed",
                        "Esta versão da foto foi registrada antes, em outra folha, com outra leitura dos dados de localização, e a leitura de um arquivo não muda entre folhas. Envie o arquivo em Documentos como novo documento na categoria Fotografia desta obra (uma nova versão do mesmo arquivo é recusada como idêntica) e anexe o novo documento. Nada foi gravado.",
                    ));
                }
                done(
                    tx.field_diary_revision_touch(tenant, last.id, last.version, actor.id)
                        .await?,
                )?;
                let new = NewPhoto {
                    id: Uuid::new_v4(),
                    document_id: doc.id,
                    document_version_id: doc.version_id,
                    sha256: &doc.sha256,
                    caption: &caption,
                    place: &place,
                    taken_time: time.as_deref(),
                    service_id: service,
                    coordinate,
                    source: source.as_str(),
                };
                match tx
                    .field_diary_photo_insert(tenant, last.id, &new, actor.id)
                    .await?
                {
                    Saved::Duplicate => {
                        return Err(err(
                            AuthErrorKind::Conflict,
                            "field_diary_photo_exists",
                            "Esta foto já está nesta revisão do diário. Nada foi repetido.",
                        ));
                    }
                    other => done(other)?,
                }
                let origin = match found {
                    FileCoordinate::Found(_) => "Coordenada lida do próprio arquivo.",
                    FileCoordinate::Absent => {
                        "O arquivo não tem coordenada; nenhuma foi preenchida."
                    }
                    FileCoordinate::Unreadable => {
                        "O arquivo tem dados de localização que não foram lidos (incompletos, ilegíveis ou em formato não lido); nenhuma coordenada foi preenchida. O original nos documentos da obra pode conter a localização; quem só consulta a obra recebe a imagem sem esses dados."
                    }
                };
                (
                    format!("Foto anexada ao diário. {origin}"),
                    audit("field_diary_photo_attached", diary)
                        .after("numero_revisao", last.number)
                        .after("numero_versao", doc.number)
                        .after("hash", hex(&doc.sha256))
                        .after("origem_coordenada_foto", source.as_str()),
                )
            }
            DiaryCommand::RemovePhoto { photo_id, .. } => {
                draft()?;
                let pid = Uuid::parse_str(photo_id.trim())
                    .ok()
                    .filter(|p| content.photos.iter().any(|x| x.id == *p))
                    .ok_or_else(|| {
                        input("Esta foto não está na revisão aberta. Atualize a tela.")
                    })?;
                done(
                    tx.field_diary_revision_touch(tenant, last.id, last.version, actor.id)
                        .await?,
                )?;
                done(tx.field_diary_photo_delete(tenant, last.id, pid).await?)?;
                (
                    "Foto retirada do rascunho. O arquivo continua nos documentos da obra e nas revisões anteriores.".to_owned(),
                    audit("field_diary_photo_removed", diary).after("numero_revisao", last.number),
                )
            }
        };
        done(
            tx.field_diary_touch(tenant, diary, version, None, actor.id)
                .await?,
        )?;
        protection::record(
            tx,
            tenant,
            actor.id,
            draft_audit.versions(Some(version), version + 1),
        )
        .await?;
        Ok((message, diary))
    }

    /// Relatório da revisão confirmada: cita folha, revisão e resumo SHA-256 do conteúdo.
    /// Política de exposição (decisão 0026): sem coordenadas e sem imagens.
    pub async fn field_diary_report(
        &self,
        token: &str,
        query: &FieldDiaryQuery,
    ) -> Result<SheetExportFile, AuthError> {
        self.limit("field-diary-report", token, 30, 60).await?;
        check_query(query)?;
        let (Some(work), Some(diary), Some(number)) = (&query.work, &query.diary, query.revision)
        else {
            return Err(invalid(
                "Escolha a folha e a revisão confirmada do relatório.",
            ));
        };
        let (work, diary) = (id(work)?, id(diary)?);
        let (mut tx, actor) = self.organization_transaction(token).await?;
        let selection = tx.org_selection(actor.session).await?;
        let tenant = selection.tenant_id.ok_or_else(unavailable_work)?;
        tx.org_set_tenant(tenant).await?;
        tx.org_member(tenant, actor.id)
            .await?
            .filter(|m| m.effective)
            .ok_or_else(denied)?;
        let works = visible_works(&mut tx, tenant, actor.id).await?;
        let (_, name) = works
            .into_iter()
            .find(|(w, _)| *w == work)
            .ok_or_else(unavailable_work)?;
        let d = tx
            .field_diary(tenant, diary)
            .await?
            .filter(|d| d.work_id == work)
            .ok_or_else(unavailable_diary)?;
        let r = tx
            .field_diary_revisions(tenant, diary)
            .await?
            .into_iter()
            .find(|r| r.number == number && r.state == State::Confirmed.as_str())
            .ok_or_else(|| {
                invalid("O relatório cita só revisão confirmada. Escolha uma revisão confirmada da folha.")
            })?;
        let c = tx.field_diary_content(tenant, r.id).await?;
        let services = tx.field_diary_service_choices(tenant, work).await?;
        let digest = content_hash(&r, &c);
        let now = tx.now().await?;
        let acts = access::actions_on(&mut tx, tenant, actor.id, work, now).await?;
        let emails = acts.contains(&AccessAction::RecordExecution)
            || acts.contains(&AccessAction::ReviewMeasurement);
        let names = names(&mut tx, tenant, &services, !emails).await?;
        let mut lines = vec![
            "Diário de obra".to_owned(),
            format!("Obra: {name}"),
            format!("Dia: {}", show_date(&d.diary_date)),
            format!(
                "Revisão {} confirmada em {}.",
                r.number,
                r.confirmed_at.map(brasilia).unwrap_or_default()
            ),
            format!("Resumo do conteúdo (SHA-256): {digest}"),
            format!("Regras: {}", rules::RULESET),
        ];
        if let Some(reason) = &r.reason {
            lines.push(format!("Motivo desta revisão: {reason}"));
        }
        lines.push(String::new());
        lines.extend(summary(&r, &c, &names));
        lines.push(String::new());
        for p in &c.photos {
            lines.push(format!(
                "Foto {}: {} | Local: {} | Hora: {} | Serviço: {} | Arquivo SHA-256 {}",
                p.position,
                p.caption,
                p.place,
                p.taken_time
                    .clone()
                    .unwrap_or_else(|| "não informada".into()),
                p.service_id
                    .map(|s| names.service(s))
                    .unwrap_or_else(|| "não informado".into()),
                hex(&p.sha256)
            ));
        }
        if !c.photos.is_empty() {
            lines.push("As coordenadas das fotos não constam deste relatório (política de exposição do diário).".into());
        }
        lines.push(String::new());
        lines.extend(trail(&r, &names, emails));
        lines.push(format!("Emitido em {} por {}.", brasilia(now), actor.email));
        protection::record(
            &mut tx,
            tenant,
            actor.id,
            AuditDraft::new("field_diary_report_exported", ENTITY, Some(diary))
                .scope(Some(work))
                .after("numero_revisao", r.number)
                .after("hash_conteudo", digest),
        )
        .await?;
        tx.commit().await?;
        Ok(SheetExportFile {
            file_name: format!("diario-obra-{}-revisao-{}.txt", d.diary_date, r.number),
            media_type: "text/plain; charset=utf-8",
            bytes: (lines.join("\n") + "\n").into_bytes(),
        })
    }
}

#[cfg(test)]
mod tests {
    /// Revisão 028, M3: a recusa do banco chega à pessoa como consequência e saída, sem
    /// falar do banco.
    #[test]
    fn refusal_tells_the_consequence_without_internals() {
        let e = super::refused();
        assert_eq!(e.code(), "field_diary_refused");
        assert!(!e.message().contains("banco"), "{}", e.message());
        assert!(
            e.message().contains("Atualize a tela") && e.message().contains("Nada foi gravado")
        );
        for m in [super::VERSION_CONFLICT, super::COORDINATE_HIDDEN] {
            assert!(!m.contains('\u{2014}') && !m.contains('\u{2013}'), "{m}");
        }
    }
}
