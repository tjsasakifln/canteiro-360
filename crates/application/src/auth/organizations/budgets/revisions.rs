//! Revisões, cópia, duplicação e atualização de preços (issue 20; decisão 0018;
//! `C360-ATUALIZACAO-1`).
//!
//! - nova revisão temporal na mesma variação, a partir de qualquer revisão dela: duplicar
//!   mantém os preços; copiar com atualização usa o preço da edição de catálogo escolhida
//!   quando ela tem o código na mesma unidade (ORC07). A origem não muda;
//! - no máximo uma revisão em preparação (em conferência) por variação;
//! - fator ou índice só na revisão em preparação, nunca na aprovada ou vinculada (ORC21);
//!   aplica só aos serviços marcados; todos exige confirmação própria e registra cada linha
//!   atingida (ORC22); outro fator sobre serviço já atualizado exige confirmação;
//! - prévia antes de gravar, com o mesmo cálculo da gravação; confirmar exige a mesma prévia.
use super::*;
use canteiro_domain::budget_revision::{
    self as pricing, CatalogMatch, CopyOutcome, PRICE_UPDATE_POLICY, PriceBasis, PriceChange,
    PriceScope, PriceUpdateError, RevisionMode,
};
use canteiro_domain::decimal::Factor;
use canteiro_persistence::budget_revisions::*;
use chrono::NaiveDate;
use sha2::{Digest, Sha256};

/// Linhas mostradas na prévia; as demais entram na conta e são informadas como omitidas.
const PREVIEW_LINES: usize = 800;

fn hash_of(text: &str) -> String {
    data_encoding::HEXLOWER.encode(&Sha256::digest(text.as_bytes()))
}

fn pricing_error(error: PriceUpdateError) -> AuthError {
    input(error)
}

fn preview_changed() -> AuthError {
    conflict(
        "preview_changed",
        "A prévia mudou depois que você a viu (planilha, preços da edição ou campos). Confira a prévia atual e confirme de novo. Nada foi gravado.",
    )
}

fn in_preparation(sequence: i32) -> AuthError {
    conflict(
        "revision_in_preparation",
        format!(
            "Esta variação já tem a revisão {sequence} em preparação. Continue nela; uma nova revisão só é criada quando nenhuma revisão da variação está em conferência nem finalizada à espera de aprovação. Nada foi gravado."
        ),
    )
}

fn catalog_required() -> AuthError {
    AuthError::new(
        AuthErrorKind::Forbidden,
        "catalog_required",
        "Copiar com preços atualizados exige consulta ao catálogo. Peça esse acesso ao administrador ou duplique mantendo os preços. Nada foi gravado.",
    )
}

fn month(value: &str, what: &str) -> Result<NaiveDate, AuthError> {
    pricing::parse_month(value.trim())
        .and_then(|(y, m)| NaiveDate::from_ymd_opt(y, m, 1))
        .ok_or_else(|| {
            input(format!(
                "Informe {what} no formato MM/AAAA, por exemplo 03/2026."
            ))
        })
}

fn month_text(value: NaiveDate) -> String {
    value.format("%m/%Y").to_string()
}

fn factor_text(value: ExactDecimal) -> String {
    format_decimal_pt_br(&value.to_string())
}

fn change_line(
    i: &StoredBudgetItem,
    change: &PriceChange,
    note: &str,
) -> Result<ChangeLine, AuthError> {
    Ok(ChangeLine {
        code: i.code.clone(),
        description: i.description.clone(),
        unit: i.unit.clone(),
        quantity: number(&i.quantity),
        price_before: format!(
            "R$ {}",
            price_text(&change.price_before.value().to_string())
        ),
        price_after: format!("R$ {}", price_text(&change.price_after.value().to_string())),
        total_before: money(change.total_before.value()),
        total_after: money(change.total_after.value()),
        changed: change.changed(),
        note: note.to_owned(),
    })
}

/// Linhas alteradas primeiro, até o limite exibido.
fn shown(mut lines: Vec<ChangeLine>) -> (Vec<ChangeLine>, u32) {
    lines.sort_by_key(|l| !l.changed);
    let omitted = lines.len().saturating_sub(PREVIEW_LINES);
    lines.truncate(PREVIEW_LINES);
    (lines, u32::try_from(omitted).unwrap_or(u32::MAX))
}

fn quantity_of(i: &StoredBudgetItem) -> Result<Quantity, AuthError> {
    Quantity::new(dec(&i.quantity)).map_err(|_| refused())
}
fn price_of(i: &StoredBudgetItem) -> Result<UnitPrice, AuthError> {
    UnitPrice::new(dec(&i.unit_price)).map_err(|_| refused())
}

// Nova revisão.

