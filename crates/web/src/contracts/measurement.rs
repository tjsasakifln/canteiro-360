//! Capa e cronologia das medições (issue 31). Número, competência, anterior, percentual do
//! Sem avanço, pendências e botões vêm prontos do servidor, que confere tudo de novo em
//! cada ato; o que foi digitado fica na tela quando o servidor recusa.
use super::pause::{field, go, lines, pending};
use super::{K, k};
use canteiro_contracts::contracts::*;
use leptos::{ev, prelude::*};

const P: &str = "md-";

fn val(k: K, id: &str, default: &str) -> String {
    k.vals
        .with_untracked(|m| m.get(id).cloned())
        .unwrap_or_else(|| default.to_owned())
}

fn pick(
    k: K,
    f: &'static str,
    label: &'static str,
    options: &[PauseChoice],
    default: String,
) -> AnyView {
    let id = format!("{P}{f}");
    let read = {
        let id = id.clone();
        move || {
            k.vals
                .with(|m| m.get(&id).cloned().unwrap_or_else(|| default.clone()))
        }
    };
    let write = {
        let id = id.clone();
        move |e: ev::Event| k.set(id.clone(), event_target_value(&e))
    };
    view! {
        <div class="field"><label for=id.clone()>{label}</label>
            <select id=id prop:value=read disabled=move || k.busy.get() on:change=write>
                {options.iter().map(|c| view! { <option value=c.value.clone()>{c.label.clone()}</option> }).collect_view()}
            </select></div>
    }
    .into_any()
}

fn check(k: K, id: String, label: String, on: bool) -> AnyView {
    let read = {
        let id = id.clone();
        move || k.vals.with(|m| m.get(&id).map_or(on, |v| v == "1"))
    };
    let write = {
        let id = id.clone();
        move |e: ev::Event| {
            k.set(
                id.clone(),
                if event_target_checked(&e) { "1" } else { "0" }.into(),
            )
        }
    };
    view! {
        <label class="md-check" for=id.clone()><input type="checkbox" id=id.clone() prop:checked=read on:change=write disabled=move || k.busy.get()/>" "{label}</label>
    }
    .into_any()
}

fn action(k: K, i: &MeasurementItemView, a: &PauseActionView) -> AnyView {
    let p = format!("{P}{}-", i.number);
    let (act, target_id, target_version) = (a.act.clone(), a.target_id.clone(), a.target_version);
    let reason_id = format!("{p}why-{}", a.act);
    let send = {
        let (reason_id, p) = (reason_id.clone(), p.clone());
        move || {
            let (act, target_id, reason) = (act.clone(), target_id.clone(), k.take(&reason_id));
            k.act(
                move |context, contract_id, expected_version| ContractCommand::DecideMeasurement {
                    context,
                    contract_id,
                    expected_version,
                    act,
                    target_id,
                    target_version,
                    reason,
                },
                p.clone(),
            );
        }
    };
    let ok = a.blocker.is_empty();
    let why = if a.act == "reopen" {
        "Motivo da reabertura"
    } else {
        "Motivo do descarte"
    };
    view! {
        <div class="form-grid" data-act=a.act.clone()>
            <p hidden=ok>{a.blocker.clone()}</p>
            {(a.needs_reason && ok).then(|| field(k, reason_id.clone(), why, "text", String::new()))}
            <div class="form-actions" hidden=!ok>{go(k, format!("{p}{}", a.act), a.label.clone(), a.primary, send)}</div>
        </div>
    }
    .into_any()
}

