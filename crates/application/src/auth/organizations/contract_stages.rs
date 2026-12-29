//! Empreitada global por etapas (issue 25; EPG01, EPG02; cálculos 5 e 10; decisão 0023).
//!
//! - o regime do contrato fica explícito antes de qualquer percentual: preço global mede
//!   por etapa; preço unitário, por quantidade;
//! - o banco fotografa grupos e etapas da base ao incluir a obra e liga cada item à sua
//!   etapa; a ficha mostra valor-base, peso no preço global (maiores restos) e critério de
//!   entrega, e a decomposição interna como informação que não soma ao contrato;
//! - grupo sem etapa, etapa sem item, item fora de etapa, etapa sem critério ou sem valor e
//!   incidência percentual impedem enviar e formalizar o contrato global, com a estrutura a
//!   corrigir; o banco repete a conferência;
//! - o critério de entrega é do gestor, no rascunho; enviado ou formalizado, a etapa é
//!   definitiva e, depois da primeira medição, acréscimo segue por suplemento formal.
use super::services::Services;
use super::*;
use canteiro_domain::decimal::ExactDecimal;
use canteiro_domain::global_price::{self as gp, Group, Stage, StageLine, Structure};
use canteiro_persistence::contract_services::StoredService;
use canteiro_persistence::contract_stages::*;

pub(super) struct Stages {
    rows: Vec<StoredStage>,
    items: Vec<StoredStageItem>,
    db_ready: bool,
}

pub(super) async fn load_stages(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    contract: Uuid,
) -> Result<Stages, AuthError> {
    Ok(Stages {
        db_ready: tx.contract_stage_checks(tenant, contract).await?,
        rows: tx.contract_stages(tenant, contract).await?,
        items: tx.contract_stage_items(tenant, contract).await?,
    })
}

fn pct_label(value: &str) -> String {
    format!("{}%", format_decimal_pt_br(value))
}

fn regime_global(regime: &str) -> bool {
    Regime::parse(regime) == Some(Regime::GlobalPrice)
}

impl Stages {
    fn find(&self, id: Uuid) -> Option<&StoredStage> {
        self.rows.iter().find(|r| r.id == id && r.kind == "stage")
    }

    fn group_title(g: &StoredStage) -> String {
        format!("{} {}", g.group_code, g.title)
    }

    /// Estrutura do contrato para as regras puras.
    fn structure(&self, services: &Services) -> Structure {
        let line = |s: &StoredService| {
            Some(StageLine {
                id: s.id.to_string(),
                total: parse_money(&s.line_total)?,
            })
        };
        let stage_of: BTreeMap<Uuid, Uuid> = self
            .items
            .iter()
            .map(|i| (i.service_id, i.stage_id))
            .collect();
        let staged: BTreeSet<Uuid> = stage_of.keys().copied().collect();
        let mut loose_left: Vec<&StoredService> = services
            .items
            .iter()
            .filter(|s| s.kind == "priced" && !staged.contains(&s.id))
            .collect();
        let mut groups = Vec::new();
        for g in self.rows.iter().filter(|r| r.kind == "group") {
            let stages = self
                .rows
                .iter()
                .filter(|r| r.kind == "stage" && r.parent_id == Some(g.id))
                .filter_map(|r| {
                    Some(Stage {
                        id: r.id.to_string(),
                        title: r.title.clone(),
                        // Na ordem dos serviços contratados (a da planilha de origem).
                        items: services
                            .items
                            .iter()
                            .filter(|x| stage_of.get(&x.id) == Some(&r.id))
                            .filter_map(line)
                            .collect(),
                        stored_base: parse_money(&r.base_amount)
                            .or_else(|| Money::new(ExactDecimal::ZERO).ok())?,
                        has_criterion: r.criterion.is_some(),
                    })
                })
                .collect();
            let (mine, rest): (Vec<&StoredService>, Vec<&StoredService>) =
                loose_left.into_iter().partition(|s| {
                    s.contract_work_id == Some(g.contract_work_id) && s.group_code == g.group_code
                });
            loose_left = rest;
            groups.push(Group {
                id: g.id.to_string(),
                title: Self::group_title(g),
                stages,
                loose: mine.into_iter().filter_map(&line).collect(),
            });
        }
        if !loose_left.is_empty() {
            groups.push(Group {
                id: "fora".into(),
                title: "sem grupo no orçamento".into(),
                stages: vec![],
                loose: loose_left.into_iter().filter_map(line).collect(),
            });
        }
        Structure {
            groups,
            incidences: services
                .items
                .iter()
                .filter(|s| s.kind == "incidence")
                .count(),
        }
    }

