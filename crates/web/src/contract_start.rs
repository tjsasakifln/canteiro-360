//! Prévia e confirmação nativas. O formulário não escreve ao consultar.
use crate::projects::{area, context_changed, display_date, hidden, shell, text_field};
use canteiro_contracts::{contract_start::*, forms::format_decimal_pt_br};
use canteiro_domain::contracts::{ContractRegime, TermDuration};
use leptos::prelude::*;
use std::collections::BTreeMap;

const HUB: &str = "/privado/inicio";
const ACTION: &str = "/privado/inicio/acao";

fn evidence(value: &StartEvidence) -> String {
    let responsible = value
        .professional
        .as_ref()
        .map_or(String::new(), |p| format!(" · {}", p.label));
    format!(
        "{}: {}{} · registro v{}",
        value.kind.label(),
        value.description,
        responsible,
        value.version
    )
}

fn summary(order: &StartOrder) -> impl IntoView + use<> {
    let number = format!("Ordem {}", order.number);
    let window = order.window;
    let release = display_date(window.issued_on);
    let span = format!(
        "{} a {}",
        display_date(window.starts_on),
        display_date(window.ends_on)
    );
    let value = format!("R$ {}", format_decimal_pt_br(&order.value.to_string()));
    let regime = match order.regime {
        ContractRegime::UnitPrice => "Preço unitário",
        ContractRegime::GlobalPrice => "Preço global por etapas",
        ContractRegime::DirectAdministration => "Administração direta",
    };
    let client = order.client.label.clone();
    let supplier = order
        .contractor
        .as_ref()
        .map_or_else(|| "Não aplicável".into(), |party| party.label.clone());
    let versions = format!(
        "Contrato v{} · cronograma v{}",
        order.contract_version, order.schedule_version
    );
    let document = order.document.label.clone();
    let document_hash = order.document.sha256.clone();
    let reason = order.reason.clone();
    let works = order.works.iter().cloned().map(|review| {
        let proof = review.responsibilities.iter().chain(&review.licenses).map(|p| view!{ <li>{evidence(p)}</li> }).collect_view();
        view!{
            <section class="record-summary">
                <h3>{review.work.label}</h3>
                <ul>{proof}</ul>
                {review.license_not_applicable.map(|why| view!{<p>{format!("Licença não aplicável: {why}")}</p>})}
            </section>
        }
    }).collect_view();
    view! {
        <section class="foundation-card" aria-label="Resumo da ordem">
            <h2>{number}</h2>
            <dl class="record-facts">
                <dt>"Emissão"</dt><dd>{release}</dd>
                <dt>"Execução autorizada"</dt><dd>{span}</dd>
                <dt>"Valor contratado"</dt><dd>{value}</dd>
                <dt>"Regime"</dt><dd>{regime}</dd>
                <dt>"Contratante"</dt><dd>{client}</dd>
                <dt>"Contratada"</dt><dd>{supplier}</dd>
                <dt>"Referências"</dt><dd>{versions}</dd>
                <dt>"Arquivo da ordem"</dt><dd>{document}<details><summary>"Código de integridade do arquivo"</summary><p style="overflow-wrap:anywhere">{document_hash}</p></details></dd>
                <dt>"Motivo"</dt><dd>{reason}</dd>
            </dl>
            {works}
        </section>
    }
}

