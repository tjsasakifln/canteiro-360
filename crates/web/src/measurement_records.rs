//! Capa de medição acessível com formulários nativos.
use crate::projects::{area, display_date, display_instant, hidden, shell, text_field};
use canteiro_contracts::{measurement_records::*, reliability::ReliabilityScope};
use canteiro_domain::{
    CivilDate, EntityId,
    contracts::ContractRegime,
    measurement_records::{
        Competence, DiaryEvidence, ExecutionRhythm, HeaderInput, MeasurementKind,
        MeasurementPurpose, MeasurementState, ScheduleStatus,
    },
};
use leptos::prelude::*;
use std::collections::BTreeMap;

pub const HUB: &str = "/privado/medicoes";
pub const ACTION: &str = "/privado/medicoes/acao";

#[derive(Default)]
pub struct NativeMeasurementForm {
    pub fields: BTreeMap<String, String>,
    pub message: Option<String>,
    pub conflict: bool,
    pub keys: [String; 8],
}

impl NativeMeasurementForm {
    fn matches(&self, action: &str, kind: Option<MeasurementKind>) -> bool {
        self.fields.get("action").is_some_and(|a| a == action)
            && kind.is_none_or(|k| self.fields.get("kind").is_some_and(|v| v == k.as_str()))
    }

    fn value(&self, matches: bool, field: &str, fallback: &str) -> String {
        if matches && let Some(value) = self.fields.get(field) {
            return value.clone();
        }
        fallback.to_owned()
    }

    fn key(&self, matches: bool, index: usize) -> String {
        self.value(matches, "operation_key", &self.keys[index])
    }
}

pub fn scope_url(scope: MeasurementScope) -> String {
    format!(
        "{HUB}?obra={}&contrato={}",
        scope.work_id, scope.contract_id
    )
}

pub fn measurement_url(scope: MeasurementScope, id: EntityId, version: Option<i64>) -> String {
    let version = version.map_or_else(String::new, |v| format!("&versao={v}"));
    format!("{}&medicao={id}{version}", scope_url(scope))
}

fn quantity_url(r: &MeasurementReceipt) -> String {
    format!(
        "{HUB}/quantidades?obra={}&contrato={}&medicao={}",
        r.scope.work_id, r.scope.contract_id, r.id
    )
}

fn review_url(r: &MeasurementReceipt) -> String {
    format!(
        "/privado/conferencia-medicoes?obra={}&contrato={}&medicao={}",
        r.scope.work_id, r.scope.contract_id, r.id
    )
}

fn measurement_step_url(path: &str, r: &MeasurementReceipt) -> String {
    format!(
        "{path}?obra={}&contrato={}&medicao={}&versao={}",
        r.scope.work_id, r.scope.contract_id, r.id, r.version
    )
}

fn regime_label(regime: ContractRegime) -> &'static str {
    match regime {
        ContractRegime::UnitPrice => "Preço unitário",
        ContractRegime::GlobalPrice => "Preço global",
        ContractRegime::DirectAdministration => "Administração direta",
    }
}

fn scope_inputs(scope: MeasurementScope, id: &str, version: i64) -> impl IntoView + use<> {
    view! {
        <input type="hidden" name="obra" value=scope.work_id.to_string()/>
        <input type="hidden" name="contrato" value=scope.contract_id.to_string()/>
        <input type="hidden" name="medicao" value=id.to_owned()/>
        <input type="hidden" name="expected_version" value=version.to_string()/>
    }
}

fn choices(choices: &[MeasurementChoice], selected: Option<EntityId>) -> impl IntoView + use<> {
    choices.iter().map(|option| {
        let picked = selected == Some(option.id);
        view! { <option value=option.id.to_string() selected=picked>{option.name.clone()}</option> }
    }).collect_view()
}

fn period_label(row: &MeasurementSummary) -> String {
    format!(
        "{} a {}",
        display_date(row.starts_on),
        display_date(row.ends_on)
    )
}