struct CopyPlan {
    mode: RevisionMode,
    edition: Option<(Uuid, String)>,
    reason: String,
    sequence: i32,
    source: Sheet,
    lines: Vec<(StoredBudgetItem, PriceChange, CopyOutcome)>,
    total_before: ExactDecimal,
    total_after: ExactDecimal,
    hash: String,
}

/// Prévia ou criação: o que o comando pede, conferido de novo a cada chamada.
async fn copy_plan(
    tx: &mut AuthTransaction,
    reach: &Reach,
    b: &StoredBudget,
    r: &StoredBudgetRevision,
    command: &BudgetCommand,
) -> Result<CopyPlan, AuthError> {
    let BudgetCommand::CreateRevision {
        expected_version,
        mode,
        edition_id,
        reason,
        ..
    } = command
    else {
        return Err(refused());
    };
    let tenant = reach.tenant;
    let mode = RevisionMode::parse(mode).ok_or_else(|| {
        input("Escolha duplicar mantendo preços ou copiar com preços atualizados.")
    })?;
    let reason = text(reason, 10, 500, "o motivo da nova revisão")?;
    if r.version != *expected_version {
        return Err(version_conflict());
    }
    let revisions = tx.budget_revisions(tenant, b.id).await?;
    let siblings: Vec<&StoredBudgetRevision> = revisions
        .iter()
        .filter(|x| x.variation_id == r.variation_id)
        .collect();
    // Revisão 020, M6: a revisão em conferência já vinculada a contrato não está em
    // preparação (fica só para consulta) e não impede nova revisão.
    // Issue 21 (decisão 0019): a revisão finalizada, à espera de aprovação, também está
    // em preparação.
    if let Some(open) = siblings
        .iter()
        .find(|x| matches!(x.state.as_str(), "in_review" | "finalized") && !x.contract_linked)
    {
        // Revisão 025-fix, I-2: a origem da escolha ligada a contrato formalizado não volta
        // para conferência; a mensagem diz a saída que funciona.
        if open.state == "finalized" && tx.contract_base_locked(tenant, b.id, open.id).await? {
            return Err(conflict(
                "revision_in_preparation",
                format!(
                    "A revisão {} desta variação está finalizada e é a origem da cotação da escolha que sustenta um contrato formalizado: ela não volta para conferência. Nova revisão só é criada depois que ela for aprovada por quem tem a alçada; então crie a nova a partir dela. Se ninguém puder aprová-la (alçada ou segregação), fale com o administrador: a saída depende de decisão pendente do responsável pelo produto. Nada foi gravado.",
                    open.sequence
                ),
            ));
        }
        return Err(in_preparation(open.sequence));
    }
    let sequence = siblings
        .iter()
        .map(|x| x.sequence)
        .max()
        .unwrap_or(0)
        .checked_add(1)
        .ok_or_else(refused)?;
    let edition = match mode {
        RevisionMode::Duplicate => {
            if !edition_id.trim().is_empty() {
                return Err(input(
                    "Duplicar mantém os preços: não escolha edição de catálogo.",
                ));
            }
            None
        }
        RevisionMode::Update => {
            if !reach.catalog {
                return Err(catalog_required());
            }
            let id = Uuid::parse_str(edition_id.trim())
                .map_err(|_| input("Escolha a edição de catálogo com os preços novos."))?;
            if !tx.budget_edition_live(tenant, id).await? {
                return Err(input(
                    "A edição escolhida não está disponibilizada ou foi retirada. Escolha outra edição.",
                ));
            }
            let label = tx
                .budget_edition_label(tenant, id)
                .await?
                .ok_or_else(refused)?;
            Some((id, label))
        }
    };
    let source = Sheet::load(tx, tenant, r.id).await?;
    let prices: BTreeMap<String, StoredEditionPrice> = match &edition {
        Some((id, _)) => {
            let codes: Vec<String> = source
                .items
                .iter()
                .map(|i| i.code.clone())
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            tx.budget_edition_prices(tenant, *id, &codes)
                .await?
                .into_iter()
                .map(|p| (p.code.clone(), p))
                .collect()
        }
        None => BTreeMap::new(),
    };
    let mut lines = vec![];
    let mut changes = vec![];
    let mut canonical = format!(
        "revision|{}|{}|{}|{}|{}|{}",
        r.id,
        r.version,
        mode.as_str(),
        edition
            .as_ref()
            .map(|e| e.0.to_string())
            .unwrap_or_default(),
        reason,
        source.nodes.len()
    );
    let mut ordered: Vec<&StoredBudgetItem> = source.items.iter().collect();
    ordered.sort_by_key(|a| a.id);
    for i in ordered {
        let found = prices.get(&i.code).and_then(|p| {
            let price = p.unit_price.as_deref().filter(|_| p.rows == 1)?;
            let unit = p.unit.as_deref()?;
            Some((unit, UnitPrice::new(dec(price)).ok()?))
        });
        let catalog = match found {
            Some((unit, price)) => CatalogMatch::Found { unit, price },
            None => CatalogMatch::Missing,
        };
        let (change, outcome) =
            pricing::copied_price(mode, &i.unit, quantity_of(i)?, price_of(i)?, catalog)
                .map_err(pricing_error)?;
        canonical.push_str(&format!(
            "|{}:{}:{}",
            i.id,
            change.price_after.value(),
            outcome.note()
        ));
        changes.push(change);
        lines.push((i.clone(), change, outcome));
    }
    let (before, after) = pricing::sum_changes(&changes).map_err(pricing_error)?;
    Ok(CopyPlan {
        mode,
        edition,
        reason,
        sequence,
        source,
        lines,
        total_before: before.value(),
        total_after: after.value(),
        hash: hash_of(&canonical),
    })
}

