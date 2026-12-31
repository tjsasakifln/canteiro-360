//! #59. Busca, favoritos e relatórios sobre os registros que a pessoa consulta.
//! Tela, arquivo e reabertura leem o mesmo documento, com a permissão do momento.
use super::{
    access::Snapshot,
    authorized_requests::entity,
    finance::{
        may_read,
        page::{Economics, economics},
    },
    projects::{RecordAccess, operation_id, record_denied, repeated_conflict},
    work_quality::reads_quality,
    *,
};
use crate::measurement_book::{RenderError, ReportValue, render_report};
use canteiro_contracts::{
    finance::EconomicsPair, forms::format_decimal_pt_br, portal::ShareView,
    reliability::ReliabilityScope, reports::*,
};
use canteiro_domain::{
    CivilDate, EntityId,
    access::AccessAction,
    decimal::{Money, POLICY_ID},
    finance::{add, split, sub},
    maintenance::{OrderState, Priority, RequestKind, RequestState},
    portfolio::WorkInput,
    reports::*,
};
use canteiro_persistence::{
    Database,
    auth::{AuthStore, AuthStoreError},
    reports::{DeskOperation, ReportLimits, SavedWrite, StoredSaved},
};
use std::collections::{BTreeMap, BTreeSet};

pub const PAGE_ROWS: usize = 100;
const FOUND: usize = 50;

fn failure(e: impl std::fmt::Display) -> AuthError {
    invalid(e.to_string())
}
fn json<T: serde::Serialize>(value: &T) -> Result<String, AuthError> {
    serde_json::to_string(value).map_err(|_| AuthError::unavailable())
}
fn from_json<T: serde::de::DeserializeOwned>(value: &str) -> Result<T, AuthError> {
    serde_json::from_str(value).map_err(|_| AuthError::unavailable())
}
fn cents(value: Money) -> Result<Money, AuthError> {
    value
        .value()
        .fixed_text(2)
        .ok()
        .and_then(|v| v.parse().ok())
        .ok_or_else(AuthError::unavailable)
}
fn nothing() -> Money {
    super::access::zero()
}

/// Registros visíveis e, neles, os que abrem valores financeiros.
fn visible(a: &RecordAccess, now: OffsetDateTime) -> (Vec<Uuid>, Vec<Uuid>) {
    let view = a
        .snapshot
        .scopes
        .iter()
        .filter(|s| a.permits(s.id, AccessAction::View, now))
        .map(|s| s.id)
        .collect::<Vec<_>>();
    let finance = view
        .iter()
        .copied()
        .filter(|s| may_read(a, *s, now))
        .collect();
    (view, finance)
}

/// Regra única de linha: vale ao montar, ao reabrir e ao baixar.
fn row_allowed(
    a: &RecordAccess,
    kind: ReportKind,
    scopes: &[EntityId],
    allowed: &BTreeSet<Uuid>,
    now: OffsetDateTime,
) -> bool {
    scopes.iter().all(|s| allowed.contains(&s.as_uuid()))
        && (kind != ReportKind::Quality
            || matches!(scopes, [work, contract] if reads_quality(a, work.as_uuid(), contract.as_uuid(), now)))
}
/// O que a pessoa consulta em um tipo de relatório, no momento.
struct Reach {
    scopes: BTreeSet<Uuid>,
    /// Registros em que ela vê também os valores.
    values: BTreeSet<Uuid>,
}
async fn reach(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    kind: ReportKind,
    now: OffsetDateTime,
) -> Result<Reach, AuthError> {
    let (view, finance) = visible(a, now);
    let manages = |s: &Uuid, acts: &[AccessAction]| acts.iter().any(|act| a.permits(*s, *act, now));
    let mut values = finance.iter().copied().collect::<BTreeSet<_>>();
    let scopes = match kind {
        ReportKind::Receivables | ReportKind::Payables => finance,
        // Motivos internos e autores ficam com quem gere ou decide no registro.
        ReportKind::History => view
            .into_iter()
            .filter(|s| {
                finance.contains(s)
                    || manages(
                        s,
                        &[
                            AccessAction::ManagePortfolio,
                            AccessAction::ApproveChange,
                            AccessAction::TechnicalAccept,
                        ],
                    )
            })
            .collect(),
        // A mesma regra da página: vínculo no ativo ou gestão da carteira.
        ReportKind::Maintenance => {
            let linked = tx.maintenance_linked_works(a.tenant, a.actor.id).await?;
            values.clear();
            for work in &linked {
                if tx
                    .maintenance_roles(a.tenant, *work, a.actor.id)
                    .await?
                    .iter()
                    .any(|r| r == "coordinator" || r == "inspector")
                {
                    values.insert(*work);
                }
            }
            view.into_iter()
                .filter(|s| linked.contains(s) || manages(s, &[AccessAction::ManagePortfolio]))
                .collect()
        }
        _ => view,
    };
    Ok(Reach {
        scopes: scopes.into_iter().collect(),
        values,
    })
}

