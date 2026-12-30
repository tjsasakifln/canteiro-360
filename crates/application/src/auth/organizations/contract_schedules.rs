//! Cronograma contratual e versões de planejamento (issue 26; CR-01 adaptada, CR-02;
//! cálculos 9 e 10; decisão 0024).
//!
//! - só o contrato formalizado tem cronograma; o cronograma zero é a proposta original,
//!   com datas, calendário e valor gravados pelo banco a partir do contrato;
//! - reprogramação tem número maior que zero, motivo, vigência e referência do contrato;
//!   término diferente exige instrumento assinado próprio e memória, sem passar da vigência;
//! - o gestor distribui percentuais por grupo e período; o valor do período é calculado no
//!   servidor por maiores restos; períodos encerrados até a vigência ficam como estavam;
//! - quem tem Aprovar alteração, com segundo fator, sem ter editado a versão, sem ser gestor
//!   e sem ligação por delegação, aprova; aprovada ou descartada, a versão é definitiva;
//! - a ficha mostra original, vigente e proposta lado a lado, tabela e gráfico equivalentes,
//!   marcos e a exportação; nenhuma execução é pressuposta.
use super::*;
use crate::auth::organizations::SheetExportFile;
use canteiro_domain::budget::Closure;
use canteiro_domain::calendar::CalendarPeriod;
use canteiro_domain::contract_schedule::{self as cs, Role, State};
use canteiro_domain::decimal::ExactDecimal;
use canteiro_persistence::contract_schedules::*;
use sha2::Digest as _;

pub(super) struct Schedules {
    rows: Vec<StoredSchedule>,
    periods: Vec<StoredSchedulePeriod>,
    groups: Vec<StoredScheduleGroup>,
    cells: BTreeMap<(Uuid, Uuid), StoredScheduleCell>,
    /// Fechamento conferido pelo banco, para a versão em preparação.
    ready: BTreeMap<Uuid, bool>,
}

pub(super) async fn load_schedules(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    contract: Uuid,
) -> Result<Schedules, AuthError> {
    let rows = tx.contract_schedules(tenant, contract).await?;
    let mut ready = BTreeMap::new();
    for r in rows.iter().filter(|r| r.state == "draft") {
        ready.insert(r.id, tx.contract_schedule_checks(tenant, r.id).await?);
    }
    Ok(Schedules {
        periods: tx.contract_schedule_periods(tenant, contract).await?,
        groups: tx.contract_schedule_groups(tenant, contract).await?,
        cells: tx
            .contract_schedule_cells(tenant, contract)
            .await?
            .into_iter()
            .map(|c| ((c.group_id, c.period_id), c))
            .collect(),
        rows,
        ready,
    })
}

fn civil(value: &str) -> Option<CivilDate> {
    CivilDate::from_str(value).ok()
}

fn dec(value: &str) -> ExactDecimal {
    ExactDecimal::from_str(value).unwrap_or(ExactDecimal::ZERO)
}

fn pct_label(value: ExactDecimal) -> String {
    format!(
        "{}%",
        format_decimal_pt_br(&value.fixed_text(2).unwrap_or_default())
    )
}

fn title_of(number: i32) -> String {
    if number == 0 {
        "Cronograma zero".into()
    } else {
        format!("Reprogramação {number}")
    }
}

pub(super) fn manager_conflict() -> AuthError {
    conflict(
        "contract_schedule_conflict",
        "Quem gere o contrato, quem preparou ou distribuiu a versão e quem está ligado a essas pessoas por delegação não aprovam o cronograma. Peça a outra pessoa com Aprovar alteração neste contrato. Nada foi gravado.",
    )
}

fn not_formalized() -> AuthError {
    conflict(
        "contract_schedule_unavailable",
        "O cronograma contratual começa com o contrato formalizado: antes disso, datas e valores ainda podem mudar. Formalize o contrato e volte aqui. Nada foi gravado.",
    )
}

fn schedule_missing() -> AuthError {
    conflict(
        "contract_schedule_missing",
        "Esta versão do cronograma não está mais em preparação (foi aprovada ou descartada agora). Atualize a página. Nada foi gravado.",
    )
}

fn schedule_stale() -> AuthError {
    AuthError::new(
        AuthErrorKind::Conflict,
        "version_conflict",
        "O cronograma foi alterado por outra pessoa depois que você abriu a tela. O que você digitou continua na tela; atualize para conferir e envie de novo. Nada foi gravado.",
    )
}

fn schedule_rule(error: cs::ScheduleError) -> AuthError {
    input(&format!("{error} Nada foi gravado."))
}

impl Schedules {
    fn current(&self) -> Option<&StoredSchedule> {
        self.rows
            .iter()
            .filter(|r| r.state == "approved")
            .max_by_key(|r| r.number)
    }
    fn original(&self) -> Option<&StoredSchedule> {
        self.rows
            .iter()
            .find(|r| r.state == "approved" && r.number == 0)
    }
    fn open(&self) -> Option<&StoredSchedule> {
        self.rows.iter().find(|r| r.state == "draft")
    }
    fn find(&self, id: Uuid) -> Option<&StoredSchedule> {
        self.rows.iter().find(|r| r.id == id)
    }
    fn periods_of(&self, id: Uuid) -> Vec<&StoredSchedulePeriod> {
        self.periods
            .iter()
            .filter(|p| p.schedule_id == id)
            .collect()
    }
    fn groups_of(&self, id: Uuid) -> Vec<&StoredScheduleGroup> {
        self.groups.iter().filter(|g| g.schedule_id == id).collect()
    }
    fn role(&self, r: &StoredSchedule) -> Role {
        cs::role(
            r.number,
            State::parse(&r.state).unwrap_or(State::Discarded),
            self.current().map(|c| c.number),
        )
    }
    fn calendar(&self, id: Uuid) -> Vec<CalendarPeriod> {
        self.periods_of(id)
            .iter()
            .filter_map(|p| {
                Some(CalendarPeriod {
                    start: civil(&p.start_date)?,
                    end: civil(&p.end_date)?,
                    days: u32::try_from(p.days).ok()?,
                    residual: p.residual,
                })
            })
            .collect()
    }
    /// Períodos encerrados até a vigência da reprogramação, na ordem dos períodos.
    fn frozen_of(&self, id: Uuid) -> Vec<bool> {
        let Some(r) = self.find(id) else {
            return vec![];
        };
        let effective = (r.number > 0).then(|| civil(&r.effective_from)).flatten();
        self.calendar(id)
            .iter()
            .map(|p| cs::frozen(r.number, p.end, effective))
            .collect()
    }
    /// Grupos da versão para as regras puras, com percentuais e valores na ordem dos
    /// períodos.
    fn domain_groups(&self, id: Uuid) -> Vec<cs::Group> {
        let periods = self.periods_of(id);
        let frozen: Vec<bool> = self.frozen_of(id);
        self.groups_of(id)
            .iter()
            .map(|g| {
                let cells: Vec<Option<&StoredScheduleCell>> = periods
                    .iter()
                    .map(|p| self.cells.get(&(g.id, p.id)))
                    .collect();
                cs::Group {
                    title: format!("{} {}", g.group_code, g.title),
                    base: parse_money(&g.base_amount).unwrap_or_else(zero_money),
                    percents: cells
                        .iter()
                        .map(|c| c.map_or(ExactDecimal::ZERO, |c| dec(&c.percent)))
                        .collect(),
                    amounts: cells
                        .iter()
                        .map(|c| c.map_or(ExactDecimal::ZERO, |c| dec(&c.amount)))
                        .collect(),
                    frozen: frozen.clone(),
                }
            })
            .collect()
    }

