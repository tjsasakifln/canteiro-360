//! Autorização de início e ordem de serviço (issue 27; CT-05 adaptada; cálculos 9.2;
//! decisão 0025).
//!
//! - a ordem de início existe a partir do contrato formalizado, A iniciar, com cronograma
//!   aprovado; o gestor ativo prepara com emissão, início e documento assinado próprio;
//! - prazo, término, escopo (contrato e cronograma, com código e versão), partes e valor vêm
//!   do contrato e são gravados pelo banco; o término segue a política C360-ORDEM-INICIO-1;
//! - a execução fica inteira na vigência e no cronograma aprovado; a ordem nunca altera a
//!   vigência;
//! - quem tem Formalizar contrato, com segundo fator e alçada para o valor, que não preparou
//!   a ordem, não gere nem geriu o contrato e não tem ligação por delegação com essas
//!   pessoas, autoriza a partir do dia de início, com as exigências técnicas do início da
//!   execução cumpridas no início e hoje; a situação passa para Em andamento uma única vez;
//! - aprovar orçamento, escolher fornecedor ou formalizar o contrato nunca inicia a execução.
use super::*;
use crate::auth::organizations::technical::gate_on;
use canteiro_domain::start_order::{self as so, Frame, Order, StartOrderError, State};
use canteiro_domain::technical::Gate;
use canteiro_persistence::contract_schedules::StoredSchedule;
use canteiro_persistence::contract_start_orders::*;

pub(super) struct StartOrders {
    rows: Vec<StoredStartOrder>,
    /// Conferências do banco para a ordem em preparação.
    checks: BTreeMap<Uuid, StartChecks>,
}

pub(super) async fn load_start_orders(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    contract: Uuid,
) -> Result<StartOrders, AuthError> {
    let rows = tx.contract_start_orders(tenant, contract).await?;
    let mut checks = BTreeMap::new();
    for r in rows.iter().filter(|r| r.state == "draft") {
        checks.insert(r.id, tx.contract_start_checks(tenant, r.id).await?);
    }
    Ok(StartOrders { rows, checks })
}

impl StartOrders {
    fn draft(&self) -> Option<&StoredStartOrder> {
        self.rows.iter().find(|r| r.state == "draft")
    }
    pub(super) fn authorized(&self) -> Option<&StoredStartOrder> {
        self.rows.iter().find(|r| r.state == "authorized")
    }
    fn find(&self, id: Uuid) -> Option<&StoredStartOrder> {
        self.rows.iter().find(|r| r.id == id)
    }
    pub(super) fn documents_used(&self) -> BTreeSet<Uuid> {
        self.rows
            .iter()
            .filter(|r| r.state != "discarded")
            .map(|r| r.document_id)
            .collect()
    }
}

fn civil(value: &str) -> Option<CivilDate> {
    CivilDate::from_str(value).ok()
}
fn show(d: CivilDate) -> String {
    d.as_naive_date().format("%d/%m/%Y").to_string()
}
fn title_of(number: i32) -> String {
    format!("Ordem de início nº {number}")
}
fn schedule_title(number: i32) -> String {
    if number == 0 {
        "Cronograma zero".into()
    } else {
        format!("Reprogramação {number}")
    }
}