/// Colunas de valor que exigem mais que a consulta ao registro.
const fn guarded_values(kind: ReportKind) -> &'static [usize] {
    match kind {
        ReportKind::Contracts => &[5],
        ReportKind::Amendments => &[3],
        ReportKind::Services => &[7, 8],
        ReportKind::Maintenance => &[6, 7],
        _ => &[],
    }
}
fn priced(kind: ReportKind, row: &ReportRow) -> bool {
    guarded_values(kind)
        .iter()
        .any(|i| !matches!(&row.cells[*i], ReportCell::Text(v) if v.is_empty()))
}
fn reads_values(row: &ReportRow, reach: &Reach) -> bool {
    row.scopes
        .first()
        .is_some_and(|s| reach.values.contains(&s.as_uuid()))
}

/// O caderno abre com a consulta. A página definitiva exige papel na medição.
fn measurement_link(a: &RecordAccess, row: &mut ReportRow, now: OffsetDateTime) {
    let [contract, work] = row.scopes[..] else {
        return;
    };
    let acts = [
        AccessAction::ReviewMeasurement,
        AccessAction::ApproveMeasurement,
    ];
    if !acts.iter().any(|act| a.permits(work.as_uuid(), *act, now))
        && !a.permits(contract.as_uuid(), AccessAction::EditContractRecord, now)
    {
        row.link = row
            .link
            .replace("/privado/medicoes/definitiva", "/privado/caderno-medicao");
    }
}

/// Título de contrato com várias obras: só a parcela da obra escolhida.
fn title_part(
    board: &Economics,
    work: EntityId,
    mut row: ReportRow,
) -> Result<Option<ReportRow>, AuthError> {
    let title = row
        .link
        .rsplit_once("&titulo=")
        .and_then(|(_, id)| id.parse::<EntityId>().ok())
        .ok_or_else(AuthError::unavailable)?;
    let shares = board.title_shares(title)?;
    if !shares.iter().any(|(w, _)| *w == work) {
        return Ok(None);
    }
    let mut part = |i: usize| -> Result<Money, AuthError> {
        let ReportCell::Money(whole) = row.cells[i] else {
            return Err(AuthError::unavailable());
        };
        let own = split(whole, &shares)
            .map_err(failure)?
            .into_iter()
            .find(|(w, _)| *w == work)
            .map_or_else(nothing, |(_, v)| v);
        let own = cents(own)?;
        row.cells[i] = ReportCell::Money(own);
        Ok(own)
    };
    part(4)?;
    let (net, settled) = (part(5)?, part(6)?);
    row.cells[7] = ReportCell::Money(cents(sub(net, settled).map_err(failure)?)?);
    Ok(Some(row))
}

/// O quadro econômico já soma cada contrato uma vez por obra.
fn figures(kind: ReportKind, f: &EconomicsPair) -> Vec<Money> {
    let mut out = vec![f.cost.committed, f.cost.measured, f.cost.settled];
    if kind == ReportKind::Portfolio {
        out.push(f.final_forecast);
    }
    out.extend([f.revenue.committed, f.revenue.measured, f.revenue.settled]);
    out
}

struct Place {
    status: String,
    input: WorkInput,
}
fn place_name(l: &canteiro_domain::portfolio::LocalityAllocation) -> String {
    format!("{}/{}", l.municipality, l.uf)
}

async fn economic_rows(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    filter: &ReportFilter,
    now: OffsetDateTime,
    board: Economics,
) -> Result<(Vec<ReportRow>, usize), AuthError> {
    let places = tx
        .portfolio_list(a.tenant)
        .await?
        .into_iter()
        .map(|w| {
            let input: WorkInput = from_json(&w.data)?;
            Ok((
                w.id,
                Place {
                    status: input.status.label().to_owned(),
                    input,
                },
            ))
        })
        .collect::<Result<BTreeMap<_, _>, AuthError>>()?;
    let wanted = filter.municipality.as_deref().map(|m| folded(m.trim()));
    let text = |v: String| ReportCell::Text(v);
    let mut rows = Vec::new();
    let mut towns = BTreeMap::<String, (String, Vec<EntityId>, Vec<Money>)>::new();
    let mut works = 0;
    for work in board.works {
        if filter.work.is_some_and(|w| w != work.work) {
            continue;
        }
        let place = places.get(&work.work.as_uuid());
        let localities = place.map_or(&[][..], |p| &p.input.localities[..]);
        if let Some(w) = &wanted
            && !localities.iter().any(|l| folded(&place_name(l)) == *w)
        {
            continue;
        }
        works += 1;
        let values = figures(filter.kind, &work.figures);
        if filter.kind == ReportKind::Portfolio {
            let names = localities
                .iter()
                .map(|l| {
                    format!(
                        "{} ({}%)",
                        place_name(l),
                        format_decimal_pt_br(&l.percentage.to_string())
                    )
                })
                .collect::<Vec<_>>()
                .join(", ");
            let mut cells = vec![
                text(work.name),
                text(names),
                text(place.map_or_else(|| "Sem cadastro".into(), |p| p.status.clone())),
            ];
            for v in values {
                cells.push(ReportCell::Money(cents(v)?));
            }
            rows.push(ReportRow {
                scopes: vec![work.work],
                cells,
                link: finance_link(a, work.work, now),
            });
            continue;
        }
        // Obra sem cadastro continua na soma, em linha própria.
        let shares = if localities.is_empty() {
            vec![("Sem município informado".to_owned(), values)]
        } else {
            let mut shares = localities
                .iter()
                .map(|l| (place_name(l), vec![]))
                .collect::<Vec<_>>();
            for v in values {
                for (slot, part) in shares
                    .iter_mut()
                    .zip(by_locality(cents(v)?, localities).map_err(failure)?)
                {
                    slot.1.push(part);
                }
            }
            shares
        };
        for (name, values) in shares {
            if wanted.as_ref().is_some_and(|w| folded(&name) != *w) {
                continue;
            }
            if wanted.is_some() {
                // Com o município escolhido, cada obra mostra só a parcela dele.
                let mut cells = vec![text(name), text(work.name.clone())];
                for v in values {
                    cells.push(ReportCell::Money(cents(v)?));
                }
                rows.push(ReportRow {
                    scopes: vec![work.work],
                    cells,
                    link: finance_link(a, work.work, now),
                });
                continue;
            }
            let slot = towns
                .entry(folded(&name))
                .or_insert_with(|| (name, vec![], vec![nothing(); values.len()]));
            slot.1.push(work.work);
            for (sum, v) in slot.2.iter_mut().zip(values) {
                *sum = add(*sum, v).map_err(failure)?;
            }
        }
    }
    for (name, scopes, values) in towns.into_values() {
        let link = format!(
            "/privado/relatorios?tipo=municipality&municipio={}",
            encoded(&name)
        );
        let mut cells = vec![text(name), ReportCell::Number(scopes.len().to_string())];
        for v in values {
            cells.push(ReportCell::Money(cents(v)?));
        }
        rows.push(ReportRow {
            scopes,
            cells,
            link,
        });
    }
    Ok((rows, works))
}