    /// O que impede aprovar a versão, na aplicação e na conferência do banco.
    fn issues(&self, r: &StoredSchedule, contract_total: Option<Money>) -> Vec<String> {
        let Some(total) = contract_total else {
            return vec!["O contrato não tem serviços com valor para distribuir.".into()];
        };
        let mut out: Vec<String> = cs::issues(&self.domain_groups(r.id), total)
            .iter()
            .map(ToString::to_string)
            .collect();
        // Os períodos gravados pelo banco são os mesmos que a regra calcula.
        let expected = match (
            civil(&r.start_date),
            civil(&r.end_date),
            cs::parse_policy(&r.calendar_policy),
        ) {
            (Some(s), Some(e), Some(p)) => cs::periods(s, e, p).ok(),
            _ => None,
        };
        if expected.as_deref() != Some(self.calendar(r.id).as_slice()) {
            out.push("Os períodos gravados não conferem com o calendário do contrato. Descarte esta versão e abra outra.".into());
        }
        if out.is_empty() && self.ready.get(&r.id) == Some(&false) {
            out.push(
                "A conferência do cronograma não fechou. Atualize a página e confira os grupos."
                    .into(),
            );
        }
        out
    }

    #[allow(clippy::too_many_lines)]
    fn version_view(
        &self,
        r: &StoredSchedule,
        l: &Loaded,
        manager: bool,
        approve: &BTreeMap<Uuid, (bool, String)>,
        see: &dyn Fn(Option<Uuid>) -> bool,
    ) -> ScheduleVersionView {
        let role = self.role(r);
        let periods = self.periods_of(r.id);
        let groups = self.domain_groups(r.id);
        let calendar = self.calendar(r.id);
        let effective = (r.number > 0).then(|| civil(&r.effective_from)).flatten();
        let totals = cs::totals(&groups, periods.len());
        let cumulative = cs::cumulative(&totals, dec(&r.base_total));
        let draft = r.state == "draft";
        let text = |t: &Option<String>, by: Option<Uuid>| match t {
            Some(v) if see(by) => v.clone(),
            Some(_) => super::REASON_HIDDEN.to_owned(),
            None => String::new(),
        };
        let instrument = r
            .document_id
            .map(|d| {
                l.documents
                    .iter()
                    .find(|x| x.id == d)
                    .map(|x| format!("{} (versão {})", x.title, x.number))
                    .unwrap_or_else(|| "Documento fora do seu acesso ou retirado".into())
            })
            .unwrap_or_default();
        let (can_approve, approve_blocker) = approve
            .get(&r.id)
            .cloned()
            .unwrap_or((false, String::new()));
        ScheduleVersionView {
            id: r.id.to_string(),
            version: r.version,
            number: r.number,
            title: title_of(r.number),
            role: role.code().into(),
            role_label: role.label().into(),
            calendar: cs::parse_policy(&r.calendar_policy)
                .map(cs::calendar_label)
                .unwrap_or_default()
                .into(),
            start: br_date(&r.start_date),
            end: br_date(&r.end_date),
            days: format!(
                "{} dias corridos",
                calendar.iter().map(|p| p.days).sum::<u32>()
            ),
            effective_from: br_date(&r.effective_from),
            reason: text(&r.reason, Some(r.created_by)),
            memory: text(&r.memory, Some(r.created_by)),
            instrument,
            reference: format!(
                "Contrato {}, versão {} da ficha",
                r.contract_code, r.contract_version
            ),
            base_total: money_label(&r.base_total),
            periods: periods
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    let frozen =
                        civil(&p.end_date).is_some_and(|end| cs::frozen(r.number, end, effective));
                    let c = cumulative.get(i).copied().unwrap_or(ExactDecimal::ZERO);
                    SchedulePeriodView {
                        label: format!(
                            "{}: {} a {}",
                            p.position,
                            br_date(&p.start_date),
                            br_date(&p.end_date)
                        ),
                        start: br_date(&p.start_date),
                        end: br_date(&p.end_date),
                        days: p.days,
                        residual: p.residual,
                        frozen,
                        total: money_label(
                            &totals
                                .get(i)
                                .copied()
                                .unwrap_or(ExactDecimal::ZERO)
                                .to_string(),
                        ),
                        cumulative: pct_label(c),
                        cumulative_value: c.fixed_text(2).unwrap_or_default(),
                    }
                })
                .collect(),
            groups: self
                .groups_of(r.id)
                .iter()
                .zip(&groups)
                .map(|(g, dg)| {
                    let closure = cs::closure(&dg.percents).unwrap_or(Closure::Empty);
                    ScheduleGroupView {
                        id: g.id.to_string(),
                        title: dg.title.clone(),
                        base: money_label(&g.base_amount),
                        closure: closure.text(),
                        closed: closure == Closure::Closed,
                        cells: dg
                            .percents
                            .iter()
                            .zip(&dg.amounts)
                            .map(|(p, a)| ScheduleCellView {
                                percent: p.fixed_text(2).unwrap_or_default(),
                                percent_label: pct_label(*p),
                                amount: money_label(&a.to_string()),
                            })
                            .collect(),
                    }
                })
                .collect(),
            milestones: cs::milestones(&calendar, &groups, effective)
                .iter()
                .map(|m| format!("{}: {}", m.on.as_naive_date().format("%d/%m/%Y"), m.label))
                .collect(),
            issues: if draft {
                self.issues(r, l.services.total())
            } else {
                vec![]
            },
            opened: format!("Aberta em {}", br_time(r.created_at)),
            decided: match (r.approved_at, r.discarded_at) {
                (Some(at), _) => format!(
                    "Aprovada em {} por quem aprova alterações do contrato",
                    br_time(at)
                ),
                (_, Some(at)) => format!(
                    "Descartada em {}. Motivo: {}",
                    br_time(at),
                    text(&r.discard_reason, r.discarded_by)
                ),
                _ => String::new(),
            },
            can_edit: draft && manager,
            can_approve,
            approve_blocker,
            can_discard: draft && manager,
        }
    }

    /// Original, vigente e proposta lado a lado, por período: valor do período e
    /// percentual acumulado. A versão inicial nunca sai da comparação (critério 4).
    fn comparison(&self) -> (Vec<String>, Vec<ComparisonRow>) {
        let mut cols: Vec<&StoredSchedule> = Vec::new();
        if let Some(o) = self.original() {
            cols.push(o);
        }
        if let Some(c) = self.current().filter(|c| c.number > 0) {
            cols.push(c);
        }
        if let Some(p) = self.open().filter(|p| p.number > 0) {
            cols.push(p);
        }
        if cols.len() < 2 {
            return (vec![], vec![]);
        }
        let heads = cols
            .iter()
            .map(|r| format!("{} ({})", title_of(r.number), self.role(r).label()))
            .collect();
        let data: Vec<(
            Vec<&StoredSchedulePeriod>,
            Vec<ExactDecimal>,
            Vec<ExactDecimal>,
        )> = cols
            .iter()
            .map(|r| {
                let groups = self.domain_groups(r.id);
                let periods = self.periods_of(r.id);
                let totals = cs::totals(&groups, periods.len());
                let cumulative = cs::cumulative(&totals, dec(&r.base_total));
                (periods, totals, cumulative)
            })
            .collect();
        let longest = data.iter().map(|d| d.0.len()).max().unwrap_or(0);
        let rows = (0..longest)
            .map(|i| {
                let label = data
                    .iter()
                    .rev()
                    .find_map(|d| d.0.get(i))
                    .map(|p| format!("{}: até {}", p.position, br_date(&p.end_date)))
                    .unwrap_or_default();
                ComparisonRow {
                    period: label,
                    values: data
                        .iter()
                        .map(|(p, t, c)| match (p.get(i), t.get(i), c.get(i)) {
                            (Some(p), Some(t), Some(c)) => format!(
                                "{} até {}; {} acumulado",
                                money_label(&t.to_string()),
                                br_date(&p.end_date),
                                pct_label(*c)
                            ),
                            _ => "Sem período".into(),
                        })
                        .collect(),
                }
            })
            .collect();
        (heads, rows)
    }

    pub(super) fn view(
        &self,
        l: &Loaded,
        manager: bool,
        approve: &BTreeMap<Uuid, (bool, String)>,
        see: &dyn Fn(Option<Uuid>) -> bool,
    ) -> ScheduleView {
        let formalized = state_of(&l.c) == InstrumentState::Formalized;
        let policy =
            l.c.calendar_policy
                .as_deref()
                .and_then(cs::parse_policy)
                .map(cs::calendar_label)
                .unwrap_or_default();
        if !formalized {
            return ScheduleView {
                note: "O cronograma contratual começa com o contrato formalizado. Até lá, datas e valores ainda podem mudar.".into(),
                calendar: policy.into(),
                ruleset: cs::RULESET.into(),
                ..ScheduleView::default()
            };
        }
        let open_zero = self.current().is_none();
        let open_blocker = if !manager {
            "Só gestor ativo do contrato abre versão de cronograma.".to_owned()
        } else if self.open().is_some() {
            "Já há uma versão em preparação. Peça a aprovação a quem aprova alterações neste contrato ou descarte a versão antes de abrir outra."
                .to_owned()
        } else {
            String::new()
        };
        let (comparison_heads, comparison) = self.comparison();
        ScheduleView {
            available: true,
            note: if open_zero {
                "O cronograma zero conserva a proposta original: começa no início da execução, termina no término do contrato e distribui o valor formalizado. Aprovado, não muda mais; mudanças viram reprogramação numerada.".into()
            } else if l.starts.authorized().is_some() {
                format!(
                    "Reprogramar abre nova versão numerada, com motivo e vigência. {STARTED_END} Repita o término vigente, {}. A versão original e as anteriores ficam preservadas para comparação.",
                    self.current()
                        .map(|c| br_date(&c.end_date))
                        .unwrap_or_default()
                )
            } else {
                "Reprogramar abre nova versão numerada, com motivo e vigência. A versão original e as anteriores ficam preservadas para comparação; nenhuma execução é presumida.".into()
            },
            calendar: policy.into(),
            versions: self
                .rows
                .iter()
                .rev()
                .map(|r| self.version_view(r, l, manager, approve, see))
                .collect(),
            comparison,
            comparison_heads,
            can_open: open_blocker.is_empty(),
            open_zero,
            open_blocker,
            documents: if manager && (l.starts.authorized().is_none() || l.pauses.has_approved()) {
                let used: BTreeSet<Uuid> = l
                    .starts
                    .documents_used()
                    .union(&l.pauses.documents_used())
                    .copied()
                    .collect();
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
            },
            current_end: self
                .current()
                .map(|c| c.end_date.clone())
                .unwrap_or_default(),
            valid_to: l.c.valid_to.clone().unwrap_or_default(),
            today: l.today.to_string(),
            ruleset: cs::RULESET.into(),
        }
    }

    /// Pessoas impedidas de aprovar a versão: quem a editou e os gestores do contrato.
    pub(super) fn impeded(&self, r: &StoredSchedule, l: &Loaded) -> Vec<Uuid> {
        let mut out: BTreeSet<Uuid> = r.editors.iter().copied().collect();
        out.insert(r.created_by);
        out.extend(l.managers.iter().map(|m| m.user_id));
        out.into_iter().collect()
    }

    pub(super) fn draft(&self) -> Option<&StoredSchedule> {
        self.open()
    }

    /// Issue 30: grupos (código e título) da versão aprovada vigente, frentes parciais da
    /// paralisação.
    pub(super) fn approved_groups(&self) -> Vec<(String, String)> {
        self.current()
            .map(|c| {
                self.groups_of(c.id)
                    .into_iter()
                    .map(|g| (g.group_code.clone(), g.title.clone()))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Issue 27: versão aprovada vigente (a de maior número), base da ordem de início.
    pub(super) fn approved(&self) -> Option<&StoredSchedule> {
        self.current()
    }

    /// Revisão 030, M1: número da versão aprovada com este término, aprovada a partir do
    /// instante dado (a reprogramação sustentada por um registro de ajuste aprovado).
    pub(super) fn approved_since(
        &self,
        end: &str,
        since: chrono::DateTime<chrono::Utc>,
    ) -> Option<i32> {
        self.rows
            .iter()
            .filter(|r| r.state == "approved" && r.end_date == end)
            .filter(|r| r.approved_at.is_some_and(|a| a >= since))
            .map(|r| r.number)
            .max()
    }

    /// Issue 27: documentos usados por versões não descartadas do cronograma.
    pub(super) fn documents_used(&self) -> BTreeSet<Uuid> {
        self.rows
            .iter()
            .filter(|r| r.state != "discarded")
            .filter_map(|r| r.document_id)
            .collect()
    }
}

/// Revisão 027, M3: depois da ordem de início autorizada, a reprogramação mantém o término
/// da versão vigente (decisão 0025, opção mais restritiva, pendente de confirmação).
/// Issue 30 (decisão 0028): o novo término de um registro de ajuste de prazo aprovado e ainda
/// não aplicado também serve, para o cronograma acompanhar o prazo formal.
fn started_end_change(l: &Loaded, end: &str) -> bool {
    l.starts.authorized().is_some()
        && l.schedules
            .current()
            .is_some_and(|c| c.end_date.as_str() != end)
        && !l.pauses.approved_end(end)
}
const STARTED_END: &str = "A execução já começou pela ordem de início: depois do início, a reprogramação mantém o término da versão vigente ou usa o novo término de um registro de ajuste de prazo aprovado e ainda não aplicado, na seção Paralisação. Outra mudança do prazo de execução depende de aditivo, que ainda não existe nesta versão.";

fn zero_money() -> Money {
    Money::new(ExactDecimal::ZERO).expect("zero é um valor válido")
}

/// Pode aprovar a versão em preparação agora, e o motivo quando não pode.
pub(super) async fn approval_state(
    tx: &mut AuthTransaction,
    actor: &Actor,
    tenant: Uuid,
    l: &Loaded,
    approver: bool,
    manages: bool,
) -> Result<BTreeMap<Uuid, (bool, String)>, AuthError> {
    let mut out = BTreeMap::new();
    let Some(r) = l.schedules.draft() else {
        return Ok(out);
    };
    if !approver {
        return Ok(out);
    }
    let blocker = if manages {
        "Você gere este contrato. Outra pessoa com Aprovar alteração, que não gere o contrato, precisa aprovar.".to_owned()
    } else if !actor.mfa {
        "Aprovar o cronograma exige a verificação em duas etapas nesta sessão.".to_owned()
    } else if !l.schedules.issues(r, l.services.total()).is_empty() {
        "A versão ainda não fecha. A gestão do contrato precisa completar a distribuição."
            .to_owned()
    } else if r.number > 0 && civil(&r.effective_from).is_some_and(|e| e < l.today) {
        "A vigência desta proposta já passou. A gestão precisa descartar e abrir outra.".to_owned()
    } else if r.number > 0 && started_end_change(l, &r.end_date) {
        format!(
            "{STARTED_END} A gestão precisa descartar esta proposta e, se for preciso redistribuir, abrir outra com o término vigente."
        )
    } else {
        let now = tx.now().await?;
        match Box::pin(access::schedule_authority(
            tx,
            tenant,
            actor.id,
            l.c.id,
            (r.id, r.version),
            r.created_by,
            l.schedules.impeded(r, l),
            now,
        ))
        .await?
        {
            access::Authority::Granted(_) => String::new(),
            access::Authority::Conflict => "Você preparou ou distribuiu esta versão, é gestor do contrato ou tem ligação por delegação com essas pessoas. Outra pessoa com Aprovar alteração precisa aprovar.".into(),
            access::Authority::Limit | access::Authority::Denied => {
                "Seu vínculo não permite aprovar alterações deste contrato agora.".into()
            }
        }
    };
    out.insert(r.id, (blocker.is_empty(), blocker));
    Ok(out)
}

/// Recalcula os valores por período de cada grupo da versão recém-aberta: os encerrados
/// ficam com o valor copiado, e o que sobra do valor-base é repartido entre os livres
/// (revisão 026, B-1). Devolve o número de grupos e os grupos que não fecham 100% depois
/// da cópia (revisão 026, I-2).
async fn recalculate(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    sc: &Schedules,
    sid: Uuid,
) -> Result<(usize, Vec<String>), AuthError> {
    let periods = sc.periods_of(sid);
    let groups = sc.domain_groups(sid);
    let stored = sc.groups_of(sid);
    let mut incomplete = Vec::new();
    for (g, row) in groups.iter().zip(&stored) {
        if !matches!(cs::closure(&g.percents), Ok(Closure::Closed)) {
            incomplete.push(g.title.clone());
        }
        let wanted = g.expected().map_err(schedule_rule)?;
        for ((p, want), have) in periods.iter().zip(&wanted).zip(&g.amounts) {
            if want == have {
                continue;
            }
            let pct = sc
                .cells
                .get(&(row.id, p.id))
                .map(|c| c.percent.clone())
                .ok_or_else(AuthError::unavailable)?;
            let amt = want.fixed_text(2).map_err(|_| AuthError::unavailable())?;
            match tx
                .contract_schedule_cell(tenant, row.id, p.id, &pct, &amt)
                .await?
            {
                Saved::Done => {}
                Saved::Refused => {
                    return Err(conflict(
                        "contract_schedule_cell_refused",
                        "A versão não pôde ser aberta: o valor recalculado de um período não conferiu com a regra do banco. Nada foi gravado. Informe o suporte com o número do contrato.",
                    ));
                }
                other => done(other)?,
            }
        }
    }
    Ok((stored.len(), incomplete))
}

impl AuthService {
    /// Atos do cronograma, com o contrato travado e a versão do contrato conferida por
    /// `contract_apply`.
    #[allow(clippy::too_many_lines)]
    pub(super) async fn contract_schedule_apply(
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
                .after("regras", cs::RULESET)
        };
        let total = l.services.total().ok_or_else(|| {
            conflict(
                "contract_schedule_no_value",
                "O contrato não tem serviços com valor para distribuir. Nada foi gravado.",
            )
        })?;
        // Trava a versão depois do contrato (já travado), sempre nessa ordem.
        let locked = |sid: &str| -> Result<Uuid, AuthError> { id(sid) };
        match command {
            ContractCommand::OpenSchedule {
                end_date,
                effective_from,
                reason,
                document_id,
                memory,
                ..
            } => {
                if l.schedules.draft().is_some() {
                    return Err(conflict(
                        "contract_schedule_open",
                        "Já há uma versão do cronograma em preparação. Peça a aprovação a quem aprova alterações neste contrato ou descarte a versão antes de abrir outra. Nada foi gravado.",
                    ));
                }
                if l.c.declared_value.as_deref().and_then(parse_money) != Some(total) {
                    return Err(conflict(
                        "contract_schedule_value",
                        "O valor informado do contrato não confere com os serviços contratados. O cronograma não pode ser aberto; fale com o suporte. Nada foi gravado.",
                    ));
                }
                let start =
                    l.c.execution_start
                        .as_deref()
                        .and_then(civil)
                        .ok_or_else(AuthError::unavailable)?;
                let policy =
                    l.c.calendar_policy
                        .as_deref()
                        .and_then(cs::parse_policy)
                        .ok_or_else(AuthError::unavailable)?;
                let mut opening = ScheduleOpening::default();
                let (end, effective, number) = match l.schedules.current() {
                    None => {
                        if [end_date, effective_from, reason, document_id, memory]
                            .iter()
                            .any(|v| !v.trim().is_empty())
                        {
                            return Err(input(
                                "O cronograma zero usa as datas e o valor do contrato formalizado. Término, vigência, motivo e instrumento valem só para reprogramação. Nada foi gravado.",
                            ));
                        }
                        let end =
                            l.c.execution_end
                                .as_deref()
                                .and_then(civil)
                                .ok_or_else(AuthError::unavailable)?;
                        (end, start, 0)
                    }
                    Some(cur) => {
                        let end = opt_date(end_date, "Término: informe uma data válida.")?
                            .ok_or_else(|| {
                                input("Informe o término da reprogramação. Para manter o prazo, repita o término da versão vigente. Nada foi gravado.")
                            })?;
                        let effective = opt_date(
                            effective_from,
                            "Vigência: informe uma data válida.",
                        )?
                        .ok_or_else(|| {
                            input("Informe a partir de quando a reprogramação vale. Nada foi gravado.")
                        })?;
                        if started_end_change(l, &end.to_string()) {
                            return Err(conflict(
                                "contract_schedule_started",
                                &format!(
                                    "{STARTED_END} Para redistribuir, repita o término vigente, {}. Nada foi gravado.",
                                    br_date(&cur.end_date)
                                ),
                            ));
                        }
                        let doc = opt_uuid(document_id, "Escolha o instrumento da lista.")?;
                        // Revisão 027, M2: documento de ordem de início viva não serve.
                        let used: BTreeSet<Uuid> = l
                            .starts
                            .documents_used()
                            .union(&l.pauses.documents_used())
                            .copied()
                            .collect();
                        let chosen = match doc {
                            Some(d) => Some(
                                l.documents
                                    .iter()
                                    .find(|x| {
                                        x.id == d
                                            && x.signed
                                            && Some(x.id) != l.c.document_id
                                            && !used.contains(&x.id)
                                    })
                                    .ok_or_else(|| {
                                        input("O instrumento de prorrogação é um documento da categoria Contrato desta referência, com assinatura registrada, diferente do contrato original e da ordem de início. Escolha da lista. Nada foi gravado.")
                                    })?,
                            ),
                            None => None,
                        };
                        let frame = cs::Frame {
                            start,
                            valid_to: l
                                .c
                                .valid_to
                                .as_deref()
                                .and_then(civil)
                                .ok_or_else(AuthError::unavailable)?,
                            current_end: civil(&cur.end_date).ok_or_else(AuthError::unavailable)?,
                            current_effective: civil(&cur.effective_from)
                                .ok_or_else(AuthError::unavailable)?,
                            today: l.today,
                        };
                        cs::check_reprogramming(
                            &cs::Reprogramming {
                                reason,
                                effective_from: effective,
                                end,
                                instrument: chosen.is_some(),
                                memory,
                            },
                            &frame,
                        )
                        .map_err(schedule_rule)?;
                        opening.reason = cs::reason(reason);
                        if end == frame.current_end {
                            if chosen.is_some() || !memory.trim().is_empty() {
                                return Err(input(
                                    "Sem mudança de término, a reprogramação não leva instrumento de prorrogação nem memória de prazo. Limpe esses campos. Nada foi gravado.",
                                ));
                            }
                        } else {
                            opening.memory = cs::memory(memory);
                            opening.document =
                                chosen.map(|d| (d.id, d.version_id, d.sha256.clone()));
                        }
                        let top = l.schedules.rows.iter().map(|r| r.number).max().unwrap_or(0);
                        (end, effective, top + 1)
                    }
                };
                if number > cs::MAX_NUMBER {
                    return Err(conflict(
                        "contract_schedule_limit",
                        "O contrato chegou ao limite de 999 versões de cronograma. Nada foi gravado.",
                    ));
                }
                let periods = cs::periods(start, end, policy).map_err(schedule_rule)?;
                // Revisão 026, m5: limite de grupos conferido antes, com causa verdadeira.
                let codes: BTreeSet<&str> = l
                    .services
                    .items
                    .iter()
                    .map(|s| s.group_code.as_str())
                    .collect();
                if codes.len() > cs::MAX_GROUPS {
                    return Err(conflict(
                        "contract_schedule_groups_limit",
                        &format!("{} Nada foi gravado.", cs::TOO_MANY_GROUPS),
                    ));
                }
                opening.end_date = end.to_string();
                opening.effective_from = effective.to_string();
                let new_id = Uuid::new_v4();
                match tx
                    .contract_schedule_insert(tenant, contract, new_id, &opening, actor.id)
                    .await?
                {
                    Saved::Duplicate => {
                        return Err(conflict(
                            "contract_schedule_open",
                            "Outra pessoa abriu uma versão do cronograma agora. Atualize a página. Nada foi gravado.",
                        ));
                    }
                    Saved::Refused => {
                        return Err(conflict(
                            "contract_schedule_refused",
                            "A versão não pôde ser aberta na conferência final: gestão, datas, instrumento ou valor mudaram agora. Atualize a página. Nada foi gravado.",
                        ));
                    }
                    other => done(other)?,
                }
                // Revisões 026, B-1 e I-2: o banco copiou percentual e valor da versão
                // vigente; os valores dos períodos livres são recalculados aqui, na mesma
                // operação, sobre o que sobra dos encerrados.
                let fresh = Box::pin(load_schedules(tx, tenant, contract)).await?;
                let (groups, incomplete) = recalculate(tx, tenant, &fresh, new_id).await?;
                let instrument = opening
                    .document
                    .as_ref()
                    .and_then(|(d, _, _)| l.documents.iter().find(|x| x.id == *d))
                    .map(|x| format!("{} (versão {})", x.title, x.number))
                    .unwrap_or_default();
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("contract_schedule_opened")
                        .after("numero_cronograma", title_of(number))
                        .after("calendario", cs::calendar_label(policy))
                        .after("inicio", br_date(&start.to_string()))
                        .after("termino", br_date(&end.to_string()))
                        .after("periodos", periods.len().to_string())
                        .after("grupos", groups.to_string())
                        .after("valor_cronograma", money_label(&total.to_string()))
                        .after_if(
                            number > 0,
                            "vigencia_reprogramacao",
                            br_date(&effective.to_string()),
                        )
                        .after_if(
                            opening.reason.is_some(),
                            "motivo_reprogramacao",
                            opening.reason.clone().unwrap_or_default(),
                        )
                        .after_if(
                            opening.memory.is_some(),
                            "memoria_prazo",
                            opening.memory.clone().unwrap_or_default(),
                        )
                        .after_if(!instrument.is_empty(), "instrumento", instrument),
                )
                .await?;
                Ok(if number == 0 {
                    format!(
                        "Cronograma zero aberto com {} períodos de {} a {} e {} a distribuir. Informe os percentuais de cada grupo; a aprovação é de outra pessoa.",
                        periods.len(),
                        br_date(&start.to_string()),
                        br_date(&end.to_string()),
                        money_label(&total.to_string())
                    )
                } else {
                    format!(
                        "{} aberta com {} períodos até {}. A distribuição da versão vigente foi copiada para os períodos que começam nas mesmas datas; os períodos encerrados até {} ficam como estavam. {}A versão vigente continua valendo até a aprovação.",
                        title_of(number),
                        periods.len(),
                        br_date(&end.to_string()),
                        br_date(&effective.to_string()),
                        if incomplete.is_empty() {
                            String::new()
                        } else {
                            format!(
                                "Depois da cópia, {}: distribua o que falta nos períodos livres. ",
                                cs::incomplete_groups(&incomplete)
                            )
                        }
                    )
                })
            }
            ContractCommand::SaveScheduleGroup {
                schedule_id,
                schedule_version,
                group_id,
                percents,
                linear,
                ..
            } => {
                let sid = locked(schedule_id)?;
                let r = l
                    .schedules
                    .find(sid)
                    .filter(|r| r.state == "draft")
                    .ok_or_else(schedule_missing)?;
                if tx.contract_schedule_lock(tenant, sid).await? != Some(*schedule_version)
                    || r.version != *schedule_version
                {
                    return Err(schedule_stale());
                }
                let gid = id(group_id)?;
                let group = l
                    .schedules
                    .groups_of(sid)
                    .into_iter()
                    .find(|g| g.id == gid)
                    .ok_or_else(|| {
                        conflict(
                            "contract_schedule_group_missing",
                            "Este grupo não está nesta versão do cronograma. Atualize a página. Nada foi gravado.",
                        )
                    })?;
                let periods = l.schedules.periods_of(sid);
                let calendar = l.schedules.calendar(sid);
                let effective = (r.number > 0).then(|| civil(&r.effective_from)).flatten();
                let stored: Vec<ExactDecimal> = periods
                    .iter()
                    .map(|p| {
                        l.schedules
                            .cells
                            .get(&(gid, p.id))
                            .map_or(ExactDecimal::ZERO, |c| dec(&c.percent))
                    })
                    .collect();
                let frozen: Vec<bool> = calendar
                    .iter()
                    .map(|p| cs::frozen(r.number, p.end, effective))
                    .collect();
                let wanted: Vec<ExactDecimal> = if *linear {
                    if !percents.is_empty() {
                        return Err(input(
                            "Escolha entre distribuir pelos dias ou informar os percentuais. Nada foi gravado.",
                        ));
                    }
                    let kept: Vec<Option<ExactDecimal>> = stored
                        .iter()
                        .zip(&frozen)
                        .map(|(v, f)| f.then_some(*v))
                        .collect();
                    cs::linear_remaining(&calendar, &kept).map_err(schedule_rule)?
                } else {
                    if percents.len() != periods.len() {
                        return Err(schedule_rule(cs::ScheduleError::PeriodCount));
                    }
                    percents
                        .iter()
                        .map(|p| {
                            if p.trim().is_empty() {
                                Ok(ExactDecimal::ZERO)
                            } else {
                                cs::percent(p)
                            }
                        })
                        .collect::<Result<_, _>>()
                        .map_err(schedule_rule)?
                };
                if wanted
                    .iter()
                    .zip(&stored)
                    .zip(&frozen)
                    .any(|((w, s), f)| *f && w != s)
                {
                    return Err(schedule_rule(cs::ScheduleError::Frozen));
                }
                let closure = cs::closure(&wanted).map_err(schedule_rule)?;
                if let Closure::Exceeds(_) = closure {
                    return Err(input(&format!(
                        "Os percentuais do grupo {} {} somam mais de 100%. {}. Nada foi gravado.",
                        group.group_code,
                        group.title,
                        closure.text()
                    )));
                }
                // Revisão 026, B-1: o período encerrado fica com o valor gravado, e só o que
                // sobra do valor-base é repartido entre os livres. Revisão 026, m3: os
                // valores são recalculados mesmo quando os percentuais não mudam, para
                // corrigir valores que não conferem.
                let base = parse_money(&group.base_amount).ok_or_else(AuthError::unavailable)?;
                let stored_amounts: Vec<ExactDecimal> = periods
                    .iter()
                    .map(|p| {
                        l.schedules
                            .cells
                            .get(&(gid, p.id))
                            .map_or(ExactDecimal::ZERO, |c| dec(&c.amount))
                    })
                    .collect();
                let kept: Vec<Option<ExactDecimal>> = stored_amounts
                    .iter()
                    .zip(&frozen)
                    .map(|(v, f)| f.then_some(*v))
                    .collect();
                let amounts = cs::amounts_kept(base, &wanted, &kept).map_err(schedule_rule)?;
                if wanted == stored && amounts == stored_amounts {
                    return Ok(
                        "Nada mudou na distribuição: percentuais e valores já conferem.".into(),
                    );
                }
                // Primeiro a versão (quem grava passa a constar entre os editores), depois
                // as células que mudaram.
                match tx
                    .contract_schedule_update(
                        tenant,
                        sid,
                        r.version,
                        &ScheduleChange::Touch,
                        actor.id,
                    )
                    .await?
                {
                    Saved::Stale => return Err(schedule_stale()),
                    Saved::Refused => {
                        return Err(conflict(
                            "contract_schedule_refused",
                            "A distribuição foi recusada: a versão saiu de preparação ou você deixou de ser gestor agora. Atualize a página. Nada foi gravado.",
                        ));
                    }
                    other => done(other)?,
                }
                let mut changed = 0_usize;
                for (i, p) in periods.iter().enumerate() {
                    let old = l.schedules.cells.get(&(gid, p.id));
                    let pct = wanted[i]
                        .fixed_text(2)
                        .map_err(|_| AuthError::unavailable())?;
                    let amt = amounts[i]
                        .fixed_text(2)
                        .map_err(|_| AuthError::unavailable())?;
                    if old.is_some_and(|c| {
                        dec(&c.percent) == wanted[i] && dec(&c.amount) == amounts[i]
                    }) {
                        continue;
                    }
                    match tx
                        .contract_schedule_cell(tenant, gid, p.id, &pct, &amt)
                        .await?
                    {
                        Saved::Done => changed += 1,
                        Saved::Refused => {
                            return Err(conflict(
                                "contract_schedule_cell_refused",
                                "A distribuição foi recusada na conferência final do banco: um valor por período não confere com a regra de repartição ou com o período encerrado. Nada foi gravado. Repetir a mesma distribuição não resolve; informe o suporte com o número da versão e o grupo.",
                            ));
                        }
                        other => done(other)?,
                    }
                }
                let shown: Vec<String> = wanted
                    .iter()
                    .map(|p| p.fixed_text(2).unwrap_or_default().replace('.', ","))
                    .collect();
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("contract_schedule_distributed")
                        .after("numero_cronograma", title_of(r.number))
                        .after("grupo", format!("{} {}", group.group_code, group.title))
                        .after("percentuais", shown.join("; "))
                        .after("celulas", changed.to_string())
                        .after("fechamento", closure.text())
                        .after_if(*linear, "forma_distribuicao", "Pelos dias de cada período"),
                )
                .await?;
                Ok(format!(
                    "Distribuição do grupo {} {} gravada: {}. Os valores por período foram recalculados sobre {}.",
                    group.group_code,
                    group.title,
                    closure.text(),
                    money_label(&group.base_amount)
                ))
            }
            ContractCommand::ApproveSchedule {
                schedule_id,
                schedule_version,
                ..
            } => {
                let sid = locked(schedule_id)?;
                let r = l
                    .schedules
                    .find(sid)
                    .filter(|r| r.state == "draft")
                    .ok_or_else(schedule_missing)?;
                if tx.contract_schedule_lock(tenant, sid).await? != Some(*schedule_version)
                    || r.version != *schedule_version
                {
                    return Err(schedule_stale());
                }
                let issues = l.schedules.issues(r, Some(total));
                if !issues.is_empty() {
                    return Err(conflict(
                        "contract_schedule_not_ready",
                        &format!(
                            "A versão ainda não pode ser aprovada: {} A gestão do contrato completa a distribuição. Nada foi gravado.",
                            issues.join(" ")
                        ),
                    ));
                }
                if r.number > 0 && civil(&r.effective_from).is_some_and(|e| e < l.today) {
                    return Err(conflict(
                        "contract_schedule_expired",
                        "A vigência desta proposta já passou. A gestão precisa descartá-la e abrir nova reprogramação com vigência a partir de hoje. Nada foi gravado.",
                    ));
                }
                if r.number > 0 && started_end_change(l, &r.end_date) {
                    return Err(conflict(
                        "contract_schedule_started",
                        &format!(
                            "{STARTED_END} A gestão precisa descartar esta proposta e, se for preciso redistribuir, abrir outra com o término vigente. Nada foi gravado."
                        ),
                    ));
                }
                let now = tx.now().await?;
                let (grant, grant_version) = match Box::pin(access::schedule_authority(
                    tx,
                    tenant,
                    actor.id,
                    contract,
                    (r.id, r.version),
                    r.created_by,
                    l.schedules.impeded(r, l),
                    now,
                ))
                .await?
                {
                    access::Authority::Granted(g) => g,
                    access::Authority::Conflict => return Err(manager_conflict()),
                    access::Authority::Limit | access::Authority::Denied => {
                        return Err(super::schedule_approve_denied());
                    }
                };
                match tx
                    .contract_schedule_update(
                        tenant,
                        sid,
                        r.version,
                        &ScheduleChange::Approve {
                            grant,
                            grant_version,
                        },
                        actor.id,
                    )
                    .await?
                {
                    Saved::Stale => return Err(schedule_stale()),
                    Saved::Refused => {
                        return Err(conflict(
                            "contract_schedule_refused",
                            "A aprovação foi recusada na conferência final: distribuição, gestão, vínculo ou segregação mudaram agora. Atualize a página. Nada foi gravado.",
                        ));
                    }
                    other => done(other)?,
                }
                let replaced = l.schedules.current().map(|c| title_of(c.number));
                let role = if r.number == 0 {
                    Role::OriginalCurrent
                } else {
                    Role::Current
                };
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("contract_schedule_approved")
                        .after("numero_cronograma", title_of(r.number))
                        .after("papel_cronograma", role.label())
                        .after("valor_cronograma", money_label(&r.base_total))
                        .after("termino", br_date(&r.end_date))
                        .after_if(
                            replaced.is_some(),
                            "versao_substituida",
                            replaced.clone().unwrap_or_default(),
                        ),
                )
                .await?;
                Ok(match replaced {
                    None => format!(
                        "Cronograma zero aprovado: é o original e o vigente do contrato {}. Datas, percentuais e valores não mudam mais; mudanças seguem por reprogramação.",
                        l.c.code
                    ),
                    Some(prev) => format!(
                        "{} aprovada e vigente a partir de {}. {prev} e o cronograma zero continuam preservados para comparação.",
                        title_of(r.number),
                        br_date(&r.effective_from)
                    ),
                })
            }
            ContractCommand::DiscardSchedule {
                schedule_id,
                schedule_version,
                reason,
                ..
            } => {
                let sid = locked(schedule_id)?;
                let r = l
                    .schedules
                    .find(sid)
                    .filter(|r| r.state == "draft")
                    .ok_or_else(schedule_missing)?;
                if tx.contract_schedule_lock(tenant, sid).await? != Some(*schedule_version)
                    || r.version != *schedule_version
                {
                    return Err(schedule_stale());
                }
                let why = line_text(
                    reason,
                    10,
                    1000,
                    "Motivo do descarte: de 10 a 1.000 caracteres, numa linha. Nada foi gravado.",
                )?;
                match tx
                    .contract_schedule_update(
                        tenant,
                        sid,
                        r.version,
                        &ScheduleChange::Discard(&why),
                        actor.id,
                    )
                    .await?
                {
                    Saved::Stale => return Err(schedule_stale()),
                    Saved::Refused => {
                        return Err(conflict(
                            "contract_schedule_refused",
                            "O descarte foi recusado: a versão saiu de preparação ou você deixou de ser gestor agora. Atualize a página. Nada foi gravado.",
                        ));
                    }
                    other => done(other)?,
                }
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("contract_schedule_discarded")
                        .after("numero_cronograma", title_of(r.number))
                        .after("motivo_descarte_cronograma", why),
                )
                .await?;
                Ok(format!(
                    "{} descartada. Nada foi apagado: a versão fica no histórico e a versão vigente continua valendo.",
                    title_of(r.number)
                ))
            }
            _ => Err(AuthError::unavailable()),
        }
    }
}

