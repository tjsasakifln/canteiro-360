//! #48 e #49. Aceite técnico, saldo de escopo e saldo financeiro separados.
use crate::{
    projects::{display_date, display_instant},
    record_form::*,
};
use canteiro_contracts::work_receptions::*;
use canteiro_domain::{
    EntityId,
    contracts::ExecutionState,
    measurement_finalization::{FinancialDecision, ReleaseStatus},
    work_reception::{
        Completion, CompletionReference, DeliveryDocument, DeliveryDocumentKind, Representative,
    },
};
use leptos::prelude::*;

pub const PAGE: &str = "/privado/entrega";
pub const ACTION: &str = "/privado/entrega/acao";
pub const DOSSIER: &str = "/privado/entrega/dossie";
pub const TERM: &str = "/privado/entrega/minuta";
pub const PEOPLE: usize = 4;
pub const ROWS: usize = 6;

fn query(contract: EntityId, work: EntityId) -> String {
    format!("registro={contract}:{work}")
}
pub fn link(contract: EntityId, work: EntityId) -> String {
    format!("{PAGE}?{}", query(contract, work))
}

fn scope(d: &ReceptionDetail) -> AnyView {
    view! {
        {hidden_value("contract", d.contract)}{hidden_value("work", d.work)}
        {hidden_value("expected_version", d.version)}
    }
    .into_any()
}

fn completion_text(c: &Completion) -> String {
    let way = match c.reference {
        CompletionReference::FinalMeasurement { version, .. } => {
            format!("Medição final, versão {version}")
        }
        CompletionReference::Technical { .. } => {
            "Encerramento técnico, sem nova cobrança".to_owned()
        }
    };
    format!("{way}, concluída em {}", display_date(c.completed_on))
}

/// Saldo de escopo descrito sem simular 100% de execução (MF-01, MED18).
fn balance_text(c: &Completion) -> String {
    if c.scope_balance.value().is_zero() {
        "Todos os quantitativos contratados foram medidos.".into()
    } else {
        format!(
            "Permanece saldo de escopo de {}, não executado nem medido.",
            money(c.scope_balance)
        )
    }
}

fn checklist(d: &ReceptionDetail) -> AnyView {
    let item = |done: bool, text: String| {
        view! {<li>{format!("{} · {text}", if done { "Concluído" } else { "Pendente" })}</li>}
    };
    let completed = d.completion.is_some();
    let release = d.final_measurement.as_ref().map(|m| {
        let done = m.release == ReleaseStatus::Released;
        item(
            done,
            format!(
                "Parcela da medição final de {}. {}",
                money(m.amount),
                m.release.label()
            ),
        )
    });
    view! {
        <section class="foundation-card"><h2>"Situação da entrega"</h2>
            {d.implantation_notice.clone().map(|m| view! {<p class="record-notice" role="status">{m}</p>})}
            <h3>"Aceite técnico"</h3>
            <ul>
                {item(completed, d.completion.as_ref().map_or_else(|| "Execução concluída por medição final ou encerramento técnico".into(), completion_text))}
                {item(d.provisional.is_some(), d.provisional.as_ref().map_or_else(|| "Recebimento provisório".into(), |r| format!("Recebimento provisório em {}", display_date(r.on))))}
                {release}
                {item(d.definitive.is_some(), d.definitive.as_ref().map_or_else(|| "Recebimento definitivo".into(), |r| format!("Recebimento definitivo em {}", display_date(r.on))))}
            </ul>
            <h3>"Saldo de escopo"</h3>
            <p>{d.completion.as_ref().map_or_else(|| "Será fixado na conclusão.".into(), balance_text)}</p>
            <h3>"Saldo financeiro do contrato"</h3>
            {match &d.financial {
                Some(f) => view! {
                    {facts(vec![("A faturar", money(f.to_invoice)), ("Títulos em aberto", money(f.open)), ("Retenção contratual", money(f.retained))])}
                    <p>"O recebimento da obra não quita títulos nem libera retenções. "<a href=format!("/privado/financeiro?registro={}", d.contract)>"Abrir financeiro"</a></p>
                }.into_any(),
                None => view! {<p>"Disponível para quem tem papel financeiro no contrato. O recebimento da obra não quita títulos."</p>}.into_any(),
            }}
            <p>{if d.contract_state == ExecutionState::Completed {"O contrato está concluído."} else {"O contrato conclui quando todas as suas obras tiverem medição final ou encerramento técnico."}}</p>
        </section>
    }
    .into_any()
}