fn encoded(value: &str) -> String {
    use std::fmt::Write;
    value.bytes().fold(String::new(), |mut out, b| {
        if b.is_ascii_alphanumeric() || b"-_.".contains(&b) {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
        out
    })
}

/// O registro da obra só abre no financeiro com papel nela. Sem isso, o quadro
/// geral mostra a mesma obra, vista pelo contrato.
fn finance_link(a: &RecordAccess, work: EntityId, now: OffsetDateTime) -> String {
    if may_read(a, work.as_uuid(), now) {
        format!("/privado/financeiro?registro={work}")
    } else {
        "/privado/financeiro".to_owned()
    }
}

/// Divergências de valor, visíveis só para quem já consulta esses valores.
fn value_checks(
    board: Economics,
    a: &RecordAccess,
    work: Option<EntityId>,
    now: OffsetDateTime,
) -> Result<Vec<ReportRow>, AuthError> {
    let mut rows = Vec::new();
    for w in board.works {
        if work.is_some_and(|id| id != w.work) {
            continue;
        }
        let f = &w.figures;
        for (over, base, title, detail) in [
            (
                f.cost.measured,
                f.cost.committed,
                "Custo medido e comprometido",
                "O custo medido passa do comprometido",
            ),
            (
                f.revenue.measured,
                f.revenue.committed,
                "Receita medida e contratada",
                "A receita medida passa da contratada",
            ),
        ] {
            let bad = over.value() > base.value();
            let state = if bad {
                Consistency::Inconsistent
            } else {
                Consistency::Correct
            };
            rows.push(ReportRow {
                scopes: vec![w.work],
                cells: vec![
                    ReportCell::Text(state.key().into()),
                    ReportCell::Text(w.name.clone()),
                    ReportCell::Text(title.into()),
                    ReportCell::Text(if bad { detail } else { "Registrado" }.into()),
                ],
                link: finance_link(a, w.work, now),
            });
        }
        if w.estimate_version == 0 {
            rows.push(ReportRow {
                scopes: vec![w.work],
                cells: vec![
                    ReportCell::Text(Consistency::Optional.key().into()),
                    ReportCell::Text(w.name.clone()),
                    ReportCell::Text("Estimativa a contratar".into()),
                    ReportCell::Text(
                        "Sem estimativa, o custo final previsto considera só o comprometido".into(),
                    ),
                ],
                link: finance_link(a, w.work, now),
            });
        }
    }
    Ok(rows)
}

fn relabel(kind: ReportKind, cells: &mut [ReportCell]) {
    let key = |cells: &[ReportCell], i: usize| match cells.get(i) {
        Some(ReportCell::Text(v)) => v.clone(),
        _ => String::new(),
    };
    match kind {
        ReportKind::Consistency => {
            let k = key(cells, 0);
            if let Some(v) = Consistency::parse(&k) {
                cells[0] = ReportCell::Text(v.label().into());
            }
        }
        ReportKind::Maintenance => {
            let (a, b, c) = (key(cells, 2), key(cells, 3), key(cells, 4));
            if let Some(v) = RequestKind::parse(&a) {
                cells[2] = ReportCell::Text(v.label().into());
            }
            if let Some(v) = Priority::parse(&b) {
                cells[3] = ReportCell::Text(v.label().into());
            }
            if let Some(v) = OrderState::parse(&c)
                .map(OrderState::label)
                .or_else(|| RequestState::parse(&c).map(RequestState::label))
            {
                cells[4] = ReportCell::Text(v.into());
            }
        }
        _ => {}
    }
}

fn totals(kind: ReportKind, rows: &[ReportRow]) -> Result<Vec<(String, ReportCell)>, AuthError> {
    let mut sums = BTreeMap::<(usize, String), Money>::new();
    for row in rows {
        let nature = match kind.nature().map(|i| &row.cells[i]) {
            Some(ReportCell::Text(n)) => n.clone(),
            _ => String::new(),
        };
        for i in kind.summed() {
            if let ReportCell::Money(v) = &row.cells[*i] {
                let slot = sums.entry((*i, nature.clone())).or_insert_with(nothing);
                *slot = add(*slot, *v).map_err(failure)?;
            }
        }
    }
    sums.into_iter()
        .map(|((i, nature), sum)| {
            let name = kind.columns()[i];
            let label = if nature.is_empty() {
                name.to_owned()
            } else {
                format!("{name} · {nature}")
            };
            Ok((label, ReportCell::Money(cents(sum)?)))
        })
        .collect()
}

/// Monta o relatório com os registros visíveis agora.
async fn build(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    filter: &ReportFilter,
    now: OffsetDateTime,
) -> Result<ReportDocument, AuthError> {
    let kind = filter.kind;
    let reach = reach(tx, a, kind, now).await?;
    let set = &reach.scopes;
    let titles = matches!(kind, ReportKind::Receivables | ReportKind::Payables);
    let mut board = if matches!(
        kind,
        ReportKind::Portfolio | ReportKind::Municipality | ReportKind::Consistency
    ) || (titles && filter.work.is_some())
    {
        Some(economics(tx, a, now).await?)
    } else {
        None
    };
    let basis = board
        .as_ref()
        .map(|b| b.scopes.iter().map(|s| s.id).collect())
        .unwrap_or_default();
    if let Some(work) = filter.work
        && !a.permits(work.as_uuid(), AccessAction::View, now)
    {
        return Err(record_denied());
    }
    let mut works = None;
    let mut rows = if matches!(kind, ReportKind::Portfolio | ReportKind::Municipality) {
        let board = board.take().ok_or_else(AuthError::unavailable)?;
        let (rows, n) = economic_rows(tx, a, filter, now, board).await?;
        works = Some(n);
        rows
    } else {
        let scopes = set.iter().copied().collect::<Vec<_>>();
        let stored = tx
            .report_rows(
                kind,
                &ReportLimits {
                    tenant: a.tenant,
                    scopes: &scopes,
                    from: filter.from.map(CivilDate::as_naive_date),
                    to: filter.to.map(CivilDate::as_naive_date),
                    work: filter.work.filter(|_| !titles).map(EntityId::as_uuid),
                },
            )
            .await?;
        if stored.len() > REPORT_ROWS {
            return Err(invalid(
                "O relatório passa de 20 mil linhas. Escolha uma obra ou um período menor.",
            ));
        }
        stored
            .into_iter()
            .map(|r| {
                Ok(ReportRow {
                    scopes: r.scopes.into_iter().map(entity).collect::<Result<_, _>>()?,
                    cells: from_json(&r.cells)?,
                    link: r.link,
                })
            })
            .collect::<Result<Vec<_>, AuthError>>()?
    };
    if let (true, Some(work), Some(board)) = (titles, filter.work, &board) {
        rows = rows
            .into_iter()
            .filter_map(|row| title_part(board, work, row).transpose())
            .collect::<Result<_, _>>()?;
    }
    if kind == ReportKind::Consistency {
        let board = board.take().ok_or_else(AuthError::unavailable)?;
        rows.extend(value_checks(board, a, filter.work, now)?);
        let rank = |r: &ReportRow| match r.cells.first() {
            Some(ReportCell::Text(k)) => Consistency::parse(k),
            _ => None,
        };
        rows.sort_by_key(rank);
    }
    rows.retain(|r| row_allowed(a, kind, &r.scopes, set, now));
    for row in &mut rows {
        relabel(kind, &mut row.cells);
        if kind == ReportKind::Measurements {
            measurement_link(a, row, now);
        }
        if !reads_values(row, &reach) {
            for i in guarded_values(kind) {
                row.cells[*i] = ReportCell::Text(String::new());
            }
        }
    }
    let mut sums = vec![(
        "Linhas".to_owned(),
        ReportCell::Number(rows.len().to_string()),
    )];
    if let Some(n) = works {
        sums.push(("Obras".into(), ReportCell::Number(n.to_string())));
    }
    if kind == ReportKind::Consistency {
        for state in Consistency::ALL {
            let n = rows
                .iter()
                .filter(|r| r.cells.first() == Some(&ReportCell::Text(state.label().into())))
                .count();
            sums.push((state.label().into(), ReportCell::Number(n.to_string())));
        }
    }
    sums.extend(totals(kind, &rows)?);
    Ok(ReportDocument {
        organization: a.organization_name.clone(),
        filter: filter.clone(),
        work: filter.work.and_then(|w| {
            a.snapshot
                .scopes
                .iter()
                .find(|s| s.id == w.as_uuid())
                .map(|s| s.name.clone())
        }),
        cut_at: now.to_rfc3339(),
        version: REPORT_VERSION,
        calculation_policy: POLICY_ID.to_owned(),
        basis,
        rows,
        totals: sums,
    })
}

fn day_text(day: CivilDate) -> String {
    let d = day.as_naive_date();
    format!("{:02}/{:02}/{}", d.day(), u8::from(d.month()), d.year())
}
fn shown(cell: &ReportCell) -> String {
    match cell {
        ReportCell::Text(v) => v.clone(),
        ReportCell::Number(v) => format_decimal_pt_br(v),
        ReportCell::Money(v) => {
            format_decimal_pt_br(&v.value().fixed_text(2).unwrap_or_else(|_| v.to_string()))
        }
        ReportCell::Date(v) => day_text(*v),
    }
}
/// Hora de Brasília, igual à da tela.
fn instant_text(value: &str) -> String {
    parse_utc_rfc3339(value).map_or_else(
        || value.to_owned(),
        |t| {
            let t = t - time::Duration::hours(3);
            format!(
                "{:02}/{:02}/{} {:02}:{:02}",
                t.day(),
                u8::from(t.month()),
                t.year(),
                t.hour(),
                t.minute()
            )
        },
    )
}

fn cover(d: &ReportDocument) -> Vec<(String, String)> {
    let mut out = vec![
        ("Empresa".into(), d.organization.clone()),
        ("Relatório".into(), d.filter.kind.label().to_owned()),
        ("Data de corte".into(), instant_text(&d.cut_at)),
    ];
    if let Some(work) = &d.work {
        out.push(("Obra".into(), work.clone()));
    }
    if let Some(m) = &d.filter.municipality {
        out.push(("Município".into(), m.clone()));
    }
    if let Some(day) = d.filter.from {
        out.push(("De".into(), day_text(day)));
    }
    if let Some(day) = d.filter.to {
        out.push(("Até".into(), day_text(day)));
    }
    out.push(("Origem dos valores".into(), d.filter.kind.policy().into()));
    out.push(("Versão do relatório".into(), d.version.to_string()));
    out.push(("Política de cálculo".into(), d.calculation_policy.clone()));
    out.extend(d.totals.iter().map(|(name, v)| (name.clone(), shown(v))));
    out
}

pub(super) fn files(d: &ReportDocument) -> Result<(Vec<u8>, Vec<u8>), RenderError> {
    let footer = format!(
        "{} · corte {}",
        d.filter.kind.label(),
        instant_text(&d.cut_at)
    );
    let rows = d
        .rows
        .iter()
        .map(|r| {
            r.cells
                .iter()
                .map(|c| match c {
                    // Caractere de controle em texto antigo não invalida o arquivo.
                    ReportCell::Text(v) => ReportValue::Text(
                        v.chars()
                            .map(|c| if c.is_control() && c != '\n' { ' ' } else { c })
                            .collect(),
                    ),
                    ReportCell::Number(v) => ReportValue::Number(v.clone()),
                    ReportCell::Money(v) => ReportValue::Money(*v),
                    ReportCell::Date(_) => ReportValue::Text(shown(c)),
                })
                .collect()
        })
        .collect();
    render_report(
        d.filter.kind.label(),
        &footer,
        cover(d),
        d.filter.kind.columns(),
        rows,
    )
}

/// Texto que começa como fórmula é aberto como texto na planilha.
fn csv_field(cell: &ReportCell) -> String {
    let mut value = shown(cell);
    if matches!(cell, ReportCell::Text(_)) && value.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        value.insert(0, '\'');
    }
    format!("\"{}\"", value.replace('"', "\"\""))
}
pub(super) fn csv(d: &ReportDocument) -> Vec<u8> {
    let quoted = |v: &str| csv_field(&ReportCell::Text(v.to_owned()));
    let mut out = String::from("\u{feff}");
    let mut line = |cells: Vec<String>| {
        out.push_str(&cells.join(";"));
        out.push_str("\r\n");
    };
    line(d.filter.kind.columns().iter().map(|c| quoted(c)).collect());
    for row in &d.rows {
        line(row.cells.iter().map(csv_field).collect());
    }
    line(vec![]);
    for (name, value) in cover(d) {
        line(vec![quoted(&name), quoted(&value)]);
    }
    out.into_bytes()
}