fn copy_preview(r: &StoredBudgetRevision, plan: &CopyPlan) -> Result<ChangePreview, AuthError> {
    let mut rows = vec![];
    let mut affected = 0u32;
    let mut kept_other = 0u32;
    for (i, change, outcome) in &plan.lines {
        if change.changed() {
            affected += 1;
        }
        if matches!(outcome, CopyOutcome::NotInEdition | CopyOutcome::OtherUnit) {
            kept_other += 1;
        }
        rows.push(change_line(i, change, outcome.note())?);
    }
    let total = u32::try_from(plan.lines.len()).unwrap_or(u32::MAX);
    let (lines, lines_omitted) = shown(rows);
    let difference = plan
        .total_after
        .checked_sub(plan.total_before)
        .map_err(|_| rule(BudgetError::Overflow))?;
    let mut summary = vec![
        format!(
            "Nova revisão {} da variação, a partir da revisão {} na versão {}.",
            plan.sequence, r.sequence, r.version
        ),
        format!("Modo: {}.", plan.mode.label()),
        format!(
            "Copia {} nível(is), {} serviço(s) e o cronograma. A revisão {} não muda.",
            plan.source.nodes.len(),
            total,
            r.sequence
        ),
    ];
    if let Some((_, label)) = &plan.edition {
        summary.push(format!("Edição de referência: {label}."));
    }
    let mut warnings = vec![];
    if kept_other > 0 {
        warnings.push(format!(
            "{kept_other} serviço(s) mantêm o preço porque a edição não tem o código ou o tem em outra unidade. Confira essas linhas depois de criar."
        ));
    }
    Ok(ChangePreview {
        kind: "revision".into(),
        title: format!("Prévia da revisão {}", plan.sequence),
        summary,
        lines,
        lines_omitted,
        affected,
        unchanged: total - affected,
        total_before: money(plan.total_before),
        total_after: money(plan.total_after),
        difference: money(difference),
        warnings,
        hash: plan.hash.clone(),
        ..ChangePreview::default()
    })
}