fn people(f: Draft<'_>, known: &[Representative]) -> AnyView {
    let rows = (0..PEOPLE)
        .map(|i| {
            let person = known.get(i);
            view! {
                {f.optional(&format!("person_name_{i}"), &format!("Representante {}", i + 1), person.map(|p| p.name.clone()).unwrap_or_default(), 160)}
                {f.optional(&format!("person_role_{i}"), "Função", person.map(|p| p.role.clone()).unwrap_or_default(), 120)}
            }
        })
        .collect_view();
    view! {<fieldset class="record-form"><legend>"Quem assina o termo"</legend>{rows}</fieldset>}
        .into_any()
}

fn close(form: &FormPage<'_>, d: &ReceptionDetail) -> Option<AnyView> {
    let c = d.closable.filter(|_| d.may_accept)?;
    let f = form.draft("close");
    Some(form.section(
        f, "close", "Encerrar tecnicamente sem nova cobrança",
        "Use quando a execução terminou e não há serviço novo a medir. O valor novo a faturar é zero e nenhuma medição é criada. Depois disso a obra não aceita outra medição.",
        "Registrar encerramento técnico",
        view! {
            {scope(d)}
            {facts(vec![
                ("Fim da última medição definitiva", display_date(c.ends_on)),
                ("Já medido", money(c.accumulated)),
                ("Saldo de escopo que permanecerá", money(c.scope_balance)),
            ])}
            {f.date("completed_on", "Data da conclusão", "", true)}
            {f.text("reason", "Como a conclusão foi verificada", "", 500)}
        },
    ))
}

fn provisional(form: &FormPage<'_>, d: &ReceptionDetail) -> Option<AnyView> {
    let c = d
        .completion
        .filter(|_| d.may_accept && d.provisional.is_none())?;
    let f = form.draft("provisional");
    let checked = serde_json::to_string(&c).unwrap_or_default();
    Some(form.section(
        f, "provisional", "Registrar recebimento provisório",
        "Baixe a minuta, colha as assinaturas e guarde o PDF em Documentos. O termo vale somente para a conclusão mostrada aqui.",
        "Registrar termo provisório",
        view! {
            {scope(d)}{hidden_value("completion", checked)}
            <p>{completion_text(&c)}</p><p>{balance_text(&c)}</p>
            <p><a href=format!("{TERM}?{}", query(d.contract, d.work))>"Baixar minuta do termo provisório"</a></p>
            {f.date("on", "Data do termo", "", true)}
            {f.select("document", "Termo assinado em PDF", "", document_options(&d.documents), true)}
            {f.check("signed", "O PDF está assinado por todos os representantes")}
            {people(f, &d.commission)}
            {f.text("reason", "Resultado da vistoria", "", 500)}
        },
    ))
}

fn release(form: &FormPage<'_>, d: &ReceptionDetail) -> Option<AnyView> {
    let m = d.final_measurement.as_ref()?;
    if m.release == ReleaseStatus::Released || d.provisional.is_none() {
        return None;
    }
    if m.decision != FinancialDecision::Approved {
        return Some(view! {<p class="foundation-card">"A medição final ainda depende de aprovação no cálculo definitivo antes da liberação."</p>}.into_any());
    }
    if !d.may_release {
        return None;
    }
    let f = form.draft("release");
    Some(form.section(
        f,
        "release",
        "Liberar a parcela da medição final",
        "A liberação permite emitir o título. Ela não registra pagamento.",
        "Liberar medição final",
        view! {
            {scope(d)}{hidden_value("finalization", m.finalization)}
            {facts(vec![("Medição", m.sequence.to_string()), ("Valor", money(m.amount))])}
            {f.text("reason", "Conferência realizada", "", 500)}
        },
    ))
}

