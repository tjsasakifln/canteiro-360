//! Telas de projetos. Formulários simples descritos por listas de campos; o escopo é um
//! editor de linhas (marcos e entregas) conferido enquanto se digita.
use super::model::Projects;
use canteiro_contracts::projects::*;
use canteiro_domain::projects::{
    ClosureKind, DeliverableStatus, Discipline, ProjectStatus, StakeholderRole,
};
use leptos::{ev, prelude::*};

fn pj() -> Projects {
    expect_context::<Projects>()
}

type Options = fn(&ProjectState) -> Vec<(String, String)>;

#[derive(Clone, Copy)]
enum Kind {
    Text,
    Area,
    Date,
    Choice(Options),
}

struct Spec(&'static str, &'static str, &'static str, Kind);

fn choose(items: impl Iterator<Item = (String, String)>, empty: &str) -> Vec<(String, String)> {
    std::iter::once((String::new(), empty.to_owned()))
        .chain(items)
        .collect()
}
fn disciplines(_: &ProjectState) -> Vec<(String, String)> {
    choose(
        Discipline::ALL
            .iter()
            .map(|d| (d.as_str().into(), d.label().into())),
        "Escolha",
    )
}
fn any_discipline(s: &ProjectState) -> Vec<(String, String)> {
    let mut list = disciplines(s);
    list[0].1 = "Todas".into();
    list
}
fn any_status(_: &ProjectState) -> Vec<(String, String)> {
    choose(
        ProjectStatus::ALL
            .iter()
            .map(|d| (d.as_str().into(), d.label().into())),
        "Todas",
    )
}
fn works(s: &ProjectState) -> Vec<(String, String)> {
    choose(
        s.works.iter().map(|c| (c.value.clone(), c.label.clone())),
        "Sem obra vinculada",
    )
}
fn enterprises(s: &ProjectState) -> Vec<(String, String)> {
    choose(
        s.enterprises
            .iter()
            .map(|c| (c.value.clone(), c.label.clone())),
        "Nenhum (ou o da obra)",
    )
}
fn responsibles(s: &ProjectState) -> Vec<(String, String)> {
    choose(
        s.responsibles
            .iter()
            .map(|c| (c.value.clone(), c.label.clone())),
        "Sem responsável",
    )
}
fn parties(s: &ProjectState) -> Vec<(String, String)> {
    choose(
        s.parties.iter().map(|c| (c.value.clone(), c.label.clone())),
        "Nenhum",
    )
}
fn roles(_: &ProjectState) -> Vec<(String, String)> {
    choose(
        StakeholderRole::ALL
            .iter()
            .map(|r| (r.as_str().into(), r.label().into())),
        "Escolha",
    )
}
fn closures(_: &ProjectState) -> Vec<(String, String)> {
    choose(
        ClosureKind::ALL
            .iter()
            .map(|r| (r.as_str().into(), r.label().into())),
        "Escolha",
    )
}

const NAME: &[Spec] = &[Spec(
    "pj-name",
    "Nome do projeto",
    "O nome identifica o projeto em permissões e histórico e não é alterado depois.",
    Kind::Text,
)];
const PROJECT: &[Spec] = &[
    Spec(
        "pj-code",
        "Código",
        "Único na empresa e fixo depois do cadastro. Exemplo: PRJ-001.",
        Kind::Text,
    ),
    Spec("pj-discipline", "Disciplina", "", Kind::Choice(disciplines)),
    Spec(
        "pj-discipline-label",
        "Qual disciplina (só para Outra)",
        "",
        Kind::Text,
    ),
    Spec("pj-objective", "Objetivo", "", Kind::Area),
    Spec(
        "pj-work",
        "Obra vinculada (opcional)",
        "Só obras do seu acesso. O projeto pode existir antes da obra e do contrato.",
        Kind::Choice(works),
    ),
    Spec(
        "pj-enterprise",
        "Empreendimento (opcional)",
        "Com obra vinculada, o empreendimento é o da obra.",
        Kind::Choice(enterprises),
    ),
    Spec(
        "pj-reference",
        "Referência externa (opcional)",
        "Número do cliente ou do sistema anterior.",
        Kind::Text,
    ),
    Spec(
        "pj-responsible",
        "Responsável pelo projeto (opcional)",
        "Profissional sem conta aparece como responsável, mas não ganha acesso ao sistema.",
        Kind::Choice(responsibles),
    ),
];
const FILTERS: &[Spec] = &[
    Spec(
        "pj-filter-text",
        "Código, nome, referência externa ou obra",
        "",
        Kind::Text,
    ),
    Spec("pj-filter-status", "Situação", "", Kind::Choice(any_status)),
    Spec(
        "pj-filter-discipline",
        "Disciplina",
        "",
        Kind::Choice(any_discipline),
    ),
];
const STAKEHOLDER: &[Spec] = &[
    Spec("pj-sh-name", "Nome", "", Kind::Text),
    Spec("pj-sh-role", "Papel", "", Kind::Choice(roles)),
    Spec(
        "pj-sh-role-label",
        "Qual papel (só para Outro)",
        "",
        Kind::Text,
    ),
    Spec(
        "pj-sh-party",
        "Cadastro de cliente ou fornecedor (opcional)",
        "",
        Kind::Choice(parties),
    ),
    Spec("pj-sh-contact", "Contato (opcional)", "", Kind::Text),
];
const DECISION: &[Spec] = &[
    Spec("pj-decision-date", "Data da decisão", "", Kind::Date),
    Spec(
        "pj-decision-summary",
        "Decisão",
        "Registros de decisão não são alterados depois. Para corrigir, registre outra decisão.",
        Kind::Area,
    ),
];
const CLOSE: &[Spec] = &[
    Spec(
        "pj-close-kind",
        "Como o projeto termina",
        "",
        Kind::Choice(closures),
    ),
    Spec(
        "pj-close-reason",
        "Motivo",
        "Entregas pendentes ficam registradas como estavam, sem aceite automático.",
        Kind::Text,
    ),
];
const DISCARD: &[Spec] = &[Spec(
    "pj-discard-reason",
    "Motivo do descarte",
    "O rascunho descartado fica guardado com o motivo.",
    Kind::Text,
)];

fn spec_view(spec: &'static Spec) -> AnyView {
    let p = pj();
    let Spec(id, label, hint, kind) = spec;
    let (id, label, hint) = (*id, *label, *hint);
    let hint_view = (!hint.is_empty())
        .then(|| view! { <p id=format!("{id}-hint") class="field-hint">{hint}</p> });
    let described = (!hint.is_empty()).then(|| format!("{id}-hint"));
    let value = move || p.get(id);
    let write = move |e: ev::Event| p.set(id, event_target_value(&e));
    let control = match *kind {
        Kind::Choice(options) => view! {
            <select id=id aria-describedby=described prop:value=value
                on:change=move |e| p.set(id, event_target_value(&e))>
                {move || p.state.with(|s| s.as_ref().map(options).unwrap_or_default()).into_iter().map(|(v, l)| {
                    let selected = p.get(id) == v;
                    view! { <option value=v selected=selected>{l}</option> }
                }).collect_view()}
            </select>
        }
        .into_any(),
        Kind::Area => view! {
            <textarea id=id rows="3" maxlength="2000" aria-describedby=described prop:value=value on:input=write></textarea>
        }
        .into_any(),
        Kind::Date => view! {
            <input id=id type="date" aria-describedby=described prop:value=value on:input=write/>
        }
        .into_any(),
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

fn badge(status: Option<DeliverableStatus>) -> &'static str {
    match status {
        Some(DeliverableStatus::Accepted) => "active",
        Some(DeliverableStatus::Cancelled) => "withdrawn",
        Some(DeliverableStatus::Delivered) => "pending",
        _ => "",
    }
}

pub(super) fn list_tab() -> AnyView {
    let p = pj();
    let list = move || p.state.get().map(|s| s.projects).unwrap_or_default();
    let body = view! {
        <form class="parties-filters" role="search" novalidate=true
            on:submit=move |e: ev::SubmitEvent| { e.prevent_default(); p.open.set(None); p.load(true); }>
            {fields(FILTERS)}
            <div class="form-actions"><button id="pj-search" type="submit" class="secondary-button">"Filtrar"</button></div>
        </form>
        <p class="field-hint" id="pj-total">{move || p.state.get().map(|s| format!("{} projeto(s) no seu acesso com estes filtros.", s.total)).unwrap_or_default()}</p>
        <p hidden=move || !list().is_empty()>"Nenhum projeto encontrado no seu acesso. Se precisar de um projeto, peça ao administrador da empresa o acesso Consultar nele."</p>
        <ul id="pj-list" class="documents-list">
            {move || list().into_iter().map(|r| {
                let id = r.id.clone();
                let meta = [r.discipline.clone(), r.work.clone(), r.external_reference.clone()]
                    .into_iter().filter(|v| !v.is_empty()).collect::<Vec<_>>().join(" · ");
                view! {
                    <li>
                        <p class="documents-name"><strong>{format!("{} {}", r.code, r.name)}</strong>
                            <span class="documents-badge" data-status=if r.status == ProjectStatus::Closed { "withdrawn" } else { "active" }>{r.status_label.clone()}</span></p>
                        <p class="history-meta">{meta}</p>
                        <p class="history-meta">{r.pending.clone()}</p>
                        <p class="history-meta" hidden=r.next_commitment.is_empty()>{format!("Próximo compromisso: {}", r.next_commitment)}</p>
                        <button type="button" class="secondary-button pj-open" aria-label=format!("Abrir projeto {}", r.name)
                            on:click=move |_| p.open_project(id.clone())>"Abrir"</button>
                    </li>
                }
            }).collect_view()}
        </ul>
    }
    .into_any();
    card("pj-list-title", "Projetos", body)
}

/// Cadastro do projeto, para criar ou alterar.
pub(super) fn project_editor() -> AnyView {
    let p = pj();
    let creating = move || p.editing.get().is_some_and(|(id, _)| id.is_empty());
    let title = move || {
        if creating() {
            "Cadastrar novo projeto".to_owned()
        } else {
            format!(
                "Alterar cadastro: {}",
                p.detail().map(|d| d.row.name).unwrap_or_default()
            )
        }
    };
    view! {
        <section class="documents-card pj-editor" aria-labelledby="pj-editor-title" hidden=move || p.editing.get().is_none()>
            <h2 id="pj-editor-title" tabindex="-1">{title}</h2>
            <p class="field-hint" hidden=move || !creating()>"O projeto começa em elaboração, sem escopo aprovado. Depois de criar, conceda em Permissões o acesso a quem vai geri-lo; criar o projeto não dá direito técnico automático."</p>
            <form novalidate=true on:submit=move |e: ev::SubmitEvent| { e.prevent_default(); p.save_project(); }>
                {hide(creating, fields(NAME))}
                {fields(PROJECT)}
                <div class="form-actions">
                    <button id="pj-save" type="submit" class="primary-button">{move || if creating() { "Cadastrar projeto" } else { "Gravar cadastro" }}</button>
                    {button("pj-cancel", "Cancelar", "secondary-button", move || p.editing.set(None))}
                </div>
            </form>
        </section>
    }
    .into_any()
}

fn deliverable_item(d: DeliverableView, current: bool) -> AnyView {
    let p = pj();
    let can = p.can();
    let open = p.is_open();
    let executing = p
        .detail()
        .is_some_and(|x| x.row.status == ProjectStatus::Executing);
    let status = d.status;
    let start =
        current && open && executing && can.record && status == Some(DeliverableStatus::Planned);
    let deliver = current
        && open
        && executing
        && can.record
        && matches!(
            status,
            Some(DeliverableStatus::Planned | DeliverableStatus::InProgress)
        );
    let waiting = current && open && can.accept && status == Some(DeliverableStatus::Delivered);
    let decide = waiting && !d.own;
    let meta = [
        d.discipline.clone(),
        format!("Responsável: {}", d.responsible),
        if d.due.is_empty() {
            "Sem prazo".into()
        } else if d.due_note.is_empty() {
            format!("Prazo {}", d.due)
        } else {
            format!("Prazo {} ({})", d.due, d.due_note)
        },
        if d.milestone.is_empty() {
            String::new()
        } else {
            format!("Marco {}", d.milestone)
        },
    ]
    .into_iter()
    .filter(|v| !v.is_empty())
    .collect::<Vec<_>>()
    .join(" · ");
    let id = d.id.clone();
    let criteria = d.criteria.clone();
    let checks_id = id.clone();
    let notes_id = id.clone();
    let (d1, d2, d3, d4) = (d.clone(), d.clone(), d.clone(), d.clone());
    view! {
        <li class="pj-deliverable" data-code=d.code.clone()>
            <p class="documents-name"><strong>{format!("{} {}", d.code, d.title)}</strong>
                <span class="documents-badge" data-status=badge(status)>{d.status_label.clone()}</span>
                <span class="documents-badge" data-status="withdrawn" hidden=d.ready>"Falta responsável ou critério"</span></p>
            <p class="history-meta">{meta}</p>
            <p hidden=d.description.is_empty()>{d.description.clone()}</p>
            <p class="history-meta" hidden=d.decision.is_empty()>{d.decision.clone()}</p>
            <div hidden=decide>
                <p class="field-hint">"Critérios de aceite"</p>
                <ul class="pj-criteria">{criteria.iter().map(|c| view! { <li>{c.clone()}</li> }).collect_view()}</ul>
                <p hidden=!criteria.is_empty() class="field-hint">"Sem critério de aceite."</p>
            </div>
            <p class="field-hint pj-own" hidden=!(waiting && d.own)>"Você registrou esta entrega ou responde por ela. O aceite cabe a outra pessoa com o ato Dar aceite técnico."</p>
            <fieldset class="pj-decision" hidden=!decide>
                <legend>{format!("Decisão de aceite da entrega {}", d.code)}</legend>
                {criteria.iter().enumerate().map(|(i, c)| {
                    let key = checks_id.clone();
                    let key2 = checks_id.clone();
                    let n = criteria.len();
                    view! {
                        <label class="parties-check"><input type="checkbox" class="pj-check"
                            prop:checked=move || p.checks.with(|m| m.get(&key).and_then(|v| v.get(i)).copied().unwrap_or(false))
                            on:change=move |e| { let on = event_target_checked(&e); p.checks.update(|m| { let v = m.entry(key2.clone()).or_insert_with(|| vec![false; n]); if let Some(x) = v.get_mut(i) { *x = on; } }); }/>
                            {format!("Atendido: {c}")}</label>
                    }
                }).collect_view()}
                <div class="field"><label for=format!("pj-note-{}", d.code)>"Observação (obrigatória para devolver)"</label>
                    <textarea id=format!("pj-note-{}", d.code) class="pj-note" rows="2" maxlength="2000"
                        prop:value={ let k = notes_id.clone(); move || p.notes.with(|m| m.get(&k).cloned().unwrap_or_default()) }
                        on:input={ let k = notes_id.clone(); move |e| { let v = event_target_value(&e); p.notes.update(|m| { m.insert(k.clone(), v); }); } }></textarea></div>
                <p class="field-hint">"Aceitar não gera medição, fatura nem transferência de direitos."</p>
                <div class="form-actions">
                    <button type="button" class="primary-button pj-accept" on:click=move |_| p.decide(&d1, true)>"Aceitar entrega"</button>
                    <button type="button" class="secondary-button pj-return" on:click=move |_| p.decide(&d2, false)>"Devolver para ajuste"</button>
                </div>
            </fieldset>
            <div class="form-actions" hidden=!(start || deliver)>
                <button type="button" class="secondary-button pj-start" hidden=!start on:click=move |_| p.progress(&d3, Progress::Start)>"Iniciar elaboração"</button>
                <button type="button" class="secondary-button pj-deliver" hidden=!deliver on:click=move |_| p.progress(&d4, Progress::Deliver)>"Registrar entrega"</button>
            </div>
        </li>
    }
    .into_any()
}

fn revision_body(r: RevisionView, current: bool) -> AnyView {
    let milestones = r.milestones.clone();
    let no_milestones = milestones.is_empty();
    view! {
        <p class="history-meta">{r.summary.clone()}</p>
        <h3>"Escopo"</h3>
        <p class="pj-text">{if r.scope.scope_text.is_empty() { "Sem texto de escopo.".to_owned() } else { r.scope.scope_text.clone() }}</p>
        <h3 hidden=r.scope.exclusions.is_empty()>"Fora do escopo"</h3>
        <p class="pj-text" hidden=r.scope.exclusions.is_empty()>{r.scope.exclusions.clone()}</p>
        <p class="history-meta" hidden=r.scope.change_reason.is_empty()>{format!("Motivo da alteração: {}", r.scope.change_reason)}</p>
        <h3 hidden=no_milestones>"Marcos"</h3>
        <ul class="pj-milestones" hidden=no_milestones>
            {milestones.into_iter().map(|m| view! { <li>{format!("{} {} · {}", m.code, m.name, m.target)}</li> }).collect_view()}
        </ul>
        <h3>"Entregas"</h3>
        <p hidden=!r.deliverables.is_empty()>"Nenhuma entrega nesta revisão."</p>
        <ul class="documents-list pj-deliverables">
            {r.deliverables.into_iter().map(|d| deliverable_item(d, current)).collect_view()}
        </ul>
    }
    .into_any()
}

fn scope_editor() -> AnyView {
    let p = pj();
    let scope = move || p.scope.get().map(|s| s.0).unwrap_or_default();
    let untracked = move || p.scope.get_untracked().map(|s| s.0).unwrap_or_default();
    let text = move |field: fn(&mut canteiro_domain::projects::ScopeInput) -> &mut String| {
        move |e: ev::Event| {
            let v = event_target_value(&e);
            p.update_scope(move |s| *field(s) = v);
        }
    };
    let options = move || {
        p.state
            .with(|s| s.as_ref().map(responsibles).unwrap_or_default())
    };
    let disciplines = || {
        std::iter::once((String::new(), "Disciplina do projeto".to_owned()))
            .chain(
                Discipline::ALL
                    .iter()
                    .filter(|d| d.for_deliverable())
                    .map(|d| (d.as_str().to_owned(), d.label().to_owned())),
            )
            .collect::<Vec<_>>()
    };
    let check = move || match p.scope_check() {
        Ok(v) => (false, v),
        Err(e) => (true, e),
    };
    view! {
        <section class="documents-card pj-scope-editor" aria-labelledby="pj-scope-editor-title" hidden=move || p.scope.get().is_none()>
            <h2 id="pj-scope-editor-title" tabindex="-1">"Editar rascunho do escopo"</h2>
            <p class="field-hint">"Entregas aceitas, aguardando aceite ou canceladas não mudam neste rascunho. Para aprovar, cada entrega precisa de responsável e de ao menos um critério de aceite."</p>
            <div class="field"><label for="pj-scope-text">"Escopo"</label>
                <textarea id="pj-scope-text" rows="4" maxlength="8000" prop:value=move || scope().scope_text on:input=text(|s| &mut s.scope_text)></textarea></div>
            <div class="field"><label for="pj-scope-exclusions">"Fora do escopo (opcional)"</label>
                <textarea id="pj-scope-exclusions" rows="2" maxlength="4000" prop:value=move || scope().exclusions on:input=text(|s| &mut s.exclusions)></textarea></div>
            <div class="field"><label for="pj-scope-reason">"Motivo da alteração (obrigatório a partir da segunda revisão)"</label>
                <textarea id="pj-scope-reason" rows="2" maxlength="1000" prop:value=move || scope().change_reason on:input=text(|s| &mut s.change_reason)></textarea></div>
            <h3>"Marcos"</h3>
            <ul class="pj-rows">
                {move || { p.rows.track(); untracked().milestones.into_iter().enumerate().map(|(i, m)| view! {
                    <li class="pj-row pj-milestone-row">
                        <div class="field"><label for=format!("pj-m-code-{i}")>"Código"</label>
                            <input id=format!("pj-m-code-{i}") type="text" maxlength="30" prop:value=m.code.clone()
                                on:change=move |e| { let v = event_target_value(&e); p.update_scope(|s| if let Some(x) = s.milestones.get_mut(i) { x.code = v; }); }/></div>
                        <div class="field"><label for=format!("pj-m-name-{i}")>"Nome do marco"</label>
                            <input id=format!("pj-m-name-{i}") type="text" maxlength="160" prop:value=m.name.clone()
                                on:change=move |e| { let v = event_target_value(&e); p.update_scope(|s| if let Some(x) = s.milestones.get_mut(i) { x.name = v; }); }/></div>
                        <div class="field"><label for=format!("pj-m-date-{i}")>"Data prevista"</label>
                            <input id=format!("pj-m-date-{i}") type="date" prop:value=m.target_date.clone()
                                on:change=move |e| { let v = event_target_value(&e); p.update_scope(|s| if let Some(x) = s.milestones.get_mut(i) { x.target_date = v; }); }/></div>
                        <button type="button" class="secondary-button" aria-label=format!("Retirar marco {}", m.code)
                            on:click=move |_| p.reshape(|s| { if i < s.milestones.len() { s.milestones.remove(i); } })>"Retirar"</button>
                    </li>
                }).collect_view() }}
            </ul>
            {button("pj-add-milestone", "Incluir marco", "secondary-button", move || p.add_milestone())}
            <h3>"Entregas"</h3>
            <ul class="pj-rows">
                {move || { p.rows.track(); untracked().deliverables.into_iter().enumerate().map(|(i, d)| {
                    let chosen = d.milestone.clone();
                    view! {
                    <li class="pj-row pj-deliverable-row">
                        <div class="field"><label for=format!("pj-d-code-{i}")>"Código"</label>
                            <input id=format!("pj-d-code-{i}") type="text" maxlength="30" prop:value=d.code.clone()
                                on:change=move |e| { let v = event_target_value(&e); p.update_scope(|s| if let Some(x) = s.deliverables.get_mut(i) { x.code = v; }); }/></div>
                        <div class="field"><label for=format!("pj-d-title-{i}")>"Título da entrega"</label>
                            <input id=format!("pj-d-title-{i}") type="text" maxlength="200" prop:value=d.title.clone()
                                on:change=move |e| { let v = event_target_value(&e); p.update_scope(|s| if let Some(x) = s.deliverables.get_mut(i) { x.title = v; }); }/></div>
                        <div class="field"><label for=format!("pj-d-discipline-{i}")>"Disciplina"</label>
                            <select id=format!("pj-d-discipline-{i}")
                                on:change=move |e| { let v = Discipline::parse(&event_target_value(&e)); p.update_scope(|s| if let Some(x) = s.deliverables.get_mut(i) { x.discipline = v; }); }>
                                {disciplines().into_iter().map(|(v, l)| { let selected = d.discipline.map(|x| x.as_str()) == Some(v.as_str()) || (v.is_empty() && d.discipline.is_none()); view! { <option value=v selected=selected>{l}</option> } }).collect_view()}
                            </select></div>
                        <div class="field"><label for=format!("pj-d-responsible-{i}")>"Responsável"</label>
                            <select id=format!("pj-d-responsible-{i}")
                                on:change=move |e| { let v = event_target_value(&e); p.update_scope(|s| if let Some(x) = s.deliverables.get_mut(i) { x.responsible = v; }); }>
                                {options().into_iter().map(|(v, l)| { let selected = v == d.responsible; view! { <option value=v selected=selected>{l}</option> } }).collect_view()}
                            </select></div>
                        <div class="field"><label for=format!("pj-d-due-{i}")>"Prazo (opcional)"</label>
                            <input id=format!("pj-d-due-{i}") type="date" prop:value=d.due_date.clone()
                                on:change=move |e| { let v = event_target_value(&e); p.update_scope(|s| if let Some(x) = s.deliverables.get_mut(i) { x.due_date = v; }); }/></div>
                        <div class="field"><label for=format!("pj-d-milestone-{i}")>"Marco (opcional)"</label>
                            <select id=format!("pj-d-milestone-{i}")
                                on:change=move |e| { let v = event_target_value(&e); p.update_scope(|s| if let Some(x) = s.deliverables.get_mut(i) { x.milestone = v; }); }>
                                <option value="" selected=d.milestone.is_empty()>"Nenhum"</option>
                                {move || scope().milestones.into_iter().map(|m| { let selected = m.code.eq_ignore_ascii_case(&chosen); view! { <option value=m.code.clone() selected=selected>{format!("{} {}", m.code, m.name)}</option> } }).collect_view()}
                            </select></div>
                        <div class="field pj-wide"><label for=format!("pj-d-description-{i}")>"Descrição (opcional)"</label>
                            <textarea id=format!("pj-d-description-{i}") rows="2" maxlength="2000" prop:value=d.description.clone()
                                on:change=move |e| { let v = event_target_value(&e); p.update_scope(|s| if let Some(x) = s.deliverables.get_mut(i) { x.description = v; }); }></textarea></div>
                        <div class="field pj-wide"><label for=format!("pj-d-criteria-{i}")>"Critérios de aceite, um por linha"</label>
                            <textarea id=format!("pj-d-criteria-{i}") rows="3" prop:value=d.criteria.join("\n")
                                on:change=move |e| { let v = event_target_value(&e); p.update_scope(|s| if let Some(x) = s.deliverables.get_mut(i) { x.criteria = v.lines().map(str::to_owned).filter(|l| !l.trim().is_empty()).collect(); }); }></textarea></div>
                        <button type="button" class="secondary-button" aria-label=format!("Retirar entrega {}", d.code)
                            on:click=move |_| p.reshape(|s| { if i < s.deliverables.len() { s.deliverables.remove(i); } })>"Retirar"</button>
                    </li>
                }}).collect_view() }}
            </ul>
            {button("pj-add-deliverable", "Incluir entrega", "secondary-button", move || p.add_deliverable())}
            <p id="pj-scope-check" tabindex="-1" class=move || if check().0 { "permission-notice error" } else { "field-hint" } aria-live="polite">{move || check().1}</p>
            <div class="form-actions">
                {button("pj-save-scope", "Gravar rascunho", "primary-button", move || p.save_scope())}
                {button("pj-cancel-scope", "Fechar sem gravar", "secondary-button", move || p.scope.set(None))}
            </div>
        </section>
    }
    .into_any()
}

pub(super) fn detail_tab() -> AnyView {
    let p = pj();
    let d = move || p.detail();
    let can = move || p.can();
    let open = move || p.is_open();
    let header = move || {
        d().map(|d| {
            let rows = [
                ("Código", d.row.code.clone()),
                ("Situação", d.row.status_label.clone()),
                ("Disciplina", d.row.discipline.clone()),
                ("Objetivo", d.input.objective.clone()),
                ("Obra", d.work.clone()),
                ("Empreendimento", if d.enterprise.is_empty() { "Nenhum".into() } else { d.enterprise.clone() }),
                ("Responsável", d.responsible.clone()),
                ("Referência externa", if d.input.external_reference.is_empty() { "Nenhuma".into() } else { d.input.external_reference.clone() }),
                ("Contrato", "Vínculo com contrato será feito quando os contratos estiverem disponíveis.".into()),
                ("Encerramento", d.closure.clone()),
            ];
            view! {
                <dl class="pj-facts">{rows.into_iter().filter(|(_, v)| !v.is_empty()).map(|(k, v)| view! { <div><dt>{k}</dt><dd>{v}</dd></div> }).collect_view()}</dl>
            }
        })
    };
    let title = move || {
        d().map(|d| format!("{} {}", d.row.code, d.row.name))
            .unwrap_or_default()
    };
    let commitments = move || d().map(|d| d.commitments).unwrap_or_default();
    let current = move || d().and_then(|d| d.current);
    let draft = move || d().and_then(|d| d.draft);
    let viewed = move || d().and_then(|d| d.viewed);
    let blockers = move || d().map(|d| d.blockers).unwrap_or_default();
    let diff = move || d().and_then(|d| d.diff);
    let can_start = move || {
        open()
            && can().manage
            && d().is_some_and(|d| d.row.status == ProjectStatus::Drafting && d.current.is_some())
    };
    let body = view! {
        {header}
        <p class="field-hint" hidden=move || can().manage || can().approve || can().accept || can().record>"Você consulta este projeto. Para gerir, aprovar ou aceitar entregas, peça ao administrador da empresa o ato correspondente neste projeto."</p>
        <div class="form-actions">
            <div class="parties-part" hidden=move || !(open() && can().manage)>
                {button("pj-edit", "Alterar cadastro", "secondary-button", move || p.edit_project(p.detail().as_ref()))}
            </div>
            <div class="parties-part" hidden=move || !can_start()>
                {button("pj-start-execution", "Iniciar execução", "primary-button", move || p.start_execution())}
            </div>
            {button("pj-refresh", "Atualizar", "secondary-button", move || p.load(true))}
            {button("pj-back", "Voltar à lista", "secondary-button", move || { p.open.set(None); p.tab.set("list"); p.load(false); })}
        </div>
    }
    .into_any();
    let agenda = view! {
        <p hidden=move || !commitments().is_empty()>"Nenhum compromisso pendente com data no escopo vigente."</p>
        <ul id="pj-commitments" class="documents-list">
            {move || commitments().into_iter().map(|c| view! {
                <li><p class="documents-name"><strong>{format!("{} · {} {}", c.due, c.code, c.title)}</strong>
                    <span class="documents-badge" data-status=if c.late { "withdrawn" } else { "" }>{c.note.clone()}</span>
                    <span class="documents-badge" hidden=!c.milestone>"Marco"</span></p></li>
            }).collect_view()}
        </ul>
    }
    .into_any();
    let current_view = move || {
        match current() {
        Some(r) => view! {
            <h3>{format!("Revisão {} vigente", r.number)}</h3>
            {revision_body(r, true)}
        }
        .into_any(),
        None => view! { <p>"Ainda não há escopo aprovado. Quem gere o projeto grava um rascunho; outra pessoa com o ato Aprovar alteração aprova."</p> }.into_any(),
    }
    };
    let draft_view = move || match draft() {
        Some(r) => {
            let number = r.number;
            view! {
                <h3>{format!("Rascunho da revisão {number}")}</h3>
                <p class="history-meta">{format!("Editado por: {}", r.editors.join(", "))}</p>
                <div id="pj-blockers" class=move || if blockers().is_empty() { "permission-notice" } else { "permission-notice error" }>
                    <p>{move || if blockers().is_empty() { "O rascunho atende às regras de aprovação.".to_owned() } else { format!("Antes de aprovar: {}", blockers()) }}</p>
                </div>
                {move || diff().filter(|_| current().is_some()).map(|x| view! {
                    <p id="pj-diff" class="history-meta">{format!("Em relação à revisão vigente: entregas novas {}; alteradas {}; retiradas {}.{}{}",
                        if x.added.is_empty() { "nenhuma".into() } else { x.added.join(", ") },
                        if x.changed.is_empty() { "nenhuma".into() } else { x.changed.join(", ") },
                        if x.removed.is_empty() { "nenhuma".into() } else { x.removed.join(", ") },
                        if x.scope_changed { " O texto do escopo mudou." } else { "" },
                        if x.milestones_changed { " Os marcos mudaram." } else { "" })}</p>
                })}
                {revision_body(r, false)}
            }
            .into_any()
        }
        None => view! { <p>"Nenhum rascunho aberto."</p> }.into_any(),
    };
    let draft_actions = view! {
        <div class="form-actions">
            <div class="parties-part" hidden=move || !(open() && can().manage)>
                {button("pj-edit-scope", "Editar rascunho do escopo", "secondary-button", move || p.edit_scope())}
            </div>
            <div class="parties-part" hidden=move || !(open() && can().approve && draft().is_some())>
                {button("pj-approve", "Aprovar esta revisão", "primary-button", move || p.approve())}
            </div>
        </div>
        <p class="field-hint" hidden=move || !(can().approve && draft().is_some())>"Quem editou o rascunho não aprova a mesma revisão. A aprovação substitui a revisão vigente, que fica guardada sem alteração."</p>
        <div class="parties-part" hidden=move || !(open() && can().manage && draft().is_some())>
            <form novalidate=true on:submit=move |e: ev::SubmitEvent| { e.prevent_default(); p.discard_draft(); }>
                {fields(DISCARD)}
                <div class="form-actions"><button id="pj-discard" type="submit" class="secondary-button">"Descartar rascunho"</button></div>
            </form>
        </div>
    }
    .into_any();
    let history = view! {
        <p hidden=move || d().is_some_and(|d| !d.revisions.is_empty())>"Nenhuma revisão aprovada ou descartada ainda."</p>
        <ul id="pj-revisions" class="documents-list">
            {move || d().map(|d| d.revisions).unwrap_or_default().into_iter().map(|r| {
                let n = r.number;
                view! { <li><p class="documents-name"><strong>{format!("Revisão {}", r.number)}</strong>
                    <span class="documents-badge">{r.status_label.clone()}</span></p>
                    <p class="history-meta">{r.summary.clone()}</p>
                    <button type="button" class="secondary-button pj-view-revision" aria-label=format!("Consultar revisão {}", r.number)
                        on:click=move |_| p.view_revision(Some(n))>"Consultar"</button></li> }
            }).collect_view()}
        </ul>
        {move || viewed().map(|r| view! {
            <section class="pj-viewed" aria-labelledby="pj-viewed-title">
                <h3 id="pj-viewed-title" tabindex="-1">{format!("Revisão {} ({}), somente consulta", r.number, r.status_label)}</h3>
                {revision_body(r, false)}
                {button("pj-close-view", "Fechar consulta", "secondary-button", move || p.view_revision(None))}
            </section>
        })}
    }
    .into_any();
    let people = view! {
        <p hidden=move || d().is_some_and(|d| !d.stakeholders.is_empty())>"Nenhuma parte interessada registrada."</p>
        <ul id="pj-stakeholders" class="documents-list">
            {move || d().map(|d| d.stakeholders).unwrap_or_default().into_iter().map(|s| {
                let (s1, s2) = (s.clone(), s.clone());
                let editable = open() && can().manage && s.active;
                view! { <li><p class="documents-name"><strong>{s.input.name.clone()}</strong>
                    <span class="documents-badge">{s.role_label.clone()}</span>
                    <span class="documents-badge" data-status="withdrawn" hidden=s.active>"Retirada"</span></p>
                    <p class="history-meta">{[s.party.clone(), s.input.contact.clone()].into_iter().filter(|v| !v.is_empty()).collect::<Vec<_>>().join(" · ")}</p>
                    <div class="form-actions" hidden=!editable>
                        <button type="button" class="secondary-button" aria-label=format!("Alterar {}", s.input.name) on:click=move |_| p.edit_stakeholder(Some(&s1))>"Alterar"</button>
                        <button type="button" class="secondary-button" aria-label=format!("Retirar {}", s.input.name) on:click=move |_| p.remove_stakeholder(&s2)>"Retirar"</button>
                    </div></li> }
            }).collect_view()}
        </ul>
        <div class="parties-part" hidden=move || !(open() && can().manage)>
            <div hidden=move || p.stakeholder.get().is_some()>{button("pj-add-stakeholder", "Incluir parte interessada", "secondary-button", move || p.edit_stakeholder(None))}</div>
            <form novalidate=true hidden=move || p.stakeholder.get().is_none() on:submit=move |e: ev::SubmitEvent| { e.prevent_default(); p.save_stakeholder(); }>
                <p class="field-hint">"Parte interessada não ganha acesso ao sistema."</p>
                {fields(STAKEHOLDER)}
                <div class="form-actions"><button id="pj-save-stakeholder" type="submit" class="primary-button">"Gravar parte interessada"</button>
                    {button("pj-cancel-stakeholder", "Cancelar", "secondary-button", move || p.stakeholder.set(None))}</div>
            </form>
        </div>
    }
    .into_any();
    let decisions = view! {
        <p hidden=move || d().is_some_and(|d| !d.decisions.is_empty())>"Nenhuma decisão registrada."</p>
        <ul id="pj-decisions" class="documents-list">
            {move || d().map(|d| d.decisions).unwrap_or_default().into_iter().map(|x| view! {
                <li><p class="documents-name"><strong>{format!("{} · {}", x.decided_on, x.kind_label)}</strong></p>
                    <p>{x.summary.clone()}</p><p class="history-meta">{format!("Registrada por {}", x.author)}</p></li>
            }).collect_view()}
        </ul>
        <div class="parties-part" hidden=move || !(open() && can().manage)>
            <form novalidate=true on:submit=move |e: ev::SubmitEvent| { e.prevent_default(); p.record_decision(); }>
                {fields(DECISION)}
                <div class="form-actions"><button id="pj-record-decision" type="submit" class="secondary-button">"Registrar decisão"</button></div>
            </form>
        </div>
    }
    .into_any();
    let close = view! {
        <form novalidate=true on:submit=move |e: ev::SubmitEvent| { e.prevent_default(); p.close(); }>
            <p class="field-hint" hidden=move || can().mfa>"Encerrar exige a verificação em duas etapas confirmada nesta sessão."</p>
            {fields(CLOSE)}
            <div class="form-actions"><button id="pj-close" type="submit" class="secondary-button">"Encerrar projeto"</button></div>
        </form>
    }
    .into_any();
    view! {
        <section class="documents-card" aria-labelledby="pj-detail-title">
            <h2 id="pj-detail-title" tabindex="-1">{title}</h2>
            {body}
        </section>
        {card("pj-commitments-title", "Próximos compromissos", agenda)}
        <section class="documents-card" aria-labelledby="pj-current-title">
            <h2 id="pj-current-title" tabindex="-1">"Escopo vigente"</h2>
            {current_view}
        </section>
        <div class="parties-part" hidden=move || !(can().manage || can().approve)>
            <section class="documents-card" aria-labelledby="pj-draft-title">
                <h2 id="pj-draft-title" tabindex="-1">"Revisão em preparação"</h2>
                {draft_view}
                {draft_actions}
            </section>
        </div>
        {scope_editor()}
        {card("pj-revisions-title", "Revisões anteriores", history)}
        {card("pj-stakeholders-title", "Partes interessadas", people)}
        {card("pj-decisions-title", "Decisões", decisions)}
        {hide(move || open() && can().manage, card("pj-close-title", "Encerrar projeto", close))}
    }
    .into_any()
}
