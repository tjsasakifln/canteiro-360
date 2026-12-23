//! Telas de obrigações técnicas: pendências avaliadas pelo servidor, documentos técnicos,
//! atuações e exigências com exceções. Formulários simples descritos por listas de campos.
use super::model::{Act, Technical};
use canteiro_contracts::technical::*;
use canteiro_domain::parties::UFS;
use canteiro_domain::technical::{
    Activity, BasisKind, ExceptionStatus, Gate, Origin, RecordKind, RecordStatus, Relation,
    Requirement,
};
use leptos::{ev, prelude::*};

fn tc() -> Technical {
    expect_context::<Technical>()
}

type Options = fn(&TechnicalState) -> Vec<(String, String)>;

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
macro_rules! labelled_options {
    ($name:ident, $ty:ty, $empty:literal) => {
        fn $name(_: &TechnicalState) -> Vec<(String, String)> {
            choose(
                <$ty>::ALL
                    .iter()
                    .map(|v| (v.as_str().into(), v.label().into())),
                $empty,
            )
        }
    };
}
labelled_options!(kinds, RecordKind, "Escolha");
labelled_options!(activities, Activity, "Escolha");
labelled_options!(requirements, Requirement, "Escolha");
labelled_options!(origins, Origin, "Escolha");
labelled_options!(bases, BasisKind, "Escolha");
labelled_options!(relations, Relation, "Escolha");
fn gates(_: &TechnicalState) -> Vec<(String, String)> {
    choose(
        Gate::ALL
            .iter()
            .map(|v| (v.as_str().into(), v.label().into())),
        "Escolha",
    )
}
fn eval_gates(_: &TechnicalState) -> Vec<(String, String)> {
    choose(
        Gate::ALL
            .iter()
            .map(|v| (v.as_str().into(), v.label().into())),
        "Cada exigência no próprio evento",
    )
}
fn ufs(_: &TechnicalState) -> Vec<(String, String)> {
    choose(UFS.iter().map(|u| ((*u).into(), (*u).into())), "Escolha")
}
fn scopes(s: &TechnicalState) -> Vec<(String, String)> {
    choose(
        s.scopes.iter().map(|c| (c.value.clone(), c.label.clone())),
        "Escolha a referência",
    )
}
fn detail_choices(
    s: &TechnicalState,
    pick: fn(&TechnicalDetail) -> &Vec<canteiro_contracts::parties::Choice>,
    empty: &str,
) -> Vec<(String, String)> {
    choose(
        s.detail
            .iter()
            .flat_map(|d| pick(d).iter().map(|c| (c.value.clone(), c.label.clone())))
            .collect::<Vec<_>>()
            .into_iter(),
        empty,
    )
}
fn professionals(s: &TechnicalState) -> Vec<(String, String)> {
    detail_choices(s, |d| &d.professionals, "Escolha (só ART e RRT)")
}
fn parties(s: &TechnicalState) -> Vec<(String, String)> {
    detail_choices(s, |d| &d.parties, "Nenhuma")
}
fn documents(s: &TechnicalState) -> Vec<(String, String)> {
    detail_choices(s, |d| &d.documents, "Nenhum")
}
fn evidence(s: &TechnicalState) -> Vec<(String, String)> {
    detail_choices(s, |d| &d.documents, "Escolha o documento")
}
fn obligations(s: &TechnicalState) -> Vec<(String, String)> {
    choose(
        s.detail
            .iter()
            .flat_map(|d| {
                d.obligations
                    .iter()
                    .filter(|o| o.active)
                    .map(|o| (o.id.clone(), o.label.clone()))
            })
            .collect::<Vec<_>>()
            .into_iter(),
        "Escolha a exigência",
    )
}
fn records(s: &TechnicalState) -> Vec<(String, String)> {
    choose(
        s.detail
            .iter()
            .flat_map(|d| {
                d.records
                    .iter()
                    .filter(|r| r.status == RecordStatus::Active)
                    .map(|r| (r.id.clone(), format!("{} {}", r.kind_label, r.number)))
            })
            .collect::<Vec<_>>()
            .into_iter(),
        "Escolha o registro",
    )
}
fn sources_any(s: &TechnicalState) -> Vec<(String, String)> {
    choose(
        s.sources
            .iter()
            .filter(|x| x.origin_source)
            .map(|x| (x.code.clone(), x.label.clone())),
        "Nenhuma (cite a cláusula ou a regra interna)",
    )
}
fn sources_legal(s: &TechnicalState) -> Vec<(String, String)> {
    choose(
        s.sources
            .iter()
            .filter(|x| x.legal_basis)
            .map(|x| (x.code.clone(), x.label.clone())),
        "Nenhuma",
    )
}

