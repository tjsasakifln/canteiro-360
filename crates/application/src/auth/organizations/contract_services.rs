//! Serviços contratados e orçamento de referência (issue 24; CT-07, CT-08, CT-09; cálculos
//! 5.1 e 10; decisão 0022).
//!
//! - o banco fotografa os itens da base ao incluir a obra; a ficha mostra cada item com
//!   título, unidade, quantidade, preço, total, data do preço e de onde veio (orçamento e
//!   revisão, ou proposta), sem reler o catálogo nem o orçamento;
//! - item sem unidade, sem preço ou de origem digitada sem justificativa impede enviar e
//!   formalizar; a justificativa é do gestor, no rascunho;
//! - incidência percentual: título e item obrigatórios, taxa explícita, títulos elegíveis,
//!   exclusões e inclusões de outra incidência (nunca a própria, sem ciclo), base e valor
//!   calculados aqui e conferidos no banco; cada gravação abre nova versão da lista;
//! - rateio da incidência entre as obras soma exatamente 100%; participação das obras pelo
//!   valor, com maiores restos; dimensões por obra só somam na mesma unidade;
//! - enviado ou formalizado, nada muda: a correção segue por ato próprio, em etapa futura.
use super::*;
use canteiro_contracts::forms::format_decimal_pt_br;
use canteiro_domain::contract_services::{self as svc, IncidenceRule, ItemIssues, PricedLine};
use canteiro_domain::decimal::Percent;
use canteiro_domain::units::MeasureUnit;
use canteiro_persistence::contract_services::*;

pub(super) struct Services {
    pub(super) items: Vec<StoredService>,
    entries: Vec<StoredIncidenceEntry>,
    shares: Vec<StoredAllocation>,
    dimensions: Vec<StoredDimension>,
    db_ready: bool,
}

pub(super) async fn load_services(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    contract: Uuid,
) -> Result<Services, AuthError> {
    let (db_ready, _) = tx.contract_service_checks(tenant, contract).await?;
    Ok(Services {
        items: tx.contract_services(tenant, contract).await?,
        entries: tx.contract_incidence_entries(tenant, contract).await?,
        shares: tx.contract_allocations(tenant, contract).await?,
        dimensions: tx.contract_dimensions(tenant, contract).await?,
        db_ready,
    })
}

fn pct_label(value: &str) -> String {
    format!("{}%", format_decimal_pt_br(value))
}

fn qty_label(value: &str) -> String {
    format_decimal_pt_br(value)
}

impl Services {
    fn priced(&self) -> impl Iterator<Item = &StoredService> {
        self.items.iter().filter(|s| s.kind == "priced")
    }
    fn incidences(&self) -> impl Iterator<Item = &StoredService> {
        self.items.iter().filter(|s| s.kind == "incidence")
    }

    /// Soma exata de todas as linhas; ausente sem item.
    pub(super) fn total(&self) -> Option<Money> {
        if self.items.is_empty() {
            return None;
        }
        svc::sum(self.items.iter().filter_map(|s| parse_money(&s.line_total))).ok()
    }

    fn lines(&self) -> Vec<PricedLine> {
        self.priced()
            .filter_map(|s| {
                Some(PricedLine {
                    id: s.id.to_string(),
                    title: s.group_code.clone(),
                    total: parse_money(&s.line_total)?,
                })
            })
            .collect()
    }

    fn entries_of(&self, id: Uuid, kind: &str) -> Vec<&StoredIncidenceEntry> {
        self.entries
            .iter()
            .filter(|e| e.incidence_id == id && e.entry_kind == kind)
            .collect()
    }

    fn rule_of(&self, s: &StoredService) -> Option<IncidenceRule> {
        let ids = |kind: &str| {
            self.entries_of(s.id, kind)
                .iter()
                .filter_map(|e| e.service_id.map(|v| v.to_string()))
                .collect()
        };
        Some(IncidenceRule {
            id: s.id.to_string(),
            rate: s.rate.as_deref()?.parse().ok()?,
            titles: self
                .entries_of(s.id, "title")
                .iter()
                .filter_map(|e| e.title_code.clone())
                .collect(),
            excluded: ids("exclude"),
            included: ids("incidence"),
        })
    }

