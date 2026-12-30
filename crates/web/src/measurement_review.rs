//! Conferência privada em Leptos. Todos os atos usam formulários nativos.
use crate::projects::{area, display_date, display_instant, hidden, shell, text_field};
use canteiro_contracts::{measurement_review::*, reliability::ReliabilityScope};
use canteiro_domain::{
    EntityVersion,
    measurement_review::{
        CommissionAssignment, CommissionRole, Decision, EvidenceDocument, ReviewEvent, ReviewPhoto,
    },
    obligations::TechnicalActivity,
};
use leptos::prelude::*;
use std::collections::{BTreeMap, BTreeSet};

pub const PAGE: &str = "/privado/conferencia-medicoes";
pub const ACTION: &str = "/privado/conferencia-medicoes/acao";
pub const PAGE_ITEMS: usize = 30;

type Fields = BTreeMap<String, String>;

pub fn link(target: ReviewTarget, version: Option<EntityVersion>, page: usize) -> String {
    let mut target = format!(
        "{PAGE}?obra={}&contrato={}&medicao={}&itens={}",
        target.work, target.contract, target.measurement, page
    );
    if let Some(v) = version {
        target.push_str(&format!("&versao={v}"));
    }
    target
}

fn value(raw: &Fields, key: &str, fallback: impl Into<String>) -> String {
    raw.get(key).cloned().unwrap_or_else(|| fallback.into())
}
fn attempted<'a>(raw: &'a Fields, action: &str) -> Option<&'a Fields> {
    raw.get("action")
        .is_some_and(|x| x == action)
        .then_some(raw)
}

fn fields(
    d: &ReviewDetail,
    context: &ReliabilityScope,
    csrf: &str,
    key: &str,
    action: &str,
    page: usize,
) -> impl IntoView + use<> {
    view! {
        {hidden(context,csrf,key)}
        <input type="hidden" name="action" value=action.to_owned()/>
        <input type="hidden" name="work" value=d.target.work.to_string()/>
        <input type="hidden" name="contract" value=d.target.contract.to_string()/>
        <input type="hidden" name="measurement" value=d.target.measurement.to_string()/>
        <input type="hidden" name="measurement_version" value=d.measurement_version.to_string()/>
        <input type="hidden" name="expected_commission" value=d.commission.as_ref().map_or_else(String::new, |c| c.version.to_string())/>
        <input type="hidden" name="expected_review" value=d.review_version.map_or_else(String::new, |v| v.to_string())/>
        <input type="hidden" name="item_page" value=page.to_string()/>
    }
}

fn dropdown(
    title: &str,
    name: &str,
    choices: Vec<(String, String)>,
    selected: &str,
    mandatory: bool,
) -> impl IntoView + use<> {
    let selected = selected.to_owned();
    let choices = choices
        .into_iter()
        .map(|(k, l)| {
            let current = k == selected;
            view! {<option value=k selected=current>{l}</option>}
        })
        .collect_view();
    view! {
        <label class="record-field"><span>{title.to_owned()}</span>
            <select name=name.to_owned() required=mandatory>
                <option value="">"Selecione"</option>{choices}
            </select>
        </label>
    }
}

fn document_key(d: EvidenceDocument) -> String {
    format!("{}:{}", d.id, d.version)
}
fn documents(d: &ReviewDetail) -> Vec<(String, String)> {
    d.documents
        .iter()
        .map(|choice| {
            (
                document_key(choice.reference),
                format!("{} · revisão {}", choice.name, choice.reference.version),
            )
        })
        .collect()
}

fn responsibility_roles(what: TechnicalActivity, role: CommissionRole) -> bool {
    match role {
        CommissionRole::Oversight => what == TechnicalActivity::Inspection,
        CommissionRole::Consultant => matches!(
            what,
            TechnicalActivity::Inspection | TechnicalActivity::Other
        ),
        _ => what == TechnicalActivity::Execution,
    }
}

