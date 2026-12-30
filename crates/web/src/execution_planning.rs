//! Página privada renderizada no servidor, com formulários nativos.
use crate::projects::{
    area, context_changed, display_date, display_instant, hidden, preserved_context_page, shell,
    text_field,
};
use canteiro_contracts::{
    execution_planning::*, forms::format_decimal_pt_br, reliability::ReliabilityScope,
};
use canteiro_domain::{
    EntityId,
    calendar::CalendarPolicy,
    contracts::ContractRegime,
    execution_planning::{PlanningGroupKey, ReprogrammingMemory},
};
use leptos::prelude::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Display,
};

pub const PAGE: &str = "/privado/planejamento";
pub const ACTION: &str = "/privado/planejamento/acao";
pub const CSV: &str = "/privado/planejamento/cronograma.csv";

type Fields = BTreeMap<String, String>;

fn link(id: EntityId, version: Option<i64>) -> String {
    version.map_or_else(
        || format!("{PAGE}?contract={id}"),
        |v| format!("{PAGE}?contract={id}&revision={v}"),
    )
}

fn value(draft: Option<&Fields>, key: &str, fallback: impl Into<String>) -> String {
    draft
        .and_then(|d| d.get(key))
        .cloned()
        .unwrap_or_else(|| fallback.into())
}

fn attempted<'a>(draft: &'a Fields, action: &str) -> Option<&'a Fields> {
    draft
        .get("action")
        .is_some_and(|c| c == action)
        .then_some(draft)
}

fn money(x: impl Display) -> String {
    format!("R$\u{a0}{}", format_decimal_pt_br(&x.to_string()))
}

fn label(calendar: CalendarPolicy) -> &'static str {
    match calendar {
        CalendarPolicy::Civil => "Mensal civil",
        CalendarPolicy::FixedDays => "Blocos de 30 dias",
    }
}

fn group_label(detail: &PlanningDetail, group: &PlanningGroupKey) -> String {
    let work = detail
        .work_names
        .get(&group.work_id)
        .map(String::as_str)
        .unwrap_or("Obra contratada");
    format!("{work} · {}", group.group)
}

fn identity(
    detail: &PlanningDetail,
    scope: &ReliabilityScope,
    csrf: &str,
    key: &str,
    action: &str,
    draft: Option<&Fields>,
) -> impl IntoView + use<> {
    view! {
        {hidden(scope, csrf, &value(draft, "operation_key", key))}
        <input type="hidden" name="action" value=action.to_owned()/>
        <input type="hidden" name="contract_id" value=detail.id.to_string()/>
        <input type="hidden" name="expected_contract_version" value=value(draft, "expected_contract_version", detail.contract_version.to_string())/>
    }
}