fn sequence_view(data: &MeasurementPage, scope: MeasurementScope) -> impl IntoView + use<> {
    let empty = data.rows.is_empty();
    let rows = data
        .rows
        .iter()
        .map(|row| {
            let receipt = &row.receipt;
            let href = measurement_url(receipt.scope, receipt.id, None);
            view! {
                <li>
                    <a href=href>{format!("Medição nº {}",receipt.sequence)}</a>
                    <p>{format!("{} · {}",row.kind.label(),period_label(row))}</p>
                    <p>{format!("Competência {} · {}",row.competence,receipt.state.label())}</p>
                </li>
            }
        })
        .collect_view();
    let previous = data
        .next_before
        .map(|cursor| format!("{}&before={cursor}", scope_url(scope)));
    let top = data.last_valid.as_ref().map_or_else(
        || "Nenhum período registrado para este vínculo.".into(),
        |row| {
            format!(
                "Último período nº {}: {}. {}",
                row.receipt.sequence,
                period_label(row),
                row.receipt.state.label()
            )
        },
    );
    let opening = data.implantation_opening.as_ref();
    let definitive = data.last_definitive.as_ref().map_or_else(
        || match opening {
            Some(o) => format!(
                "Nenhuma medição definitiva no Canteiro 360. O acumulado anterior vem da implantação aceita: {} informados no sistema anterior ({}) até {}, mais {} de reajuste. A primeira medição nova parte desse valor e precisa começar depois dessa data.",
                crate::record_form::money(o.base),
                o.source_system,
                display_date(o.cutoff),
                crate::record_form::money(o.adjustment)
            ),
            None => "Nenhuma medição financeira definitiva para usar como referência de acumulado.".into(),
        },
        |row| {
            format!(
                "Última medição financeira definitiva: nº {}, competência {}.",
                row.receipt.sequence, row.competence
            )
        },
    );
    view! {
        <section class="section-card" aria-labelledby="measurement-sequence">
            <h2 id="measurement-sequence">"Sequência cronológica"</h2>
            <p>{top}</p><p>{definitive}</p>
            {if empty { view!{<p>"Não há registros nesta página."</p>}.into_any() }
             else { view!{<ol class="record-list">{rows}</ol>}.into_any() }}
            {previous.map(|link| view!{<a href=link>"Consultar períodos anteriores"</a>})}
        </section>
    }
}

fn options<const N: usize>(
    opts: [(&'static str, &'static str); N],
    active: &str,
) -> impl IntoView + use<N> {
    opts.into_iter()
        .map(|(value, label)| {
            let selected = active == value;
            view! {<option value=value selected=selected>{label}</option>}
        })
        .collect_view()
}

fn evidence_key(reference: DiaryEvidence) -> String {
    format!("evidence_{}_{}", reference.diary_id, reference.version)
}

fn evidence_fields(
    data: &MeasurementPage,
    form: &NativeMeasurementForm,
    posted: bool,
    header: Option<&HeaderInput>,
) -> impl IntoView + use<> {
    let available = !data.evidence.is_empty();
    let fields = data.evidence.iter().map(|entry| {
        let name = evidence_key(entry.reference);
        let checked = if posted {
            form.fields.get(&name).is_some_and(|value|value=="1")
        } else {
            header.is_some_and(|header| header.evidence.contains(&entry.reference))
        };
        let label = format!("Diário de {} · revisão {}", display_date(entry.day),entry.reference.version);
        view! {<li><label><input type="checkbox" name=name value="1" checked=checked/>" "{label}</label></li>}
    }).collect_view();
    view! {
        <fieldset>
            <legend>"Evidências do diário (opcional)"</legend>
            <p>"Selecione apenas revisões confirmadas dentro do período informado."</p>
            {if available {view!{<ul class="record-list">{fields}</ul>}.into_any()} else {
                view!{<p>"Nenhuma revisão confirmada disponível neste vínculo para o filtro atual."</p>}.into_any()
            }}
        </fieldset>
    }
}