    fn rules(&self) -> Vec<IncidenceRule> {
        self.incidences().filter_map(|s| self.rule_of(s)).collect()
    }

    fn shares_of(&self, id: Uuid) -> Vec<(String, Percent)> {
        self.shares
            .iter()
            .filter(|a| a.service_id == id)
            .filter_map(|a| Some((a.work_id.to_string(), a.percent.parse().ok()?)))
            .collect()
    }

    /// Código da incidência que exclui um item da obra, se houver.
    pub(super) fn excluding(&self, link: Uuid) -> Option<String> {
        let items: BTreeSet<Uuid> = self
            .priced()
            .filter(|s| s.contract_work_id == Some(link))
            .map(|s| s.id)
            .collect();
        let e = self.entries.iter().find(|e| {
            e.entry_kind == "exclude" && e.service_id.is_some_and(|v| items.contains(&v))
        })?;
        self.incidences()
            .find(|i| i.id == e.incidence_id)
            .map(|i| i.code.clone())
    }

    fn title_name(&self, code: &str) -> String {
        self.priced()
            .find(|s| s.group_code == code)
            .map(|s| format!("{} {}", s.group_code, s.group_title))
            .unwrap_or_else(|| code.to_owned())
    }

    /// O que falta nos serviços para enviar e formalizar, com o motivo e a saída.
    pub(super) fn issues(&self, works: &[StoredContractWork]) -> Vec<String> {
        let mut out = Vec::new();
        for w in works {
            let mine: Vec<&StoredService> = self
                .priced()
                .filter(|s| s.contract_work_id == Some(w.id))
                .collect();
            if mine.is_empty() {
                out.push(format!(
                    "A base da obra {} não tem itens para contratar. Escolha outra base.",
                    w.work_name
                ));
                continue;
            }
            let sum = svc::sum(mine.iter().filter_map(|s| parse_money(&s.line_total)));
            if sum.ok() != parse_money(&w.base_amount) {
                out.push(format!(
                    "Os itens da obra {} não somam o valor da base ({}). Retire a obra e inclua de novo; se a base é escolha de fornecedor com item não cotado, use a revisão aprovada do orçamento.",
                    w.work_name,
                    money_label(&w.base_amount)
                ));
            }
        }
        let count = |f: fn(ItemIssues) -> bool| self.priced().filter(|s| f(item_issues(s))).count();
        let (price, unit, origin) = (count(|i| i.price), count(|i| i.unit), count(|i| i.origin));
        if price > 0 {
            out.push(format!(
                "{price} item(ns) sem preço: a proposta escolhida não cotou. Retire a obra e use a revisão aprovada do orçamento como base."
            ));
        }
        if unit > 0 {
            out.push(format!(
                "{unit} item(ns) sem unidade. Corrija a base no orçamento e inclua a obra de novo."
            ));
        }
        if origin > 0 {
            out.push(format!(
                "{origin} item(ns) com preço digitado ou alterado no orçamento (fora do catálogo), sem justificativa de origem. Justifique em Serviços contratados."
            ));
        }
        let rules = self.rules();
        let computed = svc::incidences(&self.lines(), &rules);
        let contract_works: BTreeSet<String> =
            works.iter().map(|w| w.work_id.to_string()).collect();
        for s in self.incidences() {
            let label = format!("{} {}", s.code, s.description);
            if s.unit.is_none() {
                out.push(format!(
                    "A incidência {label} está sem unidade. Abra e escolha a unidade."
                ));
            }
            if let Err(e) = svc::check_shares(&self.shares_of(s.id), &contract_works) {
                out.push(format!(
                    "Rateio da incidência {label}: {e} As obras do contrato mudaram? Abra a incidência e grave o rateio de novo."
                ));
            }
            if let Ok(values) = &computed {
                let ok = values.get(&s.id.to_string()).is_some_and(|v| {
                    Some(v.base) == s.base_amount.as_deref().and_then(parse_money)
                        && Some(v.total) == parse_money(&s.line_total)
                });
                if !ok {
                    out.push(format!(
                        "A base da incidência {label} mudou com as obras do contrato. Abra e grave a incidência de novo."
                    ));
                }
            }
        }
        if let Err(e) = computed {
            out.push(format!("Incidências: {e}"));
        }
        if out.is_empty() && !self.items.is_empty() && !self.db_ready {
            out.push(
                "A conferência dos serviços não fechou. Atualize a página e confira os itens."
                    .into(),
            );
        }
        out
    }