fn seat(
    d: &ReviewDetail,
    role: CommissionRole,
    raw: &Fields,
    optional: bool,
) -> impl IntoView + use<> {
    let stored: Option<&CommissionAssignment> = d
        .commission
        .as_ref()
        .and_then(|c| c.value.members.iter().find(|m| m.assignment.role == role))
        .map(|m| &m.assignment);
    let named = |part: &str| format!("{}_{part}", role.key());
    let read = |part: &str, default: String| value(raw, &named(part), default);
    let account = stored
        .and_then(|a| a.account)
        .map_or_else(String::new, |a| a.to_string());
    let responsibilities = d
        .responsibilities
        .iter()
        .filter(|x| responsibility_roles(x.activity, role))
        .map(|x| {
            (
                format!("{}:{}", x.id, x.version),
                format!("{} · {}", x.name, x.number),
            )
        })
        .collect();
    let responsibility = stored.map_or_else(String::new, |a| {
        format!("{}:{}", a.responsibility, a.responsibility_version)
    });
    let appointment = stored.map_or_else(String::new, |a| document_key(a.appointment));
    let start = stored.map_or_else(|| d.starts_on.to_string(), |a| a.starts_on.to_string());
    let end = stored.map_or_else(String::new, |a| a.ends_on.to_string());
    let function = stored.map_or_else(|| role.label().to_owned(), |a| a.function.clone());
    view! {
        <fieldset class="record-form">
           <legend>{role.label()}</legend>
           {dropdown("Responsabilidade confirmada na obra", &named("responsibility"),responsibilities,&read("responsibility",responsibility),!optional)}
           {dropdown("Designação em PDF", &named("appointment"),documents(d),&read("appointment",appointment),!optional)}
           {dropdown("Conta vinculada à pessoa designada", &named("account"),
               d.accounts.iter().map(|a|(a.id.clone(),a.label.clone())).collect(), &read("account",account), !optional && role.can_review())}
           {text_field("Início da atuação", &named("starts_on"),read("starts_on",start),"date",!optional,10)}
           {text_field("Fim da atuação", &named("ends_on"),read("ends_on",end),"date",!optional,10)}
           {text_field("Função e escopo da atuação", &named("function"),read("function",function),"text",!optional,250)}
        </fieldset>
    }
}