fn globals(
    detail: &PlanningDetail,
    scope: &ReliabilityScope,
    csrf: &str,
    draft: &Fields,
    key: &str,
) -> impl IntoView + use<> {
    let draft = attempted(draft, "global");
    let saved = detail.current_global_plan.as_ref();
    let snapshot = saved.map(|state| {
        let allocations = state.plan.stages.iter().map(|stage| {
            let group = group_label(detail, &stage.group);
            let share = stage.contract_percent.map(|p| format!("{}%", format_decimal_pt_br(&p.to_string())))
                .unwrap_or_else(|| "Sem peso financeiro".into());
            let items = stage.items.iter().map(|item| view! {
                <li>{format!("{} · {}{}",
                    item.service.code, money(item.distributed_amount),
                    if item.received_residual { " (recebeu centavo residual)" } else { "" })}
                </li>
            }).collect_view();
            view! {
                <article class="record-summary">
                    <h3>{stage.name.clone()}</h3>
                    <p>{group}</p>
                    <p>{format!("Base {} · {}", money(stage.base_amount), share)}</p>
                    <p>{format!("Critério de aceite · {}", stage.acceptance)}</p>
                    <details><summary>"Rateio informativo por serviço"</summary><ul>{items}</ul></details>
                </article>
            }
        }).collect_view();
        view! {
            <p>{format!("Versão {} · {} · {}", state.version, money(state.plan.amount), display_instant(&state.recorded_at))}</p>
            <p>{state.reason.clone()}</p>
            <div class="record-cards">{allocations}</div>
        }
    });
    let mut current = BTreeMap::new();
    if let Some(saved) = saved {
        for stage in &saved.plan.stages {
            for item in &stage.items {
                current.insert(
                    (stage.group.clone(), item.service.id.as_str()),
                    (
                        stage.name.as_str(),
                        stage.acceptance.as_str(),
                        item.internal_percent,
                    ),
                );
            }
        }
    }
    let editor = detail.can_edit.then(|| {
        let mut seen = BTreeSet::new();
        let mut index = 0;
        let groups = detail.groups.iter().map(|group| {
            let items = group.services.iter().map(|item| {
                let ord = index;
                index += 1;
                let (stage, criterion, weight) = current.get(&(group.key.clone(), item.id.as_str())).copied()
                    .unwrap_or((item.source_stage.as_str(), "", None));
                let first = seen.insert((group.key.clone(), stage.to_owned()));
                let criterion = if first { criterion } else { "" };
                let stage_field = format!("stage_{ord}");
                let acceptance_field = format!("acceptance_{ord}");
                let weight_field = format!("weight_{ord}");
                view! {
                    <div class="record-summary">
                        <p>{format!("{} · {} · {}", item.code, item.description, money(item.amount))}</p>
                        {text_field("Etapa", &stage_field, value(draft, &stage_field, stage), "text", true, 120)}
                        {text_field("Critério de aceite da etapa", &acceptance_field, value(draft, &acceptance_field, criterion), "text", false, 500)}
                        {text_field("Peso interno no rateio (%)", &weight_field, value(draft, &weight_field, weight.map(|p|p.to_string().replace('.', ",")).unwrap_or_default()), "text", false, 16)}
                    </div>
                }
            }).collect_view();
            view! {
                <fieldset><legend>{group_label(detail, &group.key)}</legend>{items}</fieldset>
            }
        }).collect_view();
        view! {
            <details open=draft.is_some()>
                <summary>"Organizar serviços em etapas"</summary>
                <form method="post" action=ACTION class="record-form">
                    {identity(detail, scope, csrf, key, "global", draft)}
                    <input type="hidden" name="expected_plan_version" value=value(draft, "expected_plan_version", saved.map(|p|p.version.to_string()).unwrap_or_default())/>
                    <p>"Dê o mesmo nome aos serviços de uma etapa no grupo. Escreva o critério de aceite uma vez por etapa. Para ratear de forma diferente do valor dos serviços, preencha todos os pesos da etapa até fechar 100%."</p>
                    {groups}
                    {text_field("Motivo da decomposição", "reason", value(draft, "reason", ""), "text", true, 500)}
                    <button class="primary-button" type="submit">"Salvar nova versão das etapas"</button>
                </form>
            </details>
        }
    });
    view! {
        <section class="foundation-card">
            <h2>"Empreitada global por etapas"</h2>
            <p>"O rateio dos serviços explica o valor da etapa. Não é uma segunda cobrança."</p>
            {saved.is_none().then(||view!{<p>"Ainda não há etapas configuradas. Associe todos os serviços antes de preparar o cronograma."</p>})}
            {snapshot}{editor}
        </section>
    }
}

