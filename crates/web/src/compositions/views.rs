//! Telas de composições: conjuntos de parâmetros, lista, composição com revisões, memória
//! por categoria, painel de preço por conjunto, comparação, dependentes e editor do
//! rascunho. Custo informado aparece numa faixa própria com a origem do valor.
use super::model::{Compositions, EDIT_SET_IDS, NEW_SET_IDS};
use canteiro_contracts::compositions::*;
use canteiro_domain::composition::{
    ApplyMode, ComponentCategory, CompositionKind, EquipmentUse, PriceBasis,
};
use canteiro_domain::units::MeasureUnit;
use leptos::{ev, prelude::*};

fn cp() -> Compositions {
    expect_context::<Compositions>()
}

type Options = fn(&CompositionsState) -> Vec<(String, String)>;

#[derive(Clone, Copy)]
enum Kind {
    Text,
    Area,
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
fn modes(_: &CompositionsState) -> Vec<(String, String)> {
    choose(
        ApplyMode::ALL
            .iter()
            .map(|m| (m.as_str().into(), m.label().into())),
        "Escolha",
    )
}
fn kinds(_: &CompositionsState) -> Vec<(String, String)> {
    choose(
        CompositionKind::ALL
            .iter()
            .map(|k| (k.as_str().into(), k.label().into())),
        "Escolha",
    )
}
fn units(_: &CompositionsState) -> Vec<(String, String)> {
    choose(
        MeasureUnit::ALL
            .iter()
            .map(|u| (u.symbol().into(), u.symbol().into())),
        "Escolha",
    )
}
fn editions(s: &CompositionsState) -> Vec<(String, String)> {
    choose(
        s.editions.iter().map(|e| (e.id.clone(), e.label.clone())),
        "Escolha a edição do catálogo",
    )
}
fn bases(_: &CompositionsState) -> Vec<(String, String)> {
    choose(
        PriceBasis::ALL
            .iter()
            .map(|b| (b.as_str().into(), b.label().into())),
        "Escolha",
    )
}

macro_rules! set_specs {
    ($name:ident, $ids:ident) => {
        const $name: &[Spec] = &[
            Spec(
                $ids[0],
                "Nome do conjunto",
                "Exemplo: Obra privada fictícia com BDI próprio.",
                Kind::Text,
            ),
            Spec(
                $ids[1],
                "Data-base dos preços",
                "Mês e ano a que os valores se referem.",
                Kind::Month,
            ),
            Spec(
                $ids[2],
                "Tabela de referência",
                "De onde vêm os parâmetros: tabela própria, cotação ou referência pública.",
                Kind::Text,
            ),
            Spec(
                $ids[3],
                "Salário de referência (opcional)",
                "Em reais. Só aparece na memória; o custo da mão de obra vem do catálogo.",
                Kind::Number,
            ),
            Spec(
                $ids[4],
                "Horas por mês (opcional)",
                "Usadas com o salário para mostrar o custo horário de referência.",
                Kind::Number,
            ),
            Spec(
                $ids[5],
                "Encargos sobre mão de obra (%)",
                "Obrigatório quando os encargos são aplicados.",
                Kind::Number,
            ),
            Spec(
                $ids[6],
                "Encargos",
                "Já incorporados: o preço do catálogo já tem os encargos e nada é somado.",
                Kind::Choice(modes),
            ),
            Spec(
                $ids[7],
                "BDI (%)",
                "Informe mesmo que seja 0.",
                Kind::Number,
            ),
            Spec(
                $ids[8],
                "BDI",
                "Já incorporado: o BDI não é aplicado de novo sobre o custo.",
                Kind::Choice(modes),
            ),
            Spec(
                $ids[9],
                "Desconto (%)",
                "De 0 a 100. Com 100%, o item fica identificado como gratuito.",
                Kind::Number,
            ),
            Spec(
                $ids[10],
                "Juros de equipamento (%) (opcional)",
                "Registrado com o conjunto; nenhuma fórmula de juros é aplicada nesta versão.",
                Kind::Number,
            ),
        ];
    };
}
set_specs!(NEW_SET, NEW_SET_IDS);
set_specs!(EDIT_SET, EDIT_SET_IDS);

const NEW_COMPOSITION: &[Spec] = &[
    Spec(
        "cp-cc-code",
        "Código",
        "Letras, números, ponto, barra ou hífen. Não muda depois.",
        Kind::Text,
    ),
    Spec("cp-cc-description", "Descrição", "", Kind::Text),
    Spec("cp-cc-unit", "Unidade do serviço", "", Kind::Choice(units)),
    Spec("cp-cc-kind", "Tipo", "", Kind::Choice(kinds)),
    Spec(
        "cp-cc-edition",
        "Edição do catálogo",
        "Os preços dos insumos vêm desta edição. Para usar outra, salve o rascunho com a nova edição.",
        Kind::Choice(editions),
    ),
];
const DRAFT_HEAD: &[Spec] = &[
    Spec(
        "cp-dr-edition",
        "Edição do catálogo",
        "Só edições disponibilizadas e não retiradas.",
        Kind::Choice(editions),
    ),
    Spec(
        "cp-dr-productivity",
        "Produtividade da equipe (unidades por hora)",
        "Obrigatória quando há integrantes de equipe: o custo da equipe é dividido por ela.",
        Kind::Number,
    ),
];
const INFORMED: &[Spec] = &[
    Spec(
        "cp-dr-cost",
        "Custo informado (R$ por unidade)",
        "Substitui a fórmula: os componentes ficam só como apoio.",
        Kind::Number,
    ),
    Spec(
        "cp-dr-basis",
        "O valor informado é",
        "Preço de venda já contém BDI e não recebe BDI de novo.",
        Kind::Choice(bases),
    ),
    Spec(
        "cp-dr-origin",
        "Origem do valor",
        "Fonte, cotação ou documento. Aparece junto com o valor.",
        Kind::Area,
    ),
];
const ARCHIVE: &[Spec] = &[Spec(
    "cp-ar-reason",
    "Motivo do arquivamento",
    "Ao menos 10 caracteres. Fica no histórico.",
    Kind::Area,
)];
const USES: &[Spec] = &[Spec(
    "cp-use-code",
    "Código do item",
    "Lista as revisões de composições que usam o código.",
    Kind::Text,
)];

fn spec_view(spec: &'static Spec) -> AnyView {
    let t = cp();
    let Spec(id, label, hint, kind) = spec;
    let (id, label, hint) = (*id, *label, *hint);
    let hint_view = (!hint.is_empty())
        .then(|| view! { <p id=format!("{id}-hint") class="field-hint">{hint}</p> });
    let described = (!hint.is_empty()).then(|| format!("{id}-hint"));
    let value = move || t.get(id);
    let write = move |e: ev::Event| t.set(id, event_target_value(&e));
    let input = |kind: &'static str, mode: Option<&'static str>| {
        view! { <input id=id type=kind inputmode=mode maxlength="300" aria-describedby=described.clone() prop:value=value on:input=write/> }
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
            <textarea id=id rows="2" maxlength="500" aria-describedby=described.clone() prop:value=value on:input=write></textarea>
        }
        .into_any(),
        Kind::Month => input("month", None),
        Kind::Number => input("text", Some("decimal")),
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
    let t = cp();
    view! {
        <form novalidate=true on:submit=move |e: ev::SubmitEvent| { e.prevent_default(); submit(); }>
            {fields(specs)}
            <div class="form-actions"><button id=id type="submit" class="primary-button" disabled=move || t.busy.get()>{label}</button></div>
        </form>
    }
    .into_any()
}

fn note(text: Option<String>, class: &'static str) -> AnyView {
    view! { <p class=class role="note" hidden=text.is_none()>{text.clone().unwrap_or_default()}</p> }
        .into_any()
}

fn badge(status: &str, label: String) -> AnyView {
    let data = match status {
        "published" => "active",
        "superseded" => "withdrawn",
        _ => "pending",
    };
    view! { <span class="documents-badge" data-status=data>{label}</span> }.into_any()
}

pub(super) fn sets_panel() -> AnyView {
    let t = cp();
    let sets = move || t.with(|s| s.parameter_sets.clone()).unwrap_or_default();
    let body = view! {
        <p class="field-hint">"Cada conjunto reúne data-base, encargos, BDI e desconto. Um orçamento escolherá o conjunto e a revisão; publicar uma revisão nova não muda os cálculos já registrados com a anterior."</p>
        <p hidden=move || !sets().is_empty()>"Nenhum conjunto de parâmetros cadastrado."</p>
        <ul id="cp-sets" class="documents-list">
            {move || sets().into_iter().map(|set| {
                let derive = (set.id.clone(), set.version);
                let can_derive = t.can().manage
                    && set.revisions.iter().any(|r| r.status == "published")
                    && !set.revisions.iter().any(|r| r.status == "draft");
                let label = format!("Nova revisão de {}", set.name);
                view! {
                    <li data-set=set.name.clone()>
                        <p class="documents-name"><strong>{set.name.clone()}</strong></p>
                        <p class="history-meta">{set.current_label.clone()}</p>
                        {set.revisions.iter().map(|r| revision_of_set(&set, r)).collect_view()}
                        <div class="form-actions" hidden=!can_derive>
                            <button type="button" class="secondary-button" aria-label=label
                                on:click=move |_| t.derive_set(derive.0.clone(), derive.1)>"Criar nova revisão"</button>
                        </div>
                    </li>
                }
            }).collect_view()}
        </ul>
        <div class="parties-part" hidden=move || t.editing_set.get().is_none()>
            <h3 id="cp-ed-title">"Alterar rascunho de parâmetros"</h3>
            {form("cp-ed-submit", "Salvar rascunho", EDIT_SET, move || t.save_set())}
        </div>
        <details class="ct-details" hidden=move || !t.can().manage>
            <summary>"Cadastrar conjunto de parâmetros"</summary>
            <p class="field-hint">"Nenhum valor vem preenchido. Outra pessoa com a permissão de revisão publica a primeira revisão."</p>
            {form("cp-new-submit", "Cadastrar conjunto", NEW_SET, move || t.create_set())}
        </details>
    }
    .into_any();
    card("cp-sets-title", "Conjuntos de parâmetros", body)
}

fn revision_of_set(set: &ParameterSetView, r: &ParameterRevisionView) -> AnyView {
    let t = cp();
    let draft = r.status == "draft";
    let (set_for_edit, r_for_edit) = (set.clone(), r.clone());
    let publish = (set.id.clone(), r.revision, r.version);
    let can_publish = draft && t.can().review && r.publish_block.is_none();
    view! {
        <div class="cp-revision" data-status=r.status.clone()>
            <p class="history-meta">{format!("Revisão {} ", r.revision)}{badge(&r.status, r.status_label.clone())}</p>
            <ul class="cp-lines">{r.lines.iter().map(|l| view! { <li>{l.clone()}</li> }).collect_view()}</ul>
            <p class="history-meta">{r.author_text.clone()}</p>
            {note(r.publish_block.clone(), "ct-warning")}
            {effects_view(&set.id, &r.effects)}
            <div class="form-actions" hidden=!draft>
                <button type="button" class="secondary-button" hidden=!t.can().manage
                    on:click=move |_| t.edit_set(&set_for_edit, &r_for_edit)>"Alterar rascunho"</button>
                <button type="button" class="primary-button" hidden=!can_publish disabled=move || t.busy.get()
                    on:click=move |_| t.publish_set(publish.0.clone(), publish.1, publish.2)>"Publicar revisão"</button>
            </div>
        </div>
    }
    .into_any()
}

/// Prévia do rascunho de conjunto (ORC18): efeito no PU das composições publicadas.
fn effects_view(set_id: &str, effects: &[EffectView]) -> AnyView {
    if effects.is_empty() {
        return ().into_any();
    }
    view! {
        <p class="field-hint">"Prévia do efeito deste rascunho nas composições publicadas. Nada é registrado até outra pessoa publicar."</p>
        <div class="tc-table-wrap" tabindex="0" role="region" aria-label="Efeito do rascunho no preço unitário">
            <table id=format!("cp-effects-{set_id}") class="tc-table cp-effects">
                <thead><tr><th scope="col">"Composição"</th><th scope="col">"PU publicado"</th><th scope="col">"PU com o rascunho"</th><th scope="col">"Diferença"</th></tr></thead>
                <tbody>{effects.iter().map(|e| view! {
                    <tr><td>{e.code.clone()}</td><td class="ct-price">{e.before.clone()}</td><td class="ct-price">{e.after.clone()}</td><td class="ct-price">{e.difference.clone()}</td></tr>
                }).collect_view()}</tbody>
            </table>
        </div>
    }
    .into_any()
}

pub(super) fn list_panel() -> AnyView {
    let t = cp();
    let list = move || t.with(|s| s.compositions.clone()).unwrap_or_default();
    let body = view! {
        <p hidden=move || !list().is_empty()>"Nenhuma composição cadastrada nesta empresa."</p>
        <ul id="cp-list" class="documents-list">
            {move || list().into_iter().map(|c| {
                let id = c.id.clone();
                let label = format!("Abrir composição {}", c.code);
                view! {
                    <li data-code=c.code.clone()>
                        <p class="documents-name"><strong>{format!("{} {}", c.code, c.description)}</strong></p>
                        <p class="history-meta">{format!("{}, {}. {}", c.kind_label, c.unit, c.status_label)}</p>
                        <p class="history-meta">{c.revision_text.clone()}</p>
                        <p class="history-meta">{c.mode_text.clone()}</p>
                        <div class="form-actions"><button type="button" class="secondary-button" aria-label=label
                            on:click=move |_| t.open(id.clone())>"Abrir"</button></div>
                    </li>
                }
            }).collect_view()}
        </ul>
        <details class="ct-details" hidden=move || !t.can().manage>
            <summary>"Cadastrar composição"</summary>
            {form("cp-cc-submit", "Cadastrar composição", NEW_COMPOSITION, move || t.create_composition())}
        </details>
        <h3>"Onde um item é usado"</h3>
        <form novalidate=true on:submit=move |e: ev::SubmitEvent| { e.prevent_default(); t.uses(); }>
            {fields(USES)}
            <div class="form-actions"><button id="cp-use-submit" type="submit" class="secondary-button">"Consultar usos"</button></div>
        </form>
        {move || t.with(|s| s.item_uses.clone()).flatten().map(|(code, uses)| view! {
            <div id="cp-uses">
                <p class="history-meta">{if uses.is_empty() { format!("Nenhuma composição usa o código {code}.") } else { format!("O código {code} é usado em:") }}</p>
                <ul class="cp-lines">{uses.into_iter().map(|u| view! { <li>{u.text}</li> }).collect_view()}</ul>
            </div>
        })}
    }
    .into_any();
    card("cp-list-title", "Composições", body)
}

fn memory(groups: Vec<MemoryGroupView>, id: String) -> AnyView {
    let empty = groups.is_empty();
    view! {
        <div class="cp-memory" id=id>
            <p class="field-hint" hidden=empty>"Valores mostrados com 6 casas. Cada linha é calculada com 10 casas e o custo direto é arredondado uma vez, a partir da soma; por isso a soma das linhas na tela pode diferir na última casa."</p>
            {groups.into_iter().map(|g| view! {
                <p class="cp-group">{format!("{}: subtotal {}", g.label, g.subtotal_text)}</p>
                <div class="tc-table-wrap" tabindex="0" role="region" aria-label=format!("Memória: {}", g.label)>
                    <table class="tc-table" data-category=g.category.as_str()>
                        <caption class="visually-hidden">{format!("{}: subtotal {}", g.label, g.subtotal_text)}</caption>
                        <thead><tr><th scope="col">"Nº"</th><th scope="col">"Componente"</th><th scope="col">"Cálculo"</th><th scope="col">"Valor"</th></tr></thead>
                        <tbody>
                            {g.lines.into_iter().map(|l| view! {
                                <tr data-counted=l.counted.to_string()>
                                    <td>{l.position}</td>
                                    <td>{l.label}</td>
                                    <td>{l.formula}<span class="cp-conversion" hidden=l.conversion.is_none()>{l.conversion.clone().map(|c| format!(" Conversão: {c}")).unwrap_or_default()}</span></td>
                                    <td class=if l.counted { "ct-price" } else { "ct-unpriced" }>{l.value_text}</td>
                                </tr>
                            }).collect_view()}
                        </tbody>
                    </table>
                </div>
            }).collect_view()}
        </div>
    }
    .into_any()
}

fn price_panel(p: PriceView, revision: i32) -> AnyView {
    let origin = if p.recorded {
        format!("Cálculo registrado na publicação. {}", p.recorded_text)
    } else {
        p.recorded_text.clone()
    };
    let id = format!("cp-price-{revision}-{}-{}", p.set_id, p.set_revision);
    let memory_id = format!("cp-memory-{revision}-{}-{}", p.set_id, p.set_revision);
    view! {
        <div class="cp-price" id=id data-recorded=p.recorded.to_string() data-free=p.free.to_string()>
            <h4>{p.set_label.clone()}</h4>
            <p class="history-meta">{origin}</p>
            {note(p.problem.clone(), "ct-warning")}
            <dl class="cp-totals" hidden=p.problem.is_some()>
                <dt>"Custo direto"</dt><dd class="ct-price">{p.direct_cost_text.clone()}</dd>
                <dt>"BDI"</dt><dd>{p.bdi_text.clone()}</dd>
                <dt>"Desconto"</dt><dd>{p.discount_text.clone()}</dd>
                <dt>"Preço unitário"</dt><dd class="ct-price cp-pu">{p.unit_price_text.clone()}</dd>
            </dl>
            <p class="cp-free" hidden=!p.free>"Item gratuito: desconto de 100%."</p>
            <p class="field-hint" hidden=p.note.is_empty()>{p.note.clone()}</p>
            {memory(p.groups, memory_id)}
        </div>
    }
    .into_any()
}

fn revision_panel(r: RevisionView) -> AnyView {
    let t = cp();
    let draft = r.status == "draft";
    let can_publish = draft && t.can().review && r.publish_block.is_none();
    let (revision, version) = (r.revision, r.version);
    let empty = r.prices.is_empty();
    view! {
        <article class="cp-rev" data-revision=r.revision data-status=r.status.clone()>
            <h3>{format!("Revisão {} ", r.revision)}{badge(&r.status, r.status_label.clone())}</h3>
            <p class="ct-origin">{format!("Preços da edição: {}", r.edition_label)}</p>
            <p class="cp-informed" role="note" hidden=r.informed_text.is_none()>
                <strong>"Custo informado. "</strong>{r.informed_text.clone().unwrap_or_default()}</p>
            <p class="history-meta" hidden=r.productivity_text.is_none()>{r.productivity_text.clone().unwrap_or_default()}</p>
            <p class="history-meta">{r.author_text.clone()}</p>
            {note(r.problem.clone(), "ct-warning")}
            <p class="field-hint" hidden=!empty>"Nenhum conjunto de parâmetros publicado: o preço aparece quando um conjunto for publicado."</p>
            {r.prices.into_iter().map(|p| price_panel(p, revision)).collect_view()}
            <div class="ct-publish" hidden=!draft>
                {note(r.publish_block.clone(), "ct-warning")}
                <div hidden=!can_publish>
                    <p class="field-hint">"Ao publicar, a revisão não muda mais e o cálculo com cada conjunto publicado é registrado. Composições que usam esta continuam na revisão que fixaram."</p>
                    <div class="form-actions"><button id=format!("cp-publish-{revision}") type="button" class="primary-button" disabled=move || t.busy.get()
                        on:click=move |_| t.publish(revision, version)>"Publicar revisão"</button></div>
                </div>
            </div>
        </article>
    }
    .into_any()
}

pub(super) fn detail_panel() -> AnyView {
    let t = cp();
    let d = move || t.detail();
    let can_derive = move || {
        t.can().manage
            && d().is_some_and(|d| {
                d.status == "active"
                    && d.revisions.iter().any(|r| r.status == "published")
                    && !d.revisions.iter().any(|r| r.status == "draft")
            })
    };
    view! {
        <div class="parties-part" hidden=move || d().is_none()>
            <section class="documents-card" aria-labelledby="cp-detail-title">
                <h2 id="cp-detail-title" tabindex="-1">{move || d().map(|d| format!("{} {}", d.code, d.description)).unwrap_or_default()}</h2>
                <p class="history-meta">{move || d().map(|d| format!("{}, {}. {}", d.kind_label, d.unit, d.status_label)).unwrap_or_default()}</p>
                <p class="ct-warning" hidden=move || d().is_none_or(|d| d.archived_reason.is_none())>
                    {move || d().and_then(|d| d.archived_reason).map(|r| format!("Arquivada: {r}")).unwrap_or_default()}</p>
                <div class="form-actions">
                    <button type="button" class="secondary-button" on:click=move |_| t.close()>"Voltar à lista"</button>
                    <button id="cp-derive" type="button" class="secondary-button" hidden=move || !can_derive() disabled=move || t.busy.get()
                        on:click=move |_| t.derive()>"Criar nova revisão"</button>
                </div>
                <h3>"Composições que usam esta"</h3>
                <p hidden=move || d().is_none_or(|d| !d.dependents.is_empty())>"Nenhuma composição usa esta."</p>
                <ul id="cp-dependents" class="cp-lines">
                    {move || d().map(|d| d.dependents).unwrap_or_default().into_iter().map(|u| view! { <li>{u.text}</li> }).collect_view()}
                </ul>
                {move || {
                    let mut drafts = 0;
                    d().map(|d| d.comparisons).unwrap_or_default().into_iter().map(|c| {
                        let id = if c.draft {
                            drafts += 1;
                            format!("cp-draft-comparison-{drafts}")
                        } else {
                            "cp-comparison".to_owned()
                        };
                        let heading = if c.draft { "Prévia com rascunho de conjunto" } else { "Comparação entre conjuntos" };
                        view! {
                            <h3>{heading}</h3>
                            <p class="history-meta">{c.title.clone()}</p>
                            <p class="field-hint">{c.note.clone()}</p>
                            <div class="tc-table-wrap" tabindex="0" role="region" aria-label=c.title.clone()>
                                <table id=id class="tc-table" data-draft=c.draft.to_string()>
                                    <thead><tr><th scope="col">"Parcela"</th><th scope="col">"Antes"</th><th scope="col">"Depois"</th><th scope="col">"Diferença"</th></tr></thead>
                                    <tbody>{c.lines.into_iter().map(|l| view! { <tr><td>{l.field}</td><td class="ct-price">{l.before}</td><td class="ct-price">{l.after}</td><td class="ct-price">{l.difference}</td></tr> }).collect_view()}</tbody>
                                </table>
                            </div>
                        }
                    }).collect_view()
                }}
                {editor()}
                {move || d().map(|d| d.revisions).unwrap_or_default().into_iter().map(revision_panel).collect_view()}
                <details class="ct-details" hidden=move || !t.can().manage || d().is_none_or(|d| d.status != "active")>
                    <summary>"Arquivar composição"</summary>
                    <p class="field-hint">"Arquivada, a composição não entra em novas composições. Revisões publicadas e cálculos continuam consultáveis. Composição usada por outra ativa não é arquivada."</p>
                    {form("cp-ar-submit", "Arquivar", ARCHIVE, move || t.archive())}
                </details>
            </section>
        </div>
    }
    .into_any()
}

fn row_input(
    id: String,
    label: &'static str,
    hint: &'static str,
    value: impl Fn() -> String + Send + Sync + 'static,
    write: impl Fn(String) + Send + Sync + 'static,
) -> AnyView {
    let hint_id = format!("{id}-hint");
    view! {
        <div class="field"><label for=id.clone()>{label}</label>
            <input id=id type="text" inputmode="decimal" maxlength="40" aria-describedby=hint_id.clone()
                prop:value=value on:input=move |e| write(event_target_value(&e))/>
            <p id=hint_id class="field-hint" hidden=hint.is_empty()>{hint}</p></div>
    }
    .into_any()
}

fn row_choice(
    id: String,
    label: &'static str,
    options: Vec<(String, String)>,
    value: impl Fn() -> String + Send + Sync + Clone + 'static,
    write: impl Fn(String) + Send + Sync + 'static,
) -> AnyView {
    view! {
        <div class="field"><label for=id.clone()>{label}</label>
            <select id=id prop:value=value.clone() on:change=move |e| write(event_target_value(&e))>
                {options.into_iter().map(|(v, l)| {
                    let selected = value() == v;
                    view! { <option value=v selected=selected>{l}</option> }
                }).collect_view()}
            </select></div>
    }
    .into_any()
}

fn categories(empty: &str) -> Vec<(String, String)> {
    choose(
        ComponentCategory::ALL
            .iter()
            .filter(|c| **c != ComponentCategory::Incidence)
            .map(|c| (c.as_str().into(), c.label().into())),
        empty,
    )
}

fn row_view(index: usize, kind: Option<ComponentKind>, total: usize) -> AnyView {
    let t = cp();
    let n = index + 1;
    let kind = kind.unwrap_or(ComponentKind::Item);
    let get = move |f: fn(&ComponentInput) -> String| {
        move || t.rows.with(|r| r.get(index).map(f).unwrap_or_default())
    };
    let id = |name: &str| format!("cp-row-{n}-{name}");
    let first = format!("cp-row-{n}-first");
    let main = match kind {
        ComponentKind::Item | ComponentKind::Crew | ComponentKind::Transport => view! {
            <div class="field"><label for=first.clone()>"Código do item"</label>
                <input id=first.clone() type="text" maxlength="40" list="cp-items" aria-describedby=format!("{first}-hint")
                    prop:value=get(|r| r.item_code.clone()) on:input=move |e| { let v = event_target_value(&e); t.edit_row(index, |r| r.item_code = v) }/>
                <p id=format!("{first}-hint") class="field-hint">"Código na edição escolhida. O preço vem da edição."</p></div>
        }
        .into_any(),
        ComponentKind::Child => view! {
            <div class="field"><label for=first.clone()>"Código da composição"</label>
                <input id=first.clone() type="text" maxlength="40" aria-describedby=format!("{first}-hint")
                    prop:value=get(|r| r.child_code.clone()) on:input=move |e| { let v = event_target_value(&e); t.edit_row(index, |r| r.child_code = v) }/>
                <p id=format!("{first}-hint") class="field-hint">"Fica fixada na revisão publicada vigente ao salvar."</p></div>
        }
        .into_any(),
        ComponentKind::Incidence => row_input(
            first.clone(),
            "Taxa (%)",
            "Aplicada sobre a soma das bases marcadas abaixo.",
            get(|r| r.rate.clone()),
            move |v| t.edit_row(index, |r| r.rate = v),
        ),
    };
    let coefficient_label = match kind {
        ComponentKind::Crew => "Quantidade na equipe",
        _ => "Coeficiente por unidade do serviço",
    };
    let extra = match kind {
        ComponentKind::Item => view! {
            {row_input(id("coef"), coefficient_label, "Até 6 casas decimais. Não pode ser negativo.", get(|r| r.coefficient.clone()), move |v| t.edit_row(index, |r| r.coefficient = v))}
            {row_choice(id("unit"), "Unidade da linha", choose(MeasureUnit::ALL.iter().map(|u| (u.symbol().into(), u.symbol().into())), "A mesma do item"), get(|r| r.line_unit.clone()), move |v| t.edit_row(index, |r| r.line_unit = v))}
            {row_choice(id("category"), "Categoria", categories("Pela categoria do catálogo"), get(|r| r.category.map(|c| c.as_str().to_owned()).unwrap_or_default()), move |v| t.edit_row(index, |r| r.category = ComponentCategory::parse(&v)))}
            {row_choice(id("use"), "Uso do equipamento", choose(EquipmentUse::ALL.iter().map(|u| (u.as_str().into(), u.label().into())), "Não se aplica"), get(|r| r.equipment_use.map(|u| u.as_str().to_owned()).unwrap_or_default()), move |v| t.edit_row(index, |r| r.equipment_use = EquipmentUse::parse(&v)))}
        }
        .into_any(),
        ComponentKind::Crew => row_input(id("coef"), coefficient_label, "Preço por hora do item; o total é dividido pela produtividade.", get(|r| r.coefficient.clone()), move |v| t.edit_row(index, |r| r.coefficient = v)),
        ComponentKind::Child => view! {
            {row_input(id("coef"), coefficient_label, "", get(|r| r.coefficient.clone()), move |v| t.edit_row(index, |r| r.coefficient = v))}
            {row_choice(id("category"), "Categoria", categories("Serviço (padrão)"), get(|r| r.category.map(|c| c.as_str().to_owned()).unwrap_or_default()), move |v| t.edit_row(index, |r| r.category = ComponentCategory::parse(&v)))}
        }
        .into_any(),
        ComponentKind::Transport => view! {
            {row_input(id("mass"), "Massa (t por unidade do serviço)", "", get(|r| r.mass.clone()), move |v| t.edit_row(index, |r| r.mass = v))}
            {row_input(id("distance"), "Distância", "Fórmula do Canteiro 360: massa × distância em km × preço por t·km.", get(|r| r.distance.clone()), move |v| t.edit_row(index, |r| r.distance = v))}
            {row_choice(id("dunit"), "Unidade da distância", vec![("km".into(), "km".into()), ("m".into(), "m".into())], get(|r| r.distance_unit.clone()), move |v| t.edit_row(index, |r| r.distance_unit = v))}
            <div class="field ct-check" hidden=move || t.rows.with(|r| r.get(index).is_none_or(|r| r.distance_unit != "m"))>
                <input id=id("confirm") type="checkbox" prop:checked=move || t.rows.with(|r| r.get(index).is_some_and(|r| r.distance_confirmed))
                    on:change=move |e| { let v = event_target_checked(&e); t.edit_row(index, |r| r.distance_confirmed = v) }/>
                <label for=id("confirm")>"Confirmo a conversão de metros para quilômetros (1.000 m = 1 km)"</label></div>
        }
        .into_any(),
        ComponentKind::Incidence => {
            let positions: Vec<u32> = (1..=total as u32).filter(|p| *p != n as u32).collect();
            view! {
                <fieldset class="cp-bases"><legend>"Base: componentes"</legend>
                    {positions.into_iter().map(|p| {
                        let box_id = format!("cp-row-{n}-base-{p}");
                        view! { <div class="field ct-check">
                            <input id=box_id.clone() type="checkbox" prop:checked=move || t.rows.with(|r| r.get(index).is_some_and(|r| r.base_positions.contains(&p)))
                                on:change=move |e| { let on = event_target_checked(&e); t.edit_row(index, |r| { r.base_positions.retain(|x| *x != p); if on { r.base_positions.push(p); r.base_positions.sort_unstable(); } }) }/>
                            <label for=box_id>{format!("Componente {p}")}</label></div> }
                    }).collect_view()}
                </fieldset>
                <fieldset class="cp-bases"><legend>"Base: categorias inteiras"</legend>
                    {ComponentCategory::ALL.iter().copied().filter(|c| *c != ComponentCategory::Incidence).map(|c| {
                        let box_id = format!("cp-row-{n}-cat-{}", c.as_str());
                        view! { <div class="field ct-check">
                            <input id=box_id.clone() type="checkbox" prop:checked=move || t.rows.with(|r| r.get(index).is_some_and(|r| r.base_categories.contains(&c)))
                                on:change=move |e| { let on = event_target_checked(&e); t.edit_row(index, |r| { r.base_categories.retain(|x| *x != c); if on { r.base_categories.push(c); } }) }/>
                            <label for=box_id>{c.label()}</label></div> }
                    }).collect_view()}
                </fieldset>
            }
            .into_any()
        }
    };
    view! {
        <fieldset class="cp-row" data-kind=kind.as_str()>
            <legend>{format!("Componente {n}: {}", kind.label())}</legend>
            <div class="documents-grid">{main}{extra}</div>
            <div class="form-actions"><button type="button" class="secondary-button" aria-label=format!("Remover componente {n}")
                on:click=move |_| t.remove_row(index)>"Remover"</button></div>
        </fieldset>
    }
    .into_any()
}

fn editor() -> AnyView {
    let t = cp();
    let open = move || t.can().manage && t.draft().is_some();
    // Só a lista de tipos redesenha as linhas: digitar não recria os campos nem tira o foco.
    let shape = Memo::new(move |_| {
        t.rows
            .with(|r| r.iter().map(|x| x.kind).collect::<Vec<_>>())
    });
    let informed = move || !t.get("cp-dr-informed").is_empty();
    view! {
        <div class="cp-editor" hidden=move || !open()>
            <h3 id="cp-editor-title">{move || t.draft().map(|r| format!("Rascunho da revisão {}", r.revision)).unwrap_or_default()}</h3>
            <p class="field-hint">"Salvar confere unidades, conversões, preços da edição, incidências e referências circulares. A prévia abaixo é calculada pelo servidor com cada conjunto publicado."</p>
            <datalist id="cp-items">
                {move || t.with(|s| s.items.clone()).unwrap_or_default().into_iter().map(|i| view! { <option value=i.code>{i.label}</option> }).collect_view()}
            </datalist>
            <form novalidate=true on:submit=move |e: ev::SubmitEvent| { e.prevent_default(); t.save_draft(); }>
                {fields(DRAFT_HEAD)}
                <div class="field ct-check">
                    <input id="cp-dr-informed" type="checkbox" aria-describedby="cp-dr-informed-hint" prop:checked=informed
                        on:change=move |e| t.set("cp-dr-informed", if event_target_checked(&e) { "1".into() } else { String::new() })/>
                    <label for="cp-dr-informed">"Usar custo informado em vez da fórmula"</label></div>
                <p id="cp-dr-informed-hint" class="field-hint">"Com custo informado, a fórmula não é executada: os componentes ficam como apoio e não somam."</p>
                <div class="cp-informed" hidden=move || !informed()>{fields(INFORMED)}</div>
                <h4 id="cp-rows-title" tabindex="-1">"Componentes"</h4>
                <p class="field-hint" hidden=move || t.rows.with(|r| !r.is_empty())>"Nenhum componente. Inclua ao menos um ou use custo informado."</p>
                {move || {
                    let kinds = shape.get();
                    let total = kinds.len();
                    kinds.into_iter().enumerate().map(|(i, k)| row_view(i, k, total)).collect_view()
                }}
                <div class="form-actions cp-add">
                    {ComponentKind::ALL.iter().copied().map(|k| view! {
                        <button type="button" class="secondary-button" data-add=k.as_str() on:click=move |_| t.add_row(k)>{format!("Incluir: {}", k.label())}</button>
                    }).collect_view()}
                </div>
                <div class="form-actions"><button id="cp-dr-submit" type="submit" class="primary-button" disabled=move || t.busy.get()>"Salvar rascunho"</button></div>
            </form>
        </div>
    }
    .into_any()
}