    pub(super) fn view(
        &self,
        works: &[StoredContractWork],
        editable: bool,
        instrument: InstrumentState,
        see_note: &dyn Fn(Option<Uuid>) -> bool,
    ) -> ServicesView {
        let budget_of: BTreeMap<Uuid, &str> = works
            .iter()
            .map(|w| (w.id, w.budget_name.as_str()))
            .collect();
        let work_name: BTreeMap<Uuid, &str> = works
            .iter()
            .map(|w| (w.work_id, w.work_name.as_str()))
            .collect();
        let totals: Vec<(String, Option<Money>)> = works
            .iter()
            .map(|w| {
                let t = svc::sum(
                    self.priced()
                        .filter(|s| s.contract_work_id == Some(w.id))
                        .filter_map(|s| parse_money(&s.line_total)),
                )
                .ok();
                (w.id.to_string(), t)
            })
            .collect();
        let weighted: Vec<(String, Money)> = totals
            .iter()
            .filter_map(|(id, t)| Some((id.clone(), (*t)?)))
            .collect();
        let shown = svc::participation(&weighted, 2).ok();
        let units: Vec<(MeasureUnit, canteiro_domain::decimal::Quantity)> = self
            .dimensions
            .iter()
            .filter_map(|d| svc::parse_dimension(&d.unit, &d.quantity).ok())
            .collect();
        let computed = svc::incidences(&self.lines(), &self.rules()).ok();
        let total = self.total();
        ServicesView {
            works: works
                .iter()
                .zip(&totals)
                .map(|(w, (_, t))| WorkServices {
                    link_id: w.id.to_string(),
                    work_id: w.work_id.to_string(),
                    work: w.work_name.clone(),
                    total: t.map(|t| money_label(&t.to_string())).unwrap_or_default(),
                    base: money_label(&w.base_amount),
                    reconciled: t.is_some() && parse_money(&w.base_amount) == *t,
                    participation: shown
                        .as_ref()
                        .and_then(|a| a.parts.iter().find(|p| p.id == w.id.to_string()))
                        .map(|p| pct_label(&p.value.fixed_text(2).unwrap_or_default()))
                        .unwrap_or_default(),
                    participation_residual: shown
                        .as_ref()
                        .and_then(|a| a.parts.iter().find(|p| p.id == w.id.to_string()))
                        .is_some_and(|p| p.received_residual),
                    dimensions: self
                        .dimensions
                        .iter()
                        .filter(|d| d.contract_work_id == w.id)
                        .map(|d| DimensionView {
                            unit: d.unit.clone(),
                            quantity: qty_label(&d.quantity),
                        })
                        .collect(),
                    items: self
                        .priced()
                        .filter(|s| s.contract_work_id == Some(w.id))
                        .map(|s| {
                            service_view(s, budget_of.get(&w.id).copied().unwrap_or(""), see_note)
                        })
                        .collect(),
                })
                .collect(),
            incidences: self
                .incidences()
                .map(|s| self.incidence_view(s, &work_name, computed.as_ref()))
                .collect(),
            titles: {
                let mut seen = BTreeSet::new();
                self.priced()
                    .filter(|s| seen.insert(s.group_code.clone()))
                    .map(|s| Choice {
                        value: s.group_code.clone(),
                        label: self.title_name(&s.group_code),
                    })
                    .collect()
            },
            units: if editable {
                MeasureUnit::ALL
                    .iter()
                    .map(|u| u.symbol().to_owned())
                    .collect()
            } else {
                vec![]
            },
            total: total
                .map(|t| money_label(&t.to_string()))
                .unwrap_or_else(|| "Sem serviços".into()),
            executed: if instrument == InstrumentState::Formalized {
                "R$ 0,00 (a execução é registrada em etapa própria)".into()
            } else {
                "Sem execução: contrato não formalizado".into()
            },
            balance: total
                .map(|t| money_label(&t.to_string()))
                .unwrap_or_default(),
            pending_notes: if editable {
                self.priced()
                    .filter(|s| {
                        s.source_origin.as_deref() == Some("manual") && s.origin_note.is_none()
                    })
                    .map(|s| s.id.to_string())
                    .collect()
            } else {
                vec![]
            },
            dimension_totals: svc::dimension_totals(&units)
                .map(|t| {
                    t.into_iter()
                        .map(|(u, q)| format!("{} {u}", qty_label(&q.to_string())))
                        .collect()
                })
                .unwrap_or_default(),
            ruleset: svc::RULESET.into(),
        }
    }