fn next_day(data: &MeasurementPage, administrative: bool) -> Option<CivilDate> {
    let starts = data.execution_start?;
    let day = match data.last_valid.as_ref() {
        Some(record) => {
            CivilDate::from_naive_date(record.ends_on.as_naive_date().next_day()?).ok()?
        }
        None => starts,
    };
    let end = if administrative {
        data.no_progress_end?
    } else {
        data.execution_end?
    };
    let upper = data.today?.min(end);
    (day >= starts && day <= upper).then_some(day)
}

fn header_fields(
    data: &MeasurementPage,
    form: &NativeMeasurementForm,
    kind: MeasurementKind,
    header: Option<&HeaderInput>,
    proposed_day: CivilDate,
    posted: bool,
) -> impl IntoView + use<> {
    let start = header.map_or(proposed_day, |h| h.starts_on).to_string();
    let end = header.map_or(proposed_day, |h| h.ends_on).to_string();
    let month = header
        .map_or(Competence::for_day(proposed_day), |h| h.competence)
        .to_string();
    let start = form.value(posted, "starts_on", &start);
    let end = form.value(posted, "ends_on", &end);
    let month = form.value(posted, "competence", &month);
    let why = form.value(
        posted,
        "explanation",
        header.map_or("", |h| h.explanation.as_str()),
    );
    let zero = kind == MeasurementKind::NoProgress;
    let financial_fields = (!zero).then(|| {
        let purpose = options([("partial","Parcial"),("final","Final")], &form.value(posted, "purpose", header.map_or(MeasurementPurpose::Partial, |h| h.purpose).as_str()));
        let rhythm = options([("regular","Regular"),("slow","Lento"),("accelerated","Acelerado")], &form.value(posted, "rhythm",
            header.and_then(|h|h.rhythm).unwrap_or(ExecutionRhythm::Regular).as_str()));
        let timing = options([("on_schedule","No prazo"),("behind","Atrasado"),("ahead","Adiantado")], &form.value(posted,"schedule_status",
            header.and_then(|h|h.schedule_status).unwrap_or(ScheduleStatus::OnSchedule).as_str()));
        let physical = form.value(posted, "physical_percent", &header.and_then(|h|h.physical_percent).map_or_else(String::new, |v|v.to_string()));
        view! {
            <label class="record-field"><span>"Finalidade"</span><select name="purpose">{purpose}</select></label>
            <label class="record-field"><span>"Ritmo da obra"</span><select name="rhythm">{rhythm}</select></label>
            <label class="record-field"><span>"Situação do cronograma"</span><select name="schedule_status">{timing}</select></label>
            {text_field("Percentual físico acumulado (%) · opcional","physical_percent",physical,"text",false,30)}
            <p>"O valor financeiro e os acumulados são calculados à parte. Justifique quando o cronograma estiver atrasado."</p>
        }
    });
    let evidence = evidence_fields(data, form, posted, header);
    view! {
        <input type="hidden" name="kind" value=kind.as_str()/>
        {text_field("Início do período","starts_on",start,"date",true,10)}
        {text_field("Fim do período","ends_on",end,"date",true,10)}
        {text_field("Competência (ano e mês do fim do período)","competence",month,"month",true,7)}
        {financial_fields}
        {zero.then(|| view!{ <input type="hidden" name="purpose" value="partial"/> })}
        {area(
            if zero { "Motivo de não ter havido avanço" } else { "Justificativa do período ou do atraso" },
            "explanation", why, zero, 2_000,
        )}
        {evidence}
    }
}