fn schedule_summary(detail: &PlanningDetail, selected: &ScheduleView) -> impl IntoView + use<> {
    let schedule = &selected.schedule;
    let date_range = format!(
        "{} a {}",
        display_date(schedule.starts_on),
        display_date(schedule.ends_on)
    );
    let amount = money(schedule.total);
    let saved = display_instant(&selected.recorded_at);
    let effective_on = display_date(schedule.effective_on);
    let approval = selected.approved_at.as_ref().map(|r| display_instant(r));
    let notes = selected.approval_reason.clone();
    let plan_version = selected
        .global_plan_version
        .map(|v| format!("Decomposição global v{v}"));
    let calendars = label(schedule.calendar);
    let comparison = detail
        .original
        .as_ref()
        .filter(|_| selected.version != 0)
        .map(|base| {
            let original = format!(
                "Original · {} a {} · {}",
                display_date(base.starts_on),
                display_date(base.ends_on),
                money(base.total)
            );
            view! {<p>{original}</p>}
        });
    let max = schedule
        .periods
        .iter()
        .filter_map(|p| p.amount.value().scaled_integer(2).ok())
        .max()
        .unwrap_or(1)
        .max(1)
        .to_string();
    let graph = schedule.periods.iter().enumerate().map(|(i, p)| {
        let display = money(p.amount);
        let value = p.amount.value().scaled_integer(2).unwrap_or_default().to_string();
        let aria = format!("Período {}. {}", i+1, display);
        view! {
            <li><div class="record-actions"><span>{format!("Período {}", i+1)}</span><meter min="0" max=max.clone() value=value aria-label=aria></meter><span>{display}</span></div></li>
        }
    }).collect_view();
    let summary_rows = schedule.periods.iter().enumerate().map(|(i, p)| view! {
        <tr><th scope="row">{(i+1).to_string()}</th><td>{display_date(p.starts_on)}</td>
            <td>{display_date(p.ends_on)}</td><td>{p.days.to_string()}{p.residual_period.then_some(" (residual)")}</td><td>{money(p.amount)}</td></tr>
    }).collect_view();
    let groups = schedule.groups.iter().map(|g| {
        let name = format!("{} · {}", group_label(detail, &g.key), money(g.total));
        let rows = g.periods.iter().enumerate().map(|(i, share)| view! {
            <tr><th scope="row">{(i+1).to_string()}</th>
                <td>{format!("{}%", format_decimal_pt_br(&share.percentage.to_string()))}</td>
                <td>{money(share.amount)}{share.received_residual.then_some(" (centavo residual)")}</td></tr>
        }).collect_view();
        view! {
            <details><summary>{name.clone()}</summary>
                <div class="commercial-scroll" tabindex="0" role="region" aria-label=name>
                    <table class="commercial-table"><thead><tr><th scope="col">"Período"</th><th scope="col">"Percentual"</th><th scope="col">"Valor previsto"</th></tr></thead><tbody>{rows}</tbody></table>
                </div>
            </details>
        }
    }).collect_view();
    let milestones = schedule
        .milestones
        .iter()
        .map(|m| {
            view! {
                <li>{format!("{} · {}", display_date(m.on), m.name)}</li>
            }
        })
        .collect_view();
    let extension = schedule.extension.as_ref().map(|e| {
        let v = format!("Documento formal · versão {}", e.document_version.get());
        let memory = e.memory.clone();
        view! {<p>{v}</p><p>{memory}</p>}
    });
    let reprogrammed = schedule
        .reprogramming
        .as_ref()
        .map(|m| memory(detail, m, "Base desta reprogramação"));
    let export = format!("{CSV}?contract={}&revision={}", detail.id, selected.version);
    let title = if selected.version == 0 {
        "Cronograma original".into()
    } else {
        format!("Cronograma · versão {}", selected.version)
    };
    let pin = detail.pinned_global_plan.as_ref().map(|plan| {
        let description = format!("Etapas vinculadas a esta revisão · versão {}", plan.version);
        let stages = plan.plan.stages.iter().map(|s| view!{<li>{format!("{} · {} · {} · {}", group_label(detail, &s.group), s.name, money(s.base_amount), s.acceptance)}</li>}).collect_view();
        view! {<details><summary>{description}</summary><ul>{stages}</ul></details>}
    });
    let status = if approval.is_none() {
        "Proposta sem aprovação"
    } else if detail.effective_schedule_version == Some(selected.version) {
        "Vigente"
    } else {
        "Histórico ou de vigência futura"
    };
    view! {
        <section class="foundation-card">
            <h3>{title}</h3>
            <p class="record-status">{status}</p>
            <p>{format!("{date_range} · {calendars} · {amount}")}</p>
            <p>{format!("Registrado em {saved} · vigência indicada a partir de {effective_on}")}</p>
            <p>{selected.reason.clone()}</p>
            {comparison}{reprogrammed}{approval.map(|day|view!{<p>{format!("Aprovado em {day}")}</p>})}{notes.map(|note|view!{<p>{note}</p>})}
            {plan_version.map(|version|view!{<p>{version}</p>})}{pin}{extension}
            <p><a href=export>"Baixar cronograma desta versão em CSV"</a></p>
            <details><summary>"Gráfico do valor previsto por período"</summary><ol>{graph}</ol></details>
            <h4>"Tabela dos valores previstos"</h4>
            <p class="commercial-table-hint record-small">"Deslize de lado ou use as setas com a tabela em foco para ver todas as colunas."</p>
            <div class="commercial-scroll" tabindex="0" role="region" aria-label="Valores por período">
                <table class="commercial-table"><thead><tr><th scope="col" style="min-inline-size:4.5rem">"Período"</th><th scope="col">"Início"</th><th scope="col">"Fim"</th><th scope="col">"Dias"</th><th scope="col">"Valor previsto"</th></tr></thead><tbody>{summary_rows}</tbody></table>
            </div>
            <h4>"Distribuição por grupo"</h4>{groups}
            {(!schedule.milestones.is_empty()).then(||view!{<h4>"Marcos"</h4><ul>{milestones}</ul>})}
        </section>
    }
}