    /// O que falta na estrutura do preço global para enviar e formalizar (EPG02).
    pub(super) fn issues(
        &self,
        regime: &str,
        services: &Services,
        formalized: bool,
    ) -> Vec<String> {
        if !regime_global(regime) || services.items.is_empty() {
            return vec![];
        }
        // Revisão 025, m1: obra incluída antes da 0047 não tem estrutura fotografada; a saída
        // é incluir de novo, não mudar o orçamento.
        let staged_works: BTreeSet<Uuid> = self.rows.iter().map(|r| r.contract_work_id).collect();
        if services.items.iter().any(|x| {
            x.kind == "priced"
                && x.contract_work_id
                    .is_some_and(|w| !staged_works.contains(&w))
        }) {
            // Revisão 025-fix, m5: o contrato formalizado não tem essa saída.
            if formalized {
                return vec!["Este contrato foi formalizado antes da estrutura por etapas e não tem grupos nem etapas registrados. A estrutura de contrato formalizado só muda por aditivo, que ainda não está disponível nesta versão do sistema.".into()];
            }
            return vec!["Uma obra foi incluída antes da estrutura por etapas e não tem grupos nem etapas. No rascunho, retire a obra e inclua de novo para trazer grupos e etapas da base; enviado, devolva ao rascunho antes.".into()];
        }
        let s = self.structure(services);
        let mut out: Vec<String> = s.issues().iter().map(ToString::to_string).collect();
        if out.is_empty() {
            let closes = services.total().is_some_and(|t| s.closes(t));
            if !closes {
                out.push("A soma das etapas não fecha o preço global. Retire a obra e inclua de novo; se continuar, avise o suporte.".into());
            } else if !self.db_ready {
                out.push(
                    "A conferência das etapas não fechou. Atualize a página e confira a estrutura."
                        .into(),
                );
            }
        }
        out
    }

