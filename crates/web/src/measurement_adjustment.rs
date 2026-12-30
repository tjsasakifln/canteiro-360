//! Formulários de reajuste operáveis sem WebAssembly.
use crate::{
    measurement_records::{measurement_url, scope_url},
    projects::{display_date, hidden, shell, text_field, textarea_content},
};
use canteiro_contracts::{forms::format_decimal_pt_br, measurement_adjustment::*};
use canteiro_domain::{
    CivilDate,
    contracts::AdjustmentMode,
    decimal::Money,
    measurement_adjustment::{AdjustmentCalculation, AdjustmentStatus, IndexQuality, Observation},
};
use leptos::prelude::*;
use std::collections::BTreeMap;

pub const PATH: &str = "/privado/reajustes-medicao";
pub const ACTION: &str = "/privado/reajustes-medicao/acao";
type Fields = BTreeMap<String, String>;

pub fn url(q: AdjustmentQuery) -> String {
    let mut link = format!("{PATH}?obra={}&contrato={}", q.obra, q.contrato);
    if let Some(id) = q.medicao {
        link.push_str(&format!("&medicao={id}"));
    }
    if let Some(v) = q.versao {
        link.push_str(&format!("&versao={v}"));
    }
    link
}

fn money(n: Money) -> String {
    format!("R$ {}", format_decimal_pt_br(&n.to_string()))
}
fn month(day: CivilDate) -> String {
    let y = day.to_string();
    format!("{}/{}", &y[5..7], &y[..4])
}
fn quality(q: IndexQuality) -> &'static str {
    match q {
        IndexQuality::Published => "Publicado",
        IndexQuality::Provisional => "Provisório",
    }
}
fn observation(o: Option<&Observation>, expected: CivilDate) -> String {
    o.map_or_else(
        || format!("{} · índice faltante", month(expected)),
        |o| {
            format!(
                "{} · {} · {} · revisão {}",
                month(o.value.competence),
                format_decimal_pt_br(&o.value.value.to_string()),
                quality(o.value.quality),
                o.revision
            )
        },
    )
}

struct Build<'a> {
    model: &'a AdjustmentPage,
    fields: &'a Fields,
    keys: &'a [String; 6],
}

