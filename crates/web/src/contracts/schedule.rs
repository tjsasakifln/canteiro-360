//! Cronograma contratual e versões de planejamento (issue 26). A tela mostra o calendário
//! antes das datas, o papel de cada versão (original, vigente, proposta), a tabela e o
//! gráfico equivalentes, os marcos e a comparação; períodos, valores, fechamento e quem pode
//! aprovar vêm prontos do servidor, que confere tudo de novo em cada ato.
use super::{button, input, k};
use crate::prototype::encode_query as encode;
use canteiro_contracts::contracts::*;
use canteiro_contracts::forms::{DecimalKind, parse_decimal_pt_br};
use leptos::prelude::*;

/// Percentual digitado no formato brasileiro, em texto com ponto; o que não for número
/// segue como está e o servidor explica a recusa.
fn canon(raw: &str) -> String {
    parse_decimal_pt_br(raw, DecimalKind::Percent)
        .map(|p| p.canonical)
        .unwrap_or_else(|_| raw.trim().to_owned())
}

/// Curva do percentual acumulado, desenhada no servidor de dados já calculados. A tabela
/// ao lado tem os mesmos números.
fn curve(v: &ScheduleVersionView) -> AnyView {
    let n = v.periods.len().max(1);
    // Coordenadas inteiras de desenho, a partir do acumulado em centésimos de ponto
    // percentual (texto com ponto vindo do servidor); nenhum valor decidido passa por aqui.
    let hundredths = |t: &str| -> usize {
        let (a, b) = t.split_once('.').unwrap_or((t, "0"));
        let b = format!("{b:0<2}");
        a.parse::<usize>().unwrap_or(0) * 100 + b[..2].parse::<usize>().unwrap_or(0)
    };
    let points: String = std::iter::once("0,140".to_owned())
        .chain(v.periods.iter().enumerate().map(|(i, p)| {
            let y = hundredths(&p.cumulative_value).min(10_000);
            format!("{},{}", 320 * (i + 1) / n, 140 - 140 * y / 10_000)
        }))
        .collect::<Vec<_>>()
        .join(" ");
    let last = v
        .periods
        .last()
        .map(|p| p.cumulative.clone())
        .unwrap_or_default();
    let label = format!(
        "Gráfico do percentual financeiro acumulado de {}: {} períodos, chega a {} em {}. Os valores estão na tabela a seguir.",
        v.title,
        v.periods.len(),
        last,
        v.end
    );
    view! {
        <figure class="sc-chart">
            <svg viewBox="0 0 320 150" role="img" aria-label=label.clone() focusable="false">
                <line x1="0" y1="140" x2="320" y2="140" class="sc-axis"/>
                <line x1="0" y1="0" x2="320" y2="0" class="sc-grid"/>
                <polyline points=points class="sc-line"/>
            </svg>
            <figcaption>{label}</figcaption>
        </figure>
    }
    .into_any()
}