fn memory(detail: &PlanningDetail, value: &ReprogrammingMemory, title: &'static str) -> AnyView {
    if value.executed.is_empty() && value.amendments.is_empty() && value.pauses.is_empty() {
        return ().into_any();
    }
    let acts = value
        .amendments
        .iter()
        .chain(&value.pauses)
        .map(|act| {
            let days = format!(
                "{} · {} dia(s) na execução ou vigência",
                act.label, act.added_days
            );
            view! {<li>{days}</li>}
        })
        .collect_view();
    let executed = value
        .executed
        .iter()
        .map(|item| {
            let text = format!(
                "{} · {}",
                group_label(detail, &item.group),
                money(item.amount)
            );
            view! {<li>{text}</li>}
        })
        .collect_view();
    let ends = value
        .formal_ends
        .iter()
        .map(|(work, end)| {
            let name = detail
                .work_names
                .get(work)
                .cloned()
                .unwrap_or_else(|| "Obra".into());
            let text = format!("{name} · execução até {}", display_date(*end));
            view! {<li>{text}</li>}
        })
        .collect_view();
    let valid = value
        .valid_until
        .map(|day| format!("Vigência do contrato até {}.", display_date(day)));
    view! {
        <section class="record-summary" aria-label=title>
            <h3>{title}</h3>
            <p>"O valor executado permanece reconhecido e ocupa o primeiro período. Os períodos seguintes distribuem apenas o saldo."</p>
            <h4>"Executado em medição definitiva"</h4><ul>{executed}</ul>
            <h4>"Aditivos e ajustes já aplicados uma vez"</h4><ul>{acts}</ul>
            <h4>"Términos formais"</h4><ul>{ends}</ul>
            {valid.map(|text| view! {<p>{text}</p>})}
        </section>
    }
    .into_any()
}