impl Build<'_> {
    fn value(&self, action: &str, key: &str) -> String {
        if self.fields.get("action").is_some_and(|a| a == action)
            && self.fields.get("revisao").and_then(|r| r.parse().ok()) == Some(self.model.revision)
        {
            self.fields.get(key).cloned().unwrap_or_default()
        } else {
            String::new()
        }
    }
    fn base(&self, action: &str, position: usize) -> impl IntoView + use<> {
        let p = self.model;
        view! {
            {hidden(&p.context,&p.csrf,&self.keys[position])}
            <input type="hidden" name="action" value=action.to_owned()/>
            <input type="hidden" name="obra" value=p.query.obra.to_string()/>
            <input type="hidden" name="contrato" value=p.query.contrato.to_string()/>
            <input type="hidden" name="medicao" value=p.query.medicao.map(|m|m.to_string()).unwrap_or_default()/>
            <input type="hidden" name="versao" value=p.query.versao.map(|v|v.to_string()).unwrap_or_default()/>
            <input type="hidden" name="revisao" value=p.revision.to_string()/>
        }
    }
    fn why(&self, action: &str) -> impl IntoView + use<> {
        text_field(
            "Motivo do registro",
            "motivo",
            self.value(action, "motivo"),
            "text",
            true,
            500,
        )
    }
    fn document(&self, action: &str) -> impl IntoView + use<> {
        let active = self.value(action, "documento");
        let documents = self
            .model
            .documents
            .iter()
            .map(|d| {
                let id = format!("{}:{}", d.reference.id, d.reference.version);
                let selected = id == active;
                view! {<option selected=selected value=id>{d.label.clone()}</option>}
            })
            .collect_view();
        view! {
            <label class="record-field"><span>"Comprovante em PDF da obra ou do contrato"</span>
                <select required name="documento"><option value="">"Selecione documento e revisão"</option>{documents}</select>
            </label>
            {self.model.documents.is_empty().then(||view!{<p>"Vincule primeiro o comprovante na área "<a href="/documentos">"Documentos"</a>"."</p>})}
        }
    }
    fn sources(&self) -> impl IntoView + use<> {
        let active = self.value("index", "serie");
        let sources = self
            .model
            .sources
            .iter()
            .map(|series| {
                view! {
                    <option selected=*series==active value=series.clone()>{series.clone()}</option>
                }
            })
            .collect_view();
        view! {<label class="record-field"><span>"Série contratual"</span>
        <select required name="serie"><option value="">"Selecione a série"</option>{sources}</select></label>}
    }
    fn series(&self) -> impl IntoView + use<> {
        let active = self.value("series", "servico");
        let services=self.model.services.iter().map(|s|view!{
            <option selected=s.id==active value=s.id.clone()>{format!("{} · série {}",s.label,s.source)}</option>
        }).collect_view();
        view! {
            <details class="foundation-card">
                <summary>"Vincular série específica a um serviço"</summary>
                <p>"O serviço usa a série indicada na cláusula até que uma série específica seja vinculada. Após a primeira capa financeira a configuração fica congelada."</p>
                <form method="post" action=ACTION class="record-form" aria-label="Vincular série a um serviço">
                    {self.base("series",0)}
                    <label class="record-field"><span>"Serviço contratado"</span>
                        <select required name="servico"><option value="">"Selecione"</option>{services}</select></label>
                    {text_field("Série prevista no documento assinado","serie",self.value("series","serie"),"text",true,180)}
                    {self.document("series")}{self.why("series")}
                    <button type="submit" class="secondary-button">"Vincular série do serviço"</button>
                </form>
            </details>
        }
    }
    fn index(&self) -> impl IntoView + use<> {
        let q = self.value("index", "qualidade");
        view! {
            <details class="foundation-card">
                <summary>"Registrar índice de uma competência"</summary>
                <p>"O mês de execução não troca o índice do aniversário. Registre somente a série e o mês indicados na memória. A retificação conserva o valor anterior e serve para apurar diferenças em Correções."</p>
                <form method="post" action=ACTION class="record-form" aria-label="Registrar índice">
                    {self.base("index",1)}{self.sources()}
                    {text_field("Competência do índice","competencia",self.value("index","competencia"),"month",true,7)}
                    {text_field("Índice positivo, com até dez casas decimais","indice",self.value("index","indice"),"text",true,48)}
                    <label class="record-field"><span>"Situação da publicação"</span><select required name="qualidade">
                        <option value="">"Selecione"</option>
                        <option selected=q=="published" value="published">"Publicado"</option>
                        <option selected=q=="provisional" value="provisional">"Provisório"</option>
                        <option selected=q=="revised" value="revised">"Retificação de valor já publicado"</option>
                    </select></label>
                    {text_field("Data da fonte","publicado_em",self.value("index","publicado_em"),"date",true,10)}
                    {self.document("index")}{self.why("index")}
                    <button type="submit" class="secondary-button">"Registrar índice"</button>
                </form>
            </details>
        }
    }
    fn allocations(&self, c: &AdjustmentCalculation) -> impl IntoView + use<> {
        let active = self.value("alloc", "linha");
        let lines = c
            .awaiting_allocations
            .iter()
            .map(|b| (b.id.as_str(), b.label.as_str()))
            .chain(
                c.lines
                    .iter()
                    .flat_map(|row| row.basis.iter())
                    .filter(|p| p.performed_on.is_some())
                    .map(|p| (p.id.as_str(), p.label.as_str())),
            )
            .collect::<BTreeMap<_, _>>();
        let options=lines.iter().map(|(id,label)|view!{<option selected=**id==active value=(*id).to_owned()>{(*label).to_owned()}</option>}).collect_view();
        (!lines.is_empty()).then(||view!{
            <details class="foundation-card">
                <summary>"Comprovar execução antes e depois do aniversário"</summary>
                <p>"Informe o valor da execução por data e um documento que o comprove. A soma deve bater com a posição técnica do item. Não dividimos pelos dias."</p>
                <form method="post" action=ACTION class="record-form" aria-label="Comprovar repartição entre ciclos">
                    {self.base("alloc",2)}
                    <label class="record-field"><span>"Item a repartir"</span>
                        <select required name="linha"><option value="">"Selecione a linha"</option>{options}</select></label>
                    <label class="record-field"><span>"Data e valor por linha, por exemplo 2026-01-02=1500,00"</span>
                        <textarea name="partes" maxlength="16000" required>{textarea_content(&self.value("alloc","partes"))}</textarea></label>
                    {self.document("alloc")}{self.why("alloc")}
                    <button type="submit" class="secondary-button">"Registrar repartição comprovada"</button>
                </form>
            </details>
        })
    }
    fn propose(&self) -> impl IntoView + use<> {
        view! {
            <details class="foundation-card">
                <summary>"Propor cálculo provisório ou valor informado"</summary>
                <p>"Para propor o cálculo provisório registrado, deixe o valor informado vazio. Quando houver outro valor documentado, informe-o e anexe a memória. A proposta não libera cobrança."</p>
                <form method="post" action=ACTION class="record-form" aria-label="Propor reajuste provisório ou informado">
                    {self.base("propose",3)}
                    {text_field("Valor informado, se diferente do cálculo provisório","manual",self.value("propose","manual"),"text",false,48)}
                    {self.document("propose")}{self.why("propose")}
                    <button type="submit" class="secondary-button">"Propor reajuste"</button>
                </form>
            </details>
        }
    }
    fn proposal(&self, p: &AdjustmentProposalView) -> impl IntoView + use<> {
        let form = self.model.may_approve && self.model.draft && p.still_current && !p.approved;
        view! {
            <section class="foundation-card">
                <h2>"Proposta de reajuste"</h2>
                <p>{format!("Revisão {} · {} · {}",p.revision,if p.manual{"Valor informado"}else{"Cálculo provisório"},money(p.amount))}</p>
                <p>{p.reason.clone()}</p>
                <p>{if p.approved{"Aprovada para o cálculo desta revisão, sem autorização de pagamento."}
                    else if p.still_current{"Pendente de aprovação por outra pessoa com alçada."}
                    else{"A memória mudou. Registre nova proposta com a revisão correta."}}</p>
                {form.then(||view!{
                    <form method="post" action=ACTION class="record-form" aria-label="Aprovar proposta de reajuste">
                        {self.base("approve",4)}
                        <input type="hidden" name="proposta" value=p.revision.to_string()/>
                        {self.why("approve")}
                        <button type="submit" class="primary-button">"Autorizar valor para o cálculo"</button>
                    </form>
                })}
            </section>
        }
    }
    fn complement(&self, c: &AdjustmentComplementView) -> impl IntoView + use<> {
        view! {
            <section class="foundation-card">
                <h2>"Complemento da mesma competência"</h2>
                <dl>
                    <dt>"Já reconhecido"</dt><dd>{money(c.recognized)}</dd>
                    <dt>"Com índice definitivo"</dt><dd>{money(c.definitive)}</dd>
                    <dt>"Somente a diferença"</dt><dd>{money(c.difference)}</dd>
                </dl>
                {c.recorded_revision.map(|r|view!{<p>{format!("Diferença preservada na revisão {r}. Nenhum pagamento foi registrado. ")}<a href="/privado/correcoes">"Enviar a diferença para decisão"</a></p>})}
                {(self.model.may_approve && c.recorded_revision.is_none()).then(||view!{
                    <form method="post" action=ACTION class="record-form" aria-label="Registrar diferença complementar">
                        {self.base("complement",5)}{self.document("complement")}{self.why("complement")}
                        <button type="submit" class="secondary-button">"Registrar somente a diferença"</button>
                    </form>
                })}
            </section>
        }
    }
}

