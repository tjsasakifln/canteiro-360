//! Linha do tempo e formulários nativos para ordens com revisão identificada.
use crate::projects::{
    area, context_changed, display_date, display_instant, hidden, shell, text_field,
};
use canteiro_contracts::{
    execution_pause::{PauseChoiceDocument, PauseDetail, PauseEntry, PausePage},
    forms::format_decimal_pt_br,
    reliability::ReliabilityScope,
};
use canteiro_domain::{
    CivilDate, EntityId,
    execution_pause::{AdjustedSchedule, PauseEvidence, PauseProjection},
};
use leptos::prelude::*;
use std::collections::BTreeMap;

const HUB: &str = "/privado/paralisacoes";
const ACTION: &str = "/privado/paralisacoes/acao";
type Fields = BTreeMap<String, String>;

fn value(draft: &Fields, key: &str, fallback: &str) -> String {
    draft
        .get(key)
        .cloned()
        .unwrap_or_else(|| fallback.to_owned())
}

fn pick(
    name: &str,
    label: &str,
    selected: &str,
    required: bool,
    options: Vec<(String, String)>,
) -> AnyView {
    let name = name.to_owned();
    let label = label.to_owned();
    let choices = options
        .into_iter()
        .map(|(key, label)| {
            let active = key == selected;
            view! { <option value=key selected=active>{label}</option> }
        })
        .collect_view();
    view!{
        <label class="record-field"><span>{label}</span>
            <select name=name required=required><option value="">"Selecione"</option>{choices}</select>
        </label>
    }.into_any()
}
fn doc_opts(items: &[PauseChoiceDocument], scope: Option<EntityId>) -> Vec<(String, String)> {
    items
        .iter()
        .filter(|d| scope.is_none_or(|s| s == d.scope))
        .map(|d| {
            let v = &d.evidence;
            let chronology = v
                .captured_on
                .map(|on| format!(" · {}", display_date(on)))
                .unwrap_or_default();
            (
                format!("{}:{}", v.document, v.version),
                format!("{} · v{}{}", v.label, v.version, chronology),
            )
        })
        .collect()
}
fn doc_pick(
    name: &str,
    label: &str,
    draft: &Fields,
    documents: &[PauseChoiceDocument],
    scope: EntityId,
) -> AnyView {
    pick(
        name,
        label,
        &value(draft, name, ""),
        true,
        doc_opts(documents, Some(scope)),
    )
}
fn photo_picks(
    detail: &PauseDetail,
    scope: Option<EntityId>,
    draft: &Fields,
    required: bool,
) -> AnyView {
    let options = doc_opts(&detail.photos, scope);
    let first = pick(
        "photo_1",
        "Foto do Diário confirmado",
        &value(draft, "photo_1", ""),
        required,
        options.clone(),
    );
    view! {
        {first}
        <details><summary>"Mais fotos do Diário confirmado"</summary>
        {(2..=12).map(|index| {
            let id = format!("photo_{index}");
            pick(&id,&format!("Foto adicional {index}"),&value(draft,&id,""),false,options.clone())
        }).collect_view()}</details>
    }
    .into_any()
}
fn date_input(label: &str, name: &str, draft: &Fields, default: &str, required: bool) -> AnyView {
    text_field(
        label,
        name,
        value(draft, name, default),
        "date",
        required,
        24,
    )
    .into_any()
}
fn names(detail: &PauseDetail) -> Vec<(String, String)> {
    detail
        .members
        .iter()
        .map(|x| (x.id.to_string(), x.label.clone()))
        .collect()
}

fn projection(label: String, p: PauseProjection) -> AnyView {
    view!{
        <section class="record-summary">
            <h3>{label}</h3>
            <p class="record-status">{if p.paused_on_reference {"Paralisado nesta data"} else {"Sem pausa vigente nesta data"}}</p>
            <dl class="record-facts">
                <dt>"Término original da ordem"</dt><dd>{display_date(p.original_end)}</dd>
                <dt>"Término formal"</dt><dd>{display_date(p.formal_end)}</dd>
                <dt>"Término projetado"</dt><dd>{display_date(p.projected_end)}</dd>
                <dt>"Fim da vigência do contrato"</dt><dd>{display_date(p.valid_to)}</dd>
                <dt>"Dias de pausa encerrados"</dt><dd>{p.closed_days}</dd>
                <dt>"Dias transcorridos em pausa aberta"</dt><dd>{p.elapsed_open_days}</dd>
                <dt>"Dias de ajuste aplicados"</dt><dd>{p.formally_applied_days}</dd>
            </dl>
            {(!p.within_validity).then(|| view!{
                <p role="alert">"A projeção ultrapassa a vigência. O novo término não pode ser consolidado nem servir à retomada sem aditivo."</p>
            })}
        </section>
    }.into_any()
}