    pub(super) fn view(
        &self,
        regime: &str,
        services: &Services,
        works: &[StoredContractWork],
        editable: bool,
        formalized: bool,
        see: &dyn Fn(Option<Uuid>) -> bool,
    ) -> StagesView {
        let global = regime_global(regime);
        let regime_note = if global {
            "Preço global: a medição é por percentual acumulado de cada etapa, sobre o valor-base dela. O preço global é a soma das etapas; os itens de cada etapa são a decomposição e não somam de novo.".to_owned()
        } else {
            "Preço unitário: a medição é por quantidade executada de cada item, ao preço contratado. Etapas não se aplicam a este regime; para medir por etapa, mude o regime na capa enquanto o contrato é rascunho.".to_owned()
        };
        if !global {
            return StagesView {
                global,
                regime_note,
                ruleset: gp::RULESET.into(),
                ..StagesView::default()
            };
        }
        let s = self.structure(services);
        let weights = s.weights(2).ok();
        let weight_of = |id: Uuid| {
            weights
                .as_ref()
                .and_then(|w| w.parts.iter().find(|p| p.id == id.to_string()))
        };
        let work_name: BTreeMap<Uuid, &str> =
            works.iter().map(|w| (w.id, w.work_name.as_str())).collect();
        let priced: BTreeMap<Uuid, &StoredService> = services
            .items
            .iter()
            .filter(|x| x.kind == "priced")
            .map(|x| (x.id, x))
            .collect();
        let issues_all = self.issues(regime, services, formalized);
        let groups = s
            .groups
            .iter()
            .map(|g| {
                let row = self.rows.iter().find(|r| r.id.to_string() == g.id);
                let stages: Vec<StageView> = g
                    .stages
                    .iter()
                    .filter_map(|st| {
                        let r = self.find(Uuid::parse_str(&st.id).ok()?)?;
                        let shares = gp::internal_shares(st, 2).ok();
                        let w = weight_of(r.id);
                        let mut issues = Vec::new();
                        if st.items.is_empty() {
                            issues.push("sem itens".to_owned());
                        }
                        if !st.has_criterion {
                            issues.push("sem critério de entrega".to_owned());
                        }
                        if !st.items.is_empty() && st.stored_base.value().is_zero() {
                            issues.push("valor zero".to_owned());
                        }
                        Some(StageView {
                            id: r.id.to_string(),
                            version: r.version,
                            title: r.title.clone(),
                            base: money_label(&r.base_amount),
                            weight: w
                                .map(|p| pct_label(&p.value.fixed_text(2).unwrap_or_default()))
                                .unwrap_or_default(),
                            weight_residual: w.is_some_and(|p| p.received_residual),
                            // Revisão 025, m4: a mesma regra do histórico e da
                            // justificativa de origem (S15; decisão 0023, E9).
                            criterion: match &r.criterion {
                                Some(text) if see(r.criterion_by) => text.clone(),
                                Some(_) => super::REASON_HIDDEN.to_owned(),
                                None => String::new(),
                            },
                            items: st
                                .items
                                .iter()
                                .map(|i| {
                                    let x = Uuid::parse_str(&i.id)
                                        .ok()
                                        .and_then(|v| priced.get(&v).copied());
                                    let part = shares
                                        .as_ref()
                                        .and_then(|a| a.parts.iter().find(|p| p.id == i.id));
                                    StageItemView {
                                        code: x.map(|x| x.code.clone()).unwrap_or_default(),
                                        description: x
                                            .map(|x| x.description.clone())
                                            .unwrap_or_default(),
                                        total: money_label(&i.total.to_string()),
                                        share: part
                                            .map(|p| {
                                                pct_label(
                                                    &p.value.fixed_text(2).unwrap_or_default(),
                                                )
                                            })
                                            .unwrap_or_default(),
                                        share_residual: part.is_some_and(|p| p.received_residual),
                                    }
                                })
                                .collect(),
                            issues,
                        })
                    })
                    .collect();
                let weight = weights.as_ref().and_then(|w| {
                    gp_sum_pct(
                        w.parts
                            .iter()
                            .filter(|p| g.stages.iter().any(|st| st.id == p.id))
                            .map(|p| p.value),
                    )
                });
                StageGroupView {
                    work: row
                        .and_then(|r| work_name.get(&r.contract_work_id).copied())
                        .unwrap_or_default()
                        .to_owned(),
                    title: g.title.clone(),
                    base: row.map(|r| money_label(&r.base_amount)).unwrap_or_else(|| {
                        canteiro_domain::contract_services::sum(g.loose.iter().map(|l| l.total))
                            .map(|m| money_label(&m.to_string()))
                            .unwrap_or_default()
                    }),
                    weight: weight.map(|w| pct_label(&w)).unwrap_or_default(),
                    stages,
                    loose_items: g
                        .loose
                        .iter()
                        .filter_map(|l| {
                            let x = priced.get(&Uuid::parse_str(&l.id).ok()?)?;
                            Some(format!(
                                "{} {} ({})",
                                x.code,
                                x.description,
                                money_label(&x.line_total)
                            ))
                        })
                        .collect(),
                }
            })
            .collect();
        let total = s.global_price().ok();
        let contract_total = services.total();
        StagesView {
            global,
            regime_note,
            groups,
            total: total
                .map(|t| money_label(&t.to_string()))
                .unwrap_or_default(),
            contract_total: contract_total
                .map(|t| money_label(&t.to_string()))
                .unwrap_or_else(|| "Sem serviços".into()),
            closes: issues_all.is_empty() && contract_total.is_some_and(|t| s.closes(t)),
            issues: issues_all,
            freeze_note: "Enviado ou formalizado, o valor-base e os itens de cada etapa são definitivos. Depois da primeira medição, a etapa fica congelada: acréscimo vira suplemento formal com valor próprio, por aditivo, sem reprecificar a etapa medida.".into(),
            can_edit: editable,
            ruleset: gp::RULESET.into(),
        }
    }
}