/// Exportação CSV da versão (tabela equivalente ao gráfico), com metadados reconciliáveis.
pub(super) fn export_rows(
    s: &Schedules,
    r: &StoredSchedule,
    organization: &str,
    issued: &str,
) -> Vec<Vec<String>> {
    let periods = s.periods_of(r.id);
    let groups = s.domain_groups(r.id);
    let totals = cs::totals(&groups, periods.len());
    let cumulative = cs::cumulative(&totals, dec(&r.base_total));
    let plain = |v: &ExactDecimal| v.fixed_text(2).unwrap_or_default().replace('.', ",");
    let mut rows: Vec<Vec<String>> = vec![
        vec!["#Empresa".into(), organization.into()],
        vec!["#Contrato".into(), r.contract_code.clone()],
        vec!["#Versão".into(), title_of(r.number)],
        vec!["#Papel".into(), s.role(r).label().into()],
        vec![
            "#Calendário".into(),
            cs::parse_policy(&r.calendar_policy)
                .map(cs::calendar_label)
                .unwrap_or_default()
                .into(),
        ],
        vec!["#Início".into(), br_date(&r.start_date)],
        vec!["#Término".into(), br_date(&r.end_date)],
        vec!["#Vigência".into(), br_date(&r.effective_from)],
        vec!["#Total (R$)".into(), plain(&dec(&r.base_total))],
        vec!["#Política de cálculo".into(), cs::RULESET.into()],
        vec!["#Emitido em".into(), issued.into()],
        vec![
            "Grupo".into(),
            "Período".into(),
            "Início".into(),
            "Fim".into(),
            "Dias".into(),
            "Percentual (%)".into(),
            "Valor (R$)".into(),
        ],
    ];
    for (g, dg) in s.groups_of(r.id).iter().zip(&groups) {
        for (i, p) in periods.iter().enumerate() {
            rows.push(vec![
                format!("{} {}", g.group_code, g.title),
                p.position.to_string(),
                br_date(&p.start_date),
                br_date(&p.end_date),
                p.days.to_string(),
                plain(dg.percents.get(i).unwrap_or(&ExactDecimal::ZERO)),
                plain(dg.amounts.get(i).unwrap_or(&ExactDecimal::ZERO)),
            ]);
        }
    }
    for (i, p) in periods.iter().enumerate() {
        rows.push(vec![
            "Total do período".into(),
            p.position.to_string(),
            br_date(&p.start_date),
            br_date(&p.end_date),
            p.days.to_string(),
            plain(cumulative.get(i).unwrap_or(&ExactDecimal::ZERO)),
            plain(totals.get(i).unwrap_or(&ExactDecimal::ZERO)),
        ]);
    }
    rows
}