struct FormPage<'a> {
    detail: &'a PauseDetail,
    ctx: &'a ReliabilityScope,
    csrf: &'a str,
    today: CivilDate,
    draft: &'a Fields,
    keys: &'a [String],
}
impl FormPage<'_> {
    fn draft_for(&self, action: &str, prior: Option<EntityId>) -> Fields {
        let matched = self.draft.get("action").is_some_and(|a| a == action)
            && prior.is_none_or(|id| {
                self.draft
                    .get("pause")
                    .is_some_and(|s| s == &id.to_string())
            });
        if matched {
            self.draft.clone()
        } else {
            Fields::new()
        }
    }
    fn fields(
        &self,
        action: &str,
        prior: Option<&PauseEntry>,
        draft: &Fields,
        index: usize,
    ) -> AnyView {
        let key = value(
            draft,
            "operation_key",
            self.keys.get(index).map_or("", String::as_str),
        );
        let action = action.to_owned();
        let contract = self.detail.contract_id.to_string();
        let contract_version = value(
            draft,
            "contract_version",
            &self.detail.contract_version.to_string(),
        );
        let core = hidden(self.ctx, self.csrf, &key);
        let prior = prior.map(|entry| {
            let id = entry.record.id.to_string();
            let expected=value(draft,"expected",&entry.version.to_string());
            view!{<input type="hidden" name="pause" value=id/><input type="hidden" name="expected" value=expected/>}
        });
        view! {
            {core}
            <input type="hidden" name="contract" value=contract/>
            <input type="hidden" name="contract_version" value=contract_version/>
            <input type="hidden" name="action" value=action/>
            {prior}
        }
        .into_any()
    }
    fn orders(&self, action: &str, entry: Option<&PauseEntry>, index: usize) -> AnyView {
        let d = self.detail;
        let stopping = entry.is_none();
        let draft = self.draft_for(action, entry.map(|e| e.record.id));
        let hidden = self.fields(action, entry, &draft, index);
        let date_label = if stopping {
            "Início da paralisação"
        } else {
            "Data de reinício"
        };
        let date = date_input(date_label, "on", &draft, &self.today.to_string(), true);
        let responsible = pick(
            "responsible",
            "Responsável pela frente ou pelo contrato",
            &value(&draft, "responsible", ""),
            true,
            names(d),
        );
        let order = doc_pick(
            "instrument",
            if stopping {
                "PDF da ordem de paralisação"
            } else {
                "PDF da ordem de reinício"
            },
            &draft,
            &d.documents,
            d.contract_id,
        );
        let communication = doc_pick(
            "communication",
            "PDF do comprovante de comunicação às partes",
            &draft,
            &d.documents,
            d.contract_id,
        );
        let work = stopping.then(|| {
            let mut opts: Vec<_> = d
                .works
                .iter()
                .map(|w| (w.id.to_string(), w.title.clone()))
                .collect();
            if d.can_order_all {
                opts.insert(0, ("whole".into(), "Contrato inteiro".into()));
            }
            pick(
                "work",
                "Escopo da paralisação",
                &value(&draft, "work", ""),
                true,
                opts,
            )
        });
        let pause_details = stopping.then(|| {
            let estimated = date_input(
                "Previsão de reinício (se conhecida)",
                "estimated",
                &draft,
                "",
                false,
            );
            let percent = text_field(
                "Percentual físico já executado, de 0 a 100",
                "physical_percent",
                value(&draft, "physical_percent", ""),
                "text",
                true,
                24,
            );
            view! {{estimated}{percent}}
        });
        let reason = text_field(
            if stopping {
                "Causa da paralisação"
            } else {
                "Justificativa da retomada"
            },
            "reason",
            value(&draft, "reason", ""),
            "text",
            true,
            500,
        );
        let photos = photo_picks(d, entry.and_then(|e| e.record.work), &draft, stopping);
        let title = if stopping {
            "Registrar ordem de paralisação"
        } else {
            "Registrar ordem de reinício"
        };
        let guide = if stopping {
            "Escolha a frente ou o contrato inteiro. A data da foto histórica deve ser igual ou anterior à ordem."
        } else {
            "O reinício tem ordem própria. A data final ampliada continua sendo apenas uma projeção até o ajuste aprovado e aplicado."
        };
        view!{
            <details open=!draft.is_empty()>
                <summary>{title}</summary>
                <form class="record-form" method="post" action=ACTION>
                    {hidden}
                    <p>{guide}</p>{work}{date}{pause_details}{responsible}{reason}{order}{communication}{photos}
                    <button type="submit" class="primary-button">{title}</button>
                </form>
            </details>
        }.into_any()
    }
    fn adjustment(&self, action: &str, entry: &PauseEntry, index: usize) -> AnyView {
        let d = self.detail;
        let draft = self.draft_for(action, Some(entry.record.id));
        let hidden = self.fields(action, Some(entry), &draft, index);
        let title = match action {
            "propose" => "Preparar ajuste de prazo",
            "approve" => "Aprovar ajuste",
            _ => "Aplicar ajuste aprovado",
        };
        let instrument = (action == "propose").then(|| {
            doc_pick(
                "instrument",
                "PDF do instrumento de ajuste",
                &draft,
                &d.documents,
                d.contract_id,
            )
        });
        let schedule = (action == "propose").then(|| {
            if let Some(work) = entry.record.work {
                doc_pick(
                    "work_schedule",
                    "Cronograma atualizado da frente em PDF",
                    &draft,
                    &d.documents,
                    work,
                )
            } else {
                pick(
                    "schedule_version",
                    "Revisão aprovada do cronograma atualizado",
                    &value(&draft, "schedule_version", ""),
                    true,
                    d.schedules
                        .iter()
                        .map(|s| {
                            (
                                s.version.to_string(),
                                format!("v{} · até {}", s.version, display_date(s.ends_on)),
                            )
                        })
                        .collect(),
                )
            }
        });
        let why = (action != "apply").then(|| {
            text_field(
                "Justificativa",
                "reason",
                value(&draft, "reason", ""),
                "text",
                true,
                500,
            )
        });
        view!{
            <details open=!draft.is_empty()>
                <summary>{title}</summary>
                <form class="record-form" method="post" action=ACTION>
                    {hidden}
                    <p>"A aplicação muda somente o prazo de execução do escopo indicado. Vigência, preço e saldos permanecem intactos."</p>
                    {instrument}{schedule}{why}
                    <button type="submit" class="primary-button">{title}</button>
                </form>
            </details>
        }.into_any()
    }
    fn fact(&self) -> AnyView {
        let draft = self.draft_for("record_irregular", None);
        let hidden = self.fields("record_irregular", None, &draft, 1);
        let selector = pick(
            "work",
            "Frente onde ocorreu o fato",
            &value(&draft, "work", ""),
            true,
            self.detail
                .works
                .iter()
                .filter(|w| w.can_record)
                .map(|w| (w.id.to_string(), w.title.clone()))
                .collect(),
        );
        let when = date_input("Data do fato", "on", &draft, &self.today.to_string(), true);
        let description = area(
            "O que aconteceu",
            "description",
            value(&draft, "description", ""),
            true,
            1500,
        );
        view!{
            <details open=!draft.is_empty() class="record-summary"><summary>"Registrar execução irregular durante a pausa"</summary>
                <form class="record-form" method="post" action=ACTION>
                    {hidden}
                    <p>"Registre apenas o fato ocorrido. Este registro não autoriza a frente, libera medição ou permite cobrança."</p>
                    {selector}{when}{description}
                    <button type="submit" class="primary-button">"Registrar ocorrência factual"</button>
                </form>
            </details>
        }.into_any()
    }
}