const SCOPE: &[Spec] = &[Spec(
    "tc-scope",
    "Obra, contrato, orçamento ou projeto",
    "Só as referências do seu acesso. Registros de uma referência não valem para outra.",
    Kind::Choice(scopes),
)];
const EVALUATE: &[Spec] = &[
    Spec(
        "tc-eval-date",
        "Data do evento",
        "Vazio é hoje.",
        Kind::Date,
    ),
    Spec("tc-eval-gate", "Evento", "", Kind::Choice(eval_gates)),
];
const RECORD: &[Spec] = &[
    Spec(
        "tc-rec-kind",
        "Tipo",
        "ART no sistema CONFEA/CREA; RRT no CAU. CNO é só dado de apoio.",
        Kind::Choice(kinds),
    ),
    Spec(
        "tc-rec-number",
        "Número, como consta no documento",
        "Números provisórios ou de teste são recusados.",
        Kind::Text,
    ),
    Spec(
        "tc-rec-professional",
        "Profissional (ART e RRT)",
        "Só profissionais ativos com registro no conselho do tipo escolhido.",
        Kind::Choice(professionals),
    ),
    Spec(
        "tc-rec-uf",
        "UF do conselho (ART e RRT)",
        "",
        Kind::Choice(ufs),
    ),
    Spec(
        "tc-rec-issuer",
        "Emissor (licença, seguro e garantia)",
        "Órgão, seguradora ou garantidor.",
        Kind::Text,
    ),
    Spec(
        "tc-rec-description",
        "Objeto ou descrição (opcional)",
        "",
        Kind::Text,
    ),
    Spec(
        "tc-rec-amount",
        "Valor segurado ou garantido (opcional)",
        "Só para seguro e garantia. Exemplo: 150000,00.",
        Kind::Text,
    ),
    Spec(
        "tc-rec-registered",
        "Data de registro (obrigatória em ART e RRT)",
        "Data em que o documento foi registrado no conselho ou emitido, como consta nele. Na ART e no RRT ela permite conferir se o registro veio antes do início da atividade.",
        Kind::Date,
    ),
    Spec("tc-rec-from", "Início da vigência", "", Kind::Date),
    Spec("tc-rec-until", "Fim da vigência (opcional)", "", Kind::Date),
    Spec(
        "tc-rec-document",
        "Documento (opcional agora)",
        "Arquivo aceito enviado na página de documentos desta referência. Sem ele, o registro não comprova exigências.",
        Kind::Choice(documents),
    ),
];
const DESIGNATION: &[Spec] = &[
    Spec(
        "tc-des-professional",
        "Profissional",
        "",
        Kind::Choice(professionals),
    ),
    Spec(
        "tc-des-activity",
        "Atividade",
        "Elaborador do orçamento, autor do projeto, responsável pela execução ou fiscal.",
        Kind::Choice(activities),
    ),
    Spec("tc-des-position", "Cargo (opcional)", "", Kind::Text),
    Spec(
        "tc-des-party",
        "Empresa do profissional (opcional)",
        "",
        Kind::Choice(parties),
    ),
    Spec("tc-des-starts", "Início da atuação", "", Kind::Date),
];
const OBLIGATION: &[Spec] = &[
    Spec(
        "tc-obl-requirement",
        "O que é exigido",
        "",
        Kind::Choice(requirements),
    ),
    Spec(
        "tc-obl-activity",
        "Atividade",
        "Uma atividade não satisfaz a outra.",
        Kind::Choice(activities),
    ),
    Spec(
        "tc-obl-gate",
        "Evento em que é conferido",
        "Ao finalizar o orçamento, as exigências da aprovação aparecem como aviso.",
        Kind::Choice(gates),
    ),
    Spec(
        "tc-obl-origin",
        "Origem",
        "Norma, contrato ou política da empresa. Referências do SICOP não criam obrigação em contrato privado.",
        Kind::Choice(origins),
    ),
    Spec(
        "tc-obl-source",
        "Fonte do catálogo",
        "Obrigatória para norma.",
        Kind::Choice(sources_any),
    ),
    Spec(
        "tc-obl-location",
        "Artigo, cláusula ou regra",
        "Exemplo: cláusula 7.2 do contrato.",
        Kind::Text,
    ),
    Spec("tc-obl-note", "Observação (opcional)", "", Kind::Text),
];
const EXCEPTION: &[Spec] = &[
    Spec(
        "tc-exc-obligation",
        "Exigência",
        "",
        Kind::Choice(obligations),
    ),
    Spec(
        "tc-exc-kind",
        "Fundamento",
        "A ausência do campo no formulário do SICOP não é fundamento.",
        Kind::Choice(bases),
    ),
    Spec(
        "tc-exc-source",
        "Norma (para fundamento em norma)",
        "",
        Kind::Choice(sources_legal),
    ),
    Spec("tc-exc-location", "Artigo ou cláusula", "", Kind::Text),
    Spec(
        "tc-exc-document",
        "Documento do contrato (para fundamento em contrato)",
        "",
        Kind::Choice(documents),
    ),
    Spec(
        "tc-exc-justification",
        "Justificativa",
        "Ao menos 40 caracteres: por que não se aplica a esta atividade. Textos como \"não se aplica\" não bastam.",
        Kind::Area,
    ),
    Spec(
        "tc-exc-until",
        "Vale até (opcional)",
        "Vencida, a exigência volta a valer.",
        Kind::Date,
    ),
];

