//! #51. Limite, base de preços e saldo por lote.
use crate::{projects::display_date, record_form::*};
use canteiro_contracts::maintenance::*;
use canteiro_domain::{
    EntityId,
    maintenance::{LotRegime, LotState},
};
use leptos::prelude::*;

pub const PAGE: &str = "/privado/manutencao/acordos";
pub const ACTION: &str = "/privado/manutencao/acordos/acao";

pub fn link(contract: EntityId) -> String {
    format!("{PAGE}?contrato={contract}")
}

fn terms(form: &FormPage<'_>, d: &AgreementDetail, lot: Option<&LotView>) -> AnyView {
    let id = lot.map(|l| l.id.to_string()).unwrap_or_default();
    let f = form.draft_of("save_lot", "lot", &id);
    let t = lot.map(|l| &l.terms);
    let fixed = lot.is_some_and(|l| l.state == LotState::Active);
    let suppliers = d
        .suppliers
        .iter()
        .map(|(id, name)| (id.to_string(), name.clone()))
        .collect();
    let regimes = LotRegime::ALL
        .iter()
        .map(|r| (r.key().to_owned(), r.label().to_owned()))
        .collect();
    let help = if fixed {
        "O lote já recebe pedidos. Você pode mudar o nome e o limite. BDI, desconto, regime e fornecedor permanecem."
    } else {
        "BDI e desconto formam o preço: custo × (1 + BDI) × (1 - desconto), com seis casas. Mudar um deles exige importar a base outra vez."
    };
    form.section(
        f,
        "save_lot",
        if lot.is_some() { "Editar lote" } else { "Criar lote" },
        help,
        "Salvar lote",
        view! {
            {hidden_value("contract", d.contract)}{hidden_value("lot", id)}
            {hidden_value("expected_version", lot.map_or(0, |l| l.version))}
            {f.text("name", "Nome do lote", t.map(|t| t.name.clone()).unwrap_or_default(), 120)}
            {f.select("supplier", "Fornecedor", t.map(|t| t.supplier.to_string()).unwrap_or_default(), suppliers, true)}
            {f.select("regime", "Regime", t.map(|t| t.regime.key()).unwrap_or_default(), regimes, true)}
            {f.text("limit", "Limite financeiro (R$)", t.map(|t| plain_money(t.limit)).unwrap_or_default(), 30)}
            {f.text("bdi", "BDI (%)", t.map(|t| number(t.bdi)).unwrap_or_default(), 20)}
            {f.text("discount", "Desconto (%)", t.map(|t| number(t.discount)).unwrap_or_default(), 20)}
            {f.text("reason", "Motivo", "", 500)}
        },
    )
}

fn load(form: &FormPage<'_>, d: &AgreementDetail, lot: &LotView) -> AnyView {
    let f = form.draft_of("load", "lot", lot.id);
    let catalogs = d
        .catalogs
        .iter()
        .map(|c| {
            (
                format!("{}:{}", c.catalog, c.edition),
                format!("{} · competência {}", c.label, display_date(c.competence)),
            )
        })
        .collect();
    let by_quantity = lot.terms.regime == LotRegime::Quantity;
    let update = !lot.loads.is_empty();
    form.section(
        f,
        "load",
        if update { "Atualizar base de preços" } else { "Importar base de preços" },
        "Atualizar a base só amplia o que pode ser escolhido. Nenhum serviço entra em ordem existente e nenhum preço já autorizado muda. Para usar um serviço novo, inclua-o na ordem.",
        if update { "Atualizar base" } else { "Importar base" },
        view! {
            {hidden_value("contract", d.contract)}{hidden_value("lot", lot.id)}{hidden_value("expected_version", lot.version)}
            {f.select("catalog", "Base e edição", "", catalogs, true)}
            {if by_quantity {
                f.area("quantities", "Serviços e quantidades contratadas, um por linha: código;quantidade", true, 200_000)
            } else {
                view! {<p>"Lote por valor: a edição inteira entra, sem quantidade contratada."</p>}.into_any()
            }}
            {f.text("reason", "Motivo", "", 500)}
        },
    )
}

fn activate(form: &FormPage<'_>, d: &AgreementDetail, lot: &LotView) -> AnyView {
    let f = form.draft_of("activate", "lot", lot.id);
    form.section(
        f,
        "activate",
        "Liberar lote para pedidos",
        "Depois da liberação, BDI, desconto, regime e fornecedor não mudam neste lote.",
        "Liberar lote",
        view! {
            {hidden_value("contract", d.contract)}{hidden_value("lot", lot.id)}{hidden_value("expected_version", lot.version)}
            {f.text("reason", "Conferência realizada", "", 500)}
        },
    )
}