/// Cria a revisão e copia níveis, serviços e cronograma na mesma transação.
pub(super) async fn create_revision(
    tx: &mut AuthTransaction,
    actor: &Actor,
    reach: &Reach,
    b: &StoredBudget,
    r: &StoredBudgetRevision,
    command: &BudgetCommand,
) -> Result<(String, Option<Uuid>, Option<Uuid>), AuthError> {
    let BudgetCommand::CreateRevision { preview_hash, .. } = command else {
        return Err(refused());
    };
    let tenant = reach.tenant;
    let plan = copy_plan(tx, reach, b, r, command).await?;
    if plan.hash != preview_hash.trim() {
        return Err(preview_changed());
    }
    let new = Uuid::new_v4();
    match tx
        .budget_revision_create(
            tenant,
            new,
            b.id,
            r.variation_id,
            plan.sequence,
            r.id,
            plan.mode.as_str(),
            plan.edition.as_ref().map(|e| e.0),
            &plan.reason,
            actor.id,
        )
        .await?
    {
        Saved::Done => {}
        // Outra pessoa criou a revisão em preparação desta variação ao mesmo tempo.
        Saved::Duplicate => return Err(in_preparation(plan.sequence)),
        other => done(other)?,
    }
    protection::allocate(
        tx,
        tenant,
        REVISION,
        new,
        actor.id,
        actor.session,
        1,
        EDIT_LEASE_SECONDS,
    )
    .await?;
    // Níveis de cima para baixo, para que cada um encontre a cópia do pai.
    let mut map: BTreeMap<Uuid, Uuid> = BTreeMap::new();
    for kind in ["group", "stage", "substage"] {
        let mut rows = vec![];
        for n in plan.source.nodes.iter().filter(|n| n.kind == kind) {
            let id = Uuid::new_v4();
            let parent_id = match n.parent_id {
                Some(p) => Some(*map.get(&p).ok_or_else(refused)?),
                None => None,
            };
            rows.push(NodeCopy {
                id,
                kind: n.kind.clone(),
                parent_id,
                position: n.position,
                service_group_id: n.service_group_id,
                title: n.title.clone(),
                predecessor: n.id,
            });
            map.insert(n.id, id);
        }
        done(tx.budget_nodes_copy(tenant, new, &rows, actor.id).await?)?;
    }
    if map.len() != plan.source.nodes.len() {
        return Err(refused());
    }
    let mut items = vec![];
    let mut updated = 0usize;
    for (i, change, outcome) in &plan.lines {
        let node_id = *map.get(&i.node_id).ok_or_else(refused)?;
        let catalog = *outcome == CopyOutcome::Updated;
        if change.changed() {
            updated += 1;
        }
        items.push(ItemCopy {
            id: Uuid::new_v4(),
            node_id,
            position: i.position,
            code: i.code.clone(),
            description: i.description.clone(),
            unit: i.unit.clone(),
            quantity: i.quantity.clone(),
            unit_price: change.price_after.value().to_string(),
            line_total: change
                .total_after
                .value()
                .fixed_text(2)
                .map_err(|_| refused())?,
            origin_kind: if catalog {
                "catalog".into()
            } else {
                i.origin_kind.clone()
            },
            origin_edition_id: if catalog {
                plan.edition.as_ref().map(|e| e.0)
            } else {
                i.origin_edition_id
            },
            origin_item_id: if catalog { None } else { i.origin_item_id },
            origin_revision_id: if catalog { None } else { i.origin_revision_id },
            predecessor: i.id,
        });
    }
    done(tx.budget_items_copy(tenant, new, &items, actor.id).await?)?;
    let cells = match tx.budget_schedule_copy(tenant, r.id, new, actor.id).await? {
        Ok(cells) => cells,
        Err(saved) => return done(saved).map(|()| (String::new(), None, None)),
    };
    let mut draft = AuditDraft::new("budget_revision_created", "budget_revision", Some(new))
        .scope(Some(b.id))
        .versions(None, 1)
        .after("politica_orcamento", rules::BUDGET_POLICY)
        .after("revisao", plan.sequence)
        .after("revisao_origem", r.sequence)
        .after("versao_origem", r.version)
        .after("modo_revisao", plan.mode.label())
        .after("motivo_revisao", plan.reason.as_str())
        .after("niveis_copiados", plan.source.nodes.len())
        .after("servicos_copiados", plan.lines.len())
        .after("percentuais_cronograma", cells)
        .after("precos_alterados", updated)
        .before("total", plan.total_before.fixed_text(2).unwrap_or_default())
        .after("total", plan.total_after.fixed_text(2).unwrap_or_default());
    if let Some((_, label)) = &plan.edition {
        draft = draft
            .after("politica_atualizacao", PRICE_UPDATE_POLICY)
            .after("edicao_referencia", label.as_str());
    }
    protection::record(tx, tenant, actor.id, draft).await?;
    let how = match plan.mode {
        RevisionMode::Duplicate => "com os mesmos preços".to_owned(),
        RevisionMode::Update => format!("com {updated} preço(s) da edição de referência"),
    };
    Ok((
        format!(
            "Revisão {} criada a partir da revisão {}, {how}. Total {} (origem {}). A revisão {} continua como estava. A edição da nova revisão fica reservada para você por 5 minutos.",
            plan.sequence,
            r.sequence,
            money(plan.total_after),
            money(plan.total_before),
            r.sequence
        ),
        Some(new),
        Some(b.id),
    ))
}

// Atualização de preços.

struct PricePlan {
    basis: PriceBasis,
    factor: Factor,
    index: Option<(String, ExactDecimal, ExactDecimal, NaiveDate)>,
    reference: NaiveDate,
    reason: String,
    scope: PriceScope,
    lines: Vec<(StoredBudgetItem, PriceChange)>,
    accumulated: usize,
    all_count: usize,
    total_before: ExactDecimal,
    total_after: ExactDecimal,
    hash: String,
}