fn version(v: &ScheduleVersionView, contract: &str) -> AnyView {
    let k = k();
    let edit = v.can_edit;
    let p = format!("sc-{}-", v.number);
    let heads = v
        .groups
        .iter()
        .map(|g| view! { <th scope="col">{format!("{} ({})", g.title, g.base)}</th> })
        .collect_view();
    let rows = v
        .periods
        .iter()
        .enumerate()
        .map(|(i, per)| {
            let cells = v
                .groups
                .iter()
                .map(|g| {
                    let c = g.cells.get(i).cloned().unwrap_or_default();
                    let field = format!("sc-v-{}-{i}", g.id);
                    let server = c.percent.replace('.', ",");
                    let read = {
                        let field = field.clone();
                        move || {
                            k.vals
                                .with(|m| m.get(&field).cloned().unwrap_or_else(|| server.clone()))
                        }
                    };
                    let write = {
                        let field = field.clone();
                        move |e: leptos::ev::Event| k.set(field.clone(), event_target_value(&e))
                    };
                    let label = format!("Percentual de {} no período {}", g.title, i + 1);
                    let lock = !edit || per.frozen;
                    view! {
                        <td class="ct-price">
                            {if edit {
                                view! { <label class="visually-hidden" for=field.clone()>{label}</label>
                                    <input id=field.clone() class="sc-in" type="text" inputmode="decimal" maxlength="7" prop:value=read on:input=write disabled=move || lock || k.busy.get()/> }.into_any()
                            } else {
                                view! { <span>{c.percent_label.clone()}</span> }.into_any()
                            }}
                            <br/>{c.amount.clone()}
                        </td>
                    }
                })
                .collect_view();
            let note = match (per.residual, per.frozen) {
                (true, true) => " (residual; encerrado, fica como estava)",
                (true, false) => " (residual)",
                (false, true) => " (encerrado, fica como estava)",
                _ => "",
            };
            view! {
                <tr>
                    <th scope="row">{format!("{}{note}", per.label)}<br/>{format!("{} dias", per.days)}</th>
                    {cells}
                    <td class="ct-price">{per.total.clone()}</td>
                    <td class="ct-price">{per.cumulative.clone()}</td>
                </tr>
            }
        })
        .collect_view();
    let n = v.periods.len();
    let controls = v
        .groups
        .iter()
        .map(|g| {
            let (sid, sv, gid) = (v.id.clone(), v.version, g.id.clone());
            let (sid2, gid2) = (sid.clone(), gid.clone());
            let (gid_clear, gid_clear2) = (gid.clone(), gid.clone());
            let server: Vec<String> = g.cells.iter().map(|c| c.percent.clone()).collect();
            let save = move || {
                // Célula não digitada segue com o percentual gravado.
                let percents: Vec<String> = (0..n)
                    .map(|i| {
                        let typed = k.vals.with_untracked(|m| m.get(&format!("sc-v-{gid}-{i}")).cloned());
                        typed.map_or_else(|| server.get(i).cloned().unwrap_or_default(), |t| canon(&t))
                    })
                    .collect();
                let (schedule_id, group_id) = (sid.clone(), gid.clone());
                k.act(
                    move |context, contract_id, expected_version| {
                        ContractCommand::SaveScheduleGroup {
                            context,
                            contract_id,
                            expected_version,
                            schedule_id,
                            schedule_version: sv,
                            group_id,
                            percents,
                            linear: false,
                        }
                    },
                    // Revisão 026, m6: limpa só o que foi digitado neste grupo.
                    format!("sc-v-{gid_clear}-"),
                )
            };
            let linear = move || {
                let (schedule_id, group_id) = (sid2.clone(), gid2.clone());
                k.act(
                    move |context, contract_id, expected_version| {
                        ContractCommand::SaveScheduleGroup {
                            context,
                            contract_id,
                            expected_version,
                            schedule_id,
                            schedule_version: sv,
                            group_id,
                            percents: vec![],
                            linear: true,
                        }
                    },
                    format!("sc-v-{gid_clear2}-"),
                )
            };
            view! {
                <li>
                    <strong>{g.title.clone()}</strong>{format!(": {}.", g.closure)}
                    <span hidden=!edit class="form-actions">
                        <button type="button" class="secondary-button" disabled=move || k.busy.get() on:click=move |_| save()>{format!("Gravar {}", g.title)}</button>
                        <button type="button" class="secondary-button" disabled=move || k.busy.get() on:click=move |_| linear()>{format!("Distribuir {} pelos dias", g.title)}</button>
                    </span>
                </li>
            }
        })
        .collect_view();
    let (sid, sv) = (v.id.clone(), v.version);
    let sid2 = sid.clone();
    let approve = move || {
        let schedule_id = sid.clone();
        k.act(
            move |context, contract_id, expected_version| ContractCommand::ApproveSchedule {
                context,
                contract_id,
                expected_version,
                schedule_id,
                schedule_version: sv,
            },
            "sc-a-",
        )
    };
    let discard = move || {
        let schedule_id = sid2.clone();
        let reason = k.take("sc-a-discard");
        k.act(
            move |context, contract_id, expected_version| ContractCommand::DiscardSchedule {
                context,
                contract_id,
                expected_version,
                schedule_id,
                schedule_version: sv,
                reason,
            },
            "sc-a-",
        )
    };
    let export = format!(
        "/api/contratos/cronograma/exportar?contrato={}&versao={}",
        encode(contract),
        encode(&v.id)
    );
    let draft = v.role == "zero_draft" || v.role == "proposal";
    let item = |t: &'static str, d: String| {
        view! { <div hidden=d.is_empty()><dt>{t}</dt><dd>{d.clone()}</dd></div> }
    };
    view! {
        <article class="sc-version" data-role=v.role.clone() data-number=v.number.to_string() aria-labelledby=format!("{p}h")>
            <h4 id=format!("{p}h")>{v.title.clone()}<span class="sc-badge">{v.role_label.clone()}</span></h4>
            <dl class="summary-list">
                {item("Calendário", v.calendar.clone())}
                {item("Período", format!("{} a {}, {}", v.start, v.end, v.days))}
                {item("Vale a partir de", v.effective_from.clone())}
                {item("Valor distribuído", v.base_total.clone())}
                {item("Referência", v.reference.clone())}
                {item("Motivo", v.reason.clone())}
                {item("Instrumento de prorrogação", v.instrument.clone())}
                {item("Memória do novo prazo", v.memory.clone())}
                {item("Abertura", v.opened.clone())}
                {item("Decisão", v.decided.clone())}
            </dl>
            <div class="permission-notice" hidden=v.issues.is_empty()><h5>"O que impede aprovar"</h5>
                <ul>{v.issues.iter().map(|m| view! { <li>{m.clone()}</li> }).collect_view()}</ul></div>
            <h5>"Marcos"</h5>
            <ul class="sc-marks">{v.milestones.iter().map(|m| view! { <li>{m.clone()}</li> }).collect_view()}</ul>
            {curve(v)}
            <div class="tc-table-wrap" tabindex="0"><table class="tc-table sc-table">
                <caption>{format!("{}: percentual e valor de cada grupo por período", v.title)}</caption>
                <thead><tr><th scope="col">"Período"</th>{heads}<th scope="col">"Total do período"</th><th scope="col">"Acumulado"</th></tr></thead>
                <tbody>{rows}</tbody></table></div>
            <p hidden=!edit>"Digite o percentual de cada período (por exemplo 12,5) e grave o grupo. O valor do período é calculado sobre o valor-base do grupo; o último centavo fica no período de maior resto."</p>
            <ul class="sc-groups">{controls}</ul>
            <p><a href=export download="">{format!("Exportar {} (CSV)", v.title)}</a></p>
            {draft.then(|| view! {
                <div class="form-grid">
                    <p hidden=v.approve_blocker.is_empty()>{v.approve_blocker.clone()}</p>
                    <div class="form-actions" hidden=!v.can_approve>{button("sc-a-approve", "Aprovar cronograma", true, approve)}</div>
                    <p hidden=!v.can_approve>"Aprovada, a versão não muda mais. Percentuais, valores e datas ficam como estão; mudança futura segue por reprogramação."</p>
                    <div hidden=!v.can_discard>
                        {input("sc-a-discard", "Motivo para descartar esta versão", "text", String::new())}
                        <div class="form-actions">{button("sc-a-discard-go", "Descartar versão", false, discard)}</div>
                    </div>
                </div>
            })}
        </article>
    }
    .into_any()
}