fn evidence(proof: &PauseEvidence) -> String {
    let date = proof
        .captured_on
        .map(|d| format!(" · {}", display_date(d)))
        .unwrap_or_default();
    format!("{} · versão {}{}", proof.label, proof.version, date)
}
fn scope_name(detail: &PauseDetail, id: Option<EntityId>) -> String {
    id.and_then(|work| {
        detail
            .works
            .iter()
            .find(|w| w.id == work)
            .map(|w| w.title.clone())
    })
    .unwrap_or_else(|| "Contrato inteiro".into())
}
fn summary(detail: &PauseDetail, entry: &PauseEntry) -> AnyView {
    let record = &entry.record;
    let stop = format!(
        "{} · {}",
        scope_name(detail, record.work),
        display_date(record.pause.on)
    );
    let stage = match entry.action.as_str() {
        "pause" => "Ordem de paralisação",
        "resume" => "Ordem de reinício",
        "propose" => "Ajuste em preparação",
        "approve" => "Ajuste aprovado",
        "apply" => "Ajuste aplicado",
        _ => "Registro de execução",
    };
    let updated = display_instant(&entry.recorded_at);
    let photos = record
        .pause
        .photos
        .iter()
        .map(|p| view! {<li>{evidence(p)}</li>})
        .collect_view();
    let restart = record.resume.as_ref().map(|r| {
        let photos = r
            .photos
            .iter()
            .map(|p| view! {<li>{evidence(p)}</li>})
            .collect_view();
        view! {
            <h4>"Reinício "</h4>
            <p>{display_date(r.on)}" · "{r.reason.clone()}</p>
            <dl class="record-facts">
                <dt>"Ordem"</dt><dd>{evidence(&r.instrument)}</dd>
                <dt>"Comunicação às partes"</dt><dd>{evidence(&r.communication)}</dd>
            </dl>
            <ul>{photos}</ul>
        }
    });
    let adjust=record.adjustment.as_ref().map(|a| {
        let memo=&a.memory;
        let schedule=match &a.schedule {
            AdjustedSchedule::ContractVersion { version } => format!("Cronograma aprovado v{version}"),
            AdjustedSchedule::WorkInstrument { document } => evidence(document),
        };
        let dates=format!("{} para {}, mais {} dia(s).",
            display_date(memo.before),display_date(memo.after),memo.additional_days);
        view!{
            <h4>"Memória do ajuste"</h4>
            <p>{dates}" Vigência preservada até "{display_date(memo.valid_to)}"."</p>
            <dl class="record-facts">
                <dt>"Instrumento"</dt><dd>{evidence(&a.instrument)}</dd>
                <dt>"Cronograma"</dt><dd>{schedule}</dd>
                <dt>"Justificativa"</dt><dd>{a.reason.clone()}</dd>
                {a.approval_reason.clone().map(|why|view!{<dt>"Motivo da aprovação"</dt><dd>{why}</dd>})}
            </dl>
        }
    });
    view!{
        <h3>{stop}</h3>
        <p class="record-status">{stage}" · versão "{entry.version}</p>
        <p>"Registrada em "{updated}</p>
        <dl class="record-facts">
            <dt>"Causa da paralisação"</dt><dd>{record.pause.reason.clone()}</dd>
            <dt>"Percentual físico"</dt><dd>{format_decimal_pt_br(&record.pause.physical_percent.to_string())}"%"</dd>
            <dt>"Ordem de paralisação"</dt><dd>{evidence(&record.pause.instrument)}</dd>
            <dt>"Comunicação às partes"</dt><dd>{evidence(&record.pause.communication)}</dd>
            {record.pause.estimated_restart.map(|day|view!{<dt>"Previsão de reinício"</dt><dd>{display_date(day)}</dd>})}
        </dl>
        <ul>{photos}</ul>
        {restart}{adjust}
    }.into_any()
}