fn header_form(
    data: &MeasurementPage,
    form: &NativeMeasurementForm,
    context: &ReliabilityScope,
    scope: MeasurementScope,
    kind: MeasurementKind,
    selected: Option<&MeasurementDetail>,
    proposed_day: CivilDate,
) -> AnyView {
    let action = if selected.is_some() { "edit" } else { "create" };
    let posted = form.matches(action, Some(kind));
    let version = selected.map_or(0, |d| d.summary.receipt.version);
    let index = if selected.is_some() {
        4
    } else if kind == MeasurementKind::Financial {
        0
    } else {
        2
    };
    let id = selected
        .map(|d| d.summary.receipt.id.to_string())
        .unwrap_or_else(|| form.value(posted, "medicao", &form.keys[index + 1]));
    let key = form.key(posted, index);
    let confirmation = selected.is_some_and(|d|d.has_calculation).then(||view! {
        <label><input type="checkbox" name="confirm_clear" value="1" required/>
            " Ao salvar vou retirar o cálculo da revisão atual e conferir os quantitativos novamente."
        </label>
    });
    let post_allowed = !posted || !form.conflict;
    let heading = if selected.is_some() {
        "Revisar capa do rascunho"
    } else {
        kind.label()
    };
    let label = if selected.is_some() {
        "Salvar nova versão da capa"
    } else if kind == MeasurementKind::Financial {
        "Abrir rascunho financeiro"
    } else {
        "Registrar período sem avanço"
    };
    view! {
        <form class="section-card record-form" method="post" action=ACTION aria-label=heading>
            <h2>{heading}</h2>
            {if kind == MeasurementKind::Financial {
                view!{<p>"Abre a capa antes dos quantitativos. Não consolida medição nem libera cobrança."</p>}.into_any()
             } else {
                view!{<p>"Registra um período sem avanço com valor zero e sem parcela faturável."</p>}.into_any()
             }}
            {hidden(context,&data.csrf,&key)}
            {scope_inputs(scope,&id,version)}
            <input type="hidden" name="action" value=action/>
            {header_fields(data,form,kind,selected.map(|d|&d.header),proposed_day,posted)}
            {text_field("Motivo do registro","reason",form.value(posted,"reason",""),"text",true,500)}
            {confirmation}
            {if post_allowed {
                view!{<button type="submit" class="primary-button">{label}</button>}.into_any()
            } else {
                let reload = selected.map_or_else(|| scope_url(scope), |d|measurement_url(scope,d.summary.receipt.id,None));
                view!{<p>"Os dados tentados continuam acima para copiar. Compare com a versão atual em uma nova aba."</p>
                    <a href=reload target="_blank" rel="noopener">"Consultar revisão atual"</a>}.into_any()
            }}
        </form>
    }.into_any()
}

fn retirement_forms(
    data: &MeasurementPage,
    form: &NativeMeasurementForm,
    context: &ReliabilityScope,
    detail: &MeasurementDetail,
) -> impl IntoView + use<> {
    let receipt = &detail.summary.receipt;
    let id = receipt.id.to_string();
    let transfer = (!data.transfer_targets.is_empty()).then(|| {
        let posted = form.matches("transfer",None);
        let key = form.key(posted,6);
        let current = form.value(posted,"target_scope","");
        let choices = data.transfer_targets.iter().map(|entry| {
            let target = format!("{}:{}",entry.scope.work_id,entry.scope.contract_id);
            let selected = target == current;
            view! {<option value=target selected=selected>{format!("{} · {}",entry.work_name,entry.contract_name)}</option>}
        }).collect_view();
        view! {
            <details open=posted>
                <summary>"Mudar o vínculo deste rascunho"</summary>
                <form class="record-form" method="post" action=ACTION>
                    {hidden(context,&data.csrf,&key)} {scope_inputs(receipt.scope,&id,receipt.version)}
                    <input type="hidden" name="action" value="transfer"/>
                    <input type="hidden" name="new_medicao" value=form.value(posted,"new_medicao",&form.keys[7])/>
                    <label class="record-field"><span>"Nova obra e contrato"</span>
                        <select name="target_scope" required><option value="">"Selecione o destino"</option>{choices}</select>
                    </label>
                    {text_field("Motivo da transferência","reason",form.value(posted,"reason",""),"text",true,500)}
                    <label><input type="checkbox" name="confirm_clear" value="1" required/>
                        " Vou abrir outro número no destino, sem copiar quantitativos, percentual físico ou evidências. O histórico original permanece acessível."
                    </label>
                    {(!posted || !form.conflict).then(||view!{<button type="submit" class="secondary-button">"Criar rascunho no novo vínculo"</button>})}
                </form>
            </details>
        }
    });
    let discard = form.matches("discard", None);
    let key = form.key(discard, 5);
    view! {
        <section class="section-card">
            <h2>"Manter o histórico e liberar a sequência"</h2>
            {transfer}
            <details open=discard>
                <summary>"Retirar o rascunho sem apagar"</summary>
                <form class="record-form" method="post" action=ACTION>
                    {hidden(context,&data.csrf,&key)} {scope_inputs(receipt.scope,&id,receipt.version)}
                    <input type="hidden" name="action" value="discard"/>
                    {text_field("Motivo da retirada","reason",form.value(discard,"reason",""),"text",true,500)}
                    <p>"O período deixa de bloquear outra abertura. As versões anteriores permanecem no histórico."</p>
                    {(!discard || !form.conflict).then(||view!{<button type="submit" class="secondary-button">"Retirar rascunho"</button>})}
                </form>
            </details>
        </section>
    }
}