async fn price_plan(
    tx: &mut AuthTransaction,
    tenant: Uuid,
    r: &StoredBudgetRevision,
    sheet: &Sheet,
    change: &SheetChange,
) -> Result<PricePlan, AuthError> {
    let SheetChange::UpdatePrices {
        basis,
        factor,
        index_name,
        index_base,
        index_current,
        base_month,
        reference_month,
        reason,
        scope,
        item_ids,
        ..
    } = change
    else {
        return Err(refused());
    };
    let basis = PriceBasis::parse(basis)
        .ok_or_else(|| input("Escolha atualizar por fator informado ou por índice."))?;
    let scope = PriceScope::parse(scope)
        .ok_or_else(|| input("Escolha os serviços marcados ou todos os serviços da revisão."))?;
    let reference = month(reference_month, "a competência dos preços novos")?;
    let reason = text(reason, 10, 500, "o motivo da atualização")?;
    let (factor, index) = match basis {
        PriceBasis::Factor => (
            pricing::informed_factor(decimal_field(factor, "o fator")?).map_err(pricing_error)?,
            None,
        ),
        PriceBasis::Index => {
            let name = text(index_name, 2, 80, "o nome do índice")?;
            let base = decimal_field(index_base, "o índice da data-base")?;
            let current = decimal_field(index_current, "o índice da competência")?;
            let base_month = month(base_month, "o mês da data-base")?;
            if base_month > reference {
                return Err(input(
                    "A data-base do índice vem antes ou no mesmo mês da competência dos preços novos.",
                ));
            }
            let f = pricing::index_factor(base, current).map_err(pricing_error)?;
            (f, Some((name, base, current, base_month)))
        }
    };
    let chosen: Vec<&StoredBudgetItem> = match scope {
        PriceScope::All => sheet.items.iter().collect(),
        PriceScope::Selection => {
            if item_ids.is_empty() {
                return Err(input(
                    "Marque ao menos um serviço na planilha ou escolha todos os serviços da revisão.",
                ));
            }
            if item_ids.len() > rules::MAX_ITEMS {
                return Err(rule(BudgetError::TooManyItems));
            }
            let mut ids = BTreeSet::new();
            let mut out = vec![];
            for id in item_ids {
                let id = uuid(id)?;
                if !ids.insert(id) {
                    continue;
                }
                out.push(sheet.item(id).ok_or_else(|| {
                    input("Um dos serviços marcados não está mais na planilha. Atualize a tela.")
                })?);
            }
            out
        }
    };
    if chosen.is_empty() {
        return Err(input("A revisão não tem serviços para atualizar."));
    }
    let mut ordered = chosen;
    ordered.sort_by_key(|a| a.id);
    let ids: Vec<Uuid> = ordered.iter().map(|i| i.id).collect();
    let accumulated = tx
        .budget_items_already_updated(tenant, r.id, &ids)
        .await?
        .len();
    let mut canonical = format!(
        "prices|{}|{}|{}|{}|{}|{}|{}|{}",
        r.id,
        r.version,
        basis.as_str(),
        factor.value(),
        index
            .as_ref()
            .map(|(n, b, c, m)| format!("{n}:{b}:{c}:{m}"))
            .unwrap_or_default(),
        reference,
        scope.as_str(),
        reason
    );
    let mut lines = vec![];
    let mut changes = vec![];
    for i in ordered {
        let c =
            pricing::factor_change(quantity_of(i)?, price_of(i)?, factor).map_err(pricing_error)?;
        canonical.push_str(&format!(
            "|{}:{}:{}",
            i.id,
            c.price_before.value(),
            c.price_after.value()
        ));
        changes.push(c);
        lines.push((i.clone(), c));
    }
    let (before, after) = pricing::sum_changes(&changes).map_err(pricing_error)?;
    Ok(PricePlan {
        basis,
        factor,
        index,
        reference,
        reason,
        scope,
        lines,
        accumulated,
        all_count: sheet.items.len(),
        total_before: before.value(),
        total_after: after.value(),
        hash: hash_of(&canonical),
    })
}

