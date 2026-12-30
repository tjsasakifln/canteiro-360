//! MED08/14. Nenhum estado é exibido como confirmado antes do retorno do servidor.
use crate::projects::{context_changed, display_date, hidden, shell, text_field};
use canteiro_contracts::{measurement_finalization::*, reliability::ReliabilityScope};
use canteiro_domain::{decimal::Money, measurement_records::MeasurementPurpose};
use leptos::prelude::*;
use std::collections::BTreeMap;

const ACTION: &str = "/privado/medicoes/definitiva/acao";

fn money(value: Money) -> String {
    format!(
        "R$ {}",
        canteiro_contracts::forms::format_decimal_pt_br(&value.to_string())
    )
}

fn fields(
    context: &ReliabilityScope,
    csrf: &str,
    key: &str,
    detail: &FinalizationDetail,
) -> impl IntoView + use<> {
    let target = detail.target;
    view! {
        {hidden(context,csrf,key)}
        <input type="hidden" name="obra" value=target.work.to_string()/>
        <input type="hidden" name="contrato" value=target.contract.to_string()/>
        <input type="hidden" name="medicao" value=target.measurement.to_string()/>
        <input type="hidden" name="expected_version" value=detail.version.to_string()/>
    }
}

fn totals(t: ConsolidatedTotals) -> impl IntoView + use<> {
    view! {
        <dl aria-label="Valores da medição">
            <dt>"Serviços neste período, após glosas"</dt><dd>{money(t.base)}</dd>
            <dt>"Reajuste deste período"</dt><dd>{money(t.adjustment)}</dd>
            <dt>"Valor deste período"</dt><dd><strong>{money(t.period)}</strong></dd>
            <dt>"Acumulado anterior com reajustes"</dt><dd>{money(t.previous_accumulated)}</dd>
            <dt>"Acumulado com este período"</dt><dd>{money(t.accumulated)}</dd>
            <dt>"Saldo de serviços contratados sem reajustes futuros"</dt><dd>{money(t.remaining)}</dd>
        </dl>
    }
}

struct FormView<'a> {
    ctx: &'a ReliabilityScope,
    csrf: &'a str,
    key: &'a str,
    detail: &'a FinalizationDetail,
    reason: String,
}

impl FormView<'_> {
    fn draft(&self, preview: Option<&FinalizationPreview>) -> impl IntoView + use<> {
        let hidden_values = fields(self.ctx, self.csrf, self.key, self.detail);
        let previous = preview.map(|p| {
            let effect=match p.header.purpose {
                MeasurementPurpose::Partial => "A confirmação registra o cálculo definitivo. Uma parcela só será liberada após a aprovação financeira competente.",
                MeasurementPurpose::Final => "A confirmação registra o cálculo definitivo da etapa final. A parcela permanece bloqueada sem o recebimento provisório e a liberação expressa.",
            };
            view!{
                <section id="resultado" class="foundation-card" aria-labelledby="sumario-definitivo">
                    <h2 id="sumario-definitivo">"Confira o que será registrado"</h2>
                    <p>{format!("Conferência técnica {}, comissão {}.",p.review_version,p.commission_version)}</p>
                    {totals(p.totals)}<p>{effect}</p>
                </section>
            }
        });
        let proof = preview.map(|p| p.confirmation.clone());
        let why = self.reason.clone();
        view! {
            {previous}
            <form method="post" action=ACTION class="foundation-card record-form" aria-label="Cálculo definitivo">
                {hidden_values}
                {proof.clone().map(|p|view!{
                    <input type="hidden" name="confirmation" value=p/>
                    <input type="hidden" name="reason" value=why.clone()/>
                })}
                {proof.is_none().then(||text_field("Motivo da consolidação","reason",why.clone(),"text",true,500))}
                {proof.is_some().then(||view!{<p>{format!("Motivo informado: {why}")}</p>})}
                <button type="submit" name="action" value=if proof.is_some(){"consolidate"}else{"preview"} class="primary-button">
                    {if proof.is_some() {"Confirmar cálculo definitivo"} else {"Conferir prévia definitiva"}}
                </button>
                {proof.is_some().then(||view!{<a href=bounded_url(self.detail,"/privado/medicoes/definitiva")>"Voltar e revisar o motivo"</a>})}
            </form>
        }
    }

    fn decision(&self, calculation: &FinalizationSnapshot) -> impl IntoView + use<> {
        let decision_fields = fields(self.ctx, self.csrf, self.key, self.detail);
        let finalization = calculation.id.to_string();
        let selects=self.detail.approval_options.iter().map(|grant|view!{
            <option value=format!("{}:{}",grant.id,grant.version)>{grant.label.clone()}</option>
        }).collect_view();
        view! {
            <form method="post" action=ACTION class="foundation-card record-form" aria-label="Decisão financeira">
                <h2>"Decisão financeira"</h2>
                <p>"A decisão vale apenas para esta revisão e seu valor. Aprovar não registra fatura nem pagamento."</p>
                {decision_fields}
                <input type="hidden" name="finalization" value=finalization/>
                <label class="record-field"><span>"Concessão de alçada"</span>
                    <select name="grant" required><option value="">"Selecione"</option>{selects}</select>
                </label>
                {text_field("Motivo da decisão","reason",self.reason.clone(),"text",true,500)}
                <div class="record-actions">
                    <button type="submit" name="action" value="approve" class="primary-button">"Aprovar esta revisão"</button>
                    <button type="submit" name="action" value="reject" class="secondary-button">"Rejeitar esta revisão"</button>
                </div>
            </form>
        }
    }

    fn reopen(&self, calculation: &FinalizationSnapshot) -> impl IntoView + use<> {
        let reopen_fields = fields(self.ctx, self.csrf, self.key, self.detail);
        view! {
            <details class="foundation-card">
                <summary>"Reabrir para corrigir"</summary>
                <p>"Isso cria uma nova revisão em conferência. A posição, a aprovação e os documentos antigos permanecem no histórico e não aprovam a nova edição."</p>
                <form method="post" action=ACTION class="record-form" aria-label="Reabertura controlada">
                    {reopen_fields}
                    <input type="hidden" name="finalization" value=calculation.id.to_string()/>
                    {text_field("Motivo da reabertura","reason",self.reason.clone(),"text",true,500)}
                    <button type="submit" name="action" value="reopen" class="secondary-button">"Reabrir última medição"</button>
                </form>
            </details>
        }
    }
}