fn proposal(
    detail: &PlanningDetail,
    scope: &ReliabilityScope,
    csrf: &str,
    draft: &Fields,
    key: &str,
) -> impl IntoView + use<> {
    let draft = attempted(draft, "propose");
    let selected = detail
        .selected_schedule
        .as_ref()
        .expect("rendered only for a saved schedule");
    let schedule = &selected.schedule;
    let basis = value(
        draft,
        "calendar",
        match schedule.calendar {
            CalendarPolicy::Civil => "civil",
            CalendarPolicy::FixedDays => "fixed",
        },
    );
    let shares = detail
        .groups
        .iter()
        .enumerate()
        .map(|(i, group)| {
            let name = format!("shares_{i}");
            let fallback = schedule
                .groups
                .iter()
                .find(|g| g.key == group.key)
                .map(|g| {
                    g.periods
                        .iter()
                        .map(|p| p.percentage.to_string().replace('.', ","))
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .unwrap_or_default();
            text_field(
                &group_label(detail, &group.key),
                &name,
                value(draft, &name, fallback),
                "text",
                true,
                12 * canteiro_domain::execution_planning::MAX_PERIODS,
            )
        })
        .collect_view();
    let selected_doc = value(draft, "extension_document", "");
    let documents = detail.documents.iter().map(|doc| {
        let key = format!("{}@{}", doc.document_id, doc.version);
        let selected = key == selected_doc;
        view! {<option value=key selected=selected>{format!("{} · v{}",doc.label,doc.version)}</option>}
    }).collect_view();
    let dates = [
        ("Início", "starts_on", schedule.starts_on.to_string()),
        ("Término", "ends_on", schedule.ends_on.to_string()),
        (
            "Data de vigência",
            "effective_on",
            schedule.effective_on.to_string(),
        ),
    ]
    .into_iter()
    .map(|(label, name, fallback)| {
        text_field(label, name, value(draft, name, fallback), "date", true, 10)
    })
    .collect_view();
    let marks = schedule
        .milestones
        .iter()
        .map(|m| format!("{} {}", m.on, m.name))
        .collect::<Vec<_>>()
        .join("\n");
    view! {
        <details open=draft.is_some()>
            <summary>"Propor novo cronograma"</summary>
            {memory(detail, &detail.memory, "O que a nova programação deve preservar")}
        <form action=ACTION method="post" class="record-form">
                {identity(detail, scope, csrf, key, "propose", draft)}
                <input type="hidden" name="basis_revision" value=value(draft, "basis_revision", selected.version.to_string())/>
                <p>"A proposta não muda a vigência do contrato nem autoriza o início. Em cada grupo, informe um percentual por período, separados por espaço, até fechar 100%."</p>
                {dates}
                <label class="record-field"><span>"Calendário"</span>
                    <select name="calendar" required>
                        <option value="civil" selected=basis=="civil">"Mensal civil"</option>
                        <option value="fixed" selected=basis=="fixed">"Blocos de 30 dias"</option>
                    </select>
                </label>
                {shares}
                {area("Marcos, uma data (AAAA-MM-DD) e um título por linha", "milestones", value(draft, "milestones", marks), false, 25_000)}
                <label class="record-field"><span>"Documento formal se o término mudar"</span>
                    <select name="extension_document"><option value="">"Não se aplica"</option>{documents}</select>
                </label>
                {area("Memória de cálculo para a alteração do término", "memory", value(draft, "memory", ""), false, 2_000)}
                {text_field("Motivo da proposta", "reason", value(draft, "reason", ""), "text", true, 500)}
                <button class="primary-button" type="submit">"Salvar proposta sem aprovar"</button>
            </form>
        </details>
    }
}

fn schedules(
    detail: &PlanningDetail,
    scope: &ReliabilityScope,
    csrf: &str,
    draft: &Fields,
    keys: &[String; 4],
) -> impl IntoView + use<> {
    let history = detail.history.iter().map(|summary| {
        let title = if summary.version == 0 { "Original (versão 0)".into() } else { format!("Versão {}", summary.version) };
        let label = if detail.effective_schedule_version == Some(summary.version) {
            "Vigente"
        } else if summary.approved {
            "Aprovada"
        } else {
            "Proposta de revisão"
        };
        view! {<li><a href=link(detail.id, Some(summary.version))>{title}</a>{format!(" · {label} · vigência indicada {}", display_date(summary.effective_on))}</li>}
    }).collect_view();
    let selected = detail.selected_schedule.as_ref();
    let original_draft = attempted(draft, "original");
    let approval_draft = attempted(draft, "approve");
    let can_propose = detail.can_edit
        && detail.history.iter().any(|r| r.approved)
        && selected.is_some_and(|s| detail.latest_schedule_version == Some(s.version));
    let can_create_original = detail.can_edit
        && (detail.regime != ContractRegime::GlobalPrice || detail.current_global_plan.is_some())
        && detail.latest_schedule_version.is_none();
    let generate = can_create_original.then(|| view! {
        <form action=ACTION method="post" class="record-form">
            {identity(detail, scope, csrf, &keys[1], "original", original_draft)}
            <p>"O sistema copia as datas, o calendário e os percentuais exatos das propostas aprovadas vinculadas ao instrumento."</p>
            {text_field("Motivo do registro", "reason", value(original_draft, "reason", "Registro da proposta contratada"), "text", true, 500)}
            <button type="submit" class="primary-button">"Preparar cronograma original"</button>
        </form>
    });
    let approve = selected.filter(|s| detail.can_approve
        && detail.latest_schedule_version == Some(s.version)
        && s.approved_at.is_none() && !s.authored_by_current_user).map(|s| view! {
            <form action=ACTION method="post" class="record-form">
                {identity(detail, scope, csrf, &keys[3], "approve", approval_draft)}
                <input type="hidden" name="basis_revision" value=value(approval_draft, "basis_revision", s.version.to_string())/>
                {text_field("Motivo da aprovação", "reason", value(approval_draft, "reason", ""), "text", true, 500)}
                <button type="submit" class="primary-button">{format!("Aprovar exatamente a versão {}",s.version)}</button>
            </form>
        });
    let selected_summary = selected.map(|s| schedule_summary(detail, s));
    let new = can_propose.then(|| proposal(detail, scope, csrf, draft, &keys[2]));
    view! {
        <section class="foundation-card">
            <h2>"Cronograma contratual"</h2>
            <p>"Compare o original com as reprogramações. Cada aprovação é da revisão escolhida, sem alterar o que já foi registrado."</p>
            <ul>{history}</ul>{selected_summary}{generate}{approve}{new}
        </section>
    }
}

pub fn page(
    model: &PlanningPage,
    draft: &Fields,
    message: Option<&str>,
    keys: &[String; 4],
) -> String {
    if context_changed(draft, model.context.as_ref()) {
        return preserved_context_page(
            "Planejamento contratual",
            &model.organization_name,
            draft.clone(),
        );
    }
    let contracts = model
        .contracts
        .iter()
        .map(|c| view! {<li><a href=link(c.id, None)>{c.title.clone()}</a></li>})
        .collect_view();
    let detail = model.detail.as_ref().zip(model.context.as_ref()).map(|(d, scope)| {
        let regime = match d.regime {
            ContractRegime::GlobalPrice => "Empreitada por preço global",
            ContractRegime::UnitPrice => "Empreitada por preço unitário",
            ContractRegime::DirectAdministration => "Administração direta",
        };
        let notice = (!d.formalized).then(||view!{
            <p>"Formalize o instrumento e confira a referência econômica antes de preparar o cronograma."</p>
        });
        let steps = (d.formalized && d.regime == ContractRegime::GlobalPrice)
            .then(|| globals(d, scope, &model.csrf, draft, &keys[0]));
        let plan = d.formalized.then(|| schedules(d, scope, &model.csrf, draft, keys));
        view! {
            <div class="commercial-page">
            <section class="foundation-card">
                <h2>{d.title.clone()}</h2>
                <p>{format!("{regime} · {}", money(d.contract_value))}</p>
                <p>{format!("Vigência do instrumento · {} a {}", display_date(d.valid_from), display_date(d.valid_to))}</p>
                {notice}
            </section>
            {steps}{plan}
            </div>
        }
    });
    let message = message.map(|text| view! {
        <div class="record-notice" role="alert" tabindex="-1">
            <h2>"Confira antes de salvar"</h2>
            <p>{text.to_owned()}</p>
            <p>"O preenchimento permanece no formulário. Se a versão mudou, compare com o registro salvo em outra aba antes de reaplicar."</p>
        </div>
    });
    shell(
        "Planejamento contratual",
        view! {
            <section class="record-heading">
                <p class="eyebrow">{model.organization_name.clone()}</p>
                <h1>"Planejamento contratual"</h1>
                <p>"Confira a decomposição global e o cronograma de referência antes da ordem de serviço."</p>
                <p><a href="/privado/contratacao">"Consultar contratos"</a></p>
            </section>
            {message}
            <section class="foundation-card"><h2>"Seus contratos"</h2>
                {model.contracts.is_empty().then(||view!{<p>"Não há contratos disponíveis nesta empresa para o seu acesso."</p>})}
                <ul>{contracts}</ul>
            </section>
            {detail}
        },
    )
}