fn saved_views(
    rows: Vec<StoredSaved>,
    a: &RecordAccess,
    filters: bool,
    now: OffsetDateTime,
) -> Result<Vec<SavedView>, AuthError> {
    rows.into_iter()
        .filter(|r| (r.kind == "filter") == filters)
        .map(|r| {
            // O nome vem do registro e exige acesso agora. Sem acesso, nada é dito.
            let scope = match r.scope_id {
                Some(id) => {
                    let found = a
                        .snapshot
                        .scopes
                        .iter()
                        .find(|s| s.id == id && a.permits(id, AccessAction::View, now));
                    if found.is_none() {
                        return Ok(SavedView {
                            id: entity(r.id)?,
                            entry: None,
                        });
                    }
                    found
                }
                None => None,
            };
            let entry = match r.kind.as_str() {
                "record" => scope
                    .map(|s| record_entry(s.id, &s.kind, &s.name))
                    .map(|f| (format!("{} · {}", f.kind, f.label), f.link)),
                "task" => r
                    .task
                    .as_deref()
                    .and_then(task)
                    .map(|t| (t.label.to_owned(), t.path.to_owned())),
                _ => match (r.name, r.filter) {
                    (Some(name), Some(f)) => Some((name, report_link(&from_json(&f)?))),
                    _ => None,
                },
            };
            Ok(SavedView {
                id: entity(r.id)?,
                entry,
            })
        })
        .collect()
}