    fn incidence_view(
        &self,
        s: &StoredService,
        work_name: &BTreeMap<Uuid, &str>,
        computed: Option<&BTreeMap<String, svc::IncidenceValue>>,
    ) -> IncidenceView {
        let shares = self.shares_of(s.id);
        let amounts =
            parse_money(&s.line_total).and_then(|t| svc::allocate_shares(t, &shares).ok());
        let mut issues = vec![];
        if s.unit.is_none() {
            issues.push("sem unidade".to_owned());
        }
        if computed.is_some_and(|c| {
            c.get(&s.id.to_string())
                .is_none_or(|v| Some(v.total) != parse_money(&s.line_total))
        }) {
            issues.push("valor a recalcular".to_owned());
        }
        let ids = |kind: &str| {
            self.entries_of(s.id, kind)
                .iter()
                .filter_map(|e| e.service_id.map(|v| v.to_string()))
                .collect()
        };
        IncidenceView {
            id: s.id.to_string(),
            version: s.version,
            list_version: s.list_version.unwrap_or(1),
            input: IncidenceInput {
                title_code: s.group_code.clone(),
                title_name: s.group_title.clone(),
                code: s.code.clone(),
                description: s.description.clone(),
                unit: s.unit.clone().unwrap_or_default(),
                rate: s.rate.clone().unwrap_or_default(),
                titles: self
                    .entries_of(s.id, "title")
                    .iter()
                    .filter_map(|e| e.title_code.clone())
                    .collect(),
                excluded: ids("exclude"),
                included: ids("incidence"),
                shares: self
                    .shares
                    .iter()
                    .filter(|a| a.service_id == s.id)
                    .map(|a| ShareInput {
                        work_id: a.work_id.to_string(),
                        percent: a.percent.clone(),
                    })
                    .collect(),
            },
            rate_label: s.rate.as_deref().map(pct_label).unwrap_or_default(),
            base: s
                .base_amount
                .as_deref()
                .map(money_label)
                .unwrap_or_default(),
            total: money_label(&s.line_total),
            shares: shares
                .iter()
                .map(|(w, p)| ShareView {
                    work: Uuid::parse_str(w)
                        .ok()
                        .and_then(|w| work_name.get(&w).copied())
                        .unwrap_or("Obra fora do contrato")
                        .to_owned(),
                    percent: pct_label(&p.to_string()),
                    amount: amounts
                        .as_ref()
                        .and_then(|a| a.parts.iter().find(|x| &x.id == w))
                        .map(|x| money_label(&x.value.to_string()))
                        .unwrap_or_default(),
                    residual: amounts
                        .as_ref()
                        .and_then(|a| a.parts.iter().find(|x| &x.id == w))
                        .is_some_and(|x| x.received_residual),
                })
                .collect(),
            issues,
        }
    }
}

fn item_issues(s: &StoredService) -> ItemIssues {
    ItemIssues::of(
        s.unit.as_deref(),
        s.unit_price.as_deref(),
        s.source_origin.as_deref(),
        s.origin_note.is_some(),
    )
}