pub(super) fn schedule(d: &ContractDetail) -> AnyView {
    let k = k();
    let s = d.schedule.clone();
    if !s.available {
        return view! {
            <section class="parties-part" aria-labelledby="sc-heading">
                <h3 id="sc-heading">"Cronograma contratual"</h3>
                <p id="sc-note">{s.note.clone()}</p>
            </section>
        }
        .into_any();
    }
    let zero = s.open_zero;
    let (end0, from0) = (s.current_end.clone(), s.today.clone());
    let open = move || {
        let or = |id: &str, d: &str| {
            let v = k.take(id);
            if v.is_empty() { d.to_owned() } else { v }
        };
        let (end_date, effective_from, reason, document_id, memory) = if zero {
            Default::default()
        } else {
            (
                or("sc-o-end", &end0),
                or("sc-o-from", &from0),
                k.take("sc-o-reason"),
                k.take("sc-o-doc"),
                k.take("sc-o-memory"),
            )
        };
        k.act(
            move |context, contract_id, expected_version| ContractCommand::OpenSchedule {
                context,
                contract_id,
                expected_version,
                end_date,
                effective_from,
                reason,
                document_id,
                memory,
            },
            "sc-o-",
        )
    };
    let docs = s
        .documents
        .iter()
        .map(|c| canteiro_contracts::parties::Choice {
            value: c.id.clone(),
            label: c.label.clone(),
        })
        .collect();
    let comparison = (!s.comparison_heads.is_empty()).then(|| {
        view! {
            <h4>"Comparação entre a versão original, a vigente e a proposta"</h4>
            <div class="tc-table-wrap" tabindex="0"><table class="tc-table sc-table">
                <caption>"Valor do período e percentual acumulado em cada versão"</caption>
                <thead><tr><th scope="col">"Período"</th>{s.comparison_heads.iter().map(|h| view! { <th scope="col">{h.clone()}</th> }).collect_view()}</tr></thead>
                <tbody>{s.comparison.iter().map(|r| view! { <tr><th scope="row">{r.period.clone()}</th>{r.values.iter().map(|v| view! { <td>{v.clone()}</td> }).collect_view()}</tr> }).collect_view()}</tbody>
            </table></div>
        }
    });
    view! {
        <section class="parties-part" aria-labelledby="sc-heading">
            <h3 id="sc-heading">"Cronograma contratual"</h3>
            <p id="sc-calendar" class="status-line">{s.calendar.clone()}</p>
            <p id="sc-note">{s.note.clone()}</p>
            <p hidden=s.can_open || s.open_blocker.is_empty()>{s.open_blocker.clone()}</p>
            <div hidden=!s.can_open class="form-grid">
                <div hidden=zero class="form-grid">
                    {input("sc-o-end", "Término da reprogramação", "date", s.current_end.clone())}
                    {input("sc-o-from", "Vale a partir de", "date", s.today.clone())}
                    {input("sc-o-reason", "Motivo da reprogramação", "area", String::new())}
                    <p>{format!("O término fica até {}, fim da vigência. Para mudar o término, escolha o instrumento assinado e descreva a memória do novo prazo.", super::day(&s.valid_to))}</p>
                    {super::select("sc-o-doc", "Instrumento de prorrogação", docs, String::new())}
                    {input("sc-o-memory", "Memória do novo prazo", "area", String::new())}
                </div>
                <div class="form-actions">{button("sc-o-go", if zero { "Abrir cronograma zero" } else { "Abrir reprogramação" }, true, open)}</div>
            </div>
            {comparison}
            {s.versions.iter().map(|v| version(v, &d.id)).collect_view()}
        </section>
    }
    .into_any()
}