fn memory(calc: &AdjustmentCalculation) -> impl IntoView + use<> {
    let rows=calc.lines.iter().map(|r|{
        let portions=r.basis.iter().map(|p|{
            let executed=p.performed_on.map(|d|format!(" · executado em {}",display_date(d))).unwrap_or_default();
            view! { <li>{format!("{} · {}{executed}",p.label,money(p.base))}</li> }
        }).collect_view();
        let current=r.index_current_on.map(|m|observation(r.index_current.as_ref(),m));
        view!{
            <article class="record-summary">
                <h3>{r.terms.source.clone()}</h3>
                <p>{r.cycle_starts_on.map(|d|format!("Ciclo iniciado em {}",display_date(d)))
                    .unwrap_or_else(||"Ainda não atingiu o primeiro aniversário".to_owned())}</p>
                <dl>
                    <dt>"Base executada no período"</dt><dd>{money(r.base)}</dd>
                    {current.map(|c|view!{
                        <dt>"Índice-base"</dt><dd>{observation(r.index_base.as_ref(),r.index_base_on)}</dd>
                        <dt>"Índice do aniversário"</dt><dd>{c}</dd>
                    })}
                    {r.factor.map(|f|view!{<dt>"Fator"</dt><dd>{format_decimal_pt_br(&f.to_string())}</dd>})}
                    <dt>"Reajuste"</dt><dd>{r.amount.map_or_else(||"Pendente".to_owned(),money)}</dd>
                </dl>
                {r.decrease_ignored.then(||view!{<p>"A série caiu. A cláusula não prevê reajuste negativo."</p>})}
                <details><summary>"Itens da base"</summary><ul>{portions}</ul></details>
            </article>
        }
    }).collect_view();
    let missing = calc
        .awaiting_allocations
        .iter()
        .map(|b| view! {<li>{format!("{} · {}",b.label,money(b.base))}</li>})
        .collect_view();
    view! {
        <section class="foundation-card" id="memoria">
            <h2>"Memória do reajuste"</h2>
            <p class="record-status">{calc.status.label()}</p>
            {if calc.status==AdjustmentStatus::Pending { format!("Trechos calculáveis até agora: {}. O total depende das pendências.",money(calc.amount)) }
                else {format!("Valor do reajuste {}",money(calc.amount))}}
            {(!calc.awaiting_allocations.is_empty()).then(||view!{
                <p>"Falta comprovar a execução por data para"</p><ul>{missing}</ul>
            })}
            {rows}
        </section>
    }
}

