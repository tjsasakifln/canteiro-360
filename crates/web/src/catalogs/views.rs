//! Telas de catálogos: lista, catálogo com edições e conversões, edição com itens e
//! importação, comparação, histórico de um código e permissões. Todo preço vem com a
//! linha de origem da edição.
use super::model::{Act, Catalogs};
use canteiro_contracts::catalogs::*;
use canteiro_domain::catalog::{
    CatalogCapability, CatalogCategory, LicenseKind, PayrollRegime, UF_CODES,
};
use canteiro_domain::units::MeasureUnit;
use leptos::{ev, prelude::*};

fn ct() -> Catalogs {
    expect_context::<Catalogs>()
}

type Options = fn(&CatalogsState) -> Vec<(String, String)>;

#[derive(Clone, Copy)]
enum Kind {
    Text,
    Area,
    Date,
    Month,
    Number,
    Choice(Options),
}

struct Spec(&'static str, &'static str, &'static str, Kind);

fn choose(items: impl Iterator<Item = (String, String)>, empty: &str) -> Vec<(String, String)> {
    std::iter::once((String::new(), empty.to_owned()))
        .chain(items)
        .collect()
}
fn licenses(_: &CatalogsState) -> Vec<(String, String)> {
    choose(
        LicenseKind::ALL
            .iter()
            .map(|v| (v.as_str().into(), v.label().into())),
        "Escolha",
    )
}
fn regimes(_: &CatalogsState) -> Vec<(String, String)> {
    choose(
        PayrollRegime::ALL
            .iter()
            .map(|v| (v.as_str().into(), v.label().into())),
        "Escolha",
    )
}
fn ufs(_: &CatalogsState) -> Vec<(String, String)> {
    choose(
        UF_CODES.iter().map(|(u, _)| ((*u).into(), (*u).into())),
        "Escolha",
    )
}
fn categories(_: &CatalogsState) -> Vec<(String, String)> {
    choose(
        CatalogCategory::ALL
            .iter()
            .map(|v| (v.as_str().into(), v.label().into())),
        "Todas",
    )
}
fn conventions(_: &CatalogsState) -> Vec<(String, String)> {
    choose(
        [NumericConvention::PtBr, NumericConvention::Canonical]
            .iter()
            .map(|v| (v.as_str().into(), v.label().into())),
        "Escolha",
    )
}
fn units(_: &CatalogsState) -> Vec<(String, String)> {
    choose(
        MeasureUnit::ALL
            .iter()
            .map(|u| (u.symbol().into(), u.symbol().into())),
        "Escolha",
    )
}
fn published(s: &CatalogsState) -> Vec<(String, String)> {
    choose(
        s.catalog
            .iter()
            .flat_map(|c| {
                c.editions
                    .iter()
                    .filter(|e| e.status == "published")
                    .map(|e| (e.id.clone(), e.label.clone()))
            })
            .collect::<Vec<_>>()
            .into_iter(),
        "Escolha a edição",
    )
}
fn people(s: &CatalogsState) -> Vec<(String, String)> {
    choose(
        s.people
            .iter()
            .map(|p| (p.user_id.clone(), p.email.clone())),
        "Escolha a pessoa",
    )
}
fn capabilities(_: &CatalogsState) -> Vec<(String, String)> {
    choose(
        CatalogCapability::ALL
            .iter()
            .map(|c| (c.as_str().into(), c.label().into())),
        "Escolha a permissão",
    )
}

pub(super) const NEW_CATALOG_IDS: [&str; 9] = [
    "ct-new-name",
    "ct-new-source",
    "ct-new-license",
    "ct-new-holder",
    "ct-new-reference",
    "ct-new-url",
    "ct-new-accessed",
    "ct-new-until",
    "ct-new-staleness",
];
pub(super) const EDIT_CATALOG_IDS: [&str; 9] = [
    "ct-edit-name",
    "ct-edit-source",
    "ct-edit-license",
    "ct-edit-holder",
    "ct-edit-reference",
    "ct-edit-url",
    "ct-edit-accessed",
    "ct-edit-until",
    "ct-edit-staleness",
];
macro_rules! catalog_specs {
    ($name:ident, $ids:ident) => {
        const $name: &[Spec] = &[
            Spec($ids[0], "Nome do catálogo", "Exemplo: Base de insumos fictícia SC.", Kind::Text),
            Spec($ids[1], "Origem dos preços", "Quem publica a base: a própria empresa, um órgão ou um fornecedor de base.", Kind::Text),
            Spec($ids[2], "Licença de uso", "Base de terceiro exige titular e referência da autorização.", Kind::Choice(licenses)),
            Spec($ids[3], "Titular da licença", "Obrigatório para licença de terceiro.", Kind::Text),
            Spec($ids[4], "Referência da autorização", "Número do contrato, termo ou e-mail de autorização. Obrigatório para licença de terceiro.", Kind::Text),
            Spec($ids[5], "Endereço da fonte (opcional)", "Começa com https://.", Kind::Text),
            Spec($ids[6], "Consultada em (opcional)", "", Kind::Date),
            Spec($ids[7], "Licença válida até (opcional)", "Vencida, as edições continuam consultáveis, mas nenhuma nova é disponibilizada.", Kind::Date),
            Spec($ids[8], "Avisar como desatualizada após (meses)", "De 1 a 60. Vazio é 6. O aviso não impede consultar edições antigas.", Kind::Number),
        ];
    };
}
catalog_specs!(NEW_CATALOG, NEW_CATALOG_IDS);
catalog_specs!(EDIT_CATALOG, EDIT_CATALOG_IDS);

const EDITION: &[Spec] = &[
    Spec(
        "ct-ed-competence",
        "Mês de referência dos preços",
        "Competência informada pela fonte, não a data de hoje.",
        Kind::Month,
    ),
    Spec("ct-ed-uf", "UF", "", Kind::Choice(ufs)),
    Spec(
        "ct-ed-municipality",
        "Código IBGE do município (opcional)",
        "Sete dígitos. Vazio vale para a UF inteira.",
        Kind::Text,
    ),
    Spec(
        "ct-ed-locality",
        "Local como a fonte descreve (opcional)",
        "Exemplo: Região metropolitana. Vazio usa o município ou a UF.",
        Kind::Text,
    ),
    Spec(
        "ct-ed-regime",
        "Regime",
        "Desonerado ou não, como a fonte informa. Use \"Regime não se aplica\" quando a fonte não distingue.",
        Kind::Choice(regimes),
    ),
    Spec(
        "ct-ed-published",
        "Data de publicação pela fonte (opcional)",
        "",
        Kind::Date,
    ),
];
const IMPORT: &[Spec] = &[Spec(
    "ct-imp-convention",
    "Como os números estão escritos",
    "Brasileira: 1.234,56. Ponto decimal: 1234.56, sem separador de milhar. O sistema não adivinha.",
    Kind::Choice(conventions),
)];
const FIND: &[Spec] = &[
    Spec(
        "ct-find-text",
        "Buscar por código ou descrição",
        "",
        Kind::Text,
    ),
    Spec(
        "ct-find-category",
        "Categoria",
        "",
        Kind::Choice(categories),
    ),
];
const COMPARE: &[Spec] = &[
    Spec(
        "ct-cmp-from",
        "Edição de origem",
        "",
        Kind::Choice(published),
    ),
    Spec(
        "ct-cmp-to",
        "Edição de destino",
        "",
        Kind::Choice(published),
    ),
];
const CODE: &[Spec] = &[Spec(
    "ct-cmp-code",
    "Código do item",
    "Mostra o preço do código em cada edição disponibilizada, com a origem de cada uma.",
    Kind::Text,
)];
const CONVERSION: &[Spec] = &[
    Spec("ct-cv-code", "Código do item", "", Kind::Text),
    Spec("ct-cv-from", "Unidade anterior", "", Kind::Choice(units)),
    Spec("ct-cv-to", "Unidade nova", "", Kind::Choice(units)),
    Spec(
        "ct-cv-factor",
        "Quantas unidades anteriores cabem em 1 unidade nova",
        "Exemplo: de kg para t, 1000. Use vírgula decimal.",
        Kind::Text,
    ),
    Spec(
        "ct-cv-justification",
        "Justificativa",
        "Ao menos 10 caracteres: de onde vem o fator.",
        Kind::Area,
    ),
];
const PERMISSION: &[Spec] = &[
    Spec("ct-perm-person", "Pessoa", "", Kind::Choice(people)),
    Spec(
        "ct-perm-capability",
        "Permissão",
        "Quem prepara não disponibiliza a própria edição, mesmo com as duas permissões.",
        Kind::Choice(capabilities),
    ),
    Spec(
        "ct-perm-reason",
        "Motivo",
        "Fica no histórico da empresa.",
        Kind::Text,
    ),
];
const ACT: &[Spec] = &[Spec(
    "ct-act-reason",
    "Motivo",
    "Ao menos 10 caracteres. Fica no histórico.",
    Kind::Area,
)];

fn spec_view(spec: &'static Spec) -> AnyView {
    let t = ct();
    let Spec(id, label, hint, kind) = spec;
    let (id, label, hint) = (*id, *label, *hint);
    let hint_view = (!hint.is_empty())
        .then(|| view! { <p id=format!("{id}-hint") class="field-hint">{hint}</p> });
    let described = (!hint.is_empty()).then(|| format!("{id}-hint"));
    let value = move || t.get(id);
    let write = move |e: ev::Event| t.set(id, event_target_value(&e));
    let input = |kind: &'static str, mode: Option<&'static str>| {
        view! { <input id=id type=kind inputmode=mode maxlength="500" aria-describedby=described.clone() prop:value=value on:input=write/> }
            .into_any()
    };
    let control = match *kind {
        Kind::Choice(options) => view! {
            <select id=id aria-describedby=described.clone() prop:value=value
                on:change=move |e| t.set(id, event_target_value(&e))>
                {move || t.with(options).unwrap_or_default().into_iter().map(|(v, l)| {
                    let selected = t.get(id) == v;
                    view! { <option value=v selected=selected>{l}</option> }
                }).collect_view()}
            </select>
        }
        .into_any(),
        Kind::Area => view! {
            <textarea id=id rows="3" maxlength="500" aria-describedby=described.clone() prop:value=value on:input=write></textarea>
        }
        .into_any(),
        Kind::Date => input("date", None),
        Kind::Month => input("month", None),
        Kind::Number => input("text", Some("numeric")),
        Kind::Text => input("text", None),
    };
    view! { <div class="field"><label for=id>{label}</label>{control}{hint_view}</div> }.into_any()
}

fn fields(specs: &'static [Spec]) -> AnyView {
    view! { <div class="documents-grid">{specs.iter().map(spec_view).collect_view()}</div> }
        .into_any()
}

fn card(id: &'static str, title: &'static str, body: AnyView) -> AnyView {
    view! { <section class="documents-card" aria-labelledby=id><h2 id=id tabindex="-1">{title}</h2>{body}</section> }
        .into_any()
}

fn form(
    id: &'static str,
    label: &'static str,
    specs: &'static [Spec],
    submit: impl Fn() + Copy + Send + Sync + 'static,
) -> AnyView {
    let t = ct();
    view! {
        <form novalidate=true on:submit=move |e: ev::SubmitEvent| { e.prevent_default(); submit(); }>
            {fields(specs)}
            <div class="form-actions"><button id=id type="submit" class="primary-button" disabled=move || t.busy.get()>{label}</button></div>
        </form>
    }
    .into_any()
}

fn warning(text: Option<String>, id: &'static str) -> AnyView {
    view! { <p id=id class="ct-warning" role="note" hidden=text.is_none()>{text.clone().unwrap_or_default()}</p> }
        .into_any()
}

pub(super) fn catalogs_list() -> AnyView {
    let t = ct();
    let list = move || t.with(|s| s.catalogs.clone()).unwrap_or_default();
    let body = view! {
        <p class="field-hint">{move || t.with(|s| format!("Mês corrente: {}. Uma edição de mês anterior continua valendo para o histórico; o aviso de desatualizada só orienta a escolha.", s.current_month)).unwrap_or_default()}</p>
        <p hidden=move || !list().is_empty()>"Nenhum catálogo cadastrado nesta empresa."</p>
        <ul id="ct-catalogs" class="documents-list">
            {move || list().into_iter().map(|c| {
                let id = c.id.clone();
                let label = format!("Abrir {}", c.name);
                view! {
                    <li>
                        <p class="documents-name"><strong>{c.name.clone()}</strong></p>
                        <p class="history-meta">{format!("Origem: {}", c.source_name)}</p>
                        <p class="history-meta">{c.license_text.clone()}</p>
                        <p class="history-meta">{c.latest_text.clone()}</p>
                        <p class="history-meta">{format!("{} edições, {} disponíveis", c.edition_count, c.published_count)}</p>
                        {warning(c.license_warning.clone(), "ct-list-license")}
                        <div class="form-actions"><button type="button" class="secondary-button" aria-label=label
                            on:click=move |_| t.open_catalog(id.clone())>"Abrir"</button></div>
                    </li>
                }
            }).collect_view()}
        </ul>
        <details class="ct-details" hidden=move || !t.can().manage>
            <summary>"Cadastrar catálogo"</summary>
            {form("ct-new-submit", "Cadastrar catálogo", NEW_CATALOG, move || t.create_catalog())}
        </details>
    }
    .into_any();
    card("ct-list-title", "Catálogos da empresa", body)
}

fn edition_row(e: EditionSummary) -> AnyView {
    let t = ct();
    let id = e.id.clone();
    let status = if e.withdrawn {
        "withdrawn"
    } else if e.status == "published" {
        "active"
    } else {
        "pending"
    };
    let open = format!("Abrir edição {}", e.label);
    view! {
        <li data-outdated=e.outdated.to_string()>
            <p class="documents-name"><strong>{e.label.clone()}</strong>
                <span class="documents-badge" data-status=status>{e.status_label.clone()}</span></p>
            <p class=if e.outdated { "history-meta ct-stale" } else { "history-meta" }>{e.freshness_text.clone()}</p>
            <p class="history-meta" hidden=e.item_count.is_none()>{format!("{} itens", e.item_count.unwrap_or_default())}</p>
            <p class="history-meta" hidden=e.withdrawn_reason.is_none()>{format!("Motivo da retirada: {}", e.withdrawn_reason.clone().unwrap_or_default())}</p>
            <div class="form-actions"><button type="button" class="secondary-button" aria-label=open
                on:click=move |_| t.open_edition(id.clone())>"Abrir edição"</button></div>
        </li>
    }
    .into_any()
}

pub(super) fn catalog_panel() -> AnyView {
    let t = ct();
    let editing = move || !t.get("ct-edit-open").is_empty();
    view! {
        <div class="parties-part" hidden=move || t.catalog().is_none()>
            <section class="documents-card" aria-labelledby="ct-catalog-title">
                <h2 id="ct-catalog-title" tabindex="-1">{move || t.catalog().map(|c| c.name).unwrap_or_default()}</h2>
                <p class="history-meta">{move || t.catalog().map(|c| format!("Origem: {}", c.source_name)).unwrap_or_default()}</p>
                <p class="history-meta">{move || t.catalog().map(|c| c.license_text).unwrap_or_default()}</p>
                <p class="history-meta">{move || t.catalog().map(|c| format!("Aviso de desatualizada após {} meses sem edição mais nova.", c.staleness_months)).unwrap_or_default()}</p>
                {move || warning(t.catalog().and_then(|c| c.license_warning), "ct-license-warning")}
                <div class="form-actions" hidden=move || !t.can().manage || editing()>
                    <button id="ct-edit-start" type="button" class="secondary-button" on:click=move |_| t.start_edit()>"Alterar dados do catálogo"</button>
                </div>
                <div class="parties-part" hidden=move || !editing()>
                    {form("ct-edit-submit", "Salvar catálogo", EDIT_CATALOG, move || t.update_catalog())}
                </div>
                <h3>"Edições"</h3>
                <p hidden=move || t.catalog().is_some_and(|c| !c.editions.is_empty())>"Nenhuma edição. Crie a primeira com competência, local e regime."</p>
                <ul id="ct-editions" class="documents-list">
                    {move || t.catalog().map(|c| c.editions).unwrap_or_default().into_iter().map(edition_row).collect_view()}
                </ul>
                <details class="ct-details" hidden=move || !t.can().manage>
                    <summary>"Criar edição"</summary>
                    <p class="field-hint">"Para corrigir uma edição já disponibilizada, crie outra com a mesma competência, local e regime: ela recebe a próxima revisão e a anterior continua consultável."</p>
                    {form("ct-ed-submit", "Criar edição", EDITION, move || t.create_edition())}
                </details>
                <h3>"Comparar e acompanhar"</h3>
                {form("ct-cmp-submit", "Comparar edições", COMPARE, move || t.compare())}
                <form novalidate=true on:submit=move |e: ev::SubmitEvent| { e.prevent_default(); t.history(t.take("ct-cmp-code")); }>
                    {fields(CODE)}
                    <div class="form-actions"><button id="ct-code-submit" type="submit" class="secondary-button">"Ver histórico do código"</button></div>
                </form>
                <h3>"Conversões de unidade"</h3>
                <p class="field-hint">"Quando um código muda de unidade entre edições, a nova edição só é aceita com a conversão registrada. Conversões não mudam depois de registradas."</p>
                <ul id="ct-conversions" class="documents-list">
                    {move || t.catalog().map(|c| c.conversions).unwrap_or_default().into_iter().map(conversion_item).collect_view()}
                </ul>
                <details id="ct-cv-box" class="ct-details" hidden=move || !t.can().manage
                    prop:open=move || !t.get("ct-cv-code").is_empty()>
                    <summary>"Registrar conversão"</summary>
                    {form("ct-cv-submit", "Registrar conversão", CONVERSION, move || t.register_conversion())}
                </details>
            </section>
        </div>
    }
    .into_any()
}

fn conversion_item(c: ConversionView) -> AnyView {
    view! {
        <li>
            <p class="documents-name"><strong>{format!("{}: {}", c.code, c.text)}</strong></p>
            <p class="history-meta">{c.justification.clone()}</p>
            <p class="history-meta" hidden=c.author.is_none()>{format!("Registrada por {}", c.author.clone().unwrap_or_default())}</p>
        </li>
    }
    .into_any()
}

fn items_table(items: Vec<ItemView>) -> AnyView {
    view! {
        <div class="tc-table-wrap" tabindex="0" role="region" aria-label="Itens da edição">
            <table id="ct-items" class="tc-table">
                <thead><tr><th scope="col">"Código"</th><th scope="col">"Descrição"</th><th scope="col">"Categoria"</th><th scope="col">"Unidade"</th><th scope="col">"Preço unitário"</th></tr></thead>
                <tbody>
                    {items.into_iter().map(|i| view! {
                        <tr data-code=i.code.clone()>
                            <td>{i.code.clone()}</td><td>{i.description}</td><td>{i.category_label}</td><td>{i.unit}</td>
                            <td class=if i.price.is_empty() { "ct-unpriced" } else { "ct-price" }>{i.price_text}</td>
                        </tr>
                    }).collect_view()}
                </tbody>
            </table>
        </div>
    }
    .into_any()
}

fn pager(page: u32, pages: u32, label: &'static str) -> AnyView {
    let t = ct();
    view! {
        <nav class="form-actions" aria-label=label hidden=pages <= 1>
            <button type="button" class="secondary-button" disabled=page == 0 on:click=move |_| t.page(page.saturating_sub(1))>"Página anterior"</button>
            <span class="history-meta">{format!("Página {} de {}", page + 1, pages)}</span>
            <button type="button" class="secondary-button" disabled=page + 1 >= pages on:click=move |_| t.page(page + 1)>"Próxima página"</button>
        </nav>
    }
    .into_any()
}

fn diff_table(c: &ComparisonView, id: &'static str) -> AnyView {
    view! {
        <p class="tc-summary">{format!("Incluídos: {}. Excluídos: {}. Alterados: {}. Sem mudança: {}.", c.added, c.removed, c.changed, c.same)}</p>
        <div class="tc-table-wrap" tabindex="0" role="region" aria-label="Diferenças entre as edições">
            <table id=id class="tc-table ct-diff">
                <thead><tr><th scope="col">"Código"</th><th scope="col">"Mudança"</th><th scope="col">"Antes"</th><th scope="col">"Depois"</th><th scope="col">"Diferença"</th></tr></thead>
                <tbody>
                    {c.rows.clone().into_iter().map(|r| view! {
                        <tr data-kind=r.kind.clone() data-code=r.code.clone()>
                            <td data-label="Código">{r.code.clone()}<br/><span class="history-meta">{r.description}</span></td>
                            <td data-label="Mudança">{r.kind_label}</td><td data-label="Antes">{r.before_text}</td><td data-label="Depois">{r.after_text}</td>
                            <td data-label="Diferença">{r.difference_text}<span class="history-meta" hidden=r.note.is_empty()><br/>{r.note.clone()}</span></td>
                        </tr>
                    }).collect_view()}
                </tbody>
            </table>
        </div>
    }
    .into_any()
}

fn import_card(i: ImportView) -> AnyView {
    let t = ct();
    let (for_discard, for_revalidate, for_publish) = (i.clone(), i.clone(), i.clone());
    let status = match i.status.as_str() {
        "ready" | "published" => "active",
        "validating" => "pending",
        _ => "withdrawn",
    };
    view! {
        <section id="ct-import" class="ct-import" aria-labelledby="ct-import-title" data-status=i.status.clone()>
            <h3 id="ct-import-title">{format!("Importação: {}", i.status_label)}</h3>
            <p class="documents-name"><strong>{i.file_text.clone()}</strong>
                <span class="documents-badge" data-status=status>{i.status_label.clone()}</span></p>
            <p class="history-meta">{format!("Números: {}", i.convention_label)}</p>
            <p class="history-meta" hidden=i.author.is_none()>{format!("Enviado por {}", i.author.clone().unwrap_or_default())}</p>
            <p class="history-meta" hidden=i.row_count.is_none()>{format!("{} linhas, {} com problema", i.row_count.unwrap_or_default(), i.error_count.unwrap_or_default())}</p>
            <ul class="tc-notes" hidden=i.counts.is_empty()>
                {i.counts.iter().map(|c| view! { <li>{format!("{}: {}", c.label, c.count)}</li> }).collect_view()}
            </ul>
            <p id="ct-import-failure" class="ct-warning" hidden=i.failure_text.is_none()>{i.failure_text.clone().unwrap_or_default()}</p>
            <p class="history-meta" hidden=i.discarded_reason.is_none()>{format!("Motivo do descarte: {}", i.discarded_reason.clone().unwrap_or_default())}</p>
            <details class="ct-proof">
                <summary>"Identificação técnica do arquivo"</summary>
                <p class="history-meta ct-hash" hidden=i.content_hash.is_empty()>{format!("Conteúdo conferido (SHA-256): {}", i.content_hash)}</p>
                <p class="history-meta ct-hash">{format!("Arquivo recebido (SHA-256): {}", i.file_sha256)}</p>
            </details>
            <div hidden=i.problems.is_empty()>
                <h4>"Linhas com problema"</h4>
                <p class="field-hint">"Nenhuma linha foi disponibilizada. Corrija o arquivo e envie de novo depois de descartar esta importação, ou registre a conversão indicada e confira o mesmo arquivo de novo."</p>
                <ul id="ct-problems" class="documents-list">
                    {i.problems.clone().into_iter().map(|p| {
                        let need = p.conversion.clone();
                        view! {
                            <li data-line=p.line.to_string()>
                                <p class="documents-name"><strong>{format!("Linha {}", p.line)}</strong></p>
                                <p class="history-meta ct-raw">{p.raw.clone()}</p>
                                <ul class="tc-missing">{p.problems.iter().map(|m| view! { <li>{m.clone()}</li> }).collect_view()}</ul>
                                {need.map(|n| {
                                    let label = format!("Registrar conversão de {} para {} em {}", n.from_unit.symbol(), n.to_unit.symbol(), n.code);
                                    view! { <div class="form-actions" hidden=move || !t.can().manage>
                                        <button type="button" class="secondary-button" on:click=move |_| t.prepare_conversion(&n)>{label}</button></div> }
                                })}
                            </li>
                        }
                    }).collect_view()}
                </ul>
                <p class="history-meta" hidden=i.problems_hidden == 0>{format!("Outras {} linhas com problema não aparecem aqui; corrija as mostradas e confira de novo.", i.problems_hidden)}</p>
            </div>
            {i.preview.as_ref().map(|p| view! {
                <div><h4>{format!("Comparação com {}", p.from.label)}</h4>{diff_table(p, "ct-preview")}
                    <p class="field-hint" hidden=p.total <= 50>"A prévia mostra as 50 primeiras diferenças. Depois de disponibilizar, compare as edições para ver todas."</p></div>
            })}
            <div class="form-actions">
                <button id="ct-revalidate" type="button" class="secondary-button" hidden=!i.can_revalidate disabled=move || t.busy.get()
                    on:click=move |_| t.revalidate(&for_revalidate)>"Conferir o mesmo arquivo de novo"</button>
                <button id="ct-discard" type="button" class="secondary-button" hidden=!i.can_discard
                    on:click=move |_| t.start(Act::Discard, for_discard.id.clone(), for_discard.version)>"Descartar importação"</button>
            </div>
            <div class="ct-publish" hidden=i.status != "ready">
                <h4>"Revisão e disponibilização"</h4>
                <p id="ct-publish-block" class="ct-warning" hidden=i.publish_block.is_none()>{i.publish_block.clone().unwrap_or_default()}</p>
                <div hidden=!i.can_publish>
                    <p class="field-hint">"Ao disponibilizar, todos os itens ficam consultáveis de uma vez e a edição não muda mais. Se outra pessoa conferir um arquivo diferente enquanto você revisa, a disponibilização é recusada e você revisa de novo."</p>
                    <div class="field ct-check"><input id="ct-pub-reviewed" type="checkbox" prop:checked=move || t.reviewed.get()
                        on:change=move |e| t.reviewed.set(event_target_checked(&e))/>
                        <label for="ct-pub-reviewed">"Conferi os itens, as contagens e a comparação com a edição anterior"</label></div>
                    <div class="form-actions"><button id="ct-publish" type="button" class="primary-button" disabled=move || t.busy.get()
                        on:click=move |_| t.publish(&for_publish)>"Disponibilizar edição"</button></div>
                </div>
            </div>
        </section>
    }
    .into_any()
}

pub(super) fn edition_panel() -> AnyView {
    let t = ct();
    let e = move || t.edition();
    view! {
        <div class="parties-part" hidden=move || e().is_none()>
            <section class="documents-card" aria-labelledby="ct-edition-title">
                <h2 id="ct-edition-title" tabindex="-1">{move || e().map(|e| format!("{}: {}", e.catalog_name, e.summary.label)).unwrap_or_default()}</h2>
                <p id="ct-origin" class="ct-origin">{move || e().map(|e| e.origin_text).unwrap_or_default()}</p>
                <p id="ct-freshness" class=move || if e().is_some_and(|e| e.summary.outdated) { "ct-warning" } else { "history-meta" }>
                    {move || e().map(|e| e.summary.freshness_text).unwrap_or_default()}</p>
                {move || warning(e().and_then(|e| e.license_warning), "ct-edition-license")}
                <p id="ct-edition-published-license" class="history-meta" hidden=move || e().is_none_or(|e| e.published_license.is_none())>{move || e().and_then(|e| e.published_license).unwrap_or_default()}</p>
                <p class="history-meta">{move || e().and_then(|e| e.published_text).unwrap_or_default()}</p>
                <p class="ct-warning" hidden=move || e().is_none_or(|e| !e.summary.withdrawn)>
                    {move || e().map(|e| format!("Retirada de novas escolhas. Motivo: {}. Os preços continuam consultáveis para histórico.", e.summary.withdrawn_reason.unwrap_or_default())).unwrap_or_default()}</p>
                <div class="form-actions" hidden=move || e().is_none_or(|e| !e.can_withdraw)>
                    <button id="ct-withdraw" type="button" class="secondary-button"
                        on:click=move |_| if let Some(e) = e() { t.start(Act::Withdraw, e.summary.id, e.summary.version) }>"Retirar de novas escolhas"</button>
                </div>
                <div class="parties-part" hidden=move || e().is_none_or(|e| e.summary.status != "published")>
                    <h3>"Itens"</h3>
                    <form class="parties-filters" novalidate=true on:submit=move |ev: ev::SubmitEvent| { ev.prevent_default(); t.find(); }>
                        {fields(FIND)}
                        <div class="form-actions"><button id="ct-find" type="submit" class="secondary-button">"Buscar"</button></div>
                    </form>
                    <p class="history-meta">{move || e().map(|e| format!("{} itens encontrados.", e.total)).unwrap_or_default()}</p>
                    {move || e().map(|e| items_table(e.items))}
                    {move || e().map(|e| pager(e.page, e.pages, "Páginas de itens"))}
                </div>
                <div class="parties-part" hidden=move || e().is_none_or(|e| !e.can_import)>
                    <h3>"Enviar arquivo"</h3>
                    <p class="field-hint">"CSV em UTF-8, separado por ponto e vírgula, com a primeira linha codigo;descricao;categoria;unidade;preco_unitario. Categorias: material, mao_de_obra, equipamento, servico, transporte. Preço vazio é item sem preço; zero é recusado. Até 4 MiB e 20.000 itens."</p>
                    <form novalidate=true on:submit=move |ev: ev::SubmitEvent| { ev.prevent_default(); t.submit_import(); }>
                        <div class="documents-grid">
                            <div class="field"><label for="ct-imp-file">"Arquivo CSV"</label>
                                <input id="ct-imp-file" type="file" accept=".csv,text/csv"
                                    on:change=move |ev| t.set("ct-imp-file-name", event_target_value(&ev))/></div>
                        </div>
                        {fields(IMPORT)}
                        <div class="form-actions"><button id="ct-imp-submit" type="submit" class="primary-button" disabled=move || t.busy.get()>"Enviar e conferir"</button></div>
                    </form>
                </div>
                {move || e().and_then(|e| e.import).map(import_card)}
                <details class="ct-details" hidden=move || e().is_none_or(|e| e.past_imports.is_empty())>
                    <summary>"Importações anteriores desta edição"</summary>
                    <ul class="documents-list">
                        {move || e().map(|e| e.past_imports).unwrap_or_default().into_iter().map(|i| view! {
                            <li><p class="documents-name"><strong>{i.file_text.clone()}</strong>
                                <span class="documents-badge" data-status="withdrawn">{i.status_label.clone()}</span></p>
                                <p class="history-meta">{format!("Enviado em {}", i.created_text)}</p>
                                <p class="history-meta" hidden=i.discarded_reason.is_none()>{format!("Motivo do descarte: {}", i.discarded_reason.clone().unwrap_or_default())}</p>
                                <p class="history-meta" hidden=i.failure_text.is_none()>{i.failure_text.clone().unwrap_or_default()}</p></li>
                        }).collect_view()}
                    </ul>
                </details>
            </section>
        </div>
    }
    .into_any()
}

pub(super) fn comparison_panel() -> AnyView {
    let t = ct();
    let c = move || t.with(|s| s.comparison.clone()).flatten();
    view! {
        <div class="parties-part" hidden=move || c().is_none()>
            <section class="documents-card" aria-labelledby="ct-compare-title">
                <h2 id="ct-compare-title" tabindex="-1">"Comparação entre edições"</h2>
                <p class="ct-origin">{move || c().map(|c| format!("De: {}", c.from.label)).unwrap_or_default()}</p>
                <p class="ct-origin">{move || c().map(|c| format!("Para: {}", c.to.label)).unwrap_or_default()}</p>
                <p class="field-hint">"Diferenças em reais por unidade da edição de destino. Quando a unidade mudou, o preço anterior é convertido pela conversão registrada; sem ela, os preços não são comparados."</p>
                {move || c().map(|c| diff_table(&c, "ct-diff"))}
                {move || c().map(|c| pager(c.page, c.pages, "Páginas da comparação"))}
            </section>
        </div>
    }
    .into_any()
}

pub(super) fn history_panel() -> AnyView {
    let t = ct();
    let h = move || t.with(|s| s.history.clone()).flatten();
    view! {
        <div class="parties-part" hidden=move || h().is_none()>
            <section class="documents-card" aria-labelledby="ct-history-title">
                <h2 id="ct-history-title" tabindex="-1">{move || h().map(|h| format!("Histórico do código {}", h.code)).unwrap_or_default()}</h2>
                <p hidden=move || h().is_none_or(|h| !h.points.is_empty())>"O código não aparece em nenhuma edição disponibilizada deste catálogo."</p>
                <ul id="ct-history" class="documents-list">
                    {move || h().map(|h| h.points).unwrap_or_default().into_iter().map(|p| view! {
                        <li><p class="documents-name"><strong>{format!("{} por {}", p.price_text, p.unit)}</strong></p>
                            <p class="history-meta ct-origin">{p.label.clone()}</p>
                            <p class="history-meta">{p.description.clone()}</p>
                            <p class="history-meta" hidden=!p.withdrawn>"Edição retirada de novas escolhas."</p></li>
                    }).collect_view()}
                </ul>
                <ul class="documents-list">
                    {move || h().map(|h| h.conversions).unwrap_or_default().into_iter().map(conversion_item).collect_view()}
                </ul>
            </section>
        </div>
    }
    .into_any()
}

pub(super) fn people_panel() -> AnyView {
    let t = ct();
    let list = move || t.with(|s| s.people.clone()).unwrap_or_default();
    view! {
        <div class="parties-part" hidden=move || !t.can().administer>
            <section class="documents-card" aria-labelledby="ct-people-title">
                <h2 id="ct-people-title" tabindex="-1">"Permissões de catálogo"</h2>
                <p class="field-hint">"O administrador consulta os catálogos, mas só prepara ou disponibiliza com a permissão concedida. Quem preparou a edição, enviou o arquivo ou registrou conversão usada não a disponibiliza."</p>
                <ul id="ct-people" class="documents-list">
                    {move || list().into_iter().map(|p| view! {
                        <li><p class="documents-name"><strong>{p.email.clone()}</strong></p>
                            <p class="history-meta">{
                                let granted: Vec<String> = p.grants.iter().filter(|g| g.granted).map(|g| g.label.clone()).collect();
                                if granted.is_empty() { "Nenhuma permissão de catálogo".to_owned() } else { granted.join(", ") }
                            }</p></li>
                    }).collect_view()}
                </ul>
                <form novalidate=true on:submit=move |e: ev::SubmitEvent| e.prevent_default()>
                    {fields(PERMISSION)}
                    <div class="form-actions">
                        <button id="ct-perm-grant" type="button" class="primary-button" disabled=move || t.busy.get() on:click=move |_| t.set_capability(true)>"Conceder"</button>
                        <button id="ct-perm-revoke" type="button" class="secondary-button" disabled=move || t.busy.get() on:click=move |_| t.set_capability(false)>"Retirar"</button>
                    </div>
                </form>
            </section>
        </div>
    }
    .into_any()
}

pub(super) fn act_panel() -> AnyView {
    let t = ct();
    let title = move || match t.acting.get() {
        Some((Act::Discard, ..)) => "Descartar importação",
        Some((Act::Withdraw, ..)) => "Retirar edição de novas escolhas",
        None => "",
    };
    let hint = move || match t.acting.get() {
        Some((Act::Discard, ..)) => {
            "As linhas continuam guardadas como registro e nada é disponibilizado. Depois você pode enviar outro arquivo."
        }
        Some((Act::Withdraw, ..)) => {
            "A edição deixa de ser oferecida para novas escolhas, mas continua consultável com os mesmos preços. Não é possível desfazer."
        }
        None => "",
    };
    view! {
        <div class="parties-part" hidden=move || t.acting.get().is_none()>
            <section class="documents-card ct-act" aria-labelledby="ct-act-title">
                <h2 id="ct-act-title" tabindex="-1">{title}</h2>
                <p>{hint}</p>
                <form novalidate=true on:submit=move |e: ev::SubmitEvent| { e.prevent_default(); t.submit_act(); }>
                    {fields(ACT)}
                    <div class="form-actions">
                        <button id="ct-act-submit" type="submit" class="primary-button" disabled=move || t.busy.get()>"Confirmar"</button>
                        <button type="button" class="secondary-button" on:click=move |_| t.cancel_act()>"Cancelar"</button>
                    </div>
                </form>
            </section>
        </div>
    }
    .into_any()
}