struct Layout<'a> {
    d: &'a ReviewDetail,
    context: &'a ReliabilityScope,
    csrf: &'a str,
    raw: &'a Fields,
    keys: &'a [String],
    at: usize,
}
impl Layout<'_> {
    fn identity(&self, index: usize, action: &str) -> impl IntoView + use<> {
        fields(
            self.d,
            self.context,
            self.csrf,
            self.keys.get(index).map_or("", String::as_str),
            action,
            self.at,
        )
    }

    fn commission_form(&self) -> impl IntoView + use<> {
        let d = self.d;
        let raw = attempted(self.raw, "commission")
            .cloned()
            .unwrap_or_default();
        let show = d.needs_consultant || raw.get("include_consultant").is_some_and(|r| r == "yes");
        let execution = if d.direct_execution {
            CommissionRole::DirectExecution
        } else {
            CommissionRole::Contractor
        };
        view! {
            <details open=!raw.is_empty()>
                <summary>"Configurar comissão e vigências"</summary>
                <p>"Escolha responsabilidades e designações da própria obra. As atuações devem cobrir o período e a data de conferência. A conta usada para conferir deve corresponder ao e-mail cadastrado do profissional."</p>
                <form method="post" action=ACTION class="record-form" aria-label="Comissão da obra">
                    {self.identity(0,"commission")}
                    <input type="hidden" name="direct_execution" value=if d.direct_execution {"yes"}else{"no"}/>
                    {seat(d,CommissionRole::Oversight,&raw,false)}
                    {seat(d,execution,&raw,false)}
                    <details open=show>
                        <summary>"Representação da consultoria"</summary>
                        {if d.needs_consultant {
                            view!{<input type="hidden" name="include_consultant" value="yes"/>
                                <p>"A consultoria faz parte da composição desta obra."</p>}.into_any()
                        } else {
                            view!{<label class="record-field">
                                <span><input type="checkbox" name="include_consultant" value="yes" checked=show/>
                                    " Existe consultoria no escopo"</span>
                            </label>}.into_any()
                        }}
                        {seat(d,CommissionRole::Consultant,&raw,!d.needs_consultant)}
                    </details>
                    {text_field("Motivo dessa designação", "reason",value(&raw,"reason",String::new()),"text",true,500)}
                    <button type="submit" class="primary-button">"Registrar comissão"</button>
                </form>
            </details>
        }
    }

    fn item_forms(&self) -> impl IntoView + use<> {
        let d = self.d;
        let offset = (self.at - 1) * PAGE_ITEMS;
        let total = d.items.len().div_ceil(PAGE_ITEMS).max(1);
        let articles=d.items.iter().enumerate().skip(offset).take(PAGE_ITEMS).map(|(i,item)|{
            let evaluation=d.state.evaluations.get(&item.id).filter(|e|
                d.commission.as_ref().is_some_and(|c| c.version==e.commission_version));
            let is_mine=self.raw.get("action").is_some_and(|x|x=="evaluate")
                && self.raw.get("item").is_some_and(|x| *x==item.id);
            let state=evaluation.map_or(Decision::Pending,|e|e.decision);
            let note=evaluation.map_or_else(String::new,|e|e.note.clone());
            let comment=if is_mine {value(self.raw,"note",note.clone())} else {note.clone()};
            let edit=d.can_review.then(||view!{
                <form method="post" action=ACTION class="record-form" data-review-item="true" aria-label=format!("Avaliar {}",item.label)>
                    {self.identity(i-offset+10,"evaluate")}
                    <input type="hidden" name="item" value=item.id.clone()/>
                    {area("Observação. Obrigatória para reprovar", "note",comment,false,500)}
                    <div class="record-actions">
                        <button type="submit" class="primary-button" name="decision" value="approve">"Aprovar item"</button>
                        <button type="submit" class="secondary-button" name="decision" value="reject">"Reprovar item"</button>
                        <button type="submit" class="secondary-button" name="decision" value="pending">"Manter pendente"</button>
                    </div>
                </form>
            });
            view!{
                <article class="record-summary" id=format!("item-{}",i+1)>
                    <h3>{item.label.clone()}</h3>
                    <p>{format!("Grupo {} · {}",item.group,state.label())}</p>
                    {(!note.is_empty()).then(||view!{<p>{note}</p>})}
                    {edit}
                </article>
            }
        }).collect_view();
        let explicit = Some(d.measurement_version);
        view! {
            <section class="record-section">
                <h2>"Avaliação dos itens com avanço"</h2>
                {d.items.is_empty().then(||view!{<p>"Não há item com avanço apurado nesta revisão."</p>})}
                <div class="record-cards">{articles}</div>
                {(total>1).then(||view!{
                    <nav aria-label="Páginas de itens" class="record-actions">
                        {(self.at>1).then(||view!{<a class="secondary-button" href=link(d.target,explicit,self.at-1)>"Itens anteriores"</a>})}
                        <span>{format!("Página {} de {}",self.at,total)}</span>
                        {(self.at<total).then(||view!{<a class="secondary-button" href=link(d.target,explicit,self.at+1)>"Próximos itens"</a>})}
                    </nav>
                })}
            </section>
        }
    }

    fn photos(&self) -> impl IntoView + use<> {
        let d = self.d;
        let evidence = d
            .state
            .photos
            .iter()
            .map(|p| {
                let label = photo_label(d, p);
                let exact = format!(
                    "/privado/diario/relatorio/{}/{}/{}",
                    d.target.work, p.diary_day, p.reference.diary_version
                );
                view! {<li><a href=exact>{label}</a></li>}
            })
            .collect_view();
        let available = d
            .photos
            .iter()
            .map(|p| {
                let key = format!(
                    "{}:{}:{}",
                    p.reference.diary,
                    p.reference.diary_version,
                    document_key(p.reference.document)
                );
                (key, photo_label(d, p))
            })
            .collect::<Vec<_>>();
        let selection = attempted(self.raw, "attach_photo")
            .map_or_else(String::new, |f| value(f, "photo", String::new()));
        let allow = d.can_review && !available.is_empty();
        view! {
            <section class="record-section">
                <h2>"Fotos vinculadas ao período e ao grupo"</h2>
                <p>"Fotos fora do período ficam identificadas e não cobrem a exigência. Para vincular a foto, o grupo cadastrado no diário confirmado deve coincidir com o serviço medido. Abra o relatório para conferir o registro."</p>
                <ul>{evidence}</ul>
                {allow.then(||view!{
                    <form method="post" action=ACTION class="record-form" aria-label="Vincular foto à conferência">
                        {self.identity(1,"attach_photo")}
                        {dropdown("Foto do diário confirmado","photo",available,&selection,true)}
                        <button type="submit" class="secondary-button">"Vincular foto"</button>
                    </form>
                })}
                {(d.can_review && !allow).then(||view!{<p>"Nenhuma outra foto confirmada com grupo correspondente foi localizada."</p>})}
            </section>
        }
    }

    fn exceptions(&self) -> impl IntoView + use<> {
        let d = self.d;
        let group_choices = d
            .items
            .iter()
            .map(|i| i.group.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .filter(|g| {
                !d.state
                    .exceptions
                    .get(g)
                    .is_some_and(|e| e.approval.is_some())
            })
            .map(|g| (g.clone(), g))
            .collect::<Vec<_>>();
        let approvals = d
            .state
            .exceptions
            .iter()
            .filter(|(_, e)| e.approval.is_none())
            .map(|(g, e)| (g.clone(), format!("{g} · {}", e.proposal.document.name)))
            .collect::<Vec<_>>();
        let history=d.state.exceptions.iter().map(|(group,e)| {
            let detail=match &e.approval {
                Some(a)=>format!("Exceção aprovada por outra conta. {}",a.reason),
                None=>"Aguardando aprovação independente".into()
            };
            view!{<li>{format!("{} · {} · {} · {}",group,e.proposal.document.name,e.proposal.reason,detail)}</li>}
        }).collect_view();
        let propose = attempted(self.raw, "propose_exception")
            .cloned()
            .unwrap_or_default();
        let approve = attempted(self.raw, "approve_exception")
            .cloned()
            .unwrap_or_default();
        view! {
            <section class="record-section">
                <h2>"Exceções por grupo"</h2>
                <p>"Quando a foto não for adequada, o gestor pode propor um documento equivalente e outra conta autorizada decide pela exceção desta revisão."</p>
                <ul>{history}</ul>
                {(d.can_configure && !d.historical && !group_choices.is_empty()).then(||view!{
                    <form method="post" action=ACTION class="record-form" aria-label="Propor exceção de foto">
                       {self.identity(2,"propose_exception")}
                       {dropdown("Grupo","group",group_choices,&value(&propose,"group",String::new()),true)}
                       {dropdown("Documento técnico equivalente","document",documents(d),&value(&propose,"document",String::new()),true)}
                       {area("Motivo da exceção","reason",value(&propose,"reason",String::new()),true,500)}
                       <button type="submit" class="secondary-button">"Propor exceção"</button>
                    </form>
                })}
                {(d.can_approve_exception && !approvals.is_empty()).then(||view!{
                    <form method="post" action=ACTION class="record-form" aria-label="Aprovar exceção de foto">
                       {self.identity(3,"approve_exception")}
                       {dropdown("Exceção proposta", "group",approvals,&value(&approve,"group",String::new()),true)}
                       {area("Justificativa da aprovação","reason",value(&approve,"reason",String::new()),true,500)}
                       <button type="submit" class="secondary-button">"Aprovar exceção técnica"</button>
                    </form>
                })}
            </section>
        }
    }

    fn close_forms(&self) -> impl IntoView + use<> {
        let d = self.d;
        let returning = attempted(self.raw, "return")
            .map_or_else(String::new, |v| value(v, "reason", String::new()));
        let note = attempted(self.raw, "validate")
            .map_or_else(String::new, |v| value(v, "reason", String::new()));
        let pending = d.summary.pending != 0 || !d.summary.groups_without_evidence.is_empty();
        view! {
            <section class="record-section">
                <h2>"Decisão da conferência"</h2>
                <p>"A decisão técnica não aprova valores definitivos nem libera pagamento. Itens reprovados permanecem identificados como glosa nesta revisão."</p>
                {d.state.conclusion.clone().map(|r|view!{<p>{r}</p>})}
                {d.state.base_after_glosas.map(|n|view!{<p>{format!("Valor técnico proposto após glosas, sem autorização de pagamento · R$ {}",canteiro_contracts::forms::format_decimal_pt_br(&n.to_string()))}</p>})}
                {d.can_review.then(||view!{
                    <form method="post" action=ACTION class="record-form" aria-label="Devolver medição">
                       {self.identity(4,"return")}
                       {area("Motivo da devolução","reason",returning,true,500)}
                       <button type="submit" class="secondary-button">"Devolver para correção"</button>
                    </form>
                })}
                {d.can_validate.then(||view!{
                    <form method="post" action=ACTION class="record-form" aria-label="Registrar validação técnica">
                       {self.identity(5,"validate")}
                       {area("Conclusão técnica","reason",note,true,500)}
                       {(pending).then(||view!{<p>"Resolva as pendências de avaliação e evidência para concluir."</p>})}
                       <button type="submit" class="primary-button" disabled=pending>"Registrar validação técnica"</button>
                    </form>
                })}
            </section>
        }
    }
}