fn report_link(f: &ReportFilter) -> String {
    let mut out = format!("/privado/relatorios?tipo={}", f.kind.key());
    if let Some(v) = f.work {
        out.push_str(&format!("&obra={v}"));
    }
    if let Some(v) = &f.municipality {
        out.push_str(&format!("&municipio={}", encoded(v)));
    }
    if let Some(v) = f.from {
        out.push_str(&format!("&de={v}"));
    }
    if let Some(v) = f.to {
        out.push_str(&format!("&ate={v}"));
    }
    out
}

fn record_entry(id: Uuid, kind: &str, name: &str) -> Found {
    let (label, link) = match kind {
        "project" => ("Projeto", format!("/projetos?project={id}")),
        "contract" => ("Contrato", format!("/privado/inicio?contrato={id}")),
        "work" => (
            "Obra",
            format!("/privado/relatorios?tipo=consistency&obra={id}"),
        ),
        "budget" => ("Orçamento", "/orcamentos".to_owned()),
        _ => ("Registro", "/carteira".to_owned()),
    };
    Found {
        kind: label.into(),
        label: name.to_owned(),
        detail: String::new(),
        link,
        scope: EntityId::from_uuid(id).ok(),
    }
}

impl AuthService {
    pub async fn finder_page(
        &self,
        token: &str,
        context: Option<&ReliabilityScope>,
        query: &str,
    ) -> Result<FinderPage, AuthError> {
        self.limit("finder", token, 120, 60).await?;
        let (mut tx, access) = self.record_access(token, context).await?;
        let mut page = FinderPage {
            csrf: self.csrf(token),
            query: query.trim().chars().take(200).collect(),
            ..FinderPage::default()
        };
        page.tasks = find_tasks(&page.query)
            .into_iter()
            .map(|t| (t.key.into(), t.label.into(), t.path.into()))
            .collect();
        let Some(a) = access else {
            tx.commit().await?;
            return Ok(page);
        };
        page.context = Some(a.context.clone());
        page.organization.clone_from(&a.organization_name);
        let now = tx.now().await?;
        let (view, finance) = visible(&a, now);
        let wanted = words(&page.query);
        if !wanted.is_empty() {
            page.records = a
                .snapshot
                .scopes
                .iter()
                .filter(|s| view.contains(&s.id))
                .filter(|s| {
                    let name = folded(&s.name);
                    wanted.iter().all(|w| name.contains(w.as_str()))
                })
                .map(|s| record_entry(s.id, &s.kind, &s.name))
                .collect();
            for row in tx.portal_for_recipient(a.tenant, a.actor.id).await? {
                let item: ShareView = from_json(&row)?;
                let text = folded(&item.title);
                if wanted.iter().all(|w| text.contains(w.as_str())) {
                    page.records.push(Found {
                        kind: "Item recebido".into(),
                        label: item.title,
                        detail: item.purpose.label().into(),
                        link: format!("/privado/portal?item={}", item.id),
                        scope: None,
                    });
                }
            }
            page.records.extend(
                tx.find_details(a.tenant, &view, &finance, &wanted, FOUND as i64 + 1)
                    .await?
                    .into_iter()
                    .map(|f| Found {
                        kind: f.kind,
                        label: f.label,
                        detail: f.detail,
                        link: f.link,
                        scope: None,
                    }),
            );
            page.truncated = page.records.len() > FOUND;
            page.records.truncate(FOUND);
        }
        page.saved = saved_views(tx.saved_items(a.tenant).await?, &a, false, now)?;
        tx.commit().await?;
        Ok(page)
    }