fn spec_view(spec: &'static Spec) -> AnyView {
    let t = tc();
    let Spec(id, label, hint, kind) = spec;
    let (id, label, hint) = (*id, *label, *hint);
    let hint_view = (!hint.is_empty())
        .then(|| view! { <p id=format!("{id}-hint") class="field-hint">{hint}</p> });
    let described = (!hint.is_empty()).then(|| format!("{id}-hint"));
    let value = move || t.get(id);
    let write = move |e: ev::Event| t.set(id, event_target_value(&e));
    let control = match *kind {
        Kind::Choice(options) => view! {
            <select id=id aria-describedby=described prop:value=value
                on:change=move |e| t.set(id, event_target_value(&e))>
                {move || t.state.with(|s| s.as_ref().map(options).unwrap_or_default()).into_iter().map(|(v, l)| {
                    let selected = t.get(id) == v;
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

pub(super) fn scope_picker() -> AnyView {
    let t = tc();
    let body = view! {
        <form novalidate=true on:submit=move |e: ev::SubmitEvent| { e.prevent_default(); t.open_scope(); }>
            {fields(SCOPE)}
            <div class="form-actions"><button id="tc-open" type="submit" class="secondary-button">"Abrir"</button></div>
        </form>
        <p hidden=move || t.state.with(|s| s.as_ref().is_none_or(|s| !s.scopes.is_empty()))>
            "Nenhuma obra, contrato, orçamento ou projeto no seu acesso. Peça ao administrador da empresa o acesso Consultar na referência."</p>
    }
    .into_any();
    card("tc-scope-title", "Referência", body)
}

fn rows<T: Clone + Send + Sync + 'static>(
    list: impl Fn(&TechnicalDetail) -> Vec<T> + Copy + Send + Sync + 'static,
) -> impl Fn() -> Vec<T> + Copy + Send + Sync + 'static {
    let t = tc();
    move || t.detail().map(|d| list(&d)).unwrap_or_default()
}

pub(super) fn pending_tab() -> AnyView {
    let t = tc();
    let pending = rows(|d| d.pending.clone());
    let alerts = rows(|d| d.alerts.clone());
    let body = view! {
        <form class="parties-filters" novalidate=true on:submit=move |e: ev::SubmitEvent| { e.prevent_default(); t.load(true); }>
            {fields(EVALUATE)}
            <div class="form-actions"><button id="tc-evaluate" type="submit" class="secondary-button">"Avaliar"</button></div>
        </form>
        <p id="tc-gate-summary" class="tc-summary" hidden=move || t.detail().is_none_or(|d| d.gate_summary.is_empty())>
            {move || t.detail().map(|d| d.gate_summary).unwrap_or_default()}</p>
        <p class="field-hint">{move || t.detail().map(|d| format!("Avaliação em {}. O sistema confere datas, atividades, documentos e atuações; não consulta nem autentica documentos no conselho.", show_iso(&d.evaluated_on))).unwrap_or_default()}</p>
        <section class="tc-alerts" aria-labelledby="tc-alerts-title" hidden=move || alerts().is_empty()>
            <h3 id="tc-alerts-title">"Vencimentos e substituições"</h3>
            <ul id="tc-alerts">{move || alerts().into_iter().map(|a| view! { <li>{a}</li> }).collect_view()}</ul>
        </section>
        <p hidden=move || !pending().is_empty()>"Nenhuma exigência definida nesta referência. Defina o que é necessário em cada atividade na aba Exigências e exceções."</p>
        <ul id="tc-pending" class="documents-list">
            {move || pending().into_iter().map(|r| view! {
                <li data-state=r.state.clone()>
                    <p class="documents-name"><strong>{format!("{}: {}", r.activity, r.requirement)}</strong>
                        <span class="documents-badge" data-status=match r.state.as_str() { "satisfied" => "active", "excepted" => "pending", _ => "withdrawn" }>{r.state_label.clone()}</span></p>
                    <p class="history-meta">{format!("Conferida em: {}", r.gate)}</p>
                    <p class="history-meta">{format!("Origem da regra: {}", r.origin)}</p>
                    <p class="history-meta" hidden=r.satisfied_by.is_empty()>{format!("Atendida por: {}", r.satisfied_by)}</p>
                    <p class="history-meta" hidden=r.notice.is_empty()>{r.notice.clone()}</p>
                    <div hidden=r.missing.is_empty()><p class="tc-label">"O que falta"</p>
                        <ul class="tc-missing">{r.missing.iter().map(|m| view! { <li>{m.clone()}</li> }).collect_view()}</ul></div>
                    <p class="history-meta" hidden=r.resolver.is_empty()>{format!("Quem pode resolver: {}", r.resolver)}</p>
                </li>
            }).collect_view()}
        </ul>
    }
    .into_any();
    card("tc-pending-title", "Pendências", body)
}

fn show_iso(value: &str) -> String {
    let parts: Vec<&str> = value.split('-').collect();
    if parts.len() == 3 {
        format!("{}/{}/{}", parts[2], parts[1], parts[0])
    } else {
        value.to_owned()
    }
}

fn act_button(
    label: String,
    act: Act,
    id: String,
    version: i64,
    item: String,
    aria: String,
) -> AnyView {
    let t = tc();
    view! { <button type="button" class="secondary-button" aria-label=aria
    on:click=move |_| t.start(act, id.clone(), version, item.clone())>{label}</button> }
    .into_any()
}

pub(super) fn records_tab() -> AnyView {
    let t = tc();
    let list = rows(|d| d.records.clone());
    let manage = move || t.can().manage;
    let body = view! {
        <p hidden=move || !list().is_empty()>"Nenhum documento técnico nesta referência."</p>
        <ul id="tc-records" class="documents-list">
            {move || list().into_iter().map(|r| {
                let label = format!("{} {}", r.kind_label, r.number);
                let active = r.status == RecordStatus::Active;
                let can = manage();
                view! {
                    <li>
                        <p class="documents-name"><strong>{label.clone()}</strong>
                            <span class="documents-badge" data-status=match r.status { RecordStatus::Active => "active", RecordStatus::Ended => "pending", RecordStatus::Invalidated => "withdrawn" }>{r.status_label.clone()}</span></p>
                        <dl class="pj-facts">
                            <div hidden=r.professional.is_empty()><dt>"Profissional"</dt><dd>{r.professional.clone()}</dd></div>
                            <div hidden=r.council.is_empty()><dt>"Conselho do registro"</dt><dd>{r.council.clone()}</dd></div>
                            <div hidden=r.issuer.is_empty()><dt>"Emissor"</dt><dd>{r.issuer.clone()}</dd></div>
                            <div><dt>"Atividades"</dt><dd>{r.activities.clone()}</dd></div>
                            <div><dt>"Vigência"</dt><dd>{r.period.clone()}</dd></div>
                            <div hidden=r.registered_on.is_empty()><dt>"Registro"</dt><dd>{r.registered_on.clone()}</dd></div>
                            <div hidden=r.amount.is_empty()><dt>"Valor"</dt><dd>{r.amount.clone()}</dd></div>
                            <div><dt>"Documento"</dt><dd>{r.document.clone()}</dd></div>
                        </dl>
                        <p class="history-meta" hidden=r.description.is_empty()>{r.description.clone()}</p>
                        <ul class="tc-notes">{r.notes.iter().map(|n| view! { <li>{n.clone()}</li> }).collect_view()}</ul>
                        <p class="history-meta" hidden=!r.checks.is_empty()>"Nenhuma consulta ao conselho registrada. Anexar o arquivo não é consulta."</p>
                        <ul class="tc-notes">{r.checks.iter().map(|n| view! { <li>{n.clone()}</li> }).collect_view()}</ul>
                        <div class="form-actions" hidden=!can>
                            {(active && !r.has_document).then(|| act_button("Anexar documento".into(), Act::Attach, r.id.clone(), r.version, label.clone(), format!("Anexar documento a {label}")))}
                            {(r.status != RecordStatus::Invalidated).then(|| act_button("Registrar consulta".into(), Act::Check, r.id.clone(), r.version, label.clone(), format!("Registrar consulta de {label}")))}
                            {(r.status != RecordStatus::Invalidated).then(|| act_button("Substituir ou ligar".into(), Act::Relate, r.id.clone(), r.version, label.clone(), format!("Substituir ou ligar {label}")))}
                            {active.then(|| act_button("Encerrar".into(), Act::End, r.id.clone(), r.version, label.clone(), format!("Encerrar {label}")))}
                            {(r.status != RecordStatus::Invalidated).then(|| act_button("Invalidar".into(), Act::Invalidate, r.id.clone(), r.version, label.clone(), format!("Invalidar {label}")))}
                        </div>
                    </li>
                }
            }).collect_view()}
        </ul>
        {hide(manage, view! {
            <section class="documents-card pj-editor" aria-labelledby="tc-rec-title">
                <h3 id="tc-rec-title">"Cadastrar documento técnico"</h3>
                <p class="field-hint" hidden=move || t.detail().is_none_or(|d| !d.professionals.is_empty())>
                    "A lista de profissionais aparece para quem também consulta os cadastros da empresa. Sem ela, ART e RRT não podem ser cadastradas; peça essa capacidade ao administrador."</p>
                <form novalidate=true on:submit=move |e: ev::SubmitEvent| { e.prevent_default(); t.create_record(); }>
                    {fields(RECORD)}
                    <fieldset class="pj-decision"><legend>"Atividades cobertas"</legend>
                        {Activity::ALL.iter().map(|a| {
                            let a = *a;
                            let id = format!("tc-rec-activity-{}", a.as_str());
                            let label_for = id.clone();
                            view! { <div class="permission-checkbox"><input id=id type="checkbox"
                                prop:checked=move || t.activities.with(|l| l.contains(&a))
                                on:change=move |e| t.toggle_activity(a, event_target_checked(&e))/>
                                <label for=label_for>{a.label()}</label></div> }
                        }).collect_view()}
                    </fieldset>
                    <div class="form-actions"><button id="tc-rec-save" type="submit" class="primary-button">"Gravar registro"</button></div>
                </form>
            </section>
        }.into_any())}
    }
    .into_any();
    card("tc-records-title", "Documentos técnicos", body)
}

pub(super) fn designations_tab() -> AnyView {
    let t = tc();
    let list = rows(|d| d.designations.clone());
    let report = rows(|d| d.report.clone());
    let manage = move || t.can().manage;
    let body = view! {
        <h3>"Responsáveis técnicos na data avaliada"</h3>
        <p class="field-hint">"Quem responde por cada atividade, com registro e empresa. Quem digitou aparece à parte e não é responsável técnico."</p>
        <p hidden=move || !report().is_empty()>"Nenhuma atuação vigente na data avaliada."</p>
        <div class="tc-table-wrap" hidden=move || report().is_empty()>
            <table id="tc-report" class="tc-table">
                <caption class="visually-hidden">"Responsáveis técnicos por atividade"</caption>
                <thead><tr><th scope="col">"Atividade"</th><th scope="col">"Responsável técnico"</th><th scope="col">"Registro no conselho"</th><th scope="col">"Cargo e empresa"</th><th scope="col">"ART ou RRT"</th><th scope="col">"Digitado por"</th></tr></thead>
                <tbody>{move || report().into_iter().map(|r| view! {
                    <tr><td>{r.activity}</td><td>{r.professional}</td><td>{r.registration}</td>
                        <td>{[r.position, r.company].into_iter().filter(|v| !v.is_empty()).collect::<Vec<_>>().join(", ")}</td>
                        <td>{r.records}</td><td>{r.recorded_by}</td></tr>
                }).collect_view()}</tbody>
            </table>
        </div>
        <h3>"Atuações"</h3>
        <p hidden=move || !list().is_empty()>"Nenhuma atuação nesta referência."</p>
        <ul id="tc-designations" class="documents-list">
            {move || list().into_iter().map(|d| {
                let label = format!("{}, {}", d.professional, d.activity);
                let can = manage() && d.open;
                view! {
                    <li>
                        <p class="documents-name"><strong>{label.clone()}</strong>
                            <span class="documents-badge" data-status=if d.open { "active" } else { "pending" }>{if d.open { "Em vigor" } else { "Encerrada" }}</span></p>
                        <p class="history-meta">{[d.registration.clone(), d.position.clone(), d.company.clone()].into_iter().filter(|v| !v.is_empty()).collect::<Vec<_>>().join(" · ")}</p>
                        <p class="history-meta">{d.period.clone()}</p>
                        <p class="history-meta">{format!("Registrado por: {}", d.recorded_by)}</p>
                        <div class="form-actions" hidden=!can>{act_button("Encerrar atuação".into(), Act::EndDesignation, d.id.clone(), d.version, label.clone(), format!("Encerrar atuação de {label}"))}</div>
                    </li>
                }
            }).collect_view()}
        </ul>
        {hide(manage, view! {
            <section class="documents-card pj-editor" aria-labelledby="tc-des-title">
                <h3 id="tc-des-title">"Designar atuação"</h3>
                <form novalidate=true on:submit=move |e: ev::SubmitEvent| { e.prevent_default(); t.designate(); }>
                    {fields(DESIGNATION)}
                    <div class="form-actions"><button id="tc-des-save" type="submit" class="primary-button">"Gravar atuação"</button></div>
                </form>
            </section>
        }.into_any())}
    }
    .into_any();
    card("tc-designations-title", "Atuações e responsáveis", body)
}

pub(super) fn obligations_tab() -> AnyView {
    let t = tc();
    let list = rows(|d| d.obligations.clone());
    let exceptions = rows(|d| d.exceptions.clone());
    let manage = move || t.can().manage;
    let approve = move || t.can().approve;
    let body = view! {
        <h3>"Exigências"</h3>
        <p hidden=move || !list().is_empty()>"Nenhuma exigência definida nesta referência. Defina o que é necessário em cada atividade."</p>
        <ul id="tc-obligations" class="documents-list">
            {move || list().into_iter().map(|o| {
                let can = manage() && o.active;
                view! {
                    <li>
                        <p class="documents-name"><strong>{o.label.clone()}</strong>
                            <span class="documents-badge" data-status=if o.active { "active" } else { "withdrawn" }>{if o.active { "Ativa" } else { "Retirada" }}</span></p>
                        <p class="history-meta">{o.origin.clone()}</p>
                        <p class="history-meta" hidden=o.note.is_empty()>{o.note.clone()}</p>
                        <p class="history-meta" hidden=o.retire_reason.is_empty()>{format!("Retirada: {}", o.retire_reason)}</p>
                        <div class="form-actions" hidden=!can>{act_button("Retirar exigência".into(), Act::Retire, o.id.clone(), o.version, o.label.clone(), format!("Retirar exigência {}", o.label))}</div>
                    </li>
                }
            }).collect_view()}
        </ul>
        {hide(manage, view! {
            <section class="documents-card pj-editor" aria-labelledby="tc-obl-title">
                <h3 id="tc-obl-title">"Definir exigência"</h3>
                <form novalidate=true on:submit=move |e: ev::SubmitEvent| { e.prevent_default(); t.define_obligation(); }>
                    {fields(OBLIGATION)}
                    <div class="form-actions"><button id="tc-obl-save" type="submit" class="primary-button">"Gravar exigência"</button></div>
                </form>
            </section>
        }.into_any())}
        <h3>"Exceções"</h3>
        <p hidden=move || !exceptions().is_empty()>"Nenhum pedido de exceção nesta referência."</p>
        <ul id="tc-exceptions" class="documents-list">
            {move || exceptions().into_iter().map(|x| {
                let label = format!("Exceção para {}", x.obligation);
                let decide = approve() && !x.own && x.status == ExceptionStatus::Requested;
                let revoke = (approve() || manage()) && x.status == ExceptionStatus::Approved;
                let own_pending = x.own && x.status == ExceptionStatus::Requested && approve();
                view! {
                    <li>
                        <p class="documents-name"><strong>{label.clone()}</strong>
                            <span class="documents-badge" data-status=match x.status { ExceptionStatus::Approved => "active", ExceptionStatus::Requested => "pending", _ => "withdrawn" }>{x.status_label.clone()}</span></p>
                        <p class="history-meta">{format!("Fundamento: {}", x.basis)}</p>
                        <p class="pj-text">{x.justification.clone()}</p>
                        <p class="history-meta">{format!("Vale até: {}. Pedido por: {}", x.valid_until, x.requested_by)}</p>
                        <p class="history-meta" hidden=x.decision.is_empty()>{x.decision.clone()}</p>
                        <p class="history-meta" hidden=!own_pending>"Você pediu esta exceção; outra pessoa com Aprovar exceção técnica decide."</p>
                        <div class="form-actions" hidden=!(decide || revoke)>
                            {decide.then(|| act_button("Decidir".into(), Act::Decide, x.id.clone(), x.version, label.clone(), format!("Decidir {label}")))}
                            {revoke.then(|| act_button("Revogar".into(), Act::Revoke, x.id.clone(), x.version, label.clone(), format!("Revogar {label}")))}
                        </div>
                    </li>
                }
            }).collect_view()}
        </ul>
        {hide(manage, view! {
            <section class="documents-card pj-editor" aria-labelledby="tc-exc-title">
                <h3 id="tc-exc-title">"Pedir exceção (não aplicabilidade)"</h3>
                <p class="field-hint">"A exceção precisa de fundamento: norma com artigo, cláusula do contrato com o documento, ou exceção da empresa aprovada por outra pessoa. No formulário do SICOP alguns tipos de orçamento (Projetos, Manutenção e Serviços) não pediam o campo ART/RRT; isso não dispensa a obrigação legal."</p>
                <form novalidate=true on:submit=move |e: ev::SubmitEvent| { e.prevent_default(); t.request_exception(); }>
                    {fields(EXCEPTION)}
                    <div class="form-actions"><button id="tc-exc-save" type="submit" class="primary-button">"Pedir exceção"</button></div>
                </form>
            </section>
        }.into_any())}
    }
    .into_any();
    card("tc-obligations-title", "Exigências e exceções", body)
}

pub(super) fn sources_tab() -> AnyView {
    let t = tc();
    let list = move || t.state.get().map(|s| s.sources).unwrap_or_default();
    let body = view! {
        <p class="field-hint">{move || t.state.get().map(|s| format!("Catálogo {}. Referências registradas; não constituem validação pelo conselho. As localizações marcadas como pendentes vêm da matriz de rastreabilidade e ainda não foram conferidas no texto oficial.", s.ruleset)).unwrap_or_default()}</p>
        <ul id="tc-sources" class="documents-list">
            {move || list().into_iter().map(|s| view! {
                <li>
                    <p class="documents-name"><strong>{s.label.clone()}</strong>
                        <span class="documents-badge" data-status=if s.verified { "active" } else { "pending" }>{if s.verified { "Conferida" } else { "Conferência pendente" }}</span></p>
                    <p class="history-meta">{format!("{} · {} · {}", s.code, s.nature, s.location)}</p>
                    <p class="history-meta" hidden=s.url.is_empty()><a class="text-link" href=s.url.clone() rel="noopener noreferrer" target="_blank">"Abrir fonte oficial"</a></p>
                </li>
            }).collect_view()}
        </ul>
    }
    .into_any();
    card("tc-sources-title", "Fontes e regras", body)
}

/// Formulário do ato aberto sobre um item.
pub(super) fn act_panel() -> AnyView {
    let t = tc();
    let acting = move || t.acting.get();
    let is = move |list: &'static [Act]| move || acting().is_some_and(|(a, ..)| list.contains(&a));
    let title = move || {
        acting()
            .map(|(a, _, _, label)| {
                let what = match a {
                    Act::Attach => "Anexar documento",
                    Act::End => "Encerrar",
                    Act::Invalidate => "Invalidar",
                    Act::Check => "Registrar consulta ao conselho ou ao emissor",
                    Act::Relate => "Substituir ou ligar",
                    Act::EndDesignation => "Encerrar atuação",
                    Act::Retire => "Retirar exigência",
                    Act::Decide => "Decidir exceção",
                    Act::Revoke => "Revogar exceção",
                };
                format!("{what}: {label}")
            })
            .unwrap_or_default()
    };
    let hint = move || match acting().map(|a| a.0) {
        Some(Act::Invalidate) => {
            "Invalidar é para registro com dados errados ou documento que não corresponde. Ele deixa de comprovar exigências; o que foi gravado continua no histórico. Explique com ao menos 20 caracteres."
        }
        Some(Act::End) => {
            "Vale a partir de hoje; eventos anteriores continuam com o registro que valia."
        }
        Some(Act::Check) => {
            "Registre a consulta que você fez, com a fonte e a evidência (por exemplo, a tela da consulta salva em PDF na página de documentos). O sistema não autentica o documento."
        }
        Some(Act::Relate) => {
            "Escolha o registro novo. Na substituição, o novo vale a partir da data de efeito e o anterior conserva número, profissional e período."
        }
        Some(Act::EndDesignation) => {
            "Depois do fim, o profissional só compõe eventos com nova atuação."
        }
        Some(Act::Decide) => "Confira o fundamento e a justificativa. Quem pediu não decide.",
        Some(Act::Retire) => {
            "Explique com ao menos 40 caracteres por que a exigência deixa de valer. Exigência de norma ou de contrato só é retirada depois de exceção aprovada, sem prazo, decidida por outra pessoa; quem tem pedido de exceção aberto não retira a exigência."
        }
        _ => "",
    };
    let relation_specs: &'static [Spec] = &[
        Spec(
            "tc-act-relation",
            "Tipo de ligação",
            "",
            Kind::Choice(relations),
        ),
        Spec(
            "tc-act-other",
            "Registro novo ou ligado",
            "",
            Kind::Choice(records),
        ),
    ];
    let source_specs: &'static [Spec] = &[Spec(
        "tc-act-source",
        "Onde foi consultado",
        "Exemplo: serviço de consulta pública do conselho regional.",
        Kind::Text,
    )];
    let doc_attach: &'static [Spec] = &[Spec(
        "tc-act-document",
        "Documento",
        "",
        Kind::Choice(evidence),
    )];
    let date_specs: &'static [Spec] = &[Spec("tc-act-date", "Data", "", Kind::Date)];
    let reason_specs: &'static [Spec] = &[Spec(
        "tc-act-reason",
        "Motivo ou observação",
        "",
        Kind::Area,
    )];
    view! {
        <section class="documents-card pj-editor" aria-labelledby="tc-act-title" hidden=move || acting().is_none()>
            <h2 id="tc-act-title" tabindex="-1">{title}</h2>
            <p class="field-hint">{hint}</p>
            <form novalidate=true on:submit=move |e: ev::SubmitEvent| { e.prevent_default(); t.submit_act(true); }
                on:keydown=move |e: ev::KeyboardEvent| if e.key() == "Escape" { t.cancel_act(); }>
                {hide(is(&[Act::Relate]), fields(relation_specs))}
                {hide(is(&[Act::Attach, Act::Check]), fields(doc_attach))}
                {hide(is(&[Act::Check]), fields(source_specs))}
                {hide(is(&[Act::End, Act::Check, Act::Relate, Act::EndDesignation]), fields(date_specs))}
                {hide(is(&[Act::End, Act::Invalidate, Act::Check, Act::Relate, Act::EndDesignation, Act::Retire, Act::Decide, Act::Revoke]), fields(reason_specs))}
                <div class="form-actions">
                    <button id="tc-act-confirm" type="submit" class="primary-button">{move || if acting().is_some_and(|a| a.0 == Act::Decide) { "Aprovar exceção" } else { "Confirmar" }}</button>
                    {move || acting().is_some_and(|a| a.0 == Act::Decide).then(|| view! {
                        <button id="tc-act-reject" type="button" class="secondary-button" on:click=move |_| t.submit_act(false)>"Recusar exceção"</button>
                    })}
                    <button id="tc-act-cancel" type="button" class="text-link" on:click=move |_| t.cancel_act()>"Cancelar"</button>
                </div>
            </form>
        </section>
    }
    .into_any()
}