fn detail(
    page: &PausePage,
    data: &PauseDetail,
    ctx: &ReliabilityScope,
    draft: &Fields,
    keys: &[String],
) -> AnyView {
    let ui = FormPage {
        detail: data,
        ctx,
        csrf: &page.csrf,
        today: page.today,
        draft,
        keys,
    };
    let projections = data
        .works
        .iter()
        .map(|w| projection(w.title.clone(), w.projection))
        .collect_view();
    let all = projection("Contrato inteiro".into(), data.contract_projection);
    let create = data.can_order.then(|| ui.orders("pause", None, 0));
    let fact = data.works.iter().any(|w| w.can_record).then(|| ui.fact());
    let history = data.history.iter().map(|row|view!{
        <li><details><summary>{format!("Versão {} · {}",row.version,display_instant(&row.recorded_at))}</summary>
            {summary(data,row)}</details></li>
    }).collect_view();
    let facts=data.facts.iter().map(|f| {
        view!{<li>{display_date(f.on)}" · "{scope_name(data,Some(f.work_id))}" · "{f.description.clone()}</li>}
    }).collect_view();
    let entries = data
        .entries
        .iter()
        .enumerate()
        .map(|(i, row)| {
            let link = format!(
                "{HUB}?contrato={}&ordem={}#historico-ordem",
                data.contract_id, row.record.id
            );
            let id = format!("ordem-{}", row.record.id);
            let resume = (row.record.resume.is_none() && data.can_order)
                .then(|| ui.orders("resume", Some(row), i * 3 + 2));
            let (propose, approve, apply) = if row
                .record
                .restart_on()
                .is_some_and(|r| r <= page.today && r > row.record.pause.on)
            {
                let a = row.record.adjustment.as_ref();
                let pending = a.is_none_or(|a| a.applied_by.is_none());
                let propose =
                    (pending && data.can_edit).then(|| ui.adjustment("propose", row, i * 3 + 2));
                let approve = (pending
                    && data.can_order
                    && a.is_some_and(|a| a.proposed_by != data.viewer && a.approved_by.is_none()))
                .then(|| ui.adjustment("approve", row, i * 3 + 3));
                let apply = (pending
                    && data.can_edit
                    && a.is_some_and(|a| a.approved_by.is_some_and(|u| u != data.viewer)))
                .then(|| ui.adjustment("apply", row, i * 3 + 4));
                (propose, approve, apply)
            } else {
                (None, None, None)
            };
            view! {
                <article class="foundation-card" id=id>
                    {summary(data,row)}
                    <p><a href=link>"Consultar revisões desta ordem"</a></p>
                    {resume}{propose}{approve}{apply}
                </article>
            }
        })
        .collect_view();
    let docs = "/documentos";
    let planning = format!("/privado/planejamento?contract={}", data.contract_id);
    view!{
        <section class="record-heading">
            <h2>{data.title.clone()}</h2>
            <p>"Ordem de início em "{display_date(data.starts_on)}". A pausa não suspende consultas, documentos ou atos administrativos."</p>
            <p><a href=docs>"Abrir documentos"</a>" · "<a href=planning>"Abrir planejamento"</a></p>
        </section>
        <section class="foundation-card"><h2>"Prazos e vigência"</h2>{all}{projections}</section>
        {create.map(|create|view!{<section class="foundation-card"><h2>"Ordem de paralisação"</h2>{create}</section>})}
        {fact}
        {(!data.facts.is_empty()).then(||view!{
            <section class="foundation-card"><h2>"Ocorrências sem liberação financeira"</h2><ul>{facts}</ul></section>
        })}
        <section aria-labelledby="timeline"><h2 id="timeline">"Linha do tempo"</h2>
            {data.entries.is_empty().then(||view!{<p>"Nenhuma ordem visível neste escopo."</p>})}{entries}
        </section>
        {(!data.history.is_empty()).then(||view!{
            <section class="foundation-card" id="historico-ordem">
                <h2>"Histórico imutável da ordem"</h2><ol>{history}</ol>
            </section>
        })}
    }.into_any()
}