pub fn native_page(
    model: &AdjustmentPage,
    fields: &Fields,
    notice: Option<&str>,
    keys: &[String; 6],
) -> String {
    let b = Build {
        model,
        fields,
        keys,
    };
    let title = "Reajuste da medição";
    let back = model.query.medicao.map_or_else(
        || scope_url(model.query.scope()),
        |m| measurement_url(model.query.scope(), m, model.query.versao),
    );
    let stale = notice.is_some()
        && fields.get("revisao").and_then(|r| r.parse().ok()) != Some(model.revision);
    let rescued = fields
        .iter()
        .filter(|(key, value)| {
            !value.is_empty()
                && matches!(
                    key.as_str(),
                    "serie"
                        | "competencia"
                        | "indice"
                        | "publicado_em"
                        | "partes"
                        | "manual"
                        | "motivo"
                )
        })
        .map(|(_, value)| view! {<li class="record-prewrap">{value.clone()}</li>})
        .collect_view();
    let recent = model
        .observations
        .iter()
        .map(|o| {
            view! {
                <li>{format!("{} · {}",o.value.source,observation(Some(o),o.value.competence))}</li>
            }
        })
        .collect_view();
    let history = model
        .history
        .iter()
        .map(|row| {
            view! {
                <li>{format!("Revisão {} · {} · {}",row.revision,row.action,row.reason)}</li>
            }
        })
        .collect_view();
    shell(
        title,
        view! {
            <header class="record-heading">
                <p class="eyebrow">{model.organization.clone()}</p><h1>{title}</h1>
                <p>{model.work.clone()}<br/>{model.contract.clone()}</p>
                {model.sequence.map(|n|view!{<p>{format!("Medição {n} · revisão {}",model.query.versao.unwrap_or_default())}</p>})}
                {model.starts_on.zip(model.ends_on).map(|(a,z)|view!{<p>{format!("{} a {}",display_date(a),display_date(z))}</p>})}
                <a href=back class="secondary-button">"Voltar à medição"</a>
            </header>
            {notice.map(|n|view!{<p class="record-notice" role="alert">{n.to_owned()}</p>})}
            {stale.then(||view!{
                <details><summary>"Dados que você informou, para copiar e conferir"</summary><ul>{rescued}</ul></details>
            })}
            {model.terms.as_ref().zip(model.mode).map(|(t,mode)|view!{
                <section class="foundation-card">
                    <h2>{match mode {AdjustmentMode::PerWork=>"Reajuste por obra",AdjustmentMode::PerService=>"Reajuste por serviço"}}</h2>
                    <dl>
                        <dt>"Série da cláusula"</dt><dd>{t.source.clone()}</dd>
                        <dt>"Data-base do índice inicial"</dt><dd>{display_date(t.price_base_on)}</dd>
                        <dt>"Referência para os aniversários"</dt><dd>{display_date(t.reference_on)}</dd>
                        <dt>"Periodicidade"</dt><dd>{format!("{} meses",t.interval_months)}</dd>
                    </dl>
                    {model.frozen.then(||view!{<p>"Os parâmetros estão congelados desde a primeira capa financeira."</p>})}
                </section>
            })}
            {model.mode.is_none().then(||view!{
                <section class="foundation-card"><h2>"Contrato sem reajuste"</h2>
                    <p>"O instrumento formalizado não prevê reajuste para esta medição."</p></section>
            })}
            {(model.mode.is_some() && model.may_manage && !model.frozen && model.mode==Some(AdjustmentMode::PerService)).then(||b.series())}
            {(model.mode.is_some() && model.may_manage).then(||b.index())}
            {model.calculation.as_ref().map(memory)}
            {(model.mode.is_some() && model.draft && !model.technically_checked).then(||view!{
                <p>"Conclua a conferência técnica para usar a base apurada após as glosas. Qualquer cálculo mostrado antes disso é apenas uma prévia."</p>
            })}
            {(model.may_manage && model.draft && model.technically_checked && model.mode.is_some()).then(||{
                model.calculation.as_ref().map(|c|view!{
                    {b.allocations(c)}
                    {(!c.lines.is_empty() && c.awaiting_allocations.is_empty() && c.lines.iter().any(|r|r.cycle_starts_on.is_some())).then(||b.propose())}
                })
            })}
            {model.proposal.as_ref().map(|p|b.proposal(p))}
            {model.complement.as_ref().map(|c|b.complement(c))}
            {(!model.observations.is_empty()).then(||view!{<details class="foundation-card"><summary>"Publicações recentes por série"</summary><ul>{recent}</ul></details>})}
            {(!model.history.is_empty()).then(||view!{<details class="foundation-card"><summary>"Histórico de reajustes"</summary><ol>{history}</ol></details>})}
        },
    )
}