fn cancel(form: &FormPage<'_>, d: &ReceptionDetail) -> Option<AnyView> {
    let row = d.provisional.as_ref()?;
    if !d.may_accept {
        return None;
    }
    let blocked = d.definitive.as_ref().map(|r| {
        format!(
            "O termo provisório de {} sustenta o recebimento definitivo de {} e não pode ser cancelado.",
            display_date(row.on),
            display_date(r.on)
        )
    }).or_else(|| {
        d.final_measurement
            .as_ref()
            .filter(|m| m.release == ReleaseStatus::Released)
            .map(|m| format!("O termo provisório sustenta a liberação da medição {} e não pode ser cancelado.", m.sequence))
    });
    if let Some(text) = blocked {
        return Some(view! {<p class="foundation-card">{text}</p>}.into_any());
    }
    let f = form.draft("cancel");
    Some(form.section(
        f,
        "cancel",
        "Cancelar termo provisório",
        "O termo continua no histórico e outro poderá ser registrado.",
        "Cancelar termo",
        view! {{scope(d)}{f.text("reason", "Motivo do cancelamento", "", 500)}},
    ))
}

fn definitive(form: &FormPage<'_>, d: &ReceptionDetail) -> Option<AnyView> {
    if !d.may_accept || d.provisional.is_none() || d.definitive.is_some() {
        return None;
    }
    let f = form.draft("definitive");
    let files = document_options(&d.documents);
    let documents = DeliveryDocumentKind::ALL
        .into_iter()
        .map(|k| {
            let key = k.key();
            view! {
                <fieldset class="record-form"><legend>{k.label()}</legend>
                    {f.select(&format!("file_{key}"), "PDF guardado", "", files.clone(), false)}
                    {f.optional(&format!("reason_{key}"), "Se não se aplica, o fundamento", "", 500)}
                    {f.optional(&format!("decided_{key}"), "Quem decidiu que não se aplica", "", 160)}
                </fieldset>
            }
        })
        .collect_view();
    let warranties = (0..ROWS)
        .map(|i| {
            view! {
                <fieldset class="record-form"><legend>{format!("Garantia {}", i + 1)}</legend>
                    {f.optional(&format!("w_component_{i}"), "Componente ou serviço", "", 200)}
                    {f.optional(&format!("w_responsible_{i}"), "Responsável", "", 160)}
                    {f.optional(&format!("w_basis_{i}"), "Fundamento do prazo", "", 300)}
                    {f.date(&format!("w_from_{i}"), "Início", "", false)}
                    {f.date(&format!("w_to_{i}"), "Fim", "", false)}
                </fieldset>
            }
        })
        .collect_view();
    let pending = (0..ROWS)
        .map(|i| {
            view! {
                <fieldset class="record-form"><legend>{format!("Pendência {}", i + 1)}</legend>
                    {f.optional(&format!("p_text_{i}"), "O que falta", "", 300)}
                    {f.optional(&format!("p_responsible_{i}"), "Responsável", "", 160)}
                    {f.date(&format!("p_due_{i}"), "Prazo", "", false)}
                </fieldset>
            }
        })
        .collect_view();
    Some(form.section(
        f, "definitive", "Registrar recebimento definitivo",
        "O recebimento definitivo não baixa títulos, não libera retenções e não encerra garantias.",
        "Registrar recebimento definitivo",
        view! {
            {scope(d)}
            {f.date("on", "Data do termo", "", true)}
            {f.select("document", "Termo definitivo assinado em PDF", "", files.clone(), true)}
            {f.check("signed", "O PDF está assinado por todos os representantes")}
            {people(f, &d.commission)}
            <h3>"Documentos da entrega"</h3>
            <p>"Anexe cada documento ou registre por que ele não se aplica."</p>
            {documents}
            <details><summary>"Garantias"</summary><p>"Use o prazo do contrato, do fabricante ou da lei aplicável a cada item. Não existe prazo único para todos os componentes."</p>{warranties}</details>
            <details><summary>"Pendências aceitas na entrega"</summary>{pending}</details>
            {f.area("observations", "Observações", false, 2000)}
            {f.text("reason", "Resultado da vistoria definitiva", "", 500)}
        },
    ))
}