fn photo_label(d: &ReviewDetail, p: &ReviewPhoto) -> String {
    let status = if p.in_period(d.starts_on, d.ends_on) {
        "No período"
    } else {
        "Fora do período"
    };
    format!(
        "{} · {} · {} · {}",
        p.group,
        p.name,
        display_date(p.captured_on),
        status
    )
}

fn history_note(event: &ReviewEvent) -> String {
    match event {
        ReviewEvent::Evaluated { item, evaluation } => format!(
            "Item {item} · {} · {}",
            evaluation.decision.label(),
            evaluation.note
        ),
        ReviewEvent::PhotoAttached { photo } => {
            format!("Foto vinculada · {} · {}", photo.group, photo.name)
        }
        ReviewEvent::ExceptionProposed { group, proposal } => {
            format!("Exceção proposta · {group} · {}", proposal.reason)
        }
        ReviewEvent::ExceptionApproved { group, approval } => {
            format!("Exceção aprovada · {group} · {}", approval.reason)
        }
        ReviewEvent::Returned { reason } => format!("Devolução · {reason}"),
        ReviewEvent::Validated { note, .. } => format!("Validação técnica · {note}"),
    }
}

pub fn page(
    model: &ReviewPage,
    raw: &Fields,
    error: Option<&str>,
    at: usize,
    keys: &[String],
) -> String {
    let detail=model.detail.as_ref().zip(model.context.as_ref()).map(|(d,context)| {
        let limit=d.items.len().div_ceil(PAGE_ITEMS).max(1);
        let layout=Layout{d,context,csrf:&model.csrf,raw,keys,at:at.clamp(1,limit)};
        let commission=d.commission.as_ref().map(|c| {
            let seats=c.value.members.iter().map(|m|view!{
                <li>{format!("{} · {} · {} a {} · {} · {}",
                    m.assignment.role.label(),m.name,display_date(m.assignment.starts_on),
                    display_date(m.assignment.ends_on),m.assignment.function,m.responsibility_document.name)}</li>
            }).collect_view();
            view!{
                <p>{format!("Versão {} · {}",c.version,display_instant(&c.recorded_at))}</p>
                <p>{c.reason.clone()}</p><ul>{seats}</ul>
            }
        });
        let groups=d.summary.groups_without_evidence.iter().map(|g|view!{<li>{g.clone()}</li>}).collect_view();
        let activity=d.history.iter().rev().take(50).map(|h|view!{<li>{format!(
            "{} · {}",display_instant(&h.recorded_at),history_note(&h.action))}</li>}).collect_view();
        view! {
            <section class="record-section">
                <h2>{format!("Medição {} · revisão {}",d.sequence,d.measurement_version)}</h2>
                <p>{d.work_name.clone()}</p>
                <p>{format!("{} a {} · {}",display_date(d.starts_on),display_date(d.ends_on),d.state.status.label())}</p>
                {(!d.has_calculation).then(||view!{<p>"Salve a apuração dos quantitativos antes de conferir a medição."</p>})}
                <p>{format!("{} aprovados · {} reprovados · {} pendentes",d.summary.approved,d.summary.rejected,d.summary.pending)}</p>
                {(!d.summary.groups_without_evidence.is_empty()).then(||view!{
                    <p>"Grupos sem foto no período ou exceção aprovada"</p><ul>{groups}</ul>
                })}
            </section>
            <section class="record-section">
                <h2>"Comissão da obra"</h2>{commission}
                {(!d.commission_effective && !d.historical).then(||view!{
                    <p>"A conferência exige comissão válida no período e no dia do ato. Confira as designações, a habilitação e o vínculo de acesso."</p>
                })}
                {d.can_configure.then(||layout.commission_form())}
            </section>
            {layout.item_forms()}
            {layout.photos()}
            {layout.exceptions()}
            {layout.close_forms()}
            <details><summary>"Últimos 50 atos desta revisão"</summary><ol>{activity}</ol></details>
        }
    });
    let preserved = raw
        .iter()
        .filter(|(key, value)| {
            !value.trim().is_empty()
                && (matches!(key.as_str(), "note" | "reason") || key.ends_with("_function"))
        })
        .map(|(key, value)| {
            let label = match key.as_str() {
                "note" => "Observação",
                "reason" => "Motivo",
                _ => "Função informada",
            };
            view! {<dt>{label}</dt><dd>{value.clone()}</dd>}
        })
        .collect_view();
    shell(
        "Conferência de medições",
        view! {
            <header class="record-heading">
                <h1>"Conferência de medições"</h1><p>{model.organization.clone()}</p>
                <p>"Confira os serviços apurados, a comissão da obra e as evidências antes da decisão técnica."</p>
                <a class="secondary-button" href="/privado/medicoes">"Voltar às medições"</a>
            </header>
            {error.map(|message|view!{<p role="alert">{message.to_owned()}</p>})}
            {(error.is_some() && !raw.is_empty()).then(||view!{
                <details><summary>"Seu preenchimento, para copiar e revisar"</summary><dl>{preserved}</dl></details>
            })}
            {model.detail.is_none().then(||view!{
                <p>"Abra uma medição autorizada e escolha Conferência técnica para trabalhar na revisão correspondente."</p>
            })}
            {detail}
        },
    )
}