/// Soma de percentuais com duas casas, em texto canônico.
fn gp_sum_pct(values: impl Iterator<Item = ExactDecimal>) -> Option<String> {
    let mut total = ExactDecimal::ZERO;
    for v in values {
        total = total.checked_add(v).ok()?;
    }
    total.fixed_text(2).ok()
}

impl AuthService {
    /// Critério de entrega da etapa, já com contrato travado, versão e gestor conferidos por
    /// `contract_apply`.
    pub(super) async fn contract_stage_apply(
        &self,
        tx: &mut AuthTransaction,
        actor: &Actor,
        tenant: Uuid,
        contract: Uuid,
        l: &Loaded,
        command: &ContractCommand,
    ) -> Result<String, AuthError> {
        let ContractCommand::SaveStageCriterion {
            stage_id,
            stage_version,
            criterion,
            ..
        } = command
        else {
            return Err(AuthError::unavailable());
        };
        if !regime_global(&l.c.regime) {
            return Err(conflict(
                "contract_not_global",
                "Este contrato é por preço unitário: etapas e critério de entrega valem só no regime de preço global. Mude o regime na capa antes. Nada foi gravado.",
            ));
        }
        let text = gp::criterion(criterion).ok_or_else(|| {
            input("Critério de entrega: de 10 a 1.000 caracteres, numa linha. Diga o que precisa estar pronto e conferido para a etapa ser aceita. Nada foi gravado.")
        })?;
        let target = id(stage_id)?;
        let stage = l.stages.find(target).ok_or_else(|| {
            conflict(
                "contract_stage_missing",
                "Esta etapa não está mais no rascunho (a obra pode ter sido retirada). Atualize a página. Nada foi gravado.",
            )
        })?;
        if stage.version != *stage_version {
            return Err(version_conflict());
        }
        if stage.criterion.as_deref() == Some(text.as_str()) {
            return Ok("Nada mudou na etapa.".into());
        }
        match tx
            .contract_stage_criterion(tenant, stage.id, stage.version, &text, actor.id)
            .await?
        {
            Saved::Stale => return Err(version_conflict()),
            Saved::Refused => {
                return Err(conflict(
                    "contract_stage_refused",
                    "O critério não pôde ser gravado: o contrato pode ter saído do rascunho ou você deixou de ser gestor agora. Atualize a página. Nada foi gravado.",
                ));
            }
            other => done(other)?,
        }
        let version = l.c.version;
        done(
            tx.contract_update(tenant, contract, version, &ContractChange::Touch, actor.id)
                .await?,
        )?;
        let group = self_group(l, stage);
        protection::record(
            tx,
            tenant,
            actor.id,
            AuditDraft::new("contract_stage_criterion_saved", ENTITY, Some(contract))
                .scope(Some(contract))
                .after("regras", gp::RULESET)
                .versions(Some(version), version + 1)
                .after("etapa", format!("{} ({group})", stage.title))
                .after("valor_base", money_label(&stage.base_amount))
                .after("criterio_entrega", text.clone()),
        )
        .await?;
        Ok(format!(
            "Critério de entrega da etapa {} gravado. O valor-base ({}) e os itens da etapa não mudaram.",
            stage.title,
            money_label(&stage.base_amount)
        ))
    }
}

fn self_group(l: &Loaded, stage: &StoredStage) -> String {
    l.stages
        .rows
        .iter()
        .find(|r| Some(r.id) == stage.parent_id)
        .map(Stages::group_title)
        .unwrap_or_default()
}
