//! #56. Tabela de tarefas com o mesmo conteúdo do gráfico de barras.
use crate::{
    projects::{display_date, display_instant},
    record_form::*,
};
use canteiro_contracts::project_schedule::*;
use canteiro_domain::{CivilDate, EntityId, project_schedule::*};
use leptos::prelude::*;

pub const PAGE: &str = "/privado/cronograma-projeto";
pub const ACTION: &str = "/privado/cronograma-projeto/acao";
pub const WEEK: [(&str, &str); 7] = [
    ("mon", "Segunda"),
    ("tue", "Terça"),
    ("wed", "Quarta"),
    ("thu", "Quinta"),
    ("fri", "Sexta"),
    ("sat", "Sábado"),
    ("sun", "Domingo"),
];

pub fn link(project: EntityId, task: Option<&str>) -> String {
    task.map_or_else(
        || format!("{PAGE}?projeto={project}"),
        |t| format!("{PAGE}?projeto={project}&tarefa={}", encode(t)),
    )
}
fn encode(value: &str) -> String {
    value
        .bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.') {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

fn days(from: CivilDate, to: CivilDate) -> i64 {
    (to.as_naive_date() - from.as_naive_date()).whole_days()
}

/// Barras da previsão e da linha de base. A tabela ao lado traz as mesmas datas.
fn chart(d: &PlanDetail, plan: &SchedulePlan) -> AnyView {
    let base = d.baselines.first();
    let all = plan
        .tasks
        .iter()
        .chain(base.iter().flat_map(|b| &b.plan.tasks));
    let from = all.clone().map(|t| t.starts_on).min().unwrap_or(d.today);
    let to = all.map(|t| t.ends_on).max().unwrap_or(d.today);
    let span = (days(from, to) + 1).max(1);
    let x = |day: CivilDate| 160.0 + 620.0 * days(from, day) as f64 / span as f64;
    let width = |a, b| (620.0 * (days(a, b) + 1) as f64 / span as f64).max(3.0);
    let names = d.input.iter().flat_map(|i| &i.tasks).collect::<Vec<_>>();
    let rows = plan
        .tasks
        .iter()
        .take(200)
        .enumerate()
        .map(|(i, t)| {
            let y = 24 + i * 26;
            let milestone = names.iter().any(|n| n.code == t.code && n.duration == 0);
            let label = t.code.chars().take(20).collect::<String>();
            let old = base
                .and_then(|b| b.plan.tasks.iter().find(|o| o.code == t.code))
                .map(|o| view! {<rect x=x(o.starts_on) y=y + 13 width=width(o.starts_on, o.ends_on) height="4" fill="#5b6470"/>});
            let fill = if t.critical { "#a4262c" } else { "#1f5fa8" };
            let bar = if milestone {
                let (cx, cy) = (x(t.ends_on) + width(t.ends_on, t.ends_on), y + 5);
                view! {<path d=format!("M{cx} {} l7 7 l-7 7 l-7 -7 z", cy - 7) fill=fill/>}.into_any()
            } else {
                view! {<rect x=x(t.starts_on) y=y width=width(t.starts_on, t.ends_on) height="11" rx="2" fill=fill/>}.into_any()
            };
            view! {<text x="0" y=y + 10 font-size="12">{label}</text>{bar}{old}}
        })
        .collect_view();
    let height = 40 + plan.tasks.len().min(200) * 26;
    let title = format!(
        "Previsão de {} a {}. As mesmas datas estão na tabela.",
        display_date(from),
        display_date(to)
    );
    view! {
        <figure class="foundation-card">
            <div style="overflow-x:auto" tabindex="0" role="group" aria-label="Gráfico de barras do cronograma">
                <svg viewBox=format!("0 0 790 {height}") width="790" height=height role="img" aria-label=title.clone() style="max-width:none">
                    <text x="160" y="12" font-size="11">{display_date(from)}</text>
                    <text x="780" y="12" font-size="11" text-anchor="end">{display_date(to)}</text>
                    {rows}
                </svg>
            </div>
            <figcaption>{title}" Vermelho: caminho crítico. Azul: com folga. Linha cinza: linha de base. Losango: marco."</figcaption>
        </figure>
    }
    .into_any()
}

fn task_table(d: &PlanDetail, input: &ScheduleInput, plan: &SchedulePlan) -> AnyView {
    let base = d.baselines.first();
    let rows = plan
        .tasks
        .iter()
        .zip(&input.tasks)
        .map(|(t, i)| {
            let old = base.and_then(|b| b.plan.tasks.iter().find(|o| o.code == t.code));
            let done = match (i.started_on, i.finished_on) {
                (Some(_), Some(_)) => "Concluída",
                (Some(_), None) => "Em andamento",
                _ => "A iniciar",
            };
            view! {
                <tr><th scope="row"><a href=link(d.project, Some(&t.code))>{t.code.clone()}</a></th><td>{i.name.clone()}</td>
                    <td>{if i.duration == 0 {"Marco".into()} else {i.duration.to_string()}}</td>
                    <td>{i.after.iter().map(dependency).collect::<Vec<_>>().join("; ")}</td>
                    <td>{display_date(t.starts_on)}</td><td>{display_date(t.ends_on)}</td>
                    <td>{old.map_or_else(|| "Fora da linha de base".into(), |o| display_date(o.ends_on))}</td>
                    <td>{if t.critical {"Crítica".into()} else {format!("{} dia(s)", t.total_slack)}}</td><td>{done}</td></tr>
            }
        })
        .collect_view();
    view! {
        <div class="table-scroll" tabindex="0" role="group" aria-label="Tarefas do cronograma"><table>
            <caption>"Tarefas, previsão e linha de base"</caption>
            <thead><tr>{["Código", "Tarefa", "Dias úteis", "Depende de", "Início previsto", "Fim previsto", "Fim na linha de base", "Folga", "Situação"].into_iter().map(|h| view! {<th scope="col">{h}</th>}).collect_view()}</tr></thead>
            <tbody>{rows}</tbody>
        </table></div>
    }
    .into_any()
}

fn dependency(d: &Dependency) -> String {
    if d.lag == 0 {
        d.task.clone()
    } else {
        format!("{} + {}", d.task, d.lag)
    }
}

fn settings(form: &FormPage<'_>, d: &PlanDetail) -> AnyView {
    let f = form.draft("settings");
    let i = d.input.as_ref();
    let boxes = WEEK
        .iter()
        .enumerate()
        .map(|(n, (key, label))| {
            let on = if f.active() {
                f.get(key, "") == "yes"
            } else {
                i.map_or(n < 5, |i| i.calendar.working[n])
            };
            view! {<label class="record-check"><input type="checkbox" name=*key value="yes" checked=on/>{*label}</label>}
        })
        .collect_view();
    let holidays = i.map_or_else(String::new, |i| {
        i.calendar
            .holidays
            .iter()
            .map(|h| display_date(*h))
            .collect::<Vec<_>>()
            .join("\n")
    });
    form.section(
        f, "settings", if i.is_some() {"Calendário e data de corte"} else {"Criar cronograma"},
        "Só contam os dias marcados e fora dos feriados que você listar. O sistema não presume feriados.", "Salvar calendário",
        view! {
            {hidden_value("project", d.project)}{hidden_value("expected_version", d.version)}
            {f.date("starts_on", "Início do projeto", i.map(|i| i.starts_on.to_string()).unwrap_or_default(), true)}
            {f.date("status_on", "Data de corte do realizado", i.map_or(d.today, |i| i.status_on), true)}
            <fieldset class="record-form"><legend>"Dias de trabalho"</legend>{boxes}</fieldset>
            {crate::projects::area("Feriados e folgas, uma data por linha: dd/mm/aaaa", "holidays", f.get("holidays", holidays), false, 6000).into_any()}
            {i.is_none().then(|| view! {<fieldset class="record-form"><legend>"Primeira tarefa"</legend>{task_fields(f, None)}</fieldset>})}
            {f.text("reason", "Motivo", "", 500)}
        },
    )
}

fn task_fields(f: Draft<'_>, t: Option<&Task>) -> AnyView {
    let date = |v: Option<CivilDate>| v.map(|v| v.to_string()).unwrap_or_default();
    let after = t.map_or_else(String::new, |t| {
        t.after
            .iter()
            .map(|d| format!("{};{}", d.task, d.lag))
            .collect::<Vec<_>>()
            .join("\n")
    });
    let resources = t.map_or_else(String::new, |t| {
        t.resources
            .iter()
            .map(|r| format!("{};{}", r.resource, number(r.share)))
            .collect::<Vec<_>>()
            .join("\n")
    });
    view! {
        {f.text("code", "Código", t.map(|t| t.code.clone()).unwrap_or_default(), 40)}
        {f.text("name", "Tarefa", t.map(|t| t.name.clone()).unwrap_or_default(), 200)}
        {f.text("duration", "Duração em dias úteis (0 para marco)", t.map(|t| t.duration.to_string()).unwrap_or_default(), 5)}
        {crate::projects::area("Depende de, um por linha: código;dias de espera", "after", f.get("after", after), false, 6000).into_any()}
        {f.date("not_before", "Não iniciar antes de", date(t.and_then(|t| t.not_before)), false)}
        {crate::projects::area("Recursos, um por linha: nome;percentual do dia", "resources", f.get("resources", resources), false, 3000).into_any()}
        {f.date("started_on", "Início realizado", date(t.and_then(|t| t.started_on)), false)}
        {f.date("finished_on", "Fim realizado", date(t.and_then(|t| t.finished_on)), false)}
    }
    .into_any()
}

fn task_form(form: &FormPage<'_>, d: &PlanDetail, t: Option<&Task>) -> AnyView {
    let old = t.map(|t| t.code.clone()).unwrap_or_default();
    let f = form.draft_of("save_task", "replaces", &old);
    form.section(
        f, "save_task", if t.is_some() {"Editar tarefa"} else {"Incluir tarefa"},
        "As datas são recalculadas ao salvar. A linha de base aprovada não muda.", "Salvar tarefa",
        view! {
            {hidden_value("project", d.project)}{hidden_value("expected_version", d.version)}{hidden_value("replaces", old)}
            {task_fields(f, t)}{f.text("reason", "Motivo da mudança", "", 500)}
        },
    )
}

fn task_view(form: &FormPage<'_>, d: &PlanDetail, t: &Task) -> AnyView {
    let f = form.draft("remove_task");
    let dates = d
        .plan
        .as_ref()
        .and_then(|p| p.tasks.iter().find(|x| x.code == t.code))
        .map(|x| {
            facts(vec![
                ("Início previsto", display_date(x.starts_on)),
                ("Fim previsto", display_date(x.ends_on)),
                ("Início mais tarde", display_date(x.latest_start)),
                ("Fim mais tarde", display_date(x.latest_end)),
                ("Folga total", format!("{} dia(s) úteis", x.total_slack)),
                (
                    "Folga até a próxima tarefa",
                    format!("{} dia(s) úteis", x.free_slack),
                ),
            ])
        });
    view! {
        <p><a href=link(d.project, None)>"Voltar ao cronograma"</a></p>
        <section class="foundation-card"><h2>{format!("{} · {}", t.code, t.name)}</h2>{dates}</section>
        {d.may_edit.then(|| view! {
            {task_form(form, d, Some(t))}
            {form.section(f, "remove_task", "Retirar tarefa", "A tarefa sai da previsão. As versões anteriores e a linha de base permanecem.", "Retirar tarefa",
                view! {{hidden_value("project", d.project)}{hidden_value("expected_version", d.version)}{hidden_value("code", t.code.clone())}{f.text("reason", "Motivo", "", 500)}})}
        })}
    }
    .into_any()
}

pub fn page(
    data: &PlanPage,
    task: Option<&str>,
    raw: &Fields,
    message: Option<&str>,
    key: &dyn Fn() -> String,
) -> String {
    let body = data.context.as_ref().map(|context| {
        let form = FormPage { context, csrf: &data.csrf, action: ACTION, raw, key };
        let options = data.projects.iter().map(|(id, label)| (id.to_string(), label.clone())).collect();
        let current = data.detail.as_ref().map(|d| d.project.to_string()).unwrap_or_default();
        let detail = data.detail.as_ref().map(|d| {
            let chosen = task.and_then(|code| d.input.as_ref().and_then(|i| i.tasks.iter().find(|t| t.code == code)));
            let content = if let Some(t) = chosen {
                task_view(&form, d, t)
            } else {
                let summary = d.plan.as_ref().zip(d.input.as_ref()).map(|(plan, input)| {
                    let base = d.baselines.first();
                    let delta = base.map(|b| days(b.plan.ends_on, plan.ends_on));
                    let overloads = plan.overloads.iter().map(|o| vec![o.resource.clone(), display_date(o.from), display_date(o.to), format!("{}%", number(&o.share))]).collect::<Vec<_>>();
                    view! {
                        <section class="foundation-card"><h2>"Prazo"</h2>
                            {facts(vec![
                                ("Fim previsto", display_date(plan.ends_on)),
                                ("Fim na linha de base", base.map_or_else(|| "Sem linha de base aprovada".into(), |b| display_date(b.plan.ends_on))),
                                ("Diferença", match delta { None => "Não se aplica".into(), Some(0) => "No prazo".into(), Some(n) if n > 0 => format!("{n} dia(s) corridos de atraso"), Some(n) => format!("{} dia(s) corridos de antecipação", -n) }),
                                ("Data de corte", display_date(input.status_on)),
                            ])}
                        </section>
                        {task_table(d, input, plan)}
                        {chart(d, plan)}
                        {(!overloads.is_empty()).then(|| view! {<section><h2>"Recursos acima de 100%"</h2><p>"Aviso para decisão da equipe. As datas não foram mudadas por isso."</p>{table("Sobrealocação", &["Recurso", "De", "Até", "Maior carga"], overloads)}</section>})}
                    }
                });
                let approve = d.may_approve.then(|| {
                    let f = form.draft("approve");
                    form.section(f, "approve", "Aprovar linha de base", "Fixa as datas desta versão para comparação. Mudanças futuras na previsão não alteram a linha de base.", "Aprovar linha de base",
                        view! {{hidden_value("project", d.project)}{hidden_value("expected_version", d.version)}{f.text("reason", "Parecer", "", 500)}})
                });
                let history = d.history.iter().map(|h| vec![h.version.to_string(), display_date(h.ends_on), h.author.clone(), h.reason.clone(), display_instant(&h.recorded_at)]).collect();
                let baselines = d.baselines.iter().map(|b| vec![b.sequence.to_string(), display_date(b.plan.ends_on), b.approved_by.clone(), b.reason.clone(), display_instant(&b.recorded_at)]).collect();
                view! {
                    {d.input.is_none().then(|| view! {<p>"Este projeto ainda não tem cronograma."</p>})}
                    {summary}
                    {(d.may_edit && d.input.is_some()).then(|| task_form(&form, d, None))}
                    {d.may_edit.then(|| settings(&form, d))}
                    {approve}
                    <details class="foundation-card"><summary>"Versões e linhas de base"</summary>
                        {table("Linhas de base", &["Número", "Fim", "Aprovada por", "Parecer", "Registro"], baselines)}
                        {table("Versões da previsão", &["Versão", "Fim previsto", "Quem salvou", "Motivo", "Registro"], history)}
                    </details>
                }.into_any()
            };
            view! {<h2>{d.label.clone()}</h2>{content}}
        });
        view! {{picker(PAGE, "projeto", "Projeto", &current, options)}{detail}}
    });
    crate::record_form::document(
        "Cronograma do projeto",
        "Planeje tarefas e dependências e compare a previsão com a linha de base aprovada.",
        &data.organization,
        data.context.as_ref(),
        raw,
        message,
        body,
    )
}
