//! Prévia, fila e download nativos, sem scripts e sem confirmação otimista.
use crate::projects::{display_date, display_instant, hidden, shell};
use canteiro_contracts::measurement_book::*;
use canteiro_domain::{EntityId, decimal::Money};
use leptos::prelude::*;

pub const PAGE: &str = "/privado/caderno-medicao";
pub const ACTION: &str = "/privado/caderno-medicao/acao";
pub const DOWNLOAD: &str = "/privado/caderno-medicao/arquivo";

pub fn revision_url(r: BookRevision) -> String {
    format!(
        "{PAGE}?obra={}&contrato={}&medicao={}&versao={}",
        r.target.work, r.target.contract, r.target.measurement, r.version
    )
}

fn file_url(r: BookRevision, id: EntityId, format: BookFormat) -> String {
    format!(
        "{DOWNLOAD}?obra={}&contrato={}&medicao={}&versao={}&pedido={id}&formato={}",
        r.target.work,
        r.target.contract,
        r.target.measurement,
        r.version,
        format.key()
    )
}

fn price(v: Money) -> String {
    format!(
        "R$ {}",
        canteiro_contracts::forms::format_decimal_pt_br(&v.to_string())
    )
}

fn create_form(
    page: &BookPage,
    r: BookRevision,
    key: &str,
    retry: Option<EntityId>,
) -> impl IntoView + use<> {
    let inputs = page.context.as_ref().map(|cx| hidden(cx, &page.csrf, key));
    view! {
        {inputs.map(|hidden|view!{
            <form method="post" action=ACTION class="record-inline-form">
                {hidden}
                <input type="hidden" name="obra" value=r.target.work.to_string()/>
                <input type="hidden" name="contrato" value=r.target.contract.to_string()/>
                <input type="hidden" name="medicao" value=r.target.measurement.to_string()/>
                <input type="hidden" name="versao" value=r.version.to_string()/>
                {retry.map(|id|view!{<input type="hidden" name="retry_of" value=id.to_string()/>})}
                <button type="submit" class=if retry.is_some() {"secondary-button"} else {"primary-button"}>
                    {if retry.is_some() {"Tentar novamente"} else {"Solicitar PDF e planilha"}}
                </button>
            </form>
        })}
    }
}

pub fn page(data: &BookPage, error: Option<&str>, keys: &[String]) -> String {
    let feedback = error.map(str::to_owned);
    let dashboard=data.preview.as_ref().zip(data.revision).map(|(preview,r)| {
        let matching=data.jobs.iter().find(|j|j.payment==preview.payment);
        let booking=matching.filter(|j|j.stage==BookStage::Failed).map(|j|j.id);
        let jobs=data.jobs.iter().enumerate().map(|(n,job)| {
            let retry=(booking==Some(job.id)).then_some(job.id);
            let tag=if n==0 {"Pedido mais recente".into()} else {format!("Pedido anterior {}",n+1)};
            let queued=matches!(job.stage,BookStage::Processing | BookStage::Queued);
            let busy=queued.then(||view!{<a class="secondary-button" href=revision_url(r)>"Atualizar andamento"</a>});
            view! {
                <article class="record-summary">
                    <h3>{tag}</h3>
                    <p class="record-status">{job.stage.label()}</p>
                    <p>{format!("Solicitado em {}",display_instant(&job.requested_at))}</p>
                    <p>{job.payment.label()}</p>
                    {(job.attempt>0).then(||view!{<p>{format!("Tentativa {}",job.attempt)}</p>})}
                    {job.reason.as_ref().map(|msg|view!{<p>{msg.clone()}</p>})}
                    {busy}
                    {(job.stage==BookStage::Ready).then(||view!{
                        <div class="record-actions">
                            <a class="secondary-button" href=file_url(r,job.id,BookFormat::Pdf) download>"Baixar caderno em PDF"</a>
                            <a class="secondary-button" href=file_url(r,job.id,BookFormat::Xlsx) download>"Baixar planilha XLSX"</a>
                        </div>
                    })}
                    {retry.zip(keys.get(n+1)).map(|(id,key)|create_form(data,r,key,Some(id)))}
                </article>
            }
        }).collect_view();
        view! {
            <section class="foundation-card">
                <h2>{format!("Medição {} · revisão definitiva {}",preview.sequence,r.version)}</h2>
                <p>{preview.work_label.clone()}</p>
                <p>{preview.contract_label.clone()}</p>
                <p>{format!("{} a {} · {}",display_date(preview.starts_on),display_date(preview.ends_on),preview.purpose)}</p>
                <dl aria-label="Totais do caderno">
                    <dt>"Base do período após glosas"</dt><dd>{price(preview.base)}</dd>
                    <dt>"Reajuste"</dt><dd>{price(preview.adjustment)}</dd>
                    <dt>"Bruto do período"</dt><dd>{price(preview.period)}</dd>
                    <dt>"Acumulado bruto"</dt><dd>{price(preview.accumulated)}</dd>
                    <dt>"Saldo base"</dt><dd>{price(preview.remaining)}</dd>
                </dl>
                <p class="record-status">{preview.payment.label()}</p>
                <p>{format!("{} grupos · {} linhas de cálculo · {} fotografias",preview.group_count,preview.line_count,preview.photo_count)}</p>
            </section>
            <section class="foundation-card">
                <h2>"Gerar arquivos desta revisão"</h2>
                <p>"O PDF e a planilha usam os mesmos valores. O PDF inclui as fotografias vinculadas. A versão e a situação financeira do corte ficam registradas no arquivo."</p>
                {matching.is_none().then(||keys.first().map(|key|create_form(data,r,key,None)))}
                {matching.is_some().then(||view!{<p>"Já há um pedido para esta revisão e situação da parcela. Confira os arquivos ou o andamento abaixo."</p>})}
            </section>
            <section aria-live="polite">
                <h2>"Andamento dos pedidos"</h2>
                {data.jobs.is_empty().then(||view!{<p>"Nenhuma geração solicitada."</p>})}
                <div class="record-cards">{jobs}</div>
            </section>
        }
    });
    shell(
        "Caderno de medição",
        view! {
            <header class="record-heading">
                <h1>"Caderno de medição"</h1>
                <p>{data.organization.clone()}</p>
                <p>"Consulte, gere e baixe o caderno de uma revisão definitiva, sem alterar a medição."</p>
                <a class="secondary-button" href="/privado/medicoes">"Voltar às medições"</a>
            </header>
            {feedback.map(|message|view!{<p role="alert" class="record-notice">{message}</p>})}
            {(data.revision.is_some() && data.preview.is_none()).then(||view!{
                <p>"Esta revisão ainda não tem cálculo definitivo. Abra uma versão definitiva para gerar o caderno."</p>
            })}
            {data.revision.is_none().then(||view!{<p>"Escolha uma revisão definitiva na capa da medição ou na página de cálculo definitivo."</p>})}
            {dashboard}
        },
    )
}