fn price_preview(plan: &PricePlan) -> Result<ChangePreview, AuthError> {
    let mut rows = vec![];
    let mut affected = 0u32;
    for (i, c) in &plan.lines {
        if c.changed() {
            affected += 1;
        }
        rows.push(change_line(
            i,
            c,
            if c.changed() {
                ""
            } else {
                "Sem mudança no preço"
            },
        )?);
    }
    let total = u32::try_from(plan.lines.len()).unwrap_or(u32::MAX);
    let (lines, lines_omitted) = shown(rows);
    let difference = plan
        .total_after
        .checked_sub(plan.total_before)
        .map_err(|_| rule(BudgetError::Overflow))?;
    let mut summary = vec![match &plan.index {
        Some((name, base, current, base_month)) => format!(
            "Índice {name}: {} em {} e {} em {}; fator {}.",
            factor_text(*base),
            month_text(*base_month),
            factor_text(*current),
            month_text(plan.reference),
            factor_text(plan.factor.value())
        ),
        None => format!("Fator informado: {}.", factor_text(plan.factor.value())),
    }];
    summary.push(format!(
        "Competência dos preços novos: {}. Alcance: {}, {total} linha(s) atingida(s).",
        month_text(plan.reference),
        plan.scope.label().to_lowercase()
    ));
    summary.push(
        "Preço novo = preço atual × fator, arredondado a 6 casas; total da linha truncado a 2 casas."
            .into(),
    );
    let mut warnings = vec![];
    if plan.accumulated > 0 {
        warnings.push(format!(
            "{} serviço(s) já receberam atualização de preço nesta revisão; o novo fator se soma ao anterior.",
            plan.accumulated
        ));
    }
    Ok(ChangePreview {
        kind: "prices".into(),
        title: format!(
            "Prévia da atualização de preços ({})",
            plan.basis.label().to_lowercase()
        ),
        summary,
        lines,
        lines_omitted,
        affected,
        unchanged: total - affected,
        total_before: money(plan.total_before),
        total_after: money(plan.total_after),
        difference: money(difference),
        warnings,
        needs_all_confirmation: plan.scope == PriceScope::All,
        all_count: u32::try_from(plan.all_count).unwrap_or(u32::MAX),
        needs_accumulate_confirmation: plan.accumulated > 0,
        accumulated_count: u32::try_from(plan.accumulated).unwrap_or(u32::MAX),
        hash: plan.hash.clone(),
    })
}

/// Grava a atualização de preços: registro, linhas, planilha e operação desfazível.
#[allow(clippy::too_many_arguments)]
pub(super) async fn update_prices(
    tx: &mut AuthTransaction,
    actor: &Actor,
    tenant: Uuid,
    b: &StoredBudget,
    r: &StoredBudgetRevision,
    sheet: &Sheet,
    change: &SheetChange,
    before_total: ExactDecimal,
) -> Result<String, AuthError> {
    let SheetChange::UpdatePrices {
        confirm_all,
        confirm_accumulate,
        preview_hash,
        ..
    } = change
    else {
        return Err(refused());
    };
    let plan = price_plan(tx, tenant, r, sheet, change).await?;
    if plan.hash != preview_hash.trim() {
        return Err(preview_changed());
    }
    let count = plan.lines.len();
    if plan.scope == PriceScope::All && !confirm_all {
        return Err(conflict(
            "all_confirm_required",
            format!(
                "Aplicar a todos os {count} serviços da revisão exige confirmação própria. Marque a confirmação na prévia e confirme de novo. Nada foi gravado."
            ),
        ));
    }
    if plan.accumulated > 0 && !confirm_accumulate {
        return Err(conflict(
            "accumulate_confirm_required",
            format!(
                "{} serviço(s) já foram atualizados nesta revisão. Aplicar outro fator acumula os reajustes; marque a confirmação na prévia e confirme de novo. Nada foi gravado.",
                plan.accumulated
            ),
        ));
    }
    let lines: Vec<PriceLine> = plan
        .lines
        .iter()
        .map(|(i, c)| {
            Ok(PriceLine {
                item_id: i.id,
                quantity: i.quantity.clone(),
                price_before: c.price_before.value().to_string(),
                price_after: c.price_after.value().to_string(),
                total_before: c
                    .total_before
                    .value()
                    .fixed_text(2)
                    .map_err(|_| refused())?,
                total_after: c.total_after.value().fixed_text(2).map_err(|_| refused())?,
            })
        })
        .collect::<Result<_, AuthError>>()?;
    let op_id = Uuid::new_v4();
    let update_id = Uuid::new_v4();
    let factor = plan.factor.value().to_string();
    let index = plan
        .index
        .as_ref()
        .map(|(n, b, c, m)| (n.clone(), b.to_string(), c.to_string(), *m));
    let total_before = plan.total_before.fixed_text(2).map_err(|_| refused())?;
    let total_after = plan.total_after.fixed_text(2).map_err(|_| refused())?;
    let row = PriceUpdateRow {
        id: update_id,
        revision_id: r.id,
        operation_id: op_id,
        policy: PRICE_UPDATE_POLICY,
        basis: plan.basis.as_str(),
        factor: &factor,
        index_name: index.as_ref().map(|i| i.0.as_str()),
        index_base: index.as_ref().map(|i| i.1.as_str()),
        index_current: index.as_ref().map(|i| i.2.as_str()),
        base_month: index.as_ref().map(|i| i.3),
        reference_month: plan.reference,
        reason: &plan.reason,
        scope: plan.scope.as_str(),
        line_count: i32::try_from(count).map_err(|_| refused())?,
        total_before: &total_before,
        total_after: &total_after,
        accumulated: plan.accumulated > 0,
    };
    done(
        tx.budget_price_update_insert(tenant, &row, actor.id)
            .await?,
    )?;
    done(
        tx.budget_price_update_lines_insert(tenant, update_id, r.id, &lines)
            .await?,
    )?;
    done(tx.budget_items_reprice(tenant, r.id, &lines).await?)?;
    let inverse_items: Vec<Value> = plan.lines.iter().map(|(i, _)| item_state(i)).collect();
    let inverse = json!({"nodes": [], "items": inverse_items, "cells": []});
    let summary = format!(
        "Atualização de preços em {count} serviço(s), fator {}",
        factor_text(plan.factor.value())
    );
    let mut details: Vec<(&'static str, Value)> = vec![
        ("politica_atualizacao", json!(PRICE_UPDATE_POLICY)),
        ("base_atualizacao", json!(plan.basis.label())),
        ("fator", json!(factor)),
        ("competencia_precos", json!(month_text(plan.reference))),
        ("motivo_atualizacao", json!(plan.reason)),
        ("alcance", json!(plan.scope.label())),
        ("linhas_atingidas", json!(count)),
        ("total_linhas_antes", json!(total_before)),
        ("total_linhas_depois", json!(total_after)),
        ("acumulado", json!(plan.accumulated > 0)),
    ];
    if let Some((name, base, current, base_month)) = &plan.index {
        details.push((
            "indice",
            json!(format!(
                "{name}: {} em {} e {} em {}",
                factor_text(*base),
                month_text(*base_month),
                factor_text(*current),
                month_text(plan.reference)
            )),
        ));
    }
    let message = format!(
        "Preços atualizados em {count} serviço(s) com fator {}. Total dessas linhas: {} (antes {}). Para voltar, use Desfazer.",
        factor_text(plan.factor.value()),
        money(plan.total_after),
        money(plan.total_before)
    );
    finish_sheet(
        tx,
        actor,
        tenant,
        b,
        r,
        change,
        (op_id, "prices_update", &summary, inverse),
        before_total,
        details,
        message,
        None,
    )
    .await
}