    /// Sem pedido, mostra a posição de agora. Com pedido, reabre o arquivo pronto.
    pub async fn report_page(
        &self,
        token: &str,
        context: Option<&ReliabilityScope>,
        filter: ReportFilter,
        request: Option<EntityId>,
        number: usize,
    ) -> Result<ReportPage, AuthError> {
        self.limit("report-page", token, 60, 60).await?;
        filter.validate().map_err(failure)?;
        let (mut tx, access) = self.record_access(token, context).await?;
        let mut page = ReportPage {
            context: None,
            csrf: self.csrf(token),
            organization: String::new(),
            works: vec![],
            filter,
            request,
            document: None,
            total_rows: 0,
            page: 1,
            pages: 1,
            requests: vec![],
            saved: vec![],
        };
        let Some(a) = access else {
            if request.is_some() {
                return Err(record_denied());
            }
            tx.commit().await?;
            return Ok(page);
        };
        page.context = Some(a.context.clone());
        page.organization.clone_from(&a.organization_name);
        let now = tx.now().await?;
        page.works = a
            .snapshot
            .scopes
            .iter()
            .filter(|s| s.kind == "work" && a.permits(s.id, AccessAction::View, now))
            .map(|s| Ok((entity(s.id)?, s.name.clone())))
            .collect::<Result<_, AuthError>>()?;
        page.requests = tx
            .report_requests(a.tenant)
            .await?
            .into_iter()
            .map(|r| {
                Ok(ReportRequestView {
                    id: entity(r.id)?,
                    filter: from_json(&r.filter)?,
                    stage: match (r.finished, &r.reason) {
                        (false, _) => ReportStage::Queued,
                        (true, None) => ReportStage::Ready,
                        (true, Some(_)) => ReportStage::Failed,
                    },
                    message: r.reason.as_deref().map(|r| {
                        match r {
                            "access" => "Seu acesso mudou antes da geração. Peça de novo.",
                            "limit" => "O relatório passou do tamanho permitido. Use uma obra ou um período menor.",
                            _ => "A geração não terminou. Peça de novo.",
                        }
                        .to_owned()
                    }),
                    requested_at: r.recorded_at.to_rfc3339(),
                })
            })
            .collect::<Result<_, AuthError>>()?;
        page.saved = saved_views(tx.saved_items(a.tenant).await?, &a, true, now)?;
        let mut document = match request {
            Some(id) => stored(&mut tx, &a, id, now).await?,
            None => build(&mut tx, &a, &page.filter, now).await?,
        };
        page.filter = document.filter.clone();
        page.total_rows = document.rows.len();
        page.pages = page.total_rows.div_ceil(PAGE_ROWS).max(1);
        page.page = number.clamp(1, page.pages);
        document.rows = document
            .rows
            .into_iter()
            .skip((page.page - 1) * PAGE_ROWS)
            .take(PAGE_ROWS)
            .collect();
        page.document = Some(document);
        tx.commit().await?;
        Ok(page)
    }