fn bounded_url(d: &FinalizationDetail, route: &str) -> String {
    format!(
        "{route}?obra={}&contrato={}&medicao={}&versao={}",
        d.target.work, d.target.contract, d.target.measurement, d.version
    )
}

pub fn page(
    model: &FinalizationPage,
    raw: &BTreeMap<String, String>,
    preview: Option<&FinalizationPreview>,
    failure: Option<&str>,
    key: &str,
) -> String {
    let reason = if context_changed(raw, model.context.as_ref()) {
        String::new()
    } else {
        raw.get("reason").cloned().unwrap_or_default()
    };
    let displayed_preview = preview.filter(|_| !context_changed(raw, model.context.as_ref()));
    let detail=model.detail.as_ref().zip(model.context.as_ref()).map(|(d,ctx)|{
        let fv=FormView{ctx,csrf:&model.csrf,key,detail:d,reason:reason.clone()};
        let q = format!("/privado/medicoes?obra={}&contrato={}&medicao={}",d.target.work,d.target.contract,d.target.measurement);
        let actions=d.consolidated.as_ref().map(|c|{
            let approval=if d.approval_options.is_empty(){None}else{Some(fv.decision(c))};
            let reopen=if d.can_reopen {Some(fv.reopen(c))} else {None};
            let history=d.decisions.iter().map(|b|view!{
                <li><strong>{if b.approved {"Aprovação registrada"} else {"Rejeição registrada"}}</strong>
                    <p>{b.reason.clone()}</p><time>{b.recorded_at.clone()}</time></li>
            }).collect_view();
            view!{
                <section class="foundation-card" aria-label="Cálculo definitivo salvo">
                    <h2>"Cálculo definitivo salvo"</h2>
                    <p>{format!("{} · {}",c.work_label,c.contract_label)}</p>
                    <p>{format!("Período de {} a {}",display_date(c.header.starts_on),display_date(c.header.ends_on))}</p>
                    <p>{format!("Validação técnica registrada na revisão {}",c.review_version)}</p>
                    {totals(c.totals)}
                    <ul class="record-plain-list">
                        <li>{d.decision.label()}</li>
                        <li>{d.release.label()}</li>
                        {d.required_approvals.map(|r|view!{<li>{format!("{} de {} aprovações independentes",d.valid_approvals,r)}</li>})}
                    </ul>
                    <p>"Esse registro não comprova pagamento."</p>
                    {(!d.current).then(||view!{<p>"Esta é uma versão histórica. Consulte a versão atual na sequência da obra."</p>})}
                    <p><a href=bounded_url(d,"/privado/caderno-medicao")>"Abrir caderno desta versão"</a></p>
                </section>
                {approval}{reopen}
                {(!d.decisions.is_empty()).then(||view!{
                    <details class="foundation-card"><summary>"Histórico de decisões desta revisão"</summary><ol>{history}</ol></details>
                })}
            }
        });
        let draft=d.may_preview.then(||fv.draft(displayed_preview));
        view!{
            <p>{format!("Medição {} · revisão {}",d.sequence,d.version)}</p>
            <div class="record-actions"><a class="secondary-button" href=q>"Voltar à capa e ao histórico"</a></div>
            {d.impediment.clone().map(|msg|view!{<p class="record-notice">{msg}</p>})}
            {actions}{draft}
        }
    });
    shell(
        "Cálculo definitivo",
        view! {
            <header class="record-heading"><p class="eyebrow">{model.organization.clone()}</p>
                <h1>"Cálculo definitivo"</h1>
                <p>"Consolidação, aprovação da alçada e parcela liberada são atos distintos."</p>
            </header>
            {failure.map(|message|view!{<p class="record-notice" role="alert">{message.to_owned()}</p>})}
            {(failure.is_some() && !reason.is_empty() && !model.detail.as_ref().is_some_and(|d|d.may_preview || d.can_reopen || !d.approval_options.is_empty())).then(||view!{
                <details open=true><summary>"Seu motivo foi preservado"</summary><p>{reason.clone()}</p></details>
            })}
            {model.detail.is_none().then(||view!{
                <p>"Escolha uma medição na obra para conferir esta etapa."</p><a href="/privado/medicoes">"Abrir medições"</a>
            })}
            {detail}
        },
    )
}
