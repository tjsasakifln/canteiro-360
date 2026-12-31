//! Paralisação, retomada e ajuste de prazo (issue 30). A tela mostra a linha do tempo por
//! frente e as linhas prontas de cada ato; dias, projeções, prazos, quem decide e as
//! pendências vêm do servidor, que confere tudo de novo em cada ato. O que foi digitado fica
//! na tela quando o servidor recusa.
use super::{K, k};
use canteiro_contracts::contracts::*;
use canteiro_contracts::parties::Choice;
use leptos::{ev, prelude::*};

pub(super) fn field(
    k: K,
    id: String,
    label: &'static str,
    kind: &'static str,
    value: String,
) -> AnyView {
    let read = {
        let (id, value) = (id.clone(), value);
        move || {
            k.vals
                .with(|m| m.get(&id).cloned().unwrap_or_else(|| value.clone()))
        }
    };
    let write = {
        let id = id.clone();
        move |e: ev::Event| k.set(id.clone(), event_target_value(&e))
    };
    let control = if kind == "area" {
        view! { <textarea id=id.clone() rows="3" prop:value=read on:input=write disabled=move || k.busy.get()></textarea> }.into_any()
    } else {
        view! { <input id=id.clone() type=kind prop:value=read on:input=write disabled=move || k.busy.get()/> }.into_any()
    };
    view! { <div class="field"><label for=id>{label}</label>{control}</div> }.into_any()
}

fn pick(
    k: K,
    id: String,
    label: &'static str,
    options: Vec<Choice>,
    blank: &'static str,
) -> AnyView {
    let read = {
        let id = id.clone();
        move || k.vals.with(|m| m.get(&id).cloned().unwrap_or_default())
    };
    let write = {
        let id = id.clone();
        move |e: ev::Event| k.set(id.clone(), event_target_value(&e))
    };
    view! {
        <div class="field"><label for=id.clone()>{label}</label>
            <select id=id prop:value=read disabled=move || k.busy.get() on:change=write>
                <option value="">{blank}</option>
                {options.into_iter().map(|c| view! { <option value=c.value>{c.label}</option> }).collect_view()}
            </select></div>
    }
    .into_any()
}

pub(super) fn go(
    k: K,
    id: String,
    label: String,
    primary: bool,
    act: impl Fn() + 'static,
) -> AnyView {
    view! {
        <button type="button" id=id class=if primary { "primary-button" } else { "secondary-button" }
            disabled=move || k.busy.get() on:click=move |_| act()>{label}</button>
    }
    .into_any()
}

fn choices(v: &[PauseChoice]) -> Vec<Choice> {
    v.iter()
        .map(|c| Choice {
            value: c.value.clone(),
            label: c.label.clone(),
        })
        .collect()
}
fn docs(v: &[DocumentChoice]) -> Vec<Choice> {
    v.iter()
        .map(|c| Choice {
            value: c.id.clone(),
            label: c.label.clone(),
        })
        .collect()
}

pub(super) fn lines(v: &[PauseLine]) -> AnyView {
    view! {
        <dl class="summary-list">{v.iter().map(|l| view! { <div><dt>{l.label.clone()}</dt><dd>{l.value.clone()}</dd></div> }).collect_view()}</dl>
    }
    .into_any()
}

pub(super) fn pending(title: &'static str, v: &[String]) -> AnyView {
    view! {
        <div class="permission-notice" hidden=v.is_empty()><h5>{title}</h5>
            <ul>{v.iter().map(|m| view! { <li>{m.clone()}</li> }).collect_view()}</ul></div>
    }
    .into_any()
}

/// Foto anexada: documento, legenda e data, com ids do formulário.
fn photo(k: K, p: &str) -> Vec<PausePhotoInput> {
    let document_id = k.take(&format!("{p}photo"));
    if document_id.is_empty() {
        return vec![];
    }
    vec![PausePhotoInput {
        document_id,
        caption: k.take(&format!("{p}caption")),
        taken_on: k.take(&format!("{p}taken")),
    }]
}