// Prévias, antes da chave de operação: nada é gravado.

/// O comando pede só a prévia.
pub(super) fn is_preview(command: &BudgetCommand) -> bool {
    match command {
        BudgetCommand::CreateRevision { preview_hash, .. } => preview_hash.trim().is_empty(),
        BudgetCommand::Sheet {
            change: SheetChange::UpdatePrices { preview_hash, .. },
            ..
        } => preview_hash.trim().is_empty(),
        _ => false,
    }
}

/// Mesmas conferências da gravação; devolve a prévia.
pub(super) async fn preview(
    tx: &mut AuthTransaction,
    actor: &Actor,
    reach: &Reach,
    command: &BudgetCommand,
    checked: Checked,
) -> Result<ChangePreview, AuthError> {
    let b = checked.budget.ok_or_else(unavailable_budget)?;
    let r = checked.revision.ok_or_else(unavailable_budget)?;
    match command {
        BudgetCommand::CreateRevision { .. } => {
            let plan = copy_plan(tx, reach, &b, &r, command).await?;
            copy_preview(&r, &plan)
        }
        BudgetCommand::Sheet {
            lease_id,
            expected_version,
            change,
            ..
        } => {
            require_lease(tx, actor, reach.tenant, r.id, lease_id).await?;
            if r.version != *expected_version {
                return Err(version_conflict());
            }
            let sheet = Sheet::load(tx, reach.tenant, r.id).await?;
            let plan = price_plan(tx, reach.tenant, &r, &sheet, change).await?;
            price_preview(&plan)
        }
        _ => Err(refused()),
    }
}

// Leitura.

/// Origem, atualizações registradas e criação de nova revisão. O autor aparece por e-mail
/// só para o administrador com segundo fator e para a própria pessoa; os demais veem o
/// papel (decisão 0018, R12). Motivos e nome do índice, textos livres, só para quem edita
/// o orçamento e para o administrador (R13).
#[allow(clippy::too_many_arguments)]
pub(super) async fn revision_extras(
    tx: &mut AuthTransaction,
    actor: &Actor,
    reach: &Reach,
    b: &StoredBudget,
    r: &StoredBudgetRevision,
    edit: bool,
) -> Result<
    (
        Option<LineageView>,
        Vec<PriceUpdateView>,
        Option<NewRevisionView>,
    ),
    AuthError,