fn service_view(
    s: &StoredService,
    budget: &str,
    see_note: &dyn Fn(Option<Uuid>) -> bool,
) -> ServiceView {
    // Revisão 024, B1: preço de catálogo alterado ou reajustado conta como digitado.
    let price_origin = match s.source_origin.as_deref() {
        Some("catalog") => "preço do catálogo de custos",
        Some("manual") => "preço digitado ou alterado no orçamento",
        _ => "preço da proposta",
    };
    let n = s.source_number.unwrap_or_default();
    let origin = if s.source_kind == "supplier_choice" {
        format!(
            "Proposta nº {n} do fornecedor escolhido, na cotação de {budget}; item {}",
            s.code
        )
    } else {
        format!("{budget}, revisão {n}, item {}; {price_origin}", s.code)
    };
    ServiceView {
        id: s.id.to_string(),
        title: format!("{} {}", s.group_code, s.group_title),
        code: s.code.clone(),
        description: s.description.clone(),
        unit: s.unit.clone().unwrap_or_default(),
        quantity: qty_label(&s.quantity),
        unit_price: s.unit_price.as_deref().map(qty_label).unwrap_or_default(),
        total: money_label(&s.line_total),
        price_date: s.price_date.as_deref().map(br_date).unwrap_or_default(),
        origin,
        // Revisão 024, I1: a justificativa segue a regra dos motivos da capa.
        note: match &s.origin_note {
            Some(n) if see_note(s.origin_noted_by) => n.clone(),
            Some(_) => super::REASON_HIDDEN.to_owned(),
            None => String::new(),
        },
        issues: item_issues(s)
            .labels()
            .into_iter()
            .map(str::to_owned)
            .collect(),
    }
}

/// Recalcula base e valor das incidências quando os itens do contrato mudam (obra incluída
/// ou retirada). A lista não muda; o rateio é refeito pelo gestor quando as obras mudam.
pub(super) async fn refresh(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    contract: Uuid,
    actor: Uuid,
) -> Result<(), AuthError> {
    let s = load_services(tx, tenant, contract).await?;
    let Ok(values) = svc::incidences(&s.lines(), &s.rules()) else {
        return Ok(());
    };
    for i in s.incidences() {
        let Some(v) = values.get(&i.id.to_string()) else {
            continue;
        };
        if Some(v.base) != i.base_amount.as_deref().and_then(parse_money)
            || Some(v.total) != parse_money(&i.line_total)
        {
            done(
                tx.contract_incidence_values(
                    tenant,
                    i.id,
                    &v.base.to_string(),
                    &v.total.to_string(),
                    actor,
                )
                .await?,
            )?;
        }
    }
    Ok(())
}

fn rule_error(e: svc::ServiceError) -> AuthError {
    input(&format!("{e} Nada foi gravado."))
}

/// Incidência validada: campos, lista e rateio.
struct CheckedIncidence {
    fields: IncidenceFields,
    titles: Vec<String>,
    excluded: Vec<Uuid>,
    included: Vec<Uuid>,
    shares: Vec<(Uuid, Percent)>,
    rule: IncidenceRule,
}