fn action(k: K, a: &PauseActionView, p: &str) -> AnyView {
    let (act, target_id, target_version) = (a.act.clone(), a.target_id.clone(), a.target_version);
    let reason_id = format!("{p}why-{}", a.act);
    let clear = p.to_owned();
    let send = {
        let reason_id = reason_id.clone();
        move || {
            let (act, target_id, reason) = (act.clone(), target_id.clone(), k.take(&reason_id));
            k.act(
                move |context, contract_id, expected_version| ContractCommand::DecidePause {
                    context,
                    contract_id,
                    expected_version,
                    act,
                    target_id,
                    target_version,
                    reason,
                },
                clear.clone(),
            )
        }
    };
    let ok = a.blocker.is_empty();
    view! {
        <div class="form-grid" data-act=a.act.clone()>
            <p hidden=ok>{a.blocker.clone()}</p>
            {a.needs_reason.then(|| field(k, reason_id.clone(), "Motivo do descarte", "text", String::new()))}
            <div class="form-actions" hidden=!ok>{go(k, format!("{p}{}", a.act), a.label.clone(), a.primary, send)}</div>
        </div>
    }
    .into_any()
}

#[allow(clippy::too_many_lines)]
fn item(s: &PauseView, i: &PauseItemView) -> AnyView {
    let k = k();
    let p = format!("pz-{}-", i.number);
    let (pid, pv) = (i.id.clone(), i.version);
    let resume = {
        let (p, pid, suggested, today) = (
            p.clone(),
            pid.clone(),
            i.suggested_resume.clone(),
            s.today.clone(),
        );
        move || {
            let t = |f: &str| k.take(&format!("{p}r-{f}"));
            let or = |v: String, d: &str| if v.is_empty() { d.to_owned() } else { v };
            let (pause_id, issued_on, resume_on, justification, document_id, photos) = (
                pid.clone(),
                or(t("issued"), &today),
                or(t("on"), &suggested),
                t("why"),
                t("doc"),
                photo(k, &format!("{p}r-")),
            );
            k.act(
                move |context, contract_id, expected_version| ContractCommand::PrepareResume {
                    context,
                    contract_id,
                    expected_version,
                    pause_id,
                    pause_version: pv,
                    resume: Box::new(ResumeInput {
                        issued_on,
                        resume_on,
                        justification,
                        document_id,
                        photos,
                    }),
                },
                format!("{p}r-"),
            )
        }
    };
    let adjust = {
        let (p, pid) = (p.clone(), pid.clone());
        move || {
            let (pause_id, justification, document_id) = (
                pid.clone(),
                k.take(&format!("{p}a-why")),
                k.take(&format!("{p}a-doc")),
            );
            k.act(
                move |context, contract_id, expected_version| ContractCommand::PrepareAdjustment {
                    context,
                    contract_id,
                    expected_version,
                    pause_id,
                    pause_version: pv,
                    justification,
                    document_id,
                },
                format!("{p}a-"),
            )
        }
    };
    let irregular = {
        let (p, pid) = (p.clone(), pid.clone());
        move || {
            let t = |f: &str| k.take(&format!("{p}i-{f}"));
            let (pause_id, occurred_on, description, document_id) =
                (pid.clone(), t("on"), t("what"), t("doc"));
            k.act(
                move |context, contract_id, expected_version| ContractCommand::RecordIrregular {
                    context,
                    contract_id,
                    expected_version,
                    pause_id,
                    pause_version: pv,
                    occurred_on,
                    description,
                    document_id,
                },
                format!("{p}i-"),
            )
        }
    };
    let paused = i.state == "paused";
    let resumed = i.state == "resumed";
    view! {
        <article class="so-order" data-state=i.state.clone() data-number=i.number.to_string() aria-labelledby=format!("{p}h")>
            <h4 id=format!("{p}h")>{i.title.clone()}<span class="sc-badge">{i.state_label.clone()}</span></h4>
            {lines(&i.lines)}
            {pending("Pendências a resolver antes de autorizar", &i.pending)}
            {i.acts.iter().map(|a| view! {
                <section class="pz-act" aria-label=a.title.clone()>
                    <h5>{a.title.clone()}<span class="sc-badge">{a.state_label.clone()}</span></h5>
                    {lines(&a.lines)}
                    {pending("Pendências", &a.pending)}
                </section>
            }).collect_view()}
            {i.actions.iter().map(|a| action(k, a, &p)).collect_view()}
            <p hidden=!(paused && !i.can_resume && !i.resume_blocker.is_empty())>{i.resume_blocker.clone()}</p>
            {(paused && i.can_resume).then(|| view! {
                <div class="form-grid pz-form">
                    <h5>"Preparar ordem de retomada"</h5>
                    <p>"O dia da retomada já é de execução: a paralisação conta do início até a véspera. A projeção do término precisa caber na vigência."</p>
                    {field(k, format!("{p}r-issued"), "Emissão da ordem de retomada", "date", s.today.clone())}
                    {field(k, format!("{p}r-on"), "Dia da retomada", "date", i.suggested_resume.clone())}
                    {field(k, format!("{p}r-why"), "Justificativa da retomada", "area", String::new())}
                    {pick(k, format!("{p}r-doc"), "Ordem de retomada assinada", docs(&s.documents), "Escolha")}
                    {pick(k, format!("{p}r-photo"), "Foto de vistoria (opcional)", docs(&s.photos), "Nenhum")}
                    {field(k, format!("{p}r-caption"), "Legenda da foto", "text", String::new())}
                    {field(k, format!("{p}r-taken"), "Data da foto", "date", String::new())}
                    <div class="form-actions">{go(k, format!("{p}r-go"), "Preparar retomada".into(), true, resume)}</div>
                </div>
            })}
            <p hidden=!(resumed && !i.can_adjust && !i.adjust_blocker.is_empty())>{i.adjust_blocker.clone()}</p>
            {(resumed && i.can_adjust).then(|| view! {
                <div class="form-grid pz-form">
                    <h5>"Preparar registro de ajuste de prazo"</h5>
                    <p>"Dias, término anterior, novo término e memória são calculados pelo sistema. O registro muda só o prazo formal da execução desta frente, uma única vez; a vigência não muda."</p>
                    {field(k, format!("{p}a-why"), "Justificativa do ajuste", "area", String::new())}
                    {pick(k, format!("{p}a-doc"), "Registro de ajuste assinado", docs(&s.documents), "Escolha")}
                    <div class="form-actions">{go(k, format!("{p}a-go"), "Preparar registro de ajuste".into(), true, adjust)}</div>
                </div>
            })}
            {i.can_irregular.then(|| view! {
                <details class="pz-form">
                    <summary id=format!("{p}i-open")>"Registrar execução irregular durante a paralisação"</summary>
                    <div class="form-grid">
                        <p>"Registra o fato observado. Não autoriza o serviço nem libera cobrança."</p>
                        {field(k, format!("{p}i-on"), "Dia da ocorrência", "date", String::new())}
                        {field(k, format!("{p}i-what"), "O que foi executado, onde e por quem", "area", String::new())}
                        {pick(k, format!("{p}i-doc"), "Evidência (opcional)", docs(&s.evidences), "Nenhum")}
                        <div class="form-actions">{go(k, format!("{p}i-go"), "Registrar ocorrência".into(), false, irregular)}</div>
                    </div>
                </details>
            })}
        </article>
    }
    .into_any()
}