fn lot_view(form: &FormPage<'_>, d: &AgreementDetail, lot: &LotView) -> AnyView {
    let b = &lot.balance;
    let by_quantity = lot.terms.regime == LotRegime::Quantity;
    let loads = lot
        .loads
        .iter()
        .map(|l| {
            vec![
                format!("{} · edição {}", l.catalog, l.edition),
                display_date(l.competence),
                l.items.to_string(),
                display_date(l.recorded_on),
                if l.current {
                    "Em uso".into()
                } else {
                    "Substituída por mudança de BDI ou desconto".into()
                },
            ]
        })
        .collect();
    let prices = lot
        .prices
        .iter()
        .map(|p| {
            vec![
                p.code.clone(),
                p.description.clone(),
                p.unit.clone(),
                number(p.reference_price),
                number(p.unit_price),
                p.available
                    .map_or_else(|| "Sem saldo físico".into(), |q| number(q)),
            ]
        })
        .collect();
    let open = d.may_manage && d.closed_on.is_none();
    let shown = lot.prices.len();
    view! {
        <section class="foundation-card"><h2>{lot.terms.name.clone()}</h2>
            <p>{format!("{}. {}. {}.", lot.supplier_name, lot.terms.regime.label(), lot.state.label())}</p>
            {facts(vec![
                ("Limite", money(b.limit)),
                ("Disponível para novas ordens", money(lot.available)),
                ("Reservado em ordens", money(b.reserved)),
                ("Executado e confirmado", money(b.consumed)),
                ("Já medido", money(lot.measured)),
                ("BDI", format!("{}%", number(lot.terms.bdi))),
                ("Desconto", format!("{}%", number(lot.terms.discount))),
            ])}
            <p>"Disponível é o limite menos o executado e o reservado. Medir ou faturar não reduz o limite outra vez."</p>
            {table("Bases importadas", &["Base", "Competência", "Serviços", "Importada em", "Situação"], loads)}
            <details><summary>{format!("Serviços disponíveis ({})", lot.price_count)}</summary>
                {(lot.price_count > shown as i64).then(|| view! {<p>{format!("Mostrando os primeiros {shown} códigos.")}</p>})}
                {table("Serviços da base", &["Código", "Serviço", "Unidade", "Custo de referência", "Preço do lote", if by_quantity {"Quantidade disponível"} else {"Quantidade"}], prices)}
            </details>
        </section>
        {open.then(|| terms(form, d, Some(lot)))}
        {open.then(|| load(form, d, lot))}
        {(open && lot.state == LotState::Preparing).then(|| activate(form, d, lot))}
    }
    .into_any()
}

pub fn page(
    data: &AgreementPage,
    raw: &Fields,
    message: Option<&str>,
    key: &dyn Fn() -> String,
) -> String {
    let body = data.context.as_ref().map(|context| {
        let form = FormPage { context, csrf: &data.csrf, action: ACTION, raw, key };
        let options = data
            .contracts
            .iter()
            .map(|(id, label)| (id.to_string(), label.clone()))
            .collect();
        let current = data
            .detail
            .as_ref()
            .map(|d| d.contract.to_string())
            .unwrap_or_default();
        let detail = data.detail.as_ref().map(|d| {
            view! {
                <h2>{d.label.clone()}</h2>
                {facts(vec![
                    ("Valor vigente do contrato", money(d.value)),
                    ("Vigência até", display_date(d.valid_until)),
                ])}
                {d.closed_on.map(|on| view! {<p class="foundation-card">{format!("Contrato encerrado em {}. Os lotes não aceitam novas ordens.", display_date(on))}</p>})}
                {d.lots.is_empty().then(|| view! {<p>"Nenhum lote criado. A soma dos limites precisa caber no valor do contrato."</p>})}
                {d.lots.iter().map(|lot| lot_view(&form, d, lot)).collect_view()}
                {(d.may_manage && d.closed_on.is_none()).then(|| terms(&form, d, None))}
            }
        });
        view! {<p><a href=super::trail::PAGE>"Abrir pedidos de manutenção"</a></p>{picker(PAGE, "contrato", "Contrato", &current, options)}{detail}}
    });
    crate::record_form::document(
        "Acordos de manutenção",
        "Divida o contrato em lotes, importe a base de preços e acompanhe o saldo de cada um.",
        &data.organization,
        data.context.as_ref(),
        raw,
        message,
        body,
    )
}