fn detail_view(
    data: &MeasurementPage,
    form: &NativeMeasurementForm,
    context: &ReliabilityScope,
    detail: &MeasurementDetail,
) -> impl IntoView + use<> {
    let r = &detail.summary.receipt;
    let financial = detail.summary.kind == MeasurementKind::Financial;
    let draft = detail.current && financial && r.state == MeasurementState::Draft;
    let may_edit = draft && data.may_write;
    let attempted_edit =
        financial && form.conflict && form.matches("edit", Some(MeasurementKind::Financial));
    let history = detail
        .history
        .iter()
        .map(|h| {
            let link = measurement_url(r.scope, r.id, Some(h.version));
            view! {<li><a href=link>{format!("Versão {}",h.version)}</a>
            <span>{format!(" · {} · {}",h.state.label(),display_instant(&h.recorded_at))}</span>
            <p>{h.reason.clone()}</p></li>}
        })
        .collect_view();
    let info = format!(
        "{} · {} · Competência {}",
        detail.summary.kind.label(),
        period_label(&detail.summary),
        detail.summary.competence
    );
    let previous = detail.previous_definitive.as_ref().map(|p| {
        let link = measurement_url(p.scope,p.id,Some(p.version));
        view!{<p>"Última definitiva vinculada ao acumulado: " <a href=link>{format!("nº {}, versão {}",p.sequence,p.version)}</a>.</p>}
    });
    let facts = detail.header.physical_percent.map(|p| view!{<p>{format!("Percentual físico informado: {p}%. Não é percentual financeiro.")}</p>});
    let note = detail.header.explanation.clone();
    let header = &detail.header;
    let schedule = format!("Cronograma aprovado, versão {}.", detail.schedule_version);
    let linked = header.evidence.iter().map(|e| {
        data.evidence.iter().find(|choice|choice.reference==*e).map_or_else(
            || view!{<li>{format!("Diário da obra · revisão {}",e.version)}</li>}.into_any(),
            |choice| {
                let href = crate::work_diary::day_url(r.scope.work_id,choice.day,Some(e.version));
                view!{<li><a href=href>{format!("Diário de {} · revisão {}",display_date(choice.day),e.version)}</a></li>}.into_any()
            },
        )
    }).collect_view();
    view! {
        <section class="section-card" aria-labelledby="measurement-selected">
            <h2 id="measurement-selected">{format!("Medição nº {} · versão {}",r.sequence,r.version)}</h2>
            <p>{info}</p>
            <p>{format!("{} · {}",detail.summary.purpose.label(),r.state.label())}</p>
            <p>{schedule}</p>
            {previous}
            {facts}
            {(!note.is_empty()).then(||view!{<p class="record-prewrap">{note}</p>})}
            {(!financial).then(||view!{<p>"Sem avanço no período · R$ 0,00 · não gera parcela faturável."</p>})}
            {(!header.evidence.is_empty()).then(||view!{<h3>"Diários vinculados à revisão"</h3><ul class="record-list">{linked}</ul>})}
            {draft.then(|| view! {<p><a href=quantity_url(r)>"Abrir quantitativos da medição"</a></p>})}
            {(draft && detail.has_calculation).then(||view!{<p><a href=review_url(r)>"Abrir conferência técnica"</a></p>})}
            {financial.then(||view!{
                <nav class="record-actions" aria-label="Próximas etapas da medição">
                    <a class="secondary-button" href=measurement_step_url("/privado/reajustes-medicao",r)>"Abrir reajuste desta medição"</a>
                    <a class="secondary-button" href=measurement_step_url("/privado/medicoes/definitiva",r)>"Abrir cálculo definitivo"</a>
                    <a class="secondary-button" href=measurement_step_url("/privado/caderno-medicao",r)>"Abrir caderno de medição"</a>
                </nav>
            })}
        </section>
        {(may_edit || attempted_edit).then(||header_form(data,form,context,r.scope,MeasurementKind::Financial,Some(detail),header.starts_on))}
        {may_edit.then(||retirement_forms(data,form,context,detail))}
        <details class="section-card">
            <summary>"Histórico recente desta medição"</summary>
            <ol class="record-list">{history}</ol>
        </details>
    }
}