pub fn page(
    workspace: &StartWorkspace,
    draft: &BTreeMap<String, String>,
    preview: Option<&StartPreview>,
    message: Option<String>,
    fresh_key: &str,
) -> String {
    let keep = !context_changed(draft, workspace.context.as_ref());
    let company = workspace.company.clone();
    let selected = workspace.detail.as_ref().map(|d| d.contract_id);
    let contracts = workspace.contracts.iter().cloned().map(|item| {
        view!{ <option value=item.id.to_string() selected=selected==Some(item.id)>{item.label}</option> }
    }).collect_view();
    let context = workspace.context.as_ref();
    let date_now = workspace.today.to_string();

    let detail = workspace.detail.as_ref().map(|detail| {
        let scope = detail.contract_id;
        let plans = format!("/privado/planejamento?contract={scope}");
        let schedule = detail.schedule.as_ref();
        let anchor = schedule.map_or(detail.original_start, |s| s.starts_on).to_string();
        let state = detail.status.label();
        let validity = format!("Vigência do contrato de {} a {}. A ordem não altera essas datas.",
            display_date(detail.valid_from), display_date(detail.valid_to));
        let duration = match detail.duration {
            TermDuration::Days(n) => format!("{n} dias corridos"),
            TermDuration::Months(n) => format!("{n} mês(es) civis"),
            TermDuration::Years(n) => format!("{n} ano(s) civis"),
        };
        let short_draft = |name: &str, fallback: &str| {
            if keep { draft.get(name).cloned().unwrap_or_else(|| fallback.into()) } else { fallback.into() }
        };
        let query_day = short_draft("starts_on", &anchor);
        let status_rows = detail.pending.iter().cloned().map(|m|view!{<li>{m}</li>}).collect_view();
        let allowed = detail.can_authorize;
        let confirmation = preview.filter(|_| keep).map(|p| p.confirmation.clone());
        let preview_summary = preview.filter(|_| keep).map(|p| summary(&p.order));
        let form = if let (true, Some(active), Some(plan)) = (allowed, context, schedule) {
            let doc_selected = short_draft("document", "");
            let documents = detail.documents.iter().cloned().map(|d| {
                let key = format!("{}:{}", d.reference.id, d.reference.version);
                let selected = key == doc_selected;
                view!{ <option value=key selected=selected>{d.label}</option> }
            }).collect_view();
            let works = detail.works.iter().map(|w| {
                let name = format!("license_{}", w.id);
                area(&format!("Se não houver licença aplicável em {}, explique o motivo", w.label),
                    &name, short_draft(&name, ""), false, 500)
            }).collect_view();
            let key = short_draft("operation_key", fresh_key);
            let number = short_draft("number", "");
            let reason = short_draft("reason", "");
            let issued = short_draft("issued_on", &date_now);
            let starts = short_draft("starts_on", &anchor);
            let contract_version = detail.contract_version.to_string();
            let schedule_version = plan.version.to_string();
            let active_fields = hidden(active, &workspace.csrf, &key);
            Some(view!{
                <form method="post" action=ACTION class="foundation-card record-form" aria-label="Preparar ordem de início">
                    <h2>"Preparar ordem de início"</h2>
                    <p>{format!("Prazo do instrumento: {duration}. Cronograma aprovado: versão {}.",plan.version)}</p>
                    {active_fields}
                    <input type="hidden" name="contract" value=scope.to_string()/>
                    <input type="hidden" name="contract_version" value=contract_version/>
                    <input type="hidden" name="schedule_version" value=schedule_version/>
                    {text_field("Número que consta no documento", "number", number, "text", true, 80)}
                    {text_field("Data de emissão", "issued_on", issued, "date", true, 10)}
                    {text_field("Data autorizada de início", "starts_on", starts, "date", true, 10)}
                    <label class="record-field"><span>"Versão do PDF da ordem"</span>
                        <select name="document" required><option value="">"Selecione o documento"</option>{documents}</select>
                    </label>
                    <p><a href="/documentos">"Enviar ou conferir o PDF em Documentos"</a>
                    " · " <a href="/obrigacoes">"Conferir ART, RRT e licenças"</a></p>
                    {works}
                    {text_field("Motivo da autorização", "reason", reason, "text", true, 500)}
                    <button type="submit" name="action" value="preview" class="secondary-button">"Conferir antes de autorizar"</button>
                    {preview_summary}
                    {confirmation.map(|proof| view!{
                        <input type="hidden" name="confirmation" value=proof/>
                        <p>"Confira o resumo, incluindo o valor, o prazo e a documentação. Autorizar não libera medição, cobrança ou pagamento."</p>
                        <button type="submit" name="action" value="authorize" class="primary-button">"Autorizar início conforme o resumo"</button>
                    })}
                </form>
            })
        } else { None };
        view!{
            <section class="record-heading">
                <h2>{detail.label.clone()}</h2><p class="record-status">{state}</p><p>{validity}</p>
                <p><a href=plans>"Consultar o planejamento deste contrato"</a></p>
            </section>
            {(!detail.pending.is_empty() && detail.order.is_none()).then(|| view!{
                <section class="record-notice"><h3>"O que falta para autorizar"</h3><ul>{status_rows}</ul></section>
            })}
            {(detail.order.is_none() && !allowed && detail.pending.is_empty()).then(|| view!{
                <p>"Sua conta pode consultar este contrato, mas não tem autorização de início para este valor."</p>
            })}
            {detail.order.as_ref().map(summary)}
            {(detail.order.is_none()).then(|| view!{
                <form method="get" action=HUB class="foundation-card record-form" aria-label="Escolher data de referência do cronograma">
                    <input type="hidden" name="contrato" value=scope.to_string()/>
                    {text_field("Consultar cronograma aprovado para outra data de início", "inicio", query_day, "date", true, 10)}
                    <button type="submit" class="secondary-button">"Consultar programação"</button>
                </form>
            })}
            {form}
        }
    });
    shell(
        "Ordem de início",
        view! {
            <section class="record-heading">
                <p class="eyebrow">{company}</p><h1>"Ordem de início"</h1>
                <p>"Autorize a execução só depois de conferir o instrumento, a programação e as responsabilidades técnicas."</p>
            </section>
            {message.map(|m|view!{<section class="record-notice" role="alert"><p>{m}</p></section>})}
            {(workspace.contracts.is_empty()).then(||view!{<p>"Não há contratos disponíveis para sua conta nesta empresa."</p>})}
            {(!workspace.contracts.is_empty()).then(||view!{
                <form method="get" action=HUB class="foundation-card record-form" aria-label="Escolher contrato">
                    <label class="record-field"><span>"Contrato"</span><select name="contrato" required>
                        <option value="">"Selecione um contrato"</option>{contracts}
                    </select></label>
                    <button type="submit" class="secondary-button">"Abrir contrato"</button>
                </form>
            })}
            {detail}
        },
    )
}