fn check_incidence(
    s: &Services,
    works: &[StoredContractWork],
    own: Option<Uuid>,
    i: &IncidenceInput,
) -> Result<CheckedIncidence, AuthError> {
    let title_code = line_text(
        &i.title_code,
        1,
        20,
        "Código do título: de 1 a 20 caracteres.",
    )?;
    let title_name = line_text(
        &i.title_name,
        1,
        200,
        "Nome do título: de 1 a 200 caracteres.",
    )?;
    let code = line_text(&i.code, 1, 40, "Código do item: de 1 a 40 caracteres.")?;
    let description = line_text(
        &i.description,
        2,
        500,
        "Descrição do item: de 2 a 500 caracteres.",
    )?;
    let unit = match i.unit.trim() {
        "" => None,
        u => Some(
            MeasureUnit::from_str(u)
                .map_err(|_| input("Escolha a unidade da lista."))?
                .symbol()
                .to_owned(),
        ),
    };
    let rate = svc::parse_rate(&i.rate).map_err(rule_error)?;
    let titles: BTreeSet<String> = i.titles.iter().map(|t| t.trim().to_owned()).collect();
    if titles.len() > 200 || i.excluded.len() > 2000 || i.included.len() > svc::MAX_INCIDENCES {
        return Err(input(
            "A lista da incidência passa do limite (200 títulos, 2.000 exclusões, 20 incidências).",
        ));
    }
    // Repetições contam uma vez.
    let mut excluded = BTreeSet::new();
    for e in &i.excluded {
        excluded.insert(id(e)?);
    }
    let mut included = BTreeSet::new();
    for e in &i.included {
        let v = id(e)?;
        if Some(v) == own {
            return Err(rule_error(svc::ServiceError::SelfIncluded));
        }
        included.insert(v);
    }
    let (excluded, included): (Vec<Uuid>, Vec<Uuid>) = (
        excluded.into_iter().collect(),
        included.into_iter().collect(),
    );
    if i.shares.len() > rules::MAX_WORKS {
        return Err(input("O rateio vai até 50 obras."));
    }
    let mut shares = Vec::new();
    for sh in &i.shares {
        shares.push((
            id(&sh.work_id)?,
            svc::parse_share(&sh.percent).map_err(rule_error)?,
        ));
    }
    let contract_works: BTreeSet<String> = works.iter().map(|w| w.work_id.to_string()).collect();
    let share_text: Vec<(String, Percent)> =
        shares.iter().map(|(w, p)| (w.to_string(), *p)).collect();
    svc::check_shares(&share_text, &contract_works).map_err(rule_error)?;
    let rule = IncidenceRule {
        id: own.map_or_else(|| "nova".to_owned(), |v| v.to_string()),
        rate,
        titles: titles.clone(),
        excluded: excluded.iter().map(Uuid::to_string).collect(),
        included: included.iter().map(Uuid::to_string).collect(),
    };
    if let Some(x) = included
        .iter()
        .find(|v| !s.incidences().any(|i| i.id == **v))
    {
        let _ = x;
        return Err(rule_error(svc::ServiceError::UnknownIncluded));
    }
    Ok(CheckedIncidence {
        fields: IncidenceFields {
            group_code: title_code,
            group_title: title_name,
            code,
            description,
            unit,
            rate: rate.to_string(),
            ..IncidenceFields::default()
        },
        titles: titles.into_iter().collect(),
        excluded,
        included,
        shares,
        rule,
    })
}

