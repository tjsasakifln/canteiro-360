//! Telas da carteira. Formulários descritos por listas de campos e desenhados por um único
//! código; trechos e rateio são linhas editáveis com a soma conferida enquanto se digita.
use super::model::Portfolio;
use canteiro_contracts::portfolio::*;
use canteiro_domain::portfolio::{
    AllocationInput, AssetKind, CoordinateOrigin, DimensionUnit, SegmentInput, Tenure, UF_CODES,
    WorkNature,
};
use leptos::{ev, prelude::*};

fn pf() -> Portfolio {
    expect_context::<Portfolio>()
}

type Options = fn(&PortfolioState) -> Vec<(String, String)>;

#[derive(Clone, Copy)]
enum Kind {
    Text,
    Check,
    Choice(Options),
    /// UF que carrega a lista de municípios.
    Uf,
    /// Município da UF escolhida no campo indicado.
    Town(&'static str),
}

struct Spec(&'static str, &'static str, &'static str, Kind);

fn choose(items: impl Iterator<Item = (String, String)>, empty: &str) -> Vec<(String, String)> {
    std::iter::once((String::new(), empty.to_owned()))
        .chain(items)
        .collect()
}
fn natures(_: &PortfolioState) -> Vec<(String, String)> {
    choose(
        WorkNature::ALL
            .iter()
            .map(|n| (n.as_str().into(), n.label().into())),
        "Escolha",
    )
}
fn any_nature(s: &PortfolioState) -> Vec<(String, String)> {
    let mut list = natures(s);
    list[0].1 = "Todas".into();
    list
}
fn any_enterprise(s: &PortfolioState) -> Vec<(String, String)> {
    let mut list = enterprises(s);
    list[0].1 = "Todos".into();
    list
}
fn units(_: &PortfolioState) -> Vec<(String, String)> {
    choose(
        DimensionUnit::ALL
            .iter()
            .map(|u| (u.as_str().into(), u.label().into())),
        "Sem dimensão",
    )
}
fn origins(_: &PortfolioState) -> Vec<(String, String)> {
    choose(
        CoordinateOrigin::ALL
            .iter()
            .map(|o| (o.as_str().into(), o.label().into())),
        "Sem coordenada",
    )
}
fn asset_kinds(_: &PortfolioState) -> Vec<(String, String)> {
    choose(
        AssetKind::ALL
            .iter()
            .map(|k| (k.as_str().into(), k.label().into())),
        "Escolha",
    )
}
fn tenures(_: &PortfolioState) -> Vec<(String, String)> {
    choose(
        Tenure::ALL
            .iter()
            .map(|t| (t.as_str().into(), t.label().into())),
        "Escolha",
    )
}
fn enterprises(s: &PortfolioState) -> Vec<(String, String)> {
    choose(
        s.enterprises
            .iter()
            .map(|e| (e.id.clone(), e.input.title.clone())),
        "Nenhum",
    )
}
fn cost_centers(s: &PortfolioState) -> Vec<(String, String)> {
    choose(
        s.cost_centers
            .iter()
            .map(|c| (c.id.clone(), format!("{} {}", c.code, c.name))),
        "Nenhum",
    )
}
fn parties(s: &PortfolioState) -> Vec<(String, String)> {
    choose(
        s.parties.iter().map(|c| (c.value.clone(), c.label.clone())),
        "Nenhum",
    )
}
fn assets(s: &PortfolioState) -> Vec<(String, String)> {
    choose(
        s.assets
            .iter()
            .map(|a| (a.id.clone(), a.input.name.clone())),
        "Todos",
    )
}
/// Siglas em ordem alfabética, como a pessoa procura.
fn uf_list(empty: &str) -> Vec<(String, String)> {
    let mut list: Vec<&str> = UF_CODES.iter().map(|(u, _)| *u).collect();
    list.sort_unstable();
    choose(list.into_iter().map(|u| (u.into(), u.into())), empty)
}
fn ufs(_: &PortfolioState) -> Vec<(String, String)> {
    uf_list("Todas")
}
fn link_kinds(s: &PortfolioState) -> Vec<(String, String)> {
    let mut out = vec![("contract".to_owned(), "Contrato".to_owned())];
    if s.permissions.administer {
        out.push(("asset".into(), "Ativo".into()));
    }
    out
}

const NAME: &[Spec] = &[Spec(
    "pf-name",
    "Nome da obra",
    "O nome identifica a obra em permissões, documentos e histórico e não é alterado aqui.",
    Kind::Text,
)];
const WORK: &[Spec] = &[
    Spec(
        "pf-nature",
        "Natureza",
        "Edificação não exige via; obra linear admite trechos e subtrechos.",
        Kind::Choice(natures),
    ),
    Spec(
        "pf-code",
        "Código interno (opcional)",
        "Letras, números, ponto, barra ou hífen. Único na empresa.",
        Kind::Text,
    ),
    Spec("pf-description", "Descrição (opcional)", "", Kind::Text),
    Spec("pf-road", "Via ou rodovia (só obra linear)", "", Kind::Text),
    Spec(
        "pf-dimension",
        "Dimensão total (opcional)",
        "Use vírgula para decimais. Obra linear em metros.",
        Kind::Text,
    ),
    Spec("pf-unit", "Unidade da dimensão", "", Kind::Choice(units)),
];
const WORK_ADMIN: &[Spec] = &[
    Spec(
        "pf-enterprise",
        "Empreendimento",
        "",
        Kind::Choice(enterprises),
    ),
    Spec(
        "pf-cost-center",
        "Centro de custo",
        "",
        Kind::Choice(cost_centers),
    ),
];
const LOCATION: &[Spec] = &[
    Spec("pf-uf", "UF", "", Kind::Uf),
    Spec(
        "pf-municipality",
        "Município",
        "Escolha na lista da UF. Texto livre não é aceito.",
        Kind::Town("pf-uf"),
    ),
    Spec("pf-cep", "CEP (opcional)", "", Kind::Text),
    Spec("pf-street", "Logradouro (opcional)", "", Kind::Text),
    Spec("pf-number", "Número (opcional)", "", Kind::Text),
    Spec("pf-district", "Bairro (opcional)", "", Kind::Text),
    Spec(
        "pf-latitude",
        "Latitude (opcional)",
        "Exemplo: -27,5954. Até 7 casas. Deixe latitude e longitude em branco se não souber; nada é estimado.",
        Kind::Text,
    ),
    Spec(
        "pf-longitude",
        "Longitude (opcional)",
        "Exemplo: -48,5480.",
        Kind::Text,
    ),
    Spec(
        "pf-origin",
        "Origem da coordenada",
        "Obrigatória quando há coordenada.",
        Kind::Choice(origins),
    ),
    Spec(
        "pf-outside",
        "Confirmo que a coordenada fica fora do Brasil",
        "",
        Kind::Check,
    ),
];
const FILTERS: &[Spec] = &[
    Spec(
        "pf-filter-text",
        "Nome, código, município ou identificação externa",
        "",
        Kind::Text,
    ),
    Spec("pf-filter-nature", "Natureza", "", Kind::Choice(any_nature)),
    Spec("pf-filter-uf", "UF", "", Kind::Choice(ufs)),
    Spec(
        "pf-filter-enterprise",
        "Empreendimento",
        "",
        Kind::Choice(any_enterprise),
    ),
    Spec("pf-filter-asset", "Ativo", "", Kind::Choice(assets)),
    Spec(
        "pf-filter-unlocated",
        "Só obras sem localização no mapa",
        "",
        Kind::Check,
    ),
    Spec(
        "pf-filter-pending",
        "Só obras com pendência no cadastro ou no rateio",
        "",
        Kind::Check,
    ),
];
const COST_CENTER: &[Spec] = &[
    Spec("pf-cc-code", "Código", "", Kind::Text),
    Spec("pf-cc-name", "Nome", "", Kind::Text),
];
const ENTERPRISE: &[Spec] = &[
    Spec("pf-ent-title", "Título do empreendimento", "", Kind::Text),
    Spec("pf-ent-code", "Código (opcional)", "", Kind::Text),
    Spec(
        "pf-ent-client",
        "Cliente (opcional)",
        "Cadastrado em Cadastros.",
        Kind::Choice(parties),
    ),
    Spec(
        "pf-ent-cost-center",
        "Centro de custo (opcional)",
        "",
        Kind::Choice(cost_centers),
    ),
    Spec("pf-ent-description", "Descrição (opcional)", "", Kind::Text),
];
const ASSET: &[Spec] = &[
    Spec("pf-asset-name", "Nome do ativo", "", Kind::Text),
    Spec("pf-asset-kind", "Tipo", "", Kind::Choice(asset_kinds)),
    Spec(
        "pf-asset-tenure",
        "Situação",
        "Locado ou de terceiro exige o titular.",
        Kind::Choice(tenures),
    ),
    Spec("pf-asset-holder", "Titular", "", Kind::Choice(parties)),
    Spec("pf-asset-uf", "UF", "", Kind::Uf),
    Spec(
        "pf-asset-municipality",
        "Município",
        "",
        Kind::Town("pf-asset-uf"),
    ),
    Spec("pf-asset-latitude", "Latitude (opcional)", "", Kind::Text),
    Spec("pf-asset-longitude", "Longitude (opcional)", "", Kind::Text),
    Spec(
        "pf-asset-origin",
        "Origem da coordenada",
        "",
        Kind::Choice(origins),
    ),
    Spec(
        "pf-asset-outside",
        "Confirmo que a coordenada fica fora do Brasil",
        "",
        Kind::Check,
    ),
];
const LINK: &[Spec] = &[Spec(
    "pf-link-kind",
    "Tipo de vínculo",
    "",
    Kind::Choice(link_kinds),
)];
const EXTERNAL: &[Spec] = &[
    Spec(
        "pf-ext-system",
        "Sistema de origem",
        "Por exemplo: ERP ou planilha anterior.",
        Kind::Text,
    ),
    Spec("pf-ext-value", "Código nesse sistema", "", Kind::Text),
];
const END: &[Spec] = &[Spec(
    "pf-end-reason",
    "Motivo para encerrar vínculo ou identificação",
    "Fica registrado no histórico da obra.",
    Kind::Text,
)];

fn towns_for(p: Portfolio, uf: &str) -> Vec<(String, String)> {
    choose(
        p.towns
            .with(|t| {
                t.get(uf)
                    .map(|list| {
                        list.iter()
                            .map(|m| (m.code.clone(), m.name.clone()))
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default()
            })
            .into_iter(),
        "Escolha",
    )
}

fn select(
    id: &'static str,
    described: Option<String>,
    options: impl Fn() -> Vec<(String, String)> + Send + Sync + 'static,
    on_change: impl Fn(String) + 'static,
) -> AnyView {
    let p = pf();
    view! {
        <select id=id aria-describedby=described prop:value=move || p.get(id)
            on:change=move |e| on_change(event_target_value(&e))>
            {move || options().into_iter().map(|(v, l)| {
                let selected = p.get(id) == v;
                view! { <option value=v selected=selected>{l}</option> }
            }).collect_view()}
        </select>
    }
    .into_any()
}

fn spec_view(spec: &'static Spec) -> AnyView {
    let p = pf();
    let Spec(id, label, hint, kind) = spec;
    let (id, label, hint) = (*id, *label, *hint);
    let hint_view = (!hint.is_empty())
        .then(|| view! { <p id=format!("{id}-hint") class="field-hint">{hint}</p> });
    let described = (!hint.is_empty()).then(|| format!("{id}-hint"));
    let value = move || p.get(id);
    let write = move |e: ev::Event| p.set(id, event_target_value(&e));
    let control = match *kind {
        Kind::Check => {
            return view! {
                <label class="parties-check"><input type="checkbox" id=id prop:checked=move || value() == "true"
                    on:change=move |e| p.set(id, event_target_checked(&e).to_string())/>{label}</label>
            }
            .into_any();
        }
        Kind::Choice(options) => select(
            id,
            described,
            move || p.state.with(|s| s.as_ref().map(options).unwrap_or_default()),
            move |v| p.set(id, v),
        ),
        Kind::Uf => select(
            id,
            described,
            || uf_list("Escolha"),
            move |v| {
                p.set(id, v.clone());
                p.load_towns(v);
            },
        ),
        Kind::Town(uf) => select(id, described, move || towns_for(p, &p.get(uf)), move |v| p.set(id, v)),
        Kind::Text => view! {
            <input id=id type="text" maxlength="500" aria-describedby=described prop:value=value on:input=write/>
        }
        .into_any(),
    };
    view! { <div class="field"><label for=id>{label}</label>{control}{hint_view}</div> }.into_any()
}

fn fields(specs: &'static [Spec]) -> AnyView {
    view! { <div class="documents-grid">{specs.iter().map(spec_view).collect_view()}</div> }
        .into_any()
}

fn form(
    specs: &'static [Spec],
    button: (&'static str, &'static str),
    action: fn(Portfolio),
) -> AnyView {
    let p = pf();
    view! {
        <form novalidate=true on:submit=move |e: ev::SubmitEvent| { e.prevent_default(); action(p); }>
            {fields(specs)}
            <div class="form-actions"><button id=button.0 type="submit" class="primary-button">{button.1}</button></div>
        </form>
    }
    .into_any()
}

fn card(id: &'static str, title: &'static str, body: AnyView) -> AnyView {
    view! { <section class="documents-card" aria-labelledby=id><h2 id=id tabindex="-1">{title}</h2>{body}</section> }
        .into_any()
}

fn hide(cond: impl Fn() -> bool + Send + Sync + 'static, body: AnyView) -> AnyView {
    view! { <div class="parties-part" hidden=move || !cond()>{body}</div> }.into_any()
}

fn button(
    id: &'static str,
    label: &'static str,
    class: &'static str,
    action: impl Fn() + 'static,
) -> AnyView {
    view! { <button type="button" id=id class=class on:click=move |_| action()>{label}</button> }
        .into_any()
}

/// Botão repetido em listas: identificado pela classe, nunca por id.
fn action(label: &'static str, class: &'static str, run: impl Fn() + 'static) -> AnyView {
    view! { <button type="button" class=class on:click=move |_| run()>{label}</button> }.into_any()
}

fn counts(list: Vec<Count>) -> AnyView {
    view! { <ul class="pf-counts">{list.into_iter().map(|c| view! { <li><strong>{c.count}</strong>" "{c.label}</li> }).collect_view()}</ul> }
        .into_any()
}

pub(super) fn panel_tab() -> AnyView {
    let p = pf();
    let summary = move || p.state.get().map(|s| s.summary).unwrap_or_default();
    let tiles = move || {
        let s = summary();
        [
            (s.works, "obras no seu acesso"),
            (s.unlocated, "sem localização no mapa"),
            (s.incomplete, "com cadastro incompleto"),
            (s.allocation_pending, "com rateio por município pendente"),
            (s.contract_links, "contratos vinculados"),
        ]
        .into_iter()
        .map(|(n, l)| view! { <li><strong>{n}</strong>" "{l}</li> })
        .collect_view()
    };
    let points = move || p.state.get().map(|s| s.map).unwrap_or_default();
    let unlocated = move || p.state.get().map(|s| s.unlocated).unwrap_or_default();
    let body = view! {
        <ul id="pf-summary" class="pf-tiles">{tiles}</ul>
        <div class="pf-columns">
            <div><h3>"Por natureza"</h3>{move || counts(summary().by_nature)}</div>
            <div><h3>"Por UF"</h3>{move || counts(summary().by_uf)}</div>
            <div><h3>"Dimensão total por unidade"</h3>
                <p>{move || { let t = summary().dimension_totals; if t.is_empty() { "Nenhuma obra com dimensão informada.".to_owned() } else { t.join(" · ") } }}</p>
                <p class="field-hint">"Unidades diferentes nunca são somadas."</p></div>
        </div>
        <p class="field-hint">"Prazos, custos e saldos aparecerão aqui quando contratos, medições e pagamentos forem registrados."</p>
    }
    .into_any();
    let map = view! {
        <p class="field-hint">"Posição relativa entre as obras com coordenada, sem mapa de fundo e sem consulta a serviço externo. Escolha um ponto para abrir a obra."</p>
        <svg id="pf-map" class="pf-map" viewBox="0 0 1000 560" role="group" aria-label="Mapa privado das obras com coordenada">
            <rect x="0" y="0" width="1000" height="560" class="pf-map-ground"/>
            {(1..10).map(|i| view! { <line x1=i * 100 y1="0" x2=i * 100 y2="560" class="pf-map-grid"/> }).collect_view()}
            {(1..6).map(|i| view! { <line x1="0" y1=i * 93 x2="1000" y2=i * 93 class="pf-map-grid"/> }).collect_view()}
            {move || points().into_iter().map(|m| {
                let id = m.id.clone();
                let label = format!("{} em {}", m.name, m.coordinate);
                let linear = m.nature == Some(WorkNature::Linear);
                let aria = label.clone();
                // O grupo mantém o vínculo e o título no espaço de nomes do SVG.
                view! {
                    <g>
                        <a href="#" class="pf-map-point" data-linear=linear.to_string() aria-label=aria
                            on:click=move |e: ev::MouseEvent| { e.prevent_default(); p.open_work(id.clone()); }>
                            <title>{label}</title>
                            <circle cx=m.x cy=m.y r="11"/>
                        </a>
                    </g>
                }
            }).collect_view()}
        </svg>
        <table class="pf-table"><caption>"Obras no mapa"</caption>
            <thead><tr><th scope="col">"Obra"</th><th scope="col">"Coordenada"</th></tr></thead>
            <tbody>{move || points().into_iter().map(|m| view! { <tr><td>{m.name}</td><td>{m.coordinate}</td></tr> }).collect_view()}</tbody>
        </table>
        <h3>"Sem localização no mapa"</h3>
        <p hidden=move || !unlocated().is_empty()>"Todas as obras visíveis têm coordenada."</p>
        <ul id="pf-unlocated" class="documents-list">
            {move || unlocated().into_iter().map(|c| {
                let id = c.value.clone();
                view! { <li><p><strong>{c.label.clone()}</strong></p>
                    <button type="button" class="secondary-button" aria-label=format!("Abrir {}", c.label) on:click=move |_| p.open_work(id.clone())>"Abrir e informar a localização"</button></li> }
            }).collect_view()}
        </ul>
    }
    .into_any();
    view! {
        {card("pf-panel-title", "Situação da carteira", body)}
        {card("pf-map-title", "Mapa privado", map)}
    }
    .into_any()
}

pub(super) fn works_tab() -> AnyView {
    let p = pf();
    let list = move || p.state.get().map(|s| s.works).unwrap_or_default();
    let body = view! {
        <form class="parties-filters" role="search" novalidate=true
            on:submit=move |e: ev::SubmitEvent| { e.prevent_default(); p.open.set(None); p.set("pf-filter-offset", String::new()); p.load(true); }>
            {fields(FILTERS)}
            <div class="form-actions"><button id="pf-search" type="submit" class="secondary-button">"Filtrar"</button></div>
        </form>
        <p class="field-hint" id="pf-total">{move || p.state.get().map(|s| format!("{} obra(s) encontradas. Cada obra aparece uma vez, por mais vínculos que tenha.", s.total)).unwrap_or_default()}</p>
        <p hidden=move || !list().is_empty()>"Nenhuma obra encontrada no seu acesso. Se precisar de uma obra, peça ao administrador o acesso Consultar."</p>
        <ul id="pf-list" class="documents-list">
            {move || list().into_iter().map(|w| {
                let id = w.id.clone();
                let meta = [
                    w.nature.map(|n| n.label().to_owned()).unwrap_or_default(),
                    if w.municipality.is_empty() { String::new() } else { format!("{}/{}", w.municipality, w.uf) },
                    w.dimension.clone(),
                    w.enterprise.clone(),
                ].into_iter().filter(|v| !v.is_empty()).collect::<Vec<_>>().join(" · ");
                view! {
                    <li>
                        <p class="documents-name"><strong>{w.name.clone()}</strong>
                            <span class="documents-badge" hidden=w.code.is_empty()>{w.code.clone()}</span>
                            <span class="documents-badge" data-status=if w.registration == "Cadastro completo" { "active" } else { "withdrawn" }>{w.registration.clone()}</span>
                            <span class="documents-badge" hidden=w.located>"Sem localização no mapa"</span>
                            <span class="documents-badge" data-status="withdrawn" hidden=!w.allocation_pending>"Rateio pendente"</span></p>
                        <p class="history-meta">{meta}</p>
                        <p class="history-meta">{format!("{} ativo(s) · {} contrato(s){}", w.assets, w.contracts, if w.external_ids.is_empty() { String::new() } else { format!(" · {}", w.external_ids.join(", ")) })}</p>
                        <button type="button" class="secondary-button pf-open" aria-label=format!("Abrir obra {}", w.name)
                            on:click=move |_| p.open_work(id.clone())>"Abrir"</button>
                    </li>
                }
            }).collect_view()}
        </ul>
        <div class="form-actions">
            {button("pf-prev", "Página anterior", "secondary-button", move || page(p, -1))}
            {button("pf-next", "Próxima página", "secondary-button", move || page(p, 1))}
        </div>
    }
    .into_any();
    view! {
        {card("pf-list-title", "Obras", body)}
        {hide(move || p.detail().is_some(), detail_panel())}
    }
    .into_any()
}

fn page(p: Portfolio, step: i64) {
    let current: i64 = p.take("pf-filter-offset").parse().unwrap_or(0);
    let total = p
        .state
        .with_untracked(|s| s.as_ref().map_or(0, |s| s.total));
    let next = current + step * 50;
    if next < 0 || next >= total {
        return;
    }
    p.set("pf-filter-offset", next.to_string());
    p.open.set(None);
    p.load(true);
}

/// Formulário único do cadastro da obra, para criar ou alterar: um só conjunto de campos
/// na página, mostrado abaixo da aba atual enquanto há edição aberta.
pub(super) fn work_editor() -> AnyView {
    let p = pf();
    let admin = move || p.permissions().administer;
    let creating = move || p.editing.get().is_some_and(|(id, _)| id.is_empty());
    let title = move || {
        if creating() {
            "Cadastrar nova obra".to_owned()
        } else {
            format!(
                "Alterar cadastro: {}",
                p.detail().map(|d| d.row.name).unwrap_or_default()
            )
        }
    };
    view! {
        <section class="documents-card pf-editor" aria-labelledby="pf-editor-title" hidden=move || p.editing.get().is_none()>
            <h2 id="pf-editor-title" tabindex="-1">{title}</h2>
            <form novalidate=true on:submit=move |e: ev::SubmitEvent| { e.prevent_default(); p.save_work(); }>
                {hide(creating, fields(NAME))}
                {fields(WORK)}
                {hide(admin, fields(WORK_ADMIN))}
                <h3>"Localização"</h3>
                {fields(LOCATION)}
                <div class="form-actions"><button id="pf-save" type="submit" class="primary-button">
                    {move || if creating() { "Cadastrar obra" } else { "Gravar cadastro da obra" }}</button>
                    {button("pf-cancel", "Cancelar", "secondary-button", move || p.editing.set(None))}</div>
            </form>
        </section>
    }
    .into_any()
}

pub(super) fn new_work_tab() -> AnyView {
    let p = pf();
    let body = view! {
        <p>"A obra criada aqui também passa a existir em Permissões, onde você concede o acesso à equipe. Natureza, localização e dimensão podem ser completadas depois."</p>
        <div class="form-actions">{button("pf-new", "Começar cadastro", "primary-button", move || p.edit_work(None))}</div>
    }
    .into_any();
    card("pf-new-title", "Nova obra", body)
}

fn detail_panel() -> AnyView {
    let p = pf();
    let detail = move || p.detail();
    let text = move |f: fn(WorkDetail) -> String| move || detail().map(f).unwrap_or_default();
    let can_edit = move || detail().is_some_and(|d| d.can_edit);
    let registered = move || detail().is_some_and(|d| d.version > 0);
    let linear = move || detail().and_then(|d| d.input.nature) == Some(WorkNature::Linear);
    let editing = move || p.editing.get().is_some_and(|(id, _)| !id.is_empty());
    let summary = view! {
        <p class="history-meta">{text(|d| [d.row.nature.map(|n| n.label().to_owned()).unwrap_or_else(|| "Natureza não informada".into()), d.municipality_name.clone(), d.row.dimension.clone(), d.input.road.clone()].into_iter().filter(|v| !v.is_empty()).collect::<Vec<_>>().join(" · "))}</p>
        <p>{text(|d| d.row.registration)}</p>
        <p class="field-hint">{text(|d| if d.input.location.latitude.is_empty() { "Sem coordenada: a obra fica fora do mapa até a localização ser informada.".into() } else { format!("Coordenada {}, {} ({})", d.input.location.latitude, d.input.location.longitude, d.input.location.origin.map_or("", |o| o.label())) })}</p>
        <p class="field-hint" hidden=can_edit>"Você consulta esta obra. Para alterar o cadastro, peça ao administrador o ato Editar cadastro da obra."</p>
        {hide(move || can_edit() && !editing(), view! { <div class="form-actions">{button("pf-edit", "Alterar cadastro da obra", "secondary-button", move || p.edit_work(detail().as_ref()))}</div> }.into_any())}
    }
    .into_any();
    view! {
        <section class="documents-card" aria-labelledby="pf-detail-title">
            <h2 id="pf-detail-title" tabindex="-1">{text(|d| d.row.name)}</h2>
            {summary}
            {hide(move || linear() && registered(), segments_view())}
            {hide(registered, allocation_view())}
            {hide(registered, links_view())}
            {hide(move || !registered() && can_edit(), view! { <p class="documents-warning">"Complete o cadastro da obra, com a natureza, para gravar trechos, rateio e vínculos."</p> }.into_any())}
        </section>
    }
    .into_any()
}

/// Campo de uma linha editável (trecho ou rateio).
fn cell<T: Clone + Send + Sync + 'static>(
    rows: RwSignal<Vec<T>>,
    index: usize,
    id: String,
    label: &'static str,
    get: fn(&T) -> String,
    put: fn(&mut T, String),
) -> AnyView {
    view! {
        <div class="field"><label for=id.clone()>{label}</label>
            <input id=id type="text" maxlength="80"
                prop:value=move || rows.with(|r| r.get(index).map(get).unwrap_or_default())
                on:input=move |e| { let v = event_target_value(&e); rows.update(|r| if let Some(x) = r.get_mut(index) { put(x, v); }); }/></div>
    }
    .into_any()
}

fn town_cell(p: Portfolio, rows: RwSignal<Vec<AllocationInput>>, index: usize) -> AnyView {
    let id = format!("pf-line-{index}-municipality");
    view! {
        <div class="field"><label for=id.clone()>"Município"</label>
            <select id=id prop:value=move || rows.with(|r| r.get(index).map(|l| l.municipality.clone()).unwrap_or_default())
                on:change=move |e| { let v = event_target_value(&e); rows.update(|r| if let Some(x) = r.get_mut(index) { x.municipality = v; }); }>
                {move || {
                    let current = rows.with(|r| r.get(index).map(|l| l.municipality.clone()).unwrap_or_default());
                    let mut all: Vec<(String, String)> = vec![(String::new(), "Escolha".into())];
                    p.towns.with(|t| for (uf, list) in t { for m in list { all.push((m.code.clone(), format!("{}/{uf}", m.name))); } });
                    all.into_iter().map(|(v, l)| { let selected = v == current; view! { <option value=v selected=selected>{l}</option> } }).collect_view()
                }}
            </select></div>
    }
    .into_any()
}

fn segments_view() -> AnyView {
    let p = pf();
    let count = Memo::new(move |_| p.segments.with(Vec::len));
    let can_edit = move || p.detail().is_some_and(|d| d.can_edit);
    view! {
        <h3 id="pf-segments" tabindex="-1">"Trechos e subtrechos"</h3>
        <p class="field-hint">{move || p.detail().map(|d| if d.segments_revision > 0 { format!("Revisão {} gravada. Cada gravação cria uma nova revisão; as anteriores ficam guardadas sem alteração e o histórico registra quem gravou e quantos trechos.", d.segments_revision) } else { "Nenhum trecho gravado.".into() }).unwrap_or_default()}</p>
        <p class="field-hint">"Subtrecho indica o código de um trecho listado acima. Marcos em metros."</p>
        <div class="pf-rows">
            {move || (0..count.get()).map(|i| view! {
                <fieldset class="pf-row"><legend>{format!("Linha {}", i + 1)}</legend>
                    {cell(p.segments, i, format!("pf-seg-{i}-code"), "Código", |s: &SegmentInput| s.code.clone(), |s, v| s.code = v)}
                    {cell(p.segments, i, format!("pf-seg-{i}-parent"), "Trecho de origem (subtrecho)", |s: &SegmentInput| s.parent.clone(), |s, v| s.parent = v)}
                    {cell(p.segments, i, format!("pf-seg-{i}-start"), "Marco inicial", |s: &SegmentInput| s.start.clone(), |s, v| s.start = v)}
                    {cell(p.segments, i, format!("pf-seg-{i}-end"), "Marco final", |s: &SegmentInput| s.end.clone(), |s, v| s.end = v)}
                    {cell(p.segments, i, format!("pf-seg-{i}-extension"), "Extensão (m)", |s: &SegmentInput| s.extension.clone(), |s, v| s.extension = v)}
                    {cell(p.segments, i, format!("pf-seg-{i}-description"), "Descrição", |s: &SegmentInput| s.description.clone(), |s, v| s.description = v)}
                    {hide(can_edit, action("Retirar linha", "secondary-button pf-seg-remove", move || p.segments.update(|r| { if i < r.len() { r.remove(i); } })))}
                </fieldset>
            }).collect_view()}
        </div>
        {hide(can_edit, view! { <div class="form-actions">
            {button("pf-seg-add", "Acrescentar trecho", "secondary-button", move || p.segments.update(|r| r.push(SegmentInput::default())))}
            {button("pf-seg-save", "Gravar trechos", "primary-button", move || p.save_segments())}
        </div> }.into_any())}
    }
    .into_any()
}

fn allocation_view() -> AnyView {
    let p = pf();
    let count = Memo::new(move |_| p.lines.with(Vec::len));
    let can_edit = move || p.detail().is_some_and(|d| d.can_edit);
    let status = move || p.allocation_status();
    view! {
        <h3 id="pf-allocation" tabindex="-1">"Rateio por município"</h3>
        <p class="field-hint">{move || p.detail().map(|d| match d.allocation {
            Some(a) if a.outdated => format!("Revisão {} gravada para {}. A dimensão da obra mudou: grave um novo rateio.", a.revision, if a.total.is_empty() { "obra sem dimensão".into() } else { a.total }),
            Some(a) => format!("Revisão {} gravada: {}.", a.revision, a.names.join(", ")),
            None => "Nenhum rateio gravado. Os percentuais somam 100% e, se a obra tiver dimensão, as dimensões somam a dimensão total.".into(),
        }).unwrap_or_default()}</p>
        <div class="pf-rows">
            {move || (0..count.get()).map(|i| view! {
                <fieldset class="pf-row"><legend>{format!("Município {}", i + 1)}</legend>
                    {town_cell(p, p.lines, i)}
                    {cell(p.lines, i, format!("pf-line-{i}-percent"), "Percentual (%)", |l: &AllocationInput| l.percent.clone(), |l, v| l.percent = v)}
                    {cell(p.lines, i, format!("pf-line-{i}-dimension"), "Dimensão neste município", |l: &AllocationInput| l.dimension.clone(), |l, v| l.dimension = v)}
                    {hide(can_edit, action("Retirar linha", "secondary-button pf-line-remove", move || p.lines.update(|r| { if i < r.len() { r.remove(i); } })))}
                </fieldset>
            }).collect_view()}
        </div>
        <p id="pf-allocation-status" aria-live="polite" class=move || if status().is_ok() { "documents-explanation" } else { "documents-warning" }>
            {move || status().unwrap_or_else(|e| e)}</p>
        {hide(can_edit, view! {
            <div class="parties-inline">{spec_view(&Spec("pf-towns-uf", "Carregar municípios da UF", "", Kind::Uf))}</div>
            <div class="form-actions">
                {button("pf-line-add", "Acrescentar município", "secondary-button", move || p.lines.update(|r| r.push(AllocationInput::default())))}
                {button("pf-line-suggest", "Calcular percentuais pelas dimensões", "secondary-button", move || p.suggest())}
                {button("pf-line-save", "Gravar rateio", "primary-button", move || p.save_allocation())}
            </div>
        }.into_any())}
    }
    .into_any()
}

fn links_view() -> AnyView {
    let p = pf();
    let detail = move || p.detail();
    let can_edit = move || detail().is_some_and(|d| d.can_edit);
    let admin = move || p.permissions().administer;
    let targets = move || {
        p.state.with(|s| {
            let Some(s) = s.as_ref() else { return vec![] };
            if p.get("pf-link-kind") == "asset" {
                choose(
                    s.assets
                        .iter()
                        .map(|a| (a.id.clone(), a.input.name.clone())),
                    "Escolha o ativo",
                )
            } else {
                choose(
                    s.contracts
                        .iter()
                        .map(|c| (c.value.clone(), c.label.clone())),
                    "Escolha o contrato",
                )
            }
        })
    };
    view! {
        <h3>"Vínculos"</h3>
        <p class="field-hint">"Vínculos são só organizacionais: não criam rateio, custo, saldo nem acesso."</p>
        <ul id="pf-links" class="documents-list">
            {move || detail().map(|d| d.links).unwrap_or_default().into_iter().map(|l| {
                let id = l.id.clone();
                let removable = !l.principal && (l.kind == LinkKind::Contract || admin());
                view! { <li><p><strong>{l.label.clone()}</strong>" "
                    <span class="documents-badge">{match (l.kind, l.principal) { (_, true) => "Contrato desta obra", (LinkKind::Asset, _) => "Ativo", _ => "Contrato vinculado" }}</span></p>
                    {hide(move || can_edit() && removable, action("Encerrar vínculo", "secondary-button pf-link-end", move || p.end_link(id.clone())))}</li> }
            }).collect_view()}
        </ul>
        {hide(can_edit, view! {
            <form class="parties-inline" novalidate=true on:submit=move |e: ev::SubmitEvent| { e.prevent_default(); p.link(); }>
                {fields(LINK)}
                <div class="field"><label for="pf-link-target">"Ativo ou contrato"</label>
                    {select("pf-link-target", None, targets, move |v| p.set("pf-link-target", v))}</div>
                <div class="form-actions"><button id="pf-link-save" type="submit" class="secondary-button">"Vincular"</button></div>
            </form>
        }.into_any())}
        <h3>"Identificações externas"</h3>
        <ul id="pf-external" class="documents-list">
            {move || detail().map(|d| d.external_ids).unwrap_or_default().into_iter().map(|x| {
                let id = x.id.clone();
                view! { <li><p><strong>{x.system.clone()}</strong>{format!(": {}", x.value)}</p>
                    {hide(can_edit, action("Encerrar identificação", "secondary-button pf-ext-end", move || p.end_link(id.clone())))}</li> }
            }).collect_view()}
        </ul>
        {hide(can_edit, view! {
            {form(EXTERNAL, ("pf-ext-save", "Acrescentar identificação"), Portfolio::add_external)}
            {fields(END)}
        }.into_any())}
    }
    .into_any()
}

pub(super) fn base_tab() -> AnyView {
    let p = pf();
    let state = move || p.state.get();
    let cost_centers = view! {
        {form(COST_CENTER, ("pf-cc-save", "Cadastrar centro de custo"), Portfolio::save_cost_center)}
        <ul class="documents-list">{move || state().map(|s| s.cost_centers).unwrap_or_default().into_iter().map(|c| view! { <li><p><strong>{c.code}</strong>{format!(" {}", c.name)}</p></li> }).collect_view()}</ul>
    }
    .into_any();
    let enterprises = view! {
        <p class="field-hint" hidden=move || p.enterprise_editing.get().is_none()>"Alterando empreendimento existente."</p>
        {form(ENTERPRISE, ("pf-ent-save", "Gravar empreendimento"), Portfolio::save_enterprise)}
        <ul id="pf-enterprises" class="documents-list">{move || state().map(|s| s.enterprises).unwrap_or_default().into_iter().map(|e| {
            let view_e = e.clone();
            view! { <li><p><strong>{e.input.title.clone()}</strong>{format!(" · {} obra(s){}", e.works, if e.client.is_empty() { String::new() } else { format!(" · cliente {}", e.client) })}</p>
                {action("Alterar", "secondary-button pf-ent-edit", move || p.edit_enterprise(&view_e))}</li> }
        }).collect_view()}</ul>
    }
    .into_any();
    let assets = view! {
        <p class="field-hint">"Duas obras no mesmo ativo continuam sendo obras distintas."</p>
        {form(ASSET, ("pf-asset-save", "Gravar ativo"), Portfolio::save_asset)}
        <ul id="pf-assets" class="documents-list">{move || state().map(|s| s.assets).unwrap_or_default().into_iter().map(|a| {
            let view_a = a.clone();
            view! { <li><p><strong>{a.input.name.clone()}</strong>{format!(" · {} · {}{} · {} obra(s)", a.input.kind.map_or("", |k| k.label()), a.input.tenure.map_or("", |t| t.label()), if a.holder.is_empty() { String::new() } else { format!(" de {}", a.holder) }, a.works)}</p>
                {action("Alterar", "secondary-button pf-asset-edit", move || p.edit_asset(&view_a))}</li> }
        }).collect_view()}</ul>
    }
    .into_any();
    view! {
        {card("pf-ent-title-h", "Empreendimentos", enterprises)}
        {card("pf-asset-title-h", "Ativos", assets)}
        {card("pf-cc-title-h", "Centros de custo", cost_centers)}
    }
    .into_any()
}