impl AuthService {
    /// Exporta uma versão do cronograma em CSV (tabela equivalente ao gráfico). Exige
    /// Consultar no contrato; registra a emissão com o resumo do arquivo. Nada muda.
    pub async fn contract_schedule_export(
        &self,
        token: &str,
        contract: &str,
        schedule: &str,
    ) -> Result<SheetExportFile, AuthError> {
        self.limit("contract-schedule-export", token, 30, 60)
            .await?;
        let contract = Uuid::parse_str(contract.trim()).map_err(|_| unavailable())?;
        let schedule = Uuid::parse_str(schedule.trim()).map_err(|_| unavailable())?;
        let (mut tx, actor) = self.organization_transaction(token).await?;
        let selection = tx.org_selection(actor.session).await?;
        let tenant = selection.tenant_id.ok_or_else(unavailable)?;
        tx.org_set_tenant(tenant).await?;
        tx.org_member(tenant, actor.id)
            .await?
            .filter(|m| m.effective)
            .ok_or_else(unavailable)?;
        let org = tx.org_get(tenant, false).await?.ok_or_else(unavailable)?;
        if !reachable(&mut tx, tenant, actor.id)
            .await?
            .contains(&contract)
        {
            return Err(unavailable());
        }
        let l = Box::pin(load(&mut tx, tenant, contract, false)).await?;
        let r = l.schedules.find(schedule).ok_or_else(unavailable)?;
        let now = tx.now().await?;
        let rows = export_rows(
            &l.schedules,
            r,
            &org.name,
            &format!("{} (horário de Brasília, UTC-3)", br_time(now)),
        );
        let bytes = canteiro_spreadsheet::write_csv(&rows, b';');
        let sha = data_encoding::HEXLOWER.encode(&sha2::Sha256::digest(&bytes));
        protection::record(
            &mut tx,
            tenant,
            actor.id,
            AuditDraft::new("contract_schedule_exported", ENTITY, Some(contract))
                .scope(Some(contract))
                .after("regras", cs::RULESET)
                .after("numero_cronograma", title_of(r.number))
                .after("papel_cronograma", l.schedules.role(r).label())
                .after("tipo_arquivo", "CSV")
                .after("periodos", l.schedules.periods_of(r.id).len().to_string())
                .after("sha256", sha),
        )
        .await?;
        tx.commit().await?;
        let code: String = r
            .contract_code
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        Ok(SheetExportFile {
            file_name: format!("Cronograma_{code}_versao_{}.csv", r.number),
            media_type: "text/csv; charset=utf-8",
            bytes,
        })
    }
}