fn delivery_table(v: &ReceptionView) -> AnyView {
    let documents = v
        .record
        .documents
        .iter()
        .map(|(kind, item)| {
            let text = match item {
                DeliveryDocument::Attached { document: file } => {
                    format!("{} · revisão {}", file.name, file.reference.version)
                }
                DeliveryDocument::NotApplicable { reason, decided_by } => {
                    format!("Não se aplica. {reason} Decisão de {decided_by}")
                }
            };
            vec![kind.label().to_owned(), text]
        })
        .collect();
    let warranties = v
        .record
        .warranties
        .iter()
        .map(|w| {
            vec![
                w.component.clone(),
                w.responsible.clone(),
                w.basis.clone(),
                display_date(w.starts_on),
                display_date(w.ends_on),
            ]
        })
        .collect();
    view! {
        {table("Documentos da entrega", &["Documento", "Situação"], documents)}
        {table("Garantias", &["Item", "Responsável", "Fundamento", "Início", "Fim"], warranties)}
    }
    .into_any()
}

fn pending_rows(d: &ReceptionDetail) -> Vec<(EntityId, Vec<String>, bool)> {
    d.definitive
        .iter()
        .flat_map(|v| &v.record.pending)
        .map(|p| {
            let done = d.done.iter().find(|x| x.0 == p.id);
            (
                p.id,
                vec![
                    p.item.responsible.clone(),
                    p.item.description.clone(),
                    display_date(p.item.due_on),
                    done.map_or_else(
                        || "Em aberto".into(),
                        |x| format!("Concluída em {}. {}", display_date(x.1), x.2),
                    ),
                ],
                done.is_some(),
            )
        })
        .collect()
}
fn call_rows(d: &ReceptionDetail) -> Vec<Vec<String>> {
    d.calls
        .iter()
        .map(|c| {
            vec![
                c.responsible.clone(),
                c.description.clone(),
                display_date(c.opened_on),
                display_date(c.due_on),
                c.done.as_ref().map_or_else(
                    || {
                        if c.due_on < d.today {
                            "Atrasado".into()
                        } else {
                            "Em aberto".into()
                        }
                    },
                    |x| format!("Concluído em {}. {}", display_date(x.0), x.1),
                ),
            ]
        })
        .collect()
}