impl AuthService {
    /// Atos de serviços contratados no rascunho, já com contrato travado, versão e gestor
    /// conferidos por `contract_apply`.
    #[allow(clippy::too_many_lines)]
    pub(super) async fn contract_services_apply(
        &self,
        tx: &mut AuthTransaction,
        actor: &Actor,
        tenant: Uuid,
        contract: Uuid,
        l: &Loaded,
        command: &ContractCommand,
    ) -> Result<String, AuthError> {
        let version = l.c.version;
        let audit = |action: &'static str| {
            AuditDraft::new(action, ENTITY, Some(contract))
                .scope(Some(contract))
                .after("regras", svc::RULESET)
                .versions(Some(version), version + 1)
        };
        let s = &l.services;
        match command {
            ContractCommand::JustifyOrigins {
                service_ids, note, ..
            } => {
                let note = line_text(
                    note,
                    10,
                    500,
                    "Justificativa da origem: de 10 a 500 caracteres, numa linha. Diga de onde vem o preço digitado ou alterado (cotação avulsa, composição própria, contrato anterior).",
                )?;
                if service_ids.is_empty() || service_ids.len() > 2000 {
                    return Err(input("Escolha de 1 a 2.000 itens para justificar."));
                }
                let mut targets = Vec::new();
                let mut seen = BTreeSet::new();
                for raw in service_ids {
                    let sid = id(raw)?;
                    if !seen.insert(sid) {
                        continue;
                    }
                    let item = s
                        .priced()
                        .find(|x| x.id == sid && x.source_origin.as_deref() == Some("manual"))
                        .ok_or_else(|| {
                            conflict(
                                "contract_service_missing",
                                "Um dos itens não está mais no rascunho ou não tem preço digitado ou alterado. Atualize a página. Nada foi gravado.",
                            )
                        })?;
                    targets.push(item);
                }
                for t in &targets {
                    match tx
                        .contract_service_note(tenant, t.id, t.version, &note, actor.id)
                        .await?
                    {
                        Saved::Stale => return Err(version_conflict()),
                        other => done(other)?,
                    }
                }
                done(
                    tx.contract_update(tenant, contract, version, &ContractChange::Touch, actor.id)
                        .await?,
                )?;
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("contract_origin_justified")
                        .after("itens", targets.len().to_string())
                        .after("justificativa_origem", note.clone()),
                )
                .await?;
                Ok(format!(
                    "Origem de {} item(ns) justificada. O preço e o total não mudaram.",
                    targets.len()
                ))
            }
            ContractCommand::SaveIncidence {
                incidence_id,
                incidence,
                ..
            } => {
                let own = opt_uuid(incidence_id, "Incidência inválida.")?;
                let current = match own {
                    Some(v) => Some(s.incidences().find(|i| i.id == v).ok_or_else(|| {
                        conflict(
                            "contract_incidence_missing",
                            "Esta incidência não está mais no rascunho. Atualize a página. Nada foi gravado.",
                        )
                    })?),
                    None => None,
                };
                if current.is_none() && s.incidences().count() >= svc::MAX_INCIDENCES {
                    return Err(input("O contrato chegou ao limite de 20 incidências."));
                }
                let mut checked = check_incidence(s, &l.works, own, incidence)?;
                let new_id = own.unwrap_or_else(Uuid::new_v4);
                checked.rule.id = new_id.to_string();
                let mut all: Vec<IncidenceRule> = s
                    .rules()
                    .into_iter()
                    .filter(|r| r.id != checked.rule.id)
                    .collect();
                all.push(checked.rule.clone());
                let values = svc::incidences(&s.lines(), &all).map_err(rule_error)?;
                let mine = values
                    .get(&checked.rule.id)
                    .copied()
                    .ok_or_else(AuthError::unavailable)?;
                checked.fields.base_amount = mine.base.to_string();
                checked.fields.line_total = mine.total.to_string();
                let saved = match current {
                    None => {
                        tx.contract_incidence_insert(
                            tenant,
                            new_id,
                            contract,
                            &checked.fields,
                            actor.id,
                        )
                        .await?
                    }
                    Some(c) => {
                        tx.contract_incidence_update(
                            tenant,
                            c.id,
                            c.version,
                            &checked.fields,
                            actor.id,
                        )
                        .await?
                    }
                };
                match saved {
                    Saved::Stale => return Err(version_conflict()),
                    Saved::Refused => {
                        return Err(conflict(
                            "contract_incidence_refused",
                            "A incidência não pôde ser gravada: confira títulos, inclusões e rateio, e se outra pessoa mudou o rascunho agora. Nada foi gravado.",
                        ));
                    }
                    other => done(other)?,
                }
                let entries = checked
                    .titles
                    .iter()
                    .map(|t| ("title", Some(t.as_str()), None))
                    .chain(checked.excluded.iter().map(|e| ("exclude", None, Some(*e))))
                    .chain(
                        checked
                            .included
                            .iter()
                            .map(|e| ("incidence", None, Some(*e))),
                    );
                for (kind, title, service) in entries {
                    match tx
                        .contract_incidence_entry(tenant, new_id, kind, title, service, actor.id)
                        .await?
                    {
                        Saved::Refused => {
                            return Err(conflict(
                                "contract_incidence_refused",
                                "A lista da incidência foi recusada: exclusão de item fora dos títulos, inclusão que forma ciclo ou item que saiu do rascunho. Nada foi gravado.",
                            ));
                        }
                        other => done(other)?,
                    }
                }
                for (work, percent) in &checked.shares {
                    done(
                        tx.contract_allocation_insert(
                            tenant,
                            new_id,
                            *work,
                            &percent.to_string(),
                            actor.id,
                        )
                        .await?,
                    )?;
                }
                // Incidências que incluem esta passam a ter outra base.
                for i in s.incidences().filter(|i| i.id != new_id) {
                    if let Some(v) = values.get(&i.id.to_string())
                        && (Some(v.base) != i.base_amount.as_deref().and_then(parse_money)
                            || Some(v.total) != parse_money(&i.line_total))
                    {
                        done(
                            tx.contract_incidence_values(
                                tenant,
                                i.id,
                                &v.base.to_string(),
                                &v.total.to_string(),
                                actor.id,
                            )
                            .await?,
                        )?;
                    }
                }
                done(
                    tx.contract_update(tenant, contract, version, &ContractChange::Touch, actor.id)
                        .await?,
                )?;
                let list_version = current.and_then(|c| c.list_version).map_or(1, |v| v + 1);
                let names: Vec<String> = checked.titles.iter().map(|t| s.title_name(t)).collect();
                let shares: Vec<String> = checked
                    .shares
                    .iter()
                    .map(|(w, p)| {
                        format!(
                            "{} {}",
                            l.works
                                .iter()
                                .find(|x| x.work_id == *w)
                                .map(|x| x.work_name.as_str())
                                .unwrap_or_default(),
                            pct_label(&p.to_string())
                        )
                    })
                    .collect();
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("contract_incidence_saved")
                        .after("codigo", checked.fields.code.clone())
                        .after("taxa", pct_label(&checked.fields.rate))
                        .after("titulos_elegiveis", names.join(", "))
                        .after("versao_lista", list_version.to_string())
                        .after("valor_incidencia", money_label(&checked.fields.line_total))
                        .after("rateio", shares.join("; ")),
                )
                .await?;
                Ok(format!(
                    "Incidência {} gravada: base {}, taxa {}, valor {} (lista na versão {list_version}). A própria incidência e as demais não entram na base sem seleção explícita.",
                    checked.fields.code,
                    money_label(&checked.fields.base_amount),
                    pct_label(&checked.fields.rate),
                    money_label(&checked.fields.line_total)
                ))
            }
            ContractCommand::RemoveIncidence { incidence_id, .. } => {
                let target = id(incidence_id)?;
                let item = s.incidences().find(|i| i.id == target).ok_or_else(|| {
                    conflict(
                        "contract_incidence_missing",
                        "Esta incidência não está mais no rascunho. Atualize a página. Nada foi gravado.",
                    )
                })?;
                if let Some(other) = s.incidences().find(|i| {
                    i.id != target
                        && s.entries_of(i.id, "incidence")
                            .iter()
                            .any(|e| e.service_id == Some(target))
                }) {
                    return Err(conflict(
                        "contract_incidence_included",
                        &format!(
                            "A incidência {} inclui esta na base. Retire a inclusão nela antes. Nada foi gravado.",
                            other.code
                        ),
                    ));
                }
                match tx
                    .contract_incidence_delete(tenant, target, item.version)
                    .await?
                {
                    Saved::Stale => return Err(version_conflict()),
                    other => done(other)?,
                }
                done(
                    tx.contract_update(tenant, contract, version, &ContractChange::Touch, actor.id)
                        .await?,
                )?;
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("contract_incidence_removed")
                        .after("codigo", item.code.clone())
                        .after("valor_incidencia", money_label(&item.line_total)),
                )
                .await?;
                Ok(format!(
                    "Incidência {} retirada do rascunho. O valor calculado foi atualizado.",
                    item.code
                ))
            }
            ContractCommand::SaveDimension {
                link_id,
                unit,
                quantity,
                ..
            } => {
                let link = id(link_id)?;
                let w = l.works.iter().find(|w| w.id == link).ok_or_else(|| {
                    conflict(
                        "contract_work_missing",
                        "Esta obra já não está no contrato. Atualize a página. Nada foi gravado.",
                    )
                })?;
                let (u, q) = if quantity.trim().is_empty() {
                    let u = MeasureUnit::from_str(unit.trim())
                        .map_err(|_| rule_error(svc::ServiceError::Unit))?;
                    (u, None)
                } else {
                    let (u, q) = svc::parse_dimension(unit, quantity).map_err(rule_error)?;
                    (u, Some(q.to_string()))
                };
                done(
                    tx.contract_dimension_save(tenant, link, u.symbol(), q.as_deref(), actor.id)
                        .await?,
                )?;
                done(
                    tx.contract_update(tenant, contract, version, &ContractChange::Touch, actor.id)
                        .await?,
                )?;
                let shown = q
                    .as_deref()
                    .map(|q| format!("{} {}", qty_label(q), u.symbol()))
                    .unwrap_or_else(|| format!("{} retirada", u.symbol()));
                protection::record(
                    tx,
                    tenant,
                    actor.id,
                    audit("contract_dimension_saved")
                        .after("obra", w.work_name.clone())
                        .after("dimensao", shown.clone()),
                )
                .await?;
                Ok(format!(
                    "Dimensão da obra {}: {shown}. Só somam dimensões da mesma unidade.",
                    w.work_name
                ))
            }
            _ => Err(AuthError::unavailable()),
        }
    }
}