pub fn page(page: &PausePage, draft: &Fields, message: Option<String>, keys: &[String]) -> String {
    let empty = Fields::new();
    let mut keep = !context_changed(draft, page.context.as_ref());
    if let (Some(selected), Some(requested)) = (page.detail.as_ref(), draft.get("contract")) {
        keep &= selected.contract_id.to_string() == *requested;
    }
    let draft = if keep { draft } else { &empty };
    let title = "Paralisação e retomada";
    let contract = page
        .detail
        .as_ref()
        .map(|v| v.contract_id.to_string())
        .unwrap_or_default();
    let options = page
        .contracts
        .iter()
        .map(|x| (x.id.to_string(), x.label.clone()))
        .collect();
    let selection = pick(
        "contrato",
        "Contrato com ordem de início",
        &contract,
        true,
        options,
    );
    let facts = page
        .detail
        .as_ref()
        .zip(page.context.as_ref())
        .map(|(data, ctx)| detail(page, data, ctx, draft, keys));
    let message=message.map(|warn|view!{
        <aside class="record-notice" role="alert"><p>{warn}</p>
        {draft.get("reason").or_else(||draft.get("description")).filter(|s|!s.is_empty()).map(|s| view!{
            <p><strong>"Texto preservado para consulta "</strong>{s.clone()}</p>
        })}</aside>
    });
    shell(
        title,
        view! {
            <section class="record-heading">
                <p class="eyebrow">{page.organization_name.clone()}</p>
                <h1>{title}</h1>
                <p>"Registre ordens, confira os dias de pausa e separe projeções de ajustes formais."</p>
            </section>
            {message}
            {(!page.contracts.is_empty()).then(||view!{
                <form class="record-form foundation-card" method="get" action=HUB>
                    {selection}<button class="secondary-button" type="submit">"Consultar contrato"</button>
                </form>
            })}
            {page.contracts.is_empty().then(|| view!{
                <p>"Nenhum contrato iniciado está visível nesta empresa."</p>
                <p><a href="/privado/inicio">"Consultar ordens de início"</a></p>
            })}
            {facts}
        },
    )
}