fn not_formalized() -> AuthError {
    conflict(
        "contract_start_unavailable",
        "A ordem de início existe a partir do contrato formalizado. Formalize o contrato, aprove o cronograma e volte aqui. Nada foi gravado.",
    )
}
fn started() -> AuthError {
    conflict(
        "contract_start_once",
        "A execução deste contrato já começou: a ordem de início vale uma única vez. Repetir não inicia de novo nem duplica o prazo. Nada foi gravado.",
    )
}
/// Revisão 027, I1: a pendência administrativa aberta a partir de A iniciar não é início da
/// execução. Preparar espera o encerramento da pendência.
fn pending_prepare() -> AuthError {
    conflict(
        "contract_start_pending",
        "O contrato está em pendência administrativa: a execução não começou, e a ordem de início só é preparada com o contrato A iniciar. Encerre a pendência na seção Situação da execução e prepare a ordem depois. Se, depois do encerramento, o prazo pactuado não couber mais na vigência, a ordem não é preparada: a ampliação da vigência depende de aditivo, que ainda não existe nesta versão. Nada foi gravado.",
    )
}
/// Revisão 027, I1: autorizar espera o encerramento da pendência; encerrá-la muda o
/// contrato, então a ordem preparada antes é descartada e outra é preparada.
fn pending_authorize() -> AuthError {
    conflict(
        "contract_start_pending",
        "O contrato está em pendência administrativa: a execução não começa enquanto ela estiver aberta. Encerre a pendência na seção Situação da execução; depois descarte esta ordem, porque o contrato mudou, e prepare outra. Se, depois do encerramento, o prazo pactuado não couber mais na vigência, a ordem não é preparada: a ampliação da vigência depende de aditivo, que ainda não existe nesta versão. Nada foi gravado.",
    )
}
/// Situação que impede a ordem, com o motivo verdadeiro: execução iniciada, pendência
/// administrativa ou outra situação que não A iniciar.
fn status_conflict(l: &Loaded, authorize: bool) -> AuthError {
    if l.starts.authorized().is_some() {
        started()
    } else if l.c.execution_status.as_deref() == Some("administrative_pending") {
        if authorize {
            pending_authorize()
        } else {
            pending_prepare()
        }
    } else {
        conflict(
            "contract_start_unavailable",
            "A situação do contrato não é A iniciar: a ordem de início não é preparada nem autorizada. Nada foi gravado.",
        )
    }
}
/// Revisão 027, M4: data do último registro de situação do contrato. Revisão 027-fix, m1:
/// cada evento normal conta pela própria data ou, se corrigido, pela data da correção mais
/// recente; o original corrigido não conta (o banco faz o mesmo).
fn last_status_date(l: &Loaded) -> Option<CivilDate> {
    l.events
        .iter()
        .filter(|e| e.kind == "normal")
        .filter_map(|e| {
            let fixed = l
                .events
                .iter()
                .filter(|c| c.corrects_id == Some(e.id))
                .max_by_key(|c| c.sequence);
            civil(&fixed.unwrap_or(e).effective_on)
        })
        .max()
}
/// Revisão 027-fix, I-1: depois do último registro de situação, o prazo pactuado não cabe
/// mais na vigência; nenhum início é aceito e a saída é o aditivo, que ainda não existe.
fn no_room(l: &Loaded) -> Option<(CivilDate, CivilDate)> {
    let last = last_status_date(l)?;
    let to = l.c.valid_to.as_deref().and_then(civil)?;
    let (quantity, unit) = unit_of(&l.c).ok()?;
    let end = so::term(last, quantity, unit).map(|t| t.end).ok();
    (end.is_none_or(|e| e > to)).then_some((last, to))
}
fn no_room_text(last: CivilDate, to: CivilDate) -> String {
    format!(
        "Depois do último registro de situação do contrato, de {}, o prazo pactuado não cabe mais na vigência, que termina em {}: nenhum início a partir dessa data termina dentro dela. A ampliação da vigência depende de aditivo, que ainda não existe nesta versão do sistema.",
        show(last),
        show(to)
    )
}
/// Revisão 027-fix, m2: o impedimento cobre quem preparou, quem gere ou geriu (por
/// indicação ou por vínculo, vigente ou não) e quem tem ligação por delegação com eles.
pub(super) const AUTHORIZE_CONFLICT: &str = "Você preparou esta ordem, gere ou geriu este contrato, ou tem ligação por delegação com quem preparou ou gere. Outra pessoa com Formalizar contrato precisa autorizar.";
/// Revisão 027-fix, m2: a quem o administrador pode dar o vínculo para haver autorizador.
pub(super) const NOBODY_AUTHORIZES: &str = "Ninguém pode autorizar agora: peça ao administrador o vínculo Formalizar contrato, com alçada para o valor, a uma pessoa que nunca teve Gerir contrato neste contrato e não tem ligação por delegação com quem preparou a ordem ou gere o contrato.";
fn order_missing() -> AuthError {
    conflict(
        "contract_start_missing",
        "Esta ordem de início não está mais em preparação: foi autorizada ou descartada agora. Repetir não inicia de novo nem duplica o prazo. Atualize a página. Nada foi gravado.",
    )
}
fn order_stale() -> AuthError {
    AuthError::new(
        AuthErrorKind::Conflict,
        "version_conflict",
        "A ordem de início foi alterada por outra pessoa depois que você abriu a tela. Atualize para conferir e envie de novo. Nada foi gravado.",
    )
}
fn start_rule(error: StartOrderError) -> AuthError {
    let code = match error {
        StartOrderError::BeforeValidity | StartOrderError::AfterValidity => {
            "contract_start_validity"
        }
        StartOrderError::BeforeSchedule | StartOrderError::AfterSchedule => {
            "contract_start_schedule_range"
        }
        StartOrderError::StartInFuture => "contract_start_not_yet",
        StartOrderError::DiscardReason => "invalid_input",
        _ => "contract_start_dates",
    };
    AuthError::new(
        AuthErrorKind::InvalidInput,
        code,
        format!("{error} Nada foi gravado."),
    )
}
pub(super) fn start_manager_conflict() -> AuthError {
    conflict(
        "contract_start_conflict",
        "Quem gere ou geriu o contrato, quem preparou a ordem e quem está ligado a essas pessoas por delegação não autorizam o início. Peça a outra pessoa com Formalizar contrato neste contrato. Nada foi gravado.",
    )
}

fn unit_of(c: &StoredContract) -> Result<(u32, TermUnit), AuthError> {
    let q = c
        .term_quantity
        .and_then(|q| u32::try_from(q).ok())
        .ok_or_else(AuthError::unavailable)?;
    let u = c
        .term_unit
        .as_deref()
        .and_then(TermUnit::parse)
        .ok_or_else(AuthError::unavailable)?;
    Ok((q, u))
}