fn follow_up(form: &FormPage<'_>, d: &ReceptionDetail) -> Option<AnyView> {
    d.provisional.as_ref()?;
    let acts = d.may_accept || d.may_release;
    let rows = pending_rows(d);
    let finish = rows
        .iter()
        .filter(|r| !r.2 && acts)
        .map(|(id, row, _)| {
            let f = form.draft_of("pending_done", "item", id);
            form.section(
                f,
                "pending_done",
                &format!("Concluir: {}", row[1]),
                "Registre a data e o que comprova a correção.",
                "Concluir pendência",
                view! {
                    {scope(d)}{hidden_value("item", id)}{f.date("on", "Data", "", true)}{f.text("reason", "Como foi resolvida", "", 500)}
                },
            )
        })
        .collect::<Vec<_>>();
    let open_calls = d
        .calls
        .iter()
        .filter(|c| c.done.is_none() && acts)
        .map(|c| {
            let f = form.draft_of("call_done", "call", c.id);
            form.section(
                f,
                "call_done",
                &format!("Concluir chamado: {}", c.description),
                "Registre a data e o que comprova a correção.",
                "Concluir chamado",
                view! {
                    {scope(d)}{hidden_value("call", c.id)}{f.date("on", "Data", "", true)}{f.text("reason", "Como foi resolvido", "", 500)}
                },
            )
        })
        .collect::<Vec<_>>();
    let f = form.draft("call_open");
    let new = acts.then(|| {
        form.section(
            f,
            "call_open",
            "Abrir chamado de correção",
            "Registre o defeito, o responsável e o prazo combinado.",
            "Abrir chamado",
            view! {
                {scope(d)}{f.text("reason", "O que precisa ser corrigido", "", 500)}
                {f.text("responsible", "Responsável", "", 160)}
                {f.date("on", "Data do chamado", "", true)}{f.date("due_on", "Prazo", "", true)}
            },
        )
    });
    let pending = rows.into_iter().map(|r| r.1).collect::<Vec<_>>();
    let none = pending.is_empty() && d.calls.is_empty();
    Some(
        view! {
            <section class="foundation-card"><h2>"Pendências e chamados por responsável"</h2>
                {none.then(|| view! {<p>"Nenhuma pendência ou chamado registrado."</p>})}
                {table("Pendências aceitas na entrega", &["Responsável", "Pendência", "Prazo", "Situação"], pending)}
                {table("Chamados de correção", &["Responsável", "Chamado", "Abertura", "Prazo", "Situação"], call_rows(d))}
            </section>
            {finish}{open_calls}{new}
        }
        .into_any(),
    )
}

fn signed_term(v: &ReceptionView) -> AnyView {
    let people = v
        .record
        .representatives
        .iter()
        .map(|p| view! {<li>{format!("{} · {}", p.name, p.role)}</li>})
        .collect_view();
    view! {
        <p>{format!("{} em {}. {}", v.kind.label(), display_date(v.on), v.reason)}</p>
        {v.record.term.as_ref().map(|t| view! {<p>{format!("Termo assinado: {} · revisão {}", t.name, t.reference.version)}</p>})}
        {v.record.completion.as_ref().map(|c| view! {<p>{format!("{}. {}", completion_text(c), balance_text(c))}</p>})}
        <ul>{people}</ul>
        {(!v.record.observations.is_empty()).then(|| view! {<p>{v.record.observations.clone()}</p>})}
        <p>{format!("Registrado em {}", display_instant(&v.recorded_at))}</p>
    }
    .into_any()
}

pub fn page(
    data: &ReceptionPage,
    raw: &Fields,
    message: Option<&str>,
    key: &dyn Fn() -> String,
) -> String {
    let body = data.context.as_ref().map(|context| {
        let form = FormPage {
            context,
            csrf: &data.csrf,
            action: ACTION,
            raw,
            key,
        };
        let options = data
            .choices
            .iter()
            .map(|c| (format!("{}:{}", c.contract, c.work), c.label.clone()))
            .collect();
        let current = data
            .detail
            .as_ref()
            .map(|d| format!("{}:{}", d.contract, d.work))
            .unwrap_or_default();
        let detail = data.detail.as_ref().map(|d| {
            let history = d
                .history
                .iter()
                .rev()
                .map(|v| view! {<details class="foundation-card"><summary>{format!("{} · {}", v.kind.label(), display_date(v.on))}</summary>{signed_term(v)}</details>})
                .collect_view();
            view! {
                <h2>{d.label.clone()}</h2>
                <p><a href=format!("{DOSSIER}?{}", query(d.contract, d.work))>"Baixar dossiê da entrega"</a></p>
                {checklist(d)}
                {close(&form, d)}{provisional(&form, d)}{release(&form, d)}{definitive(&form, d)}{cancel(&form, d)}
                {d.definitive.as_ref().map(|v| view! {<section class="foundation-card"><h2>"Entrega"</h2>{delivery_table(v)}</section>})}
                {follow_up(&form, d)}
                <section><h2>"Histórico dos termos"</h2>{history}</section>
            }
        });
        view! {{picker(PAGE, "registro", "Obra e contrato", &current, options)}{detail}}
    });
    crate::record_form::document(
        "Entrega da obra",
        "Conclua a execução, registre os recebimentos e acompanhe garantias e correções.",
        &data.organization,
        data.context.as_ref(),
        raw,
        message,
        body,
    )
}