fn rescue_fields(form: &NativeMeasurementForm) -> impl IntoView + use<> {
    let allowed = [
        ("Início", "starts_on"),
        ("Fim", "ends_on"),
        ("Competência", "competence"),
        ("Percentual físico", "physical_percent"),
        ("Justificativa", "explanation"),
        ("Motivo do registro", "reason"),
    ];
    let submitted = allowed
        .into_iter()
        .filter_map(|(label, key)| {
            let value = form.fields.get(key)?.clone();
            if value.is_empty() {
                return None;
            }
            Some(view! {<dt>{label}</dt><dd class="record-prewrap">{value}</dd>})
        })
        .collect_view();
    view! {
        <details class="section-card">
            <summary>"Consultar e copiar os campos que você enviou"</summary>
            <p>"Nada foi salvo nesta tentativa. Confira o registro atual antes de reaproveitar os dados."</p>
            <dl class="record-facts">{submitted}</dl>
        </details>
    }
}

pub fn page(data: &MeasurementPage, form: &NativeMeasurementForm) -> String {
    let work = data.query.work_id;
    let contract = data.query.contract_id;
    let work_options = choices(&data.works, work);
    let contract_options = choices(&data.contracts, contract);
    let message = form.message.clone();
    let name = data.organization_name.clone();
    let context = data.context.as_ref();
    let current = work
        .zip(contract)
        .map(|(work_id, contract_id)| MeasurementScope {
            work_id,
            contract_id,
        });
    let work_name = data
        .works
        .iter()
        .find(|v| Some(v.id) == work)
        .map(|v| v.name.clone());
    let contract_name = data
        .contracts
        .iter()
        .find(|v| Some(v.id) == contract)
        .map(|v| v.name.clone());
    let regime = data.regime.map(regime_label);
    let opening = current.zip(context).and_then(|(scope, ctx)| {
        if !data.may_write
            || data.detail.is_some()
            || data.open_draft
            || data.last_valid.as_ref().is_some_and(|r| {
                r.purpose == MeasurementPurpose::Final
                    && r.receipt.state == MeasurementState::Definitive
            })
        {
            None
        } else {
            let financial = next_day(data, false).map(|day| {
                header_form(
                    data,
                    form,
                    ctx,
                    scope,
                    MeasurementKind::Financial,
                    None,
                    day,
                )
            });
            let zero = next_day(data, true).map(|day| {
                header_form(
                    data,
                    form,
                    ctx,
                    scope,
                    MeasurementKind::NoProgress,
                    None,
                    day,
                )
            });
            let zero_open =
                form.matches("create", Some(MeasurementKind::NoProgress)) || financial.is_none();
            Some(view! {
                {financial}
                {zero.map(|zero|view!{
                    <details class="section-card" open=zero_open>
                        <summary>"Sem avanço no período"</summary>
                        {zero}
                    </details>
                })}
            })
        }
    });
    let period = data
        .execution_start
        .zip(data.execution_end)
        .map(|(start, end)| {
            format!(
                "Período formal de execução: {} a {}.",
                display_date(start),
                display_date(end)
            )
        });
    shell(
        "Medições",
        view! {
            <section class="section-card">
                <h1>"Medições"</h1>
                <p>{name}</p>
                <p>"Registre a sequência da obra e do contrato. Medição financeira começa como rascunho. Sem avanço nunca gera cobrança."</p>
                {message.map(|message|view!{<p role="alert">{message}</p>})}
            </section>
            {(form.message.is_some() && !form.fields.is_empty()).then(||rescue_fields(form))}
            {if context.is_none() {
                view!{<section class="section-card"><p>"Selecione uma empresa para consultar as medições."</p>
                    <a href="/organizacoes">"Escolher empresa"</a></section>}.into_any()
            } else if data.works.is_empty() {
                view!{<section class="section-card"><p>"Nenhum vínculo com obra iniciada está disponível para sua conta."</p></section>}.into_any()
            } else {
                view! {
                    <section class="section-card">
                        <form method="get" action=HUB class="record-form" aria-label="Selecionar obra">
                            <label class="record-field"><span>"Obra"</span>
                                <select name="obra" required><option value="">"Selecione uma obra"</option>{work_options}</select>
                            </label>
                            <button type="submit" class="secondary-button">"Selecionar obra"</button>
                        </form>
                        {work.map(|work|view! {
                            <form method="get" action=HUB class="record-form" aria-label="Selecionar contrato">
                                <input type="hidden" name="obra" value=work.to_string()/>
                                <label class="record-field"><span>"Contrato"</span>
                                    <select name="contrato" required><option value="">"Selecione um contrato"</option>{contract_options}</select>
                                </label>
                                <button type="submit" class="secondary-button">"Abrir sequência do contrato"</button>
                            </form>
                        })}
                    </section>
                }.into_any()
            }}
            {current.map(|scope|view! {
                <section class="section-card">
                    <h2>{work_name.unwrap_or_default()}</h2>
                    <p>{contract_name.unwrap_or_default()}</p>
                    {regime.map(|regime|view!{<p>{regime}</p>})}
                    {period.map(|period|view!{<p>{period}</p>})}
                    {data.detail.is_none().then(||view!{
                        <p><a href=format!("/privado/reajustes-medicao?obra={}&contrato={}",scope.work_id,scope.contract_id)>"Consultar parâmetros e índices de reajuste"</a></p>
                    })}
                    {data.detail.is_some().then(||view!{<a href=scope_url(scope)>"Voltar à sequência da obra"</a>})}
                    {(data.may_write && data.open_draft && data.detail.is_none()).then(||view!{<p>"Conclua ou retire o rascunho aberto antes de registrar outro período."</p>})}
                    {(data.may_write && !data.open_draft && data.detail.is_none() && next_day(data,true).is_none()).then(||view!{<p>"Não há outro dia elegível no prazo decorrido de execução."</p>})}
                </section>
                {sequence_view(data,scope)}
            })}
            {data.detail.as_ref().zip(context).map(|(detail,ctx)|detail_view(data,form,ctx,detail))}
            {opening}
        },
    )
}