fn frame_of(l: &Loaded, cur: &StoredSchedule) -> Result<Frame, AuthError> {
    let get = |v: Option<&str>| v.and_then(civil).ok_or_else(AuthError::unavailable);
    Ok(Frame {
        valid_from: get(l.c.valid_from.as_deref())?,
        valid_to: get(l.c.valid_to.as_deref())?,
        schedule_start: get(Some(&cur.start_date))?,
        schedule_end: get(Some(&cur.end_date))?,
        today: l.today,
    })
}

/// Documento da ordem como a ficha e a auditoria mostram.
fn document_label(l: &Loaded, r: &StoredStartOrder) -> String {
    l.documents
        .iter()
        .find(|d| d.id == r.document_id)
        .map(|d| format!("{} (versão {})", d.title, d.number))
        .unwrap_or_else(|| "Documento fora do seu acesso ou retirado".into())
}

/// Pessoas impedidas de autorizar: quem preparou e quem gere ou geriu o contrato, pela
/// indicação de gestor (atual ou passada) ou por vínculo com Gerir contrato, vigente ou não
/// (revisão 027, I2: o delegado de quem tem Gerir contrato sem indicação também fica
/// ligado a essa pessoa).
async fn impeded(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    order: &StoredStartOrder,
    l: &Loaded,
) -> Result<Vec<Uuid>, AuthError> {
    let rights = access::rights(tx, tenant).await?;
    let mut out: BTreeSet<Uuid> = l.managers.iter().map(|m| m.user_id).collect();
    out.insert(order.created_by);
    out.extend(rights.ever_held(l.c.id, AccessAction::ManageContract));
    Ok(out.into_iter().collect())
}

/// Exigências técnicas do início da execução ainda sem registro, no contrato e nas obras
/// dele, no dia de início e hoje. Cada item diz o que falta e onde resolver.
async fn technical_pending(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    l: &Loaded,
    start: CivilDate,
) -> Result<Vec<String>, AuthError> {
    // Revisão 027, M1: cada linha diz em qual referência resolver.
    let mut scopes: BTreeMap<Uuid, String> =
        BTreeMap::from([(l.c.id, format!("no contrato {}", l.c.code))]);
    for w in &l.works {
        scopes.insert(w.work_id, format!("na obra {}", w.work_name));
    }
    for (w, name) in tx.contract_candidate_works(tenant, l.c.id).await? {
        scopes.insert(w, format!("na obra {name}"));
    }
    let mut out = Vec::new();
    let mut days = vec![start];
    if l.today != start {
        days.push(l.today);
    }
    for (scope, place) in scopes {
        for day in &days {
            for g in Box::pin(gate_on(tx, tenant, scope, Gate::ExecutionStart, *day)).await? {
                if g.blocking && g.state == "pending" {
                    let line = format!(
                        "{}{}, {place}: {} Resolva em Obrigações técnicas, {place}, com registro válido ou exceção aprovada.",
                        g.label,
                        if *day == l.today && *day != start {
                            " (hoje)"
                        } else {
                            " (no início)"
                        },
                        g.missing.join(" ")
                    );
                    if !out.contains(&line) {
                        out.push(line);
                    }
                }
            }
        }
    }
    Ok(out)
}

/// O que impede autorizar a ordem agora, para qualquer pessoa, cada item com a saída real.
async fn pending_of(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    l: &Loaded,
    starts: &StartOrders,
    r: &StoredStartOrder,
) -> Result<Vec<String>, AuthError> {
    let mut out = Vec::new();
    let start = civil(&r.start_date).ok_or_else(AuthError::unavailable)?;
    if l.c.execution_status.as_deref() == Some("administrative_pending") {
        out.push("O contrato está em pendência administrativa: a execução não começa enquanto ela estiver aberta. Encerre a pendência na seção Situação da execução; depois a gestão descarta esta ordem, porque o contrato mudou, e prepara outra. Se, depois do encerramento, o prazo pactuado não couber mais na vigência, a ordem não é preparada: a ampliação da vigência depende de aditivo, que ainda não existe nesta versão.".into());
        return Ok(out);
    }
    if l.c.execution_status.as_deref() != Some("not_started") {
        out.push("A execução já começou: esta ordem não tem mais efeito. A gestão pode descartá-la com motivo.".into());
        return Ok(out);
    }
    if let Some((last, to)) = no_room(l).filter(|(last, _)| start < *last) {
        out.push(format!(
            "{} Descartar esta ordem e preparar outra não resolve.",
            no_room_text(last, to)
        ));
    } else if r.contract_version != l.c.version {
        out.push("O contrato mudou depois da preparação. A gestão precisa descartar esta ordem e preparar outra.".into());
    }
    let cur = l.schedules.approved();
    if cur.map(|c| (c.id, c.version)) != Some((r.schedule_id, r.schedule_version)) {
        out.push("O cronograma aprovado mudou depois da preparação. A gestão precisa descartar esta ordem e preparar outra.".into());
    }
    if start > l.today {
        out.push(format!(
            "O início da execução ({}) ainda não chegou: a autorização fica disponível a partir desse dia.",
            show(start)
        ));
    }
    let checks = starts.checks.get(&r.id).copied().unwrap_or_default();
    if checks.document_signed != Some(true) {
        out.push("O documento da ordem deixou de estar assinado na versão vigente. A gestão precisa descartar esta ordem e preparar outra com o documento assinado.".into());
    }
    if !effective_manager(tx, tenant, l).await? {
        out.push("O contrato está sem gestor ativo com Gerir contrato vigente. Peça ao administrador da empresa para indicar um gestor.".into());
    }
    out.extend(Box::pin(technical_pending(tx, tenant, l, start)).await?);
    Ok(out)
}