    pub async fn desk_execute(
        &self,
        token: &str,
        command: DeskCommand,
    ) -> Result<DeskReceipt, AuthError> {
        self.limit("desk", token, 30, 60).await?;
        let operation = operation_id(&command.operation_key)?;
        let fingerprint = crypto::hash("desk-v1", &json(&command)?);
        let (mut tx, a) = self.record_access(token, Some(&command.context)).await?;
        let a = a.ok_or_else(record_denied)?;
        if let Some((print, id)) = tx.desk_operation(a.tenant, operation).await? {
            if print != fingerprint {
                return Err(repeated_conflict());
            }
            tx.commit().await?;
            return Ok(DeskReceipt {
                id: entity(id)?,
                repeated: true,
            });
        }
        let now = tx.now().await?;
        let o = DeskOperation {
            tenant: a.tenant,
            actor: a.actor.id,
            operation,
            fingerprint: &fingerprint,
        };
        let id = Uuid::new_v4();
        let sees = |scope: EntityId| {
            if a.permits(scope.as_uuid(), AccessAction::View, now) {
                Ok(Some(scope.as_uuid()))
            } else {
                Err(record_denied())
            }
        };
        let mut save = SavedWrite {
            id,
            kind: "record",
            scope: None,
            task: None,
            name: None,
            filter: None,
        };
        let text;
        let id = match &command.change {
            DeskChange::Generate { filter } => {
                filter.validate().map_err(failure)?;
                filter.work.map(sees).transpose()?;
                let waiting = tx
                    .report_requests(a.tenant)
                    .await?
                    .iter()
                    .filter(|r| !r.finished)
                    .count();
                if waiting >= 5 {
                    return Err(invalid(
                        "Você já tem cinco relatórios em geração. Aguarde um deles terminar.",
                    ));
                }
                tx.report_request_insert(id, filter.kind.key(), &json(filter)?, &o)
                    .await?;
                tx.org_audit(
                    a.tenant,
                    a.actor.id,
                    "relatorio_pedido",
                    Some(id),
                    filter.kind.label(),
                )
                .await?;
                id
            }
            DeskChange::Remove { item } => {
                if !tx
                    .saved_items(a.tenant)
                    .await?
                    .iter()
                    .any(|s| s.id == item.as_uuid())
                {
                    return Err(invalid("Este item já foi removido."));
                }
                tx.saved_remove(item.as_uuid(), &o).await?;
                item.as_uuid()
            }
            change => {
                match change {
                    DeskChange::SaveFilter { name, filter } => {
                        filter.validate().map_err(failure)?;
                        let name = name.trim();
                        if !(2..=120).contains(&name.chars().count()) {
                            return Err(failure(ReportError::Name));
                        }
                        text = json(filter)?;
                        save.scope = filter.work.map(sees).transpose()?.flatten();
                        (save.kind, save.name, save.filter) =
                            ("filter", Some(name), Some(text.as_str()));
                    }
                    DeskChange::SaveTask { task: key } => {
                        let t =
                            task(key).ok_or_else(|| invalid("Selecione uma tarefa do menu."))?;
                        (save.kind, save.task) = ("task", Some(t.key));
                    }
                    DeskChange::SaveRecord { scope } => save.scope = sees(*scope)?,
                    DeskChange::Generate { .. } | DeskChange::Remove { .. } => {
                        return Err(AuthError::unavailable());
                    }
                }
                let items = tx.saved_items(a.tenant).await?;
                let same = items.iter().find(|s| {
                    s.kind == save.kind
                        && s.kind != "filter"
                        && s.scope_id == save.scope
                        && s.task.as_deref() == save.task
                });
                if let Some(same) = same {
                    same.id
                } else if items.len() >= 200 {
                    return Err(invalid("Remova um favorito antes de guardar outro."));
                } else {
                    tx.saved_insert(&save, &o).await?;
                    id
                }
            }
        };
        self.locked(&mut tx, token).await?;
        tx.commit().await?;
        Ok(DeskReceipt {
            id: entity(id)?,
            repeated: false,
        })
    }