pub(super) fn pause(d: &ContractDetail) -> AnyView {
    let k = k();
    let s = (*d.pause).clone();
    if !s.available {
        return view! {
            <section id="paralisacao" class="parties-part" aria-labelledby="pz-heading">
                <h3 id="pz-heading">"Paralisação"</h3>
                <p id="pz-note">{s.note.clone()}</p>
            </section>
        }
        .into_any();
    }
    let today = s.today.clone();
    let prepare = move || {
        let t = |f: &str| k.take(&format!("pz-p-{f}"));
        let or = |v: String| if v.is_empty() { today.clone() } else { v };
        let command = (
            t("front"),
            or(t("issued")),
            or(t("start")),
            t("estimate"),
            t("cause"),
            t("why"),
            t("who"),
            t("percent"),
            t("told"),
            t("doc"),
            photo(k, "pz-p-"),
        );
        k.act(
            move |context, contract_id, expected_version| {
                let (
                    group_code,
                    issued_on,
                    start_on,
                    estimated_resume_on,
                    cause,
                    justification,
                    responsible_id,
                    physical_percent,
                    communication,
                    document_id,
                    photos,
                ) = command;
                ContractCommand::PreparePause {
                    context,
                    contract_id,
                    expected_version,
                    pause: Box::new(PauseInput {
                        group_code,
                        issued_on,
                        start_on,
                        estimated_resume_on,
                        cause,
                        justification,
                        responsible_id,
                        physical_percent,
                        communication,
                        document_id,
                        photos,
                    }),
                }
            },
            "pz-p-",
        )
    };
    view! {
        <section id="paralisacao" class="parties-part" aria-labelledby="pz-heading">
            <h3 id="pz-heading">"Paralisação"</h3>
            <p id="pz-note">{s.note.clone()}</p>
            <div class="pz-fronts">{s.fronts.iter().map(|f| view! {
                <article class="pz-front" data-beyond=f.beyond_validity.to_string() aria-label=f.label.clone()>
                    <h4>{f.label.clone()}<span class="sc-badge">{f.state_label.clone()}</span></h4>
                    {lines(&f.lines)}
                </article>
            }).collect_view()}</div>
            <p hidden=s.can_prepare || s.prepare_blocker.is_empty()>{s.prepare_blocker.clone()}</p>
            <details class="pz-form" hidden=!s.can_prepare>
                <summary id="pz-p-open">"Preparar ordem de paralisação"</summary>
                <div class="form-grid">
                    <p>"A paralisação conta do início até a véspera da retomada. Ela começa depois do último serviço executado registrado no diário da frente, não se sobrepõe a outra da mesma frente e a do contrato inteiro alcança todos os grupos."</p>
                    {pick(k, "pz-p-front".into(), "Frente", choices(s.groups.get(1..).unwrap_or_default()), "Contrato inteiro")}
                                        {field(k, "pz-p-issued".into(), "Emissão da ordem", "date", s.today.clone())}
                    {field(k, "pz-p-start".into(), "Início da paralisação", "date", s.today.clone())}
                    {field(k, "pz-p-estimate".into(), "Retomada estimada (opcional)", "date", String::new())}
                    {pick(k, "pz-p-cause".into(), "Causa", choices(&s.causes), "Escolha")}
                    {field(k, "pz-p-why".into(), "Justificativa", "area", String::new())}
                    {pick(k, "pz-p-who".into(), "Responsável", choices(&s.responsibles), "Escolha")}
                    {field(k, "pz-p-percent".into(), "Percentual físico executado até o início (por exemplo 42,50)", "text", String::new())}
                    {field(k, "pz-p-told".into(), "Evidência de comunicação à outra parte", "text", String::new())}
                    {pick(k, "pz-p-doc".into(), "Termo de paralisação assinado", docs(&s.documents), "Escolha")}
                    {pick(k, "pz-p-photo".into(), "Foto histórica do estado da frente", docs(&s.photos), "Escolha")}
                    {field(k, "pz-p-caption".into(), "Legenda da foto", "text", String::new())}
                    {field(k, "pz-p-taken".into(), "Data da foto, até o início", "date", String::new())}
                    <div class="form-actions">{go(k, "pz-p-go".into(), "Preparar ordem de paralisação".into(), true, prepare)}</div>
                    <p>"Preparar não para a execução: a ordem segue para quem tem Formalizar contrato autorizar."</p>
                </div>
            </details>
            {s.items.iter().map(|i| item(&s, i)).collect_view()}
        </section>
    }
    .into_any()
}