/// Seção Ordem de início da ficha.
#[allow(clippy::too_many_arguments)]
pub(super) async fn start_order_view(
    tx: &mut AuthTransaction,
    actor: &Actor,
    tenant: Uuid,
    l: &Loaded,
    me: &Can,
    company: &str,
    see: &(dyn Fn(Option<Uuid>) -> bool + Sync),
) -> Result<StartOrderView, AuthError> {
    let starts = &l.starts;
    if state_of(&l.c) != InstrumentState::Formalized {
        return Ok(StartOrderView {
            note: "A ordem de início existe a partir do contrato formalizado, com cronograma aprovado. Formalizar não inicia a execução.".into(),
            ruleset: so::RULESET.into(),
            ..StartOrderView::default()
        });
    }
    let (quantity, unit) = unit_of(&l.c)?;
    let cur = l.schedules.approved();
    let not_started = l.c.execution_status.as_deref() == Some("not_started");
    let prepare_blocker = if !me.manager {
        "Só gestor ativo do contrato prepara a ordem de início.".to_owned()
    } else if starts.authorized().is_some() {
        "A execução já começou: a ordem de início vale uma única vez.".to_owned()
    } else if l.c.execution_status.as_deref() == Some("administrative_pending") {
        "O contrato está em pendência administrativa. Encerre a pendência na seção Situação da execução para preparar a ordem de início. Se, depois do encerramento, o prazo pactuado não couber mais na vigência, a ordem não é preparada: a ampliação da vigência depende de aditivo, que ainda não existe nesta versão.".to_owned()
    } else if !not_started {
        "A situação do contrato não é A iniciar: a ordem de início não é preparada.".to_owned()
    } else if let Some((last, to)) = no_room(l) {
        no_room_text(last, to)
    } else if cur.is_none() {
        "A ordem de início exige o cronograma contratual aprovado. Abra o cronograma zero na seção Cronograma e peça a aprovação.".to_owned()
    } else if starts.draft().is_some() {
        "Já há uma ordem em preparação. Peça a autorização a quem tem Formalizar contrato ou descarte a ordem antes de preparar outra.".to_owned()
    } else if starts.rows.len() >= usize::try_from(so::MAX_NUMBER).unwrap_or(99) {
        "O contrato chegou ao limite de 99 ordens de início.".to_owned()
    } else {
        String::new()
    };
    let used: BTreeSet<Uuid> = starts
        .documents_used()
        .union(&l.schedules.documents_used())
        .chain(l.pauses.documents_used().iter())
        .copied()
        .collect();
    let documents: Vec<DocumentChoice> = if me.manager && prepare_blocker.is_empty() {
        l.documents
            .iter()
            .filter(|d| d.signed && Some(d.id) != l.c.document_id && !used.contains(&d.id))
            .map(|d| DocumentChoice {
                id: d.id.to_string(),
                label: format!("{} (versão {}), assinada", d.title, d.number),
                signed: true,
            })
            .collect()
    } else {
        vec![]
    };
    let prepare_blocker = if prepare_blocker.is_empty() && documents.is_empty() {
        "Nenhum documento assinado disponível para a ordem. Envie em Documentos, na categoria Contrato desta referência, a ordem de início assinada e registre a assinatura; o instrumento do contrato e os documentos das reprogramações não servem.".to_owned()
    } else {
        prepare_blocker
    };
    let party = l.party.as_ref().map(|p| p.name.clone()).unwrap_or_default();
    let parties = match perspective_of(&l.c) {
        Perspective::Revenue => vec![
            format!("Contratante: {party}"),
            format!("Contratada: {company}"),
        ],
        Perspective::Expense => vec![
            format!("Contratante: {company}"),
            format!("Contratada: {party}"),
        ],
    };
    let mut orders = Vec::new();
    for r in starts.rows.iter().rev() {
        let state = State::parse(&r.state).unwrap_or(State::Discarded);
        let draft = state == State::Draft;
        let pending = if draft {
            Box::pin(pending_of(tx, tenant, l, starts, r)).await?
        } else {
            vec![]
        };
        let authorize_blocker = if !draft {
            String::new()
        } else if me.manage || me.manager || r.created_by == actor.id {
            "Você preparou esta ordem ou gere este contrato. Outra pessoa com Formalizar contrato, que não gere o contrato, precisa autorizar.".to_owned()
        } else if !me.formalize {
            "Autorizar o início é de quem tem Formalizar contrato neste contrato, com alçada para o valor.".to_owned()
        } else if !actor.mfa {
            "Autorizar o início exige a verificação em duas etapas nesta sessão.".to_owned()
        } else if !pending.is_empty() {
            "Há pendências abaixo. Elas precisam ser resolvidas antes da autorização.".to_owned()
        } else {
            let value =
                l.c.declared_value
                    .as_deref()
                    .and_then(parse_money)
                    .ok_or_else(AuthError::unavailable)?;
            let now = tx.now().await?;
            let blocked = impeded(tx, tenant, r, l).await?;
            match Box::pin(access::formalize_authority(
                tx,
                tenant,
                actor.id,
                l.c.id,
                (r.id, r.version),
                r.created_by,
                blocked,
                value,
                now,
            ))
            .await?
            {
                access::Authority::Granted(_) => String::new(),
                access::Authority::Conflict => AUTHORIZE_CONFLICT.into(),
                access::Authority::Limit => "Sua alçada não cobre o valor deste contrato. A pendência continua para quem tem alçada.".into(),
                access::Authority::Denied => "Seu vínculo não permite autorizar o início deste contrato agora.".into(),
            }
        };
        let decided = match state {
            State::Authorized => format!(
                "Autorizada em {}{}",
                r.authorized_at.map(br_time).unwrap_or_default(),
                if r.authorized_by == Some(actor.id) {
                    ", por você"
                } else {
                    ""
                }
            ),
            State::Discarded => format!(
                "Descartada em {}",
                r.discarded_at.map(br_time).unwrap_or_default()
            ),
            State::Draft => String::new(),
        };
        let document = document_label(l, r);
        let term_unit = TermUnit::parse(&r.term_unit).unwrap_or(TermUnit::Days);
        orders.push(StartOrderItemView {
            id: r.id.to_string(),
            version: r.version,
            number: r.number,
            title: title_of(r.number),
            state: state.as_str().into(),
            state_label: state.label().into(),
            issued_on: br_date(&r.issued_on),
            start: br_date(&r.start_date),
            end: br_date(&r.end_date),
            term: format!(
                "{} ({} dias corridos até o término)",
                so::term_label(u32::try_from(r.term_quantity).unwrap_or(0), term_unit),
                r.term_days
            ),
            scope: format!(
                "Contrato {} na versão {} e {} na versão {}",
                r.contract_code,
                r.contract_version,
                schedule_title(r.schedule_number),
                r.schedule_version
            ),
            parties: parties.clone(),
            value: money_label(&r.declared_value),
            validity: format!(
                "Vigência de {} a {}, sem alteração pela ordem",
                br_date(&r.valid_from),
                br_date(&r.valid_to)
            ),
            document,
            can_authorize: draft && authorize_blocker.is_empty(),
            authorize_blocker,
            can_discard: draft && me.manager,
            pending,
            prepared: format!(
                "Preparada em {}{}",
                br_time(r.created_at),
                if r.created_by == actor.id {
                    ", por você"
                } else {
                    ""
                }
            ),
            decided,
            discard_reason: match &r.discard_reason {
                Some(t) if see(Some(r.created_by)) || r.discarded_by == Some(actor.id) => t.clone(),
                Some(_) => REASON_HIDDEN.to_owned(),
                None => String::new(),
            },
        });
    }
    let note = if let Some(a) = starts.authorized() {
        format!(
            "Execução iniciada pela {}: de {} a {}. A vigência do contrato não mudou.",
            title_of(a.number).to_lowercase(),
            br_date(&a.start_date),
            br_date(&a.end_date)
        )
    } else {
        "A situação continua A iniciar até a autorização da ordem de início. Aprovar orçamento, escolher fornecedor ou formalizar não inicia a execução.".into()
    };
    Ok(StartOrderView {
        available: true,
        note,
        orders,
        can_prepare: prepare_blocker.is_empty(),
        prepare_blocker,
        documents,
        term: so::term_label(quantity, unit),
        planned_start: cur.map(|c| c.start_date.clone()).unwrap_or_default(),
        today: l.today.to_string(),
        ruleset: so::RULESET.into(),
    })
}