    pub async fn report_download(
        &self,
        token: &str,
        request: EntityId,
        format: ReportFormat,
    ) -> Result<Vec<u8>, AuthError> {
        self.limit("report-file", token, 30, 60).await?;
        let (mut tx, a) = self.record_access(token, None).await?;
        let a = a.ok_or_else(record_denied)?;
        let now = tx.now().await?;
        let document = stored(&mut tx, &a, request, now).await?;
        let bytes = match format {
            ReportFormat::Csv => csv(&document),
            other => tx
                .report_file(a.tenant, request.as_uuid(), other == ReportFormat::Pdf)
                .await?
                .ok_or_else(record_denied)?,
        };
        self.locked(&mut tx, token).await?;
        tx.org_audit(
            a.tenant,
            a.actor.id,
            "relatorio_exportado",
            Some(request.as_uuid()),
            document.filter.kind.label(),
        )
        .await?;
        tx.commit().await?;
        Ok(bytes)
    }
}

/// Um arquivo pronto deixa de abrir quando qualquer registro dele sai do acesso.
async fn stored(
    tx: &mut AuthTransaction,
    a: &RecordAccess,
    id: EntityId,
    now: OffsetDateTime,
) -> Result<ReportDocument, AuthError> {
    let document: ReportDocument = from_json(
        &tx.report_document(a.tenant, id.as_uuid())
            .await?
            .ok_or_else(record_denied)?,
    )?;
    let kind = document.filter.kind;
    let reach = reach(tx, a, kind, now).await?;
    let (_, finance) = visible(a, now);
    let named =
        |id: Option<EntityId>| id.is_none_or(|id| a.permits(id.as_uuid(), AccessAction::View, now));
    let economic = matches!(kind, ReportKind::Portfolio | ReportKind::Municipality);
    // O valor soma vários registros. Sem um deles, o arquivo não abre.
    let still = named(document.filter.work)
        && document
            .basis
            .iter()
            .all(|s| finance.contains(&s.as_uuid()))
        && !(economic && document.basis.is_empty() && !document.rows.is_empty())
        && document.rows.iter().all(|r| {
            row_allowed(a, kind, &r.scopes, &reach.scopes, now)
                && (!priced(kind, r) || reads_values(r, &reach))
        });
    if still {
        Ok(document)
    } else {
        Err(AuthError::new(
            AuthErrorKind::Forbidden,
            "report_access_changed",
            "Seu acesso mudou desde este relatório. Gere um novo com os registros que você consulta hoje.",
        ))
    }
}

#[derive(Debug, thiserror::Error)]
#[error("Não foi possível consultar a fila de relatórios.")]
pub struct ReportWorkerError(#[from] AuthStoreError);

/// Lê com a permissão de quem pediu, no momento da geração.
async fn source(
    database: &Database,
    lease: &canteiro_persistence::reports::ReportLease,
) -> Result<Result<ReportDocument, &'static str>, AuthError> {
    let mut tx = AuthStore::new(database.clone()).begin().await?;
    tx.org_set_actor(lease.task_actor).await?;
    tx.org_set_tenant(lease.task_tenant).await?;
    let actor = Actor {
        id: lease.task_actor,
        email: String::new(),
        session: Uuid::nil(),
        mfa: false,
    };
    let (org, member) = match authorize(&mut tx, &actor, lease.task_tenant).await {
        Ok(v) => v,
        Err(e) if e.kind() == AuthErrorKind::Forbidden => return Ok(Err("access")),
        Err(e) => return Err(e),
    };
    let snapshot = Snapshot::load_permissions(&mut tx, lease.task_tenant).await?;
    let a = RecordAccess {
        tenant: lease.task_tenant,
        actor,
        snapshot,
        context: ReliabilityScope {
            organization_id: lease.task_tenant.to_string(),
            context_version: 0,
        },
        organization_name: org.name,
        administrator: member.role == "administrator",
        member_until: member.valid_until,
    };
    let filter: ReportFilter = from_json(
        &tx.report_filter(a.tenant, lease.task_id)
            .await?
            .ok_or_else(AuthError::unavailable)?,
    )?;
    let now = tx.now().await?;
    let document = match build(&mut tx, &a, &filter, now).await {
        Ok(d) => Ok(d),
        Err(e) if e.kind() == AuthErrorKind::Forbidden => Err("access"),
        Err(e) if e.kind() == AuthErrorKind::InvalidInput => Err("limit"),
        Err(e) => return Err(e),
    };
    tx.commit().await?;
    Ok(document)
}

/// Gera um relatório da fila. Uma falha passageira é repetida até três vezes.
pub async fn run_next(database: &Database) -> Result<bool, ReportWorkerError> {
    let Some(lease) = database.report_claim().await? else {
        return Ok(false);
    };
    let outcome = match source(database, &lease).await {
        Ok(Ok(document)) => tokio::task::spawn_blocking(move || {
            let (pdf, xlsx) = files(&document).map_err(|e| match e {
                RenderError::Limit => "limit",
                _ => "render",
            })?;
            let text = serde_json::to_string(&document).map_err(|_| "render")?;
            if text.len() > 32 * 1024 * 1024 {
                return Err("limit");
            }
            Ok((text, pdf, xlsx))
        })
        .await
        .unwrap_or(Err("render")),
        Ok(Err(reason)) => Err(reason),
        Err(_) => return Err(AuthStoreError::default().into()),
    };
    match outcome {
        Ok(files) => database.report_finish(&lease, Some(files), None).await?,
        Err(reason) => database.report_finish(&lease, None, Some(reason)).await?,
    };
    Ok(true)
}