> {
    let tenant = reach.tenant;
    let full = edit || reach.administrator;
    let who = |id: Uuid, email: &str| super::manager_label(actor, reach, id, email);
    let free = |text: String| {
        if full || text.is_empty() {
            text
        } else {
            super::REASON_HIDDEN.to_owned()
        }
    };
    let lineage = match tx.budget_revision_lineage(tenant, r.id).await? {
        Some(l) if l.source_revision_id.is_some() => {
            let edition = match l.price_edition_id {
                Some(e) if reach.catalog || full => tx
                    .budget_edition_label(tenant, e)
                    .await?
                    .unwrap_or_default(),
                Some(_) => "Edição de catálogo de referência".into(),
                None => String::new(),
            };
            Some(LineageView {
                source_sequence: l.source_sequence.unwrap_or_default(),
                mode_label: l
                    .creation_mode
                    .as_deref()
                    .and_then(RevisionMode::parse)
                    .map(|m| m.label().to_owned())
                    .unwrap_or_default(),
                edition,
                reason: free(l.creation_reason.unwrap_or_default()),
                author: who(l.created_by, &l.author_email),
                created_at: local_time(l.created_at),
            })
        }
        _ => None,
    };
    let updates = tx
        .budget_price_updates(tenant, r.id)
        .await?
        .into_iter()
        .map(|u| PriceUpdateView {
            id: u.id.to_string(),
            created_at: local_time(u.created_at),
            author: who(u.actor_id, &u.author_email),
            basis_label: PriceBasis::parse(&u.basis)
                .map(|x| x.label().to_owned())
                .unwrap_or_default(),
            factor: factor_text(dec(&u.factor)),
            index: match (&u.index_name, &u.index_base, &u.index_current, u.base_month) {
                (Some(n), Some(b), Some(c), Some(m)) => format!(
                    "{}: {} em {} e {} em {}",
                    if full {
                        n.as_str()
                    } else {
                        "Índice informado"
                    },
                    factor_text(dec(b)),
                    month_text(m),
                    factor_text(dec(c)),
                    month_text(u.reference_month)
                ),
                _ => String::new(),
            },
            reference_month: month_text(u.reference_month),
            reason: free(u.reason),
            scope_label: PriceScope::parse(&u.scope)
                .map(|x| x.label().to_owned())
                .unwrap_or_default(),
            lines: u.line_count,
            total_before: money(dec(&u.total_before)),
            total_after: money(dec(&u.total_after)),
            accumulated: u.accumulated,
            undone: u.undone,
        })
        .collect();
    let new_revision = if edit {
        let revisions = tx.budget_revisions(tenant, b.id).await?;
        let siblings: Vec<&StoredBudgetRevision> = revisions
            .iter()
            .filter(|x| x.variation_id == r.variation_id)
            .collect();
        let open = siblings
            .iter()
            .find(|x| matches!(x.state.as_str(), "in_review" | "finalized") && !x.contract_linked);
        let next = siblings
            .iter()
            .map(|x| x.sequence)
            .max()
            .unwrap_or(0)
            .saturating_add(1);
        let editions = if reach.catalog {
            tx.budget_catalog_editions(tenant)
                .await?
                .into_iter()
                .map(|(id, label)| OptionView {
                    id: id.to_string(),
                    label,
                })
                .collect()
        } else {
            vec![]
        };
        // Revisão 025-fix, I-2: a origem da escolha ligada a contrato formalizado não volta
        // para conferência; a saída real é aprová-la e criar a nova a partir dela.
        let locked = match open {
            Some(o) if o.state == "finalized" => {
                tx.contract_base_locked(tenant, b.id, o.id).await?
            }
            _ => false,
        };
        Some(NewRevisionView {
            allowed: open.is_none(),
            blocked_reason: match open {
                Some(o) if locked => format!(
                    "A revisão {} desta variação está finalizada e é a origem da cotação da escolha que sustenta um contrato formalizado: ela não volta para conferência. Nova revisão só é criada depois que ela for aprovada por quem tem a alçada; então crie a nova a partir dela. Se ninguém puder aprová-la (alçada ou segregação), fale com o administrador: a saída depende de decisão pendente do responsável pelo produto.",
                    o.sequence
                ),
                Some(o) if o.id == r.id && o.state == "finalized" => format!(
                    "Esta revisão {} está finalizada, à espera de aprovação. Ela precisa ser aprovada, ou devolvida para ajuste por quem confere, antes de nova revisão; a devolução é recusada quando ela é a origem da escolha que sustenta contrato formalizado, e então só a aprovação libera a nova revisão.",
                    o.sequence
                ),
                Some(o) if o.id == r.id => format!(
                    "Esta revisão {} está em preparação. Altere-a diretamente; nova revisão só é criada quando nenhuma revisão da variação está em conferência.",
                    o.sequence
                ),
                Some(o) => format!(
                    "A revisão {} desta variação está em preparação. Continue nela; nova revisão só é criada quando nenhuma revisão da variação está em conferência nem finalizada.",
                    o.sequence
                ),
                None => String::new(),
            },
            next_sequence: next,
            source_version: r.version,
            editions,
        })
    } else {
        None
    };
    Ok((lineage, updates, new_revision))
}