impl AuthService {
    #[allow(clippy::too_many_lines)]
    pub(super) async fn contract_start_apply(
        &self,
        tx: &mut AuthTransaction,
        actor: &Actor,
        tenant: Uuid,
        contract: Uuid,
        l: &Loaded,
        command: &ContractCommand,
    ) -> Result<String, AuthError> {
        if state_of(&l.c) != InstrumentState::Formalized {
            return Err(not_formalized());
        }
        let audit = |action: &'static str| {
            AuditDraft::new(action, ENTITY, Some(contract))
                .scope(Some(contract))
                .after("regras", so::RULESET)
        };
        let starts = &l.starts;
        let not_started = l.c.execution_status.as_deref() == Some("not_started");
        match command {
            ContractCommand::PrepareStartOrder {
                issued_on,
                start_date,
                document_id,
                ..
            } => {
                if !not_started || starts.authorized().is_some() {
                    return Err(status_conflict(l, false));
                }
                if starts.draft().is_some() {
                    return Err(conflict(
                        "contract_start_open",
                        "Já há uma ordem de início em preparação. Peça a autorização a quem tem Formalizar contrato ou descarte a ordem antes de preparar outra. Nada foi gravado.",
                    ));
                }
                let cur = l.schedules.approved().ok_or_else(|| {
                    conflict(
                        "contract_start_schedule",
                        "A ordem de início exige o cronograma contratual aprovado. Abra o cronograma zero na seção Cronograma e peça a aprovação a quem aprova alterações. Nada foi gravado.",
                    )
                })?;
                if starts.rows.len() >= usize::try_from(so::MAX_NUMBER).unwrap_or(99) {
                    return Err(conflict(
                        "contract_start_full",
                        "O contrato chegou ao limite de 99 ordens de início. Nada foi gravado.",
                    ));
                }
                let issued = opt_date(issued_on, "Emissão: informe uma data válida.")?
                    .ok_or_else(|| {
                        input("Informe a data de emissão da ordem, como está no documento assinado. Nada foi gravado.")
                    })?;
                let start = opt_date(start_date, "Início: informe uma data válida.")?
                    .ok_or_else(|| {
                        input("Informe o dia de início da execução, como está no documento assinado. Nada foi gravado.")
                    })?;
                let used: BTreeSet<Uuid> = starts
                    .documents_used()
                    .union(&l.schedules.documents_used())
                    .chain(l.pauses.documents_used().iter())
                    .copied()
                    .collect();
                let doc = opt_uuid(document_id, "Escolha o documento da lista.")?
                    .and_then(|d| {
                        l.documents.iter().find(|x| {
                            x.id == d
                                && x.signed
                                && Some(x.id) != l.c.document_id
                                && !used.contains(&x.id)
                        })
                    })
                    .ok_or_else(|| {
                        AuthError::new(
                            AuthErrorKind::InvalidInput,
                            "contract_start_document",
                            "A ordem de início exige documento próprio da categoria Contrato desta referência, com assinatura registrada na versão vigente, diferente do instrumento do contrato e dos documentos das reprogramações. Escolha da lista. Nada foi gravado.",
                        )
                    })?;
                let (quantity, unit) = unit_of(&l.c)?;
                if let Some((last, to)) = no_room(l) {
                    return Err(AuthError::new(
                        AuthErrorKind::InvalidInput,
                        "contract_start_no_room",
                        format!("{} Nada foi gravado.", no_room_text(last, to)),
                    ));
                }
                let term = so::check(
                    &Order {
                        issued_on: issued,
                        start,
                        quantity,
                        unit,
                    },
                    &frame_of(l, cur)?,
                )
                .map_err(start_rule)?;
                if let Some(last) = last_status_date(l).filter(|d| start < *d) {
                    return Err(AuthError::new(
                        AuthErrorKind::InvalidInput,
                        "contract_start_after_events",
                        format!(
                            "O início da execução não pode ser anterior a {}, data do último registro de situação do contrato. Informe início a partir dessa data; se a execução passar do cronograma aprovado, aprove antes uma reprogramação com término compatível. Nada foi gravado.",
                            show(last)
                        ),
                    ));
                }
                let order = Uuid::new_v4();
                match tx
                    .contract_start_order_insert(
                        tenant,
                        contract,
                        order,
                        &issued.to_string(),
                        &start.to_string(),
                        (doc.id, doc.version_id, &doc.sha256),
                        actor.id,
                    )
                    .await?
                {
                    Saved::Done => {}
                    Saved::Duplicate => {
                        return Err(conflict(
                            "contract_start_open",
                            "Outra ordem de início deste contrato, ou com este documento, foi preparada agora. Atualize a página. Nada foi gravado.",
                        ));
                    }
                    _ => {
                        return Err(conflict(
                            "contract_start_refused",
                            "A preparação foi recusada na conferência final: situação, cronograma, gestão, datas ou documento mudaram agora. Atualize a página. Nada foi gravado.",
                        ));
                    }
                }
                let saved = tx
                    .contract_start_orders(tenant, contract)
                    .await?
                    .into_iter()
                    .find(|r| r.id == order)
                    .ok_or_else(AuthError::unavailable)?;
                // O banco calculou o término pela mesma política; divergência é defeito.
                if civil(&saved.end_date) != Some(term.end) {
                    return Err(AuthError::unavailable());
                }
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("contract_start_order_prepared")
                        .after("numero_ordem_inicio", title_of(saved.number))
                        .after("emissao", show(issued))
                        .after("inicio_execucao", show(start))
                        .after("termino_execucao", show(term.end))
                        .after("prazo_execucao", so::term_label(quantity, unit))
                        .after("cronograma", schedule_title(cur.number))
                        .after(
                            "documento_ordem",
                            format!("{} (versão {})", doc.title, doc.number),
                        )
                        .after("valor_informado", money_label(&saved.declared_value)),
                )
                .await?;
                let value =
                    l.c.declared_value
                        .as_deref()
                        .and_then(parse_money)
                        .ok_or_else(AuthError::unavailable)?;
                let mut blocked = impeded(tx, tenant, &saved, l).await?;
                blocked.push(actor.id);
                let people = inbox::start_order_prepared(
                    tx, tenant, contract, order, actor.id, &blocked, value,
                )
                .await?;
                let who = if people == 0 {
                    format!(" {NOBODY_AUTHORIZES}")
                } else {
                    String::new()
                };
                Ok(format!(
                    "{} preparada: execução de {} a {} ({}). A situação continua A iniciar até a autorização por quem tem Formalizar contrato.{who}",
                    title_of(saved.number),
                    show(start),
                    show(term.end),
                    so::term_label(quantity, unit)
                ))
            }
            ContractCommand::AuthorizeStartOrder {
                order_id,
                order_version,
                ..
            } => {
                let oid = id(order_id)?;
                let r = starts
                    .find(oid)
                    .filter(|r| r.state == "draft")
                    .ok_or_else(order_missing)?;
                if tx
                    .contract_start_order_lock(tenant, oid)
                    .await?
                    .map(|(v, _)| v)
                    != Some(*order_version)
                    || r.version != *order_version
                {
                    return Err(order_stale());
                }
                if !not_started {
                    return Err(status_conflict(l, true));
                }
                // Revisão 027-fix, I-1: preparar outra não resolve quando o prazo já não
                // cabe na vigência depois do último registro de situação.
                if let Some((last, to)) = no_room(l)
                    .filter(|(last, _)| civil(&r.start_date).is_some_and(|start| start < *last))
                {
                    return Err(AuthError::new(
                        AuthErrorKind::Conflict,
                        "contract_start_no_room",
                        format!(
                            "{} Descartar esta ordem e preparar outra não resolve. Nada foi gravado.",
                            no_room_text(last, to)
                        ),
                    ));
                }
                if r.contract_version != l.c.version {
                    return Err(conflict(
                        "contract_start_changed",
                        "O contrato mudou depois da preparação. A gestão precisa descartar esta ordem e preparar outra. Nada foi gravado.",
                    ));
                }
                let cur = l
                    .schedules
                    .approved()
                    .filter(|c| c.id == r.schedule_id && c.version == r.schedule_version)
                    .ok_or_else(|| {
                        conflict(
                            "contract_start_changed",
                            "O cronograma aprovado mudou depois da preparação. A gestão precisa descartar esta ordem e preparar outra. Nada foi gravado.",
                        )
                    })?;
                let start = civil(&r.start_date).ok_or_else(AuthError::unavailable)?;
                let issued = civil(&r.issued_on).ok_or_else(AuthError::unavailable)?;
                let (quantity, unit) = unit_of(&l.c)?;
                let term = so::check_authorize(
                    &Order {
                        issued_on: issued,
                        start,
                        quantity,
                        unit,
                    },
                    &frame_of(l, cur)?,
                )
                .map_err(start_rule)?;
                if starts.checks.get(&oid).and_then(|c| c.document_signed) != Some(true) {
                    return Err(conflict(
                        "contract_start_document",
                        "O documento da ordem deixou de estar assinado na versão vigente. A gestão precisa descartar esta ordem e preparar outra com o documento assinado. Nada foi gravado.",
                    ));
                }
                if !effective_manager(tx, tenant, l).await? {
                    return Err(conflict(
                        "contract_start_manager",
                        "O contrato está sem gestor ativo com Gerir contrato vigente: a execução não começa sem responsável pela gestão. Peça ao administrador da empresa para indicar um gestor. Nada foi gravado.",
                    ));
                }
                let technical = Box::pin(technical_pending(tx, tenant, l, start)).await?;
                if !technical.is_empty() {
                    return Err(conflict(
                        "contract_start_technical",
                        &format!(
                            "A execução não começa com exigência técnica pendente. {} Nada foi gravado.",
                            technical.join(" ")
                        ),
                    ));
                }
                let value =
                    l.c.declared_value
                        .as_deref()
                        .and_then(parse_money)
                        .ok_or_else(AuthError::unavailable)?;
                let now = tx.now().await?;
                let blocked = impeded(tx, tenant, r, l).await?;
                let (grant, grant_version) = match Box::pin(access::formalize_authority(
                    tx,
                    tenant,
                    actor.id,
                    contract,
                    (r.id, r.version),
                    r.created_by,
                    blocked,
                    value,
                    now,
                ))
                .await?
                {
                    access::Authority::Granted(g) => g,
                    access::Authority::Conflict => return Err(start_manager_conflict()),
                    access::Authority::Limit => {
                        return Err(forbidden(
                            "contract_limit",
                            "Sua alçada não cobre o valor deste contrato. A pendência continua para quem tem alçada. Nada foi gravado.",
                        ));
                    }
                    access::Authority::Denied => return Err(start_denied()),
                };
                match tx
                    .contract_start_order_update(
                        tenant,
                        oid,
                        r.version,
                        &StartOrderChange::Authorize {
                            grant,
                            grant_version,
                        },
                        actor.id,
                    )
                    .await?
                {
                    Saved::Done => {}
                    Saved::Stale => return Err(order_stale()),
                    _ => {
                        return Err(conflict(
                            "contract_start_refused",
                            "A autorização foi recusada na conferência final: situação, cronograma, documento, gestão, exigências técnicas, alçada ou segregação mudaram agora. Atualize a página e confira as pendências. Nada foi gravado.",
                        ));
                    }
                }
                let version = l.c.version;
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("contract_start_order_authorized")
                        .versions(Some(version), version + 1)
                        .after("numero_ordem_inicio", title_of(r.number))
                        .after("emissao", show(issued))
                        .after("inicio_execucao", show(start))
                        .after("termino_execucao", show(term.end))
                        .after("prazo_execucao", so::term_label(quantity, unit))
                        .after("cronograma", schedule_title(r.schedule_number))
                        .after("documento_ordem", document_label(l, r))
                        .after("valor_informado", money_label(&r.declared_value))
                        .after("situacao_execucao", "Em andamento"),
                )
                .await?;
                let managers: BTreeSet<Uuid> = l
                    .managers
                    .iter()
                    .filter(|m| m.inactivated_at.is_none())
                    .map(|m| m.user_id)
                    .collect();
                inbox::start_order_settled(tx, tenant, contract, oid, &managers, true, actor.id)
                    .await?;
                Ok(format!(
                    "Início autorizado pela {}: a situação passou para Em andamento, com execução a partir de {} e término previsto em {}. A vigência do contrato não mudou.",
                    title_of(r.number).to_lowercase(),
                    show(start),
                    show(term.end)
                ))
            }
            ContractCommand::DiscardStartOrder {
                order_id,
                order_version,
                reason,
                ..
            } => {
                let oid = id(order_id)?;
                let r = starts
                    .find(oid)
                    .filter(|r| r.state == "draft")
                    .ok_or_else(order_missing)?;
                if tx
                    .contract_start_order_lock(tenant, oid)
                    .await?
                    .map(|(v, _)| v)
                    != Some(*order_version)
                    || r.version != *order_version
                {
                    return Err(order_stale());
                }
                let why = so::discard_reason(reason)
                    .map_err(|e| input(&format!("{e} Nada foi gravado.")))?;
                match tx
                    .contract_start_order_update(
                        tenant,
                        oid,
                        r.version,
                        &StartOrderChange::Discard(&why),
                        actor.id,
                    )
                    .await?
                {
                    Saved::Done => {}
                    Saved::Stale => return Err(order_stale()),
                    _ => {
                        return Err(conflict(
                            "contract_start_refused",
                            "O descarte foi recusado: a ordem saiu de preparação ou você deixou de ser gestor agora. Atualize a página. Nada foi gravado.",
                        ));
                    }
                }
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("contract_start_order_discarded")
                        .after("numero_ordem_inicio", title_of(r.number))
                        .after("emissao", br_date(&r.issued_on))
                        .after("inicio_execucao", br_date(&r.start_date))
                        .after("termino_execucao", br_date(&r.end_date))
                        .after(
                            "prazo_execucao",
                            so::term_label(
                                u32::try_from(r.term_quantity).unwrap_or(0),
                                TermUnit::parse(&r.term_unit).unwrap_or(TermUnit::Days),
                            ),
                        )
                        .after("cronograma", schedule_title(r.schedule_number))
                        .after("documento_ordem", document_label(l, r))
                        .after("valor_informado", money_label(&r.declared_value))
                        .after("motivo_descarte_ordem_inicio", why),
                )
                .await?;
                inbox::start_order_settled(
                    tx,
                    tenant,
                    contract,
                    oid,
                    &BTreeSet::new(),
                    false,
                    actor.id,
                )
                .await?;
                Ok(format!(
                    "{} descartada. Nada foi apagado: a ordem fica no histórico e a situação continua A iniciar.",
                    title_of(r.number)
                ))
            }
            _ => Err(AuthError::unavailable()),
        }
    }
}

pub(super) fn start_denied() -> AuthError {
    forbidden(
        "contract_start_denied",
        "Autorizar o início é de quem tem Formalizar contrato neste contrato, com alçada para o valor. Peça o vínculo ao administrador da empresa. Nada foi gravado.",
    )
}

#[cfg(test)]
mod tests {
    /// Revisão 027-fix, m2: as mensagens dizem o conjunto real de impedidos e a quem o
    /// administrador pode dar o vínculo.
    #[test]
    fn segregation_texts_match_the_impeded_set() {
        for text in [super::AUTHORIZE_CONFLICT, super::NOBODY_AUTHORIZES] {
            assert!(text.contains("ligação por delegação"), "{text}");
            assert!(!text.contains('\u{2014}') && !text.contains('\u{2013}'));
        }
        assert!(super::AUTHORIZE_CONFLICT.contains("gere ou geriu este contrato"));
        assert!(super::NOBODY_AUTHORIZES.contains("nunca teve Gerir contrato neste contrato"));
    }
}