fn paper(title: &str, body: impl IntoView) -> String {
    let (head, title) = (title.to_owned(), title.to_owned());
    view! {
        <!DOCTYPE html>
        <html lang="pt-BR"><head><meta charset="utf-8"/><title>{head}</title>
            <style>"body{font:12pt/1.5 sans-serif;max-width:46rem;margin:2rem auto;padding:0 1rem;color:#111}table{border-collapse:collapse;width:100%;margin:1rem 0}th,td{border:1px solid #777;padding:.35rem;text-align:left;vertical-align:top}dl{display:grid;grid-template-columns:auto 1fr;gap:.25rem 1rem}dd{margin:0}.assinatura{margin-top:3rem;border-top:1px solid #111;padding-top:.25rem}"</style>
        </head><body><main><h1>{title}</h1>{body.into_any()}</main></body></html>
    }
    .to_html()
}

/// Minuta para assinatura, com o texto próprio de cada caso de saldo.
pub fn term(organization: &str, d: &ReceptionDetail) -> Option<String> {
    let c = d.completion?;
    let charge = match c.reference {
        CompletionReference::Technical { .. } => {
            "O encerramento técnico não gera medição nem valor novo a faturar."
        }
        CompletionReference::FinalMeasurement { .. } => {
            "A assinatura permite liberar a parcela da medição final aprovada. Ela não comprova pagamento."
        }
    };
    let signatures = d
        .commission
        .iter()
        .map(|p| view! {<p class="assinatura">{format!("{} · {}", p.name, p.role)}</p>})
        .collect_view();
    Some(paper(
        "Minuta do termo de recebimento provisório",
        view! {
            <p>{organization.to_owned()}</p><p>{d.label.clone()}</p>
            <p>{format!("{}.", completion_text(&c))}</p>
            <p><strong>{balance_text(&c)}</strong></p>
            <p>"Os representantes abaixo vistoriaram a obra e a recebem provisoriamente, sem prejuízo das pendências, garantias e obrigações registradas."</p>
            <p>{charge}</p>
            <p>"Data do recebimento: ____/____/________"</p>
            <p>"Pendências observadas:"</p><p>"____________________________________________________________"</p>
            {signatures}
            <p>"Minuta sem efeito até a assinatura de todos."</p>
        },
    ))
}

pub fn dossier(organization: &str, d: &ReceptionDetail) -> String {
    let pending = pending_rows(d).into_iter().map(|r| r.1).collect();
    let terms = d
        .history
        .iter()
        .map(|v| view! {<section><h3>{v.kind.label()}</h3>{signed_term(v)}</section>})
        .collect_view();
    paper(
        "Dossiê da entrega",
        view! {
            <p>{organization.to_owned()}</p><p>{d.label.clone()}</p>
            <p>{format!("Emitido com os registros de {}.", display_date(d.today))}</p>
            <p>{if d.definitive.is_some() {"Revisão final com recebimento definitivo registrado."} else {"Dossiê parcial. O recebimento definitivo ainda não foi registrado."}}</p>
            {checklist(d)}
            {d.definitive.as_ref().map(delivery_table)}
            <h2>"Pendências e chamados por responsável"</h2>
            {table("Pendências aceitas na entrega", &["Responsável", "Pendência", "Prazo", "Situação"], pending)}
            {table("Chamados de correção", &["Responsável", "Chamado", "Abertura", "Prazo", "Situação"], call_rows(d))}
            <h2>"Termos"</h2>{terms}
        },
    )
}