#[allow(clippy::too_many_lines)]
pub(super) fn measurement(d: &ContractDetail) -> AnyView {
    let k = k();
    let s = (*d.measurement).clone();
    if !s.available {
        return view! {
            <section id="medicoes" class="parties-part" aria-labelledby="md-heading">
                <h3 id="md-heading">"Medições"</h3>
                <p id="md-note">{s.note.clone()}</p>
            </section>
        }
        .into_any();
    }
    let f = s.form.clone();
    let editing = s.can_edit;
    let show_form = editing || s.can_prepare;
    let send = {
        let (f, ev, draft_id, draft_version) = (
            f.clone(),
            s.evidences.clone(),
            s.draft_id.clone(),
            s.draft_version,
        );
        move || {
            let t = |id: &str, d: &str| val(k, &format!("{P}{id}"), d);
            let evidence = ev
                .iter()
                .filter(|c| {
                    let on = f.evidence.contains(&c.value);
                    val(k, &format!("{P}ev-{}", c.value), if on { "1" } else { "0" }) == "1"
                })
                .map(|c| c.value.clone())
                .collect();
            let input = Box::new(MeasurementInput {
                target: t("target", &f.target),
                kind: t("kind", &f.kind),
                stage: t("stage", &f.stage),
                period_start: t("start", &f.period_start),
                period_end: t("end", &f.period_end),
                schedule_status: t("schedule", &f.schedule_status),
                delay_reason: t("delay", &f.delay_reason),
                pace: t("pace", &f.pace),
                physical_percent: t("percent", &f.physical_percent),
                justification: t("why", &f.justification),
                evidence,
            });
            let confirm = t("confirm", "0") == "1";
            let (draft_id, draft_version) = (draft_id.clone(), draft_version);
            k.act(
                move |context, contract_id, expected_version| {
                    if editing {
                        ContractCommand::SaveMeasurement {
                            context,
                            contract_id,
                            expected_version,
                            measurement_id: draft_id,
                            measurement_version: draft_version,
                            measurement: input,
                            confirm_context_change: confirm,
                        }
                    } else {
                        ContractCommand::PrepareMeasurement {
                            context,
                            contract_id,
                            expected_version,
                            measurement: input,
                        }
                    }
                },
                P,
            );
        }
    };
    let delayed = move || k.get(&format!("{P}schedule")) == "delayed";
    let delayed_default = f.schedule_status == "delayed";
    view! {
        <section id="medicoes" class="parties-part" aria-labelledby="md-heading">
            <h3 id="md-heading">"Medições"</h3>
            <p id="md-note">{s.note.clone()}</p>
            <p id="md-next">{s.next_label.clone()}</p>
            <p id="md-blocker" hidden=show_form || s.prepare_blocker.is_empty()>{s.prepare_blocker.clone()}</p>
            {show_form.then(|| view! {
                <div class="form-grid pz-form" id="md-form">
                    <h4>{if editing { "Rascunho da medição" } else { "Preparar capa de medição" }}</h4>
                    <p>"Sem avanço registra a competência sem execução: valor zero, percentual físico acumulado preservado e nenhuma parcela faturável. A medição financeira fica em rascunho até os quantitativos, na etapa seguinte."</p>
                    {pick(k, "kind", "Tipo", &s.kinds, f.kind.clone())}
                    {pick(k, "stage", "Etapa", &s.stages, f.stage.clone())}
                    {field(k, format!("{P}start"), "Início do período", "date", f.period_start.clone())}
                    {field(k, format!("{P}end"), "Fim do período", "date", f.period_end.clone())}
                    {pick(k, "target", "Contrato e obra", &s.targets, f.target.clone())}
                    {pick(k, "schedule", "Cronograma", &s.schedules, f.schedule_status.clone())}
                    <div hidden=move || !(delayed() || (delayed_default && k.vals.with(|m| !m.contains_key("md-schedule"))))>
                        {field(k, format!("{P}delay"), "Motivo do atraso", "area", f.delay_reason.clone())}
                    </div>
                    {pick(k, "pace", "Ritmo", &s.paces, f.pace.clone())}
                    {field(k, format!("{P}percent"), "Percentual físico acumulado (na medição financeira; por exemplo 42,50)", "text", f.physical_percent.clone())}
                    {field(k, format!("{P}why"), "Justificativa (obrigatória no Sem avanço)", "area", f.justification.clone())}
                    <fieldset class="md-evidence"><legend>"Evidências da obra no período"</legend>
                        <p hidden=!s.evidences.is_empty()>"Não há folha do diário confirmada, documento ativo ou não conformidade desta obra para o período."</p>
                        {s.evidences.iter().map(|c| check(k, format!("{P}ev-{}", c.value), c.label.clone(), f.evidence.contains(&c.value))).collect_view()}
                    </fieldset>
                    {(editing && s.draft_has_evidence).then(|| check(k, format!("{P}confirm"), "Confirmo mudar contrato ou obra: as evidências escolhidas são retiradas e conferidas de novo no novo contexto.".into(), false))}
                    <div class="form-actions">{go(k, "md-go".into(), if editing { "Gravar rascunho".into() } else { "Preparar capa".into() }, true, send)}</div>
                </div>
            })}
            {s.items.iter().map(|i| view! {
                <article class="so-order" data-state=i.state.clone() data-number=i.number.to_string() aria-labelledby=format!("{P}{}-h", i.number)>
                    <h4 id=format!("{P}{}-h", i.number)>{i.title.clone()}<span class="sc-badge">{i.state_label.clone()}</span></h4>
                    {lines(&i.lines)}
                    <ul hidden=i.evidence.is_empty()>{i.evidence.iter().map(|e| view! { <li>{e.clone()}</li> }).collect_view()}</ul>
                    {pending("Pendências", &i.pending)}
                    {i.actions.iter().map(|a| action(k, i, a)).collect_view()}
                </article>
            }).collect_view()}
        </section>
    }
    .into_any()
}
