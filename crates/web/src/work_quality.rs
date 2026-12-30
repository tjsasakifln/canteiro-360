//! Fluxo de qualidade renderizado no servidor e utilizável pelo teclado.
use crate::projects::{
    area, context_changed, display_date, display_instant, hidden, shell, text_field,
};
use canteiro_contracts::{reliability::ReliabilityScope, work_quality::*};
use canteiro_domain::{
    EntityId, EntityVersion,
    work_quality::{QualityAttachment, QualityAttachmentKind, QualityKind},
};
use leptos::prelude::*;
use std::{cell::RefCell, collections::BTreeMap};

pub struct QualityPage {
    pub context: QualityContext,
    pub work: Option<EntityId>,
    pub contract: Option<EntityId>,
    pub occurrence: Option<EntityId>,
    pub new_occurrence: String,
    pub operation_keys: Vec<String>,
    pub error: Option<String>,
    pub draft: BTreeMap<String, String>,
}

fn choices(items: &[QualityChoice], selected: &str, empty: &str) -> impl IntoView + use<> {
    let selected = selected.to_owned();
    let items = items.to_vec();
    let empty = empty.to_owned();
    view! {<option value="">{empty}</option>{items.into_iter().map(move|v|{
        let chosen=v.id==selected;view!{<option value=v.id selected=chosen>{v.name}</option>}
    }).collect_view()}}
}

fn draft_reference(docs: &[QualityAttachment], kind: QualityAttachmentKind) -> String {
    docs.iter()
        .filter(|a| a.kind == kind)
        .map(|a| format!("{} {}", a.document_id, a.version.get()))
        .collect::<Vec<_>>()
        .join("\n")
}

struct WorkPage<'a> {
    ctx: &'a QualityContext,
    scope: &'a ReliabilityScope,
    work: EntityId,
    contract: EntityId,
    operations: RefCell<Vec<String>>,
    draft: &'a BTreeMap<String, String>,
}
impl WorkPage<'_> {
    fn base(&self) -> String {
        format!(
            "/privado/qualidade?obra={}&contrato={}",
            self.work, self.contract
        )
    }
    fn retrying(&self, id: &str, action: &str) -> bool {
        self.draft.get("occurrence_id").is_some_and(|i| i == id)
            && self.draft.get("action").is_some_and(|a| a == action)
    }
    fn value(&self, id: &str, action: &str, key: &str, fallback: String) -> String {
        if self.retrying(id, action) {
            self.draft.get(key).cloned().unwrap_or(fallback)
        } else {
            fallback
        }
    }
    fn fields(
        &self,
        id: String,
        version: Option<EntityVersion>,
        action: &str,
    ) -> impl IntoView + use<> {
        let action = action.to_owned();
        let work = self.work.to_string();
        let contract = self.contract.to_string();
        let key = self.value(
            &id,
            &action,
            "operation_key",
            self.operations.borrow_mut().pop().unwrap_or_default(),
        );
        let fields = hidden(self.scope, &self.ctx.csrf, &key);
        let latest = version.map_or_else(String::new, |v| v.get().to_string());
        let expected = self.value(&id, &action, "expected_version", latest.clone());
        let stale = expected != latest;
        let to_latest = format!("{}&ocorrencia={id}", self.base());
        let stage = if version.is_some() {
            "existing"
        } else {
            "create"
        };
        view! { {fields}
            {stale.then(||view!{<p class="record-notice" role="status">"Seu preenchimento permanece na revisão anterior e não será aplicado automaticamente. "
                <a href=to_latest target="_blank" rel="noopener">"Abra a revisão atual em outra aba"</a>
                " e, após conferir as diferenças, copie para lá apenas o que deseja reaplicar."
            </p>})}
            <input type="hidden" name="work_id" value=work/><input type="hidden" name="contract_id" value=contract/>
            <input type="hidden" name="occurrence_id" value=id/><input type="hidden" name="expected_version" value=expected/>
            <input type="hidden" name="action" value=action/><input type="hidden" name="form_stage" value=stage/>
        }
    }
    fn file_list(
        &self,
        id: EntityId,
        version: EntityVersion,
        files: &[QualityAttachment],
    ) -> impl IntoView + use<> {
        let prefix = format!(
            "/api/work-quality/{}/{}/{}/{}/attachments",
            self.work,
            self.contract,
            id,
            version.get()
        );
        let suffix = format!(
            "organization_id={}&context_version={}",
            self.scope.organization_id, self.scope.context_version
        );
        let files = files.to_vec();
        view! {<ul class="record-plain-list">{files.into_iter().map(move|a|{
            let name=match a.kind{QualityAttachmentKind::FormalReport=>"Relatório PDF",QualityAttachmentKind::Photo=>"Fotografia",QualityAttachmentKind::Evidence=>"Evidência"};
            let label=format!("{name} · versão {}",a.version.get());
            let href=format!("{prefix}/{}/{}?{suffix}",a.document_id,a.version.get());
            view!{<li><a href=href>{label}</a></li>}
        }).collect_view()}</ul>}
    }
    fn attachments_reference(&self) -> impl IntoView + use<> {
        let docs = self.ctx.documents.clone();
        view! {<details><summary>"Consultar identificadores dos documentos da obra"</summary>
            <p>"Copie a referência desejada. Cada anexo ocupa uma linha. Só aparecem versões já verificadas; use Documentos para carregar novos arquivos."</p>
            <p><a href="/documentos">"Abrir Documentos"</a></p>
            {docs.into_iter().map(|d|view!{<label class="record-field"><span>{d.name}</span><input type="text" readonly value=d.id/></label>}).collect_view()}
        </details>}
    }
    fn edit(&self, id: String, record: Option<&QualityStaffView>) -> impl IntoView + use<> {
        let d = record.map(|r| &r.revision.draft);
        let value = |key: &str, fallback: String| self.value(&id, "save", key, fallback);
        let text =
            |key: &str, label: &str, default: String, kind: &str, require: bool, max: usize| {
                text_field(label, key, value(key, default), kind, require, max)
            };
        let field = |key: &str, label: &str, default: String, require: bool, max: usize| {
            area(label, key, value(key, default), require, max)
        };
        let docs = d.map_or(&[][..], |d| &d.attachments[..]);
        let responsible = value(
            "responsible",
            d.map_or_else(String::new, |d| d.responsible.to_string()),
        );
        let service = value(
            "service_id",
            d.and_then(|d| d.service_id.clone()).unwrap_or_default(),
        );
        let people = choices(
            &self.ctx.people,
            &responsible,
            "Selecione a pessoa responsável",
        );
        let services = choices(&self.ctx.services, &service, "Sem vínculo com serviço");
        let reference = |v: Option<canteiro_domain::work_quality::RelatedRevision>| {
            v.map_or_else(String::new, |v| format!("{} {}", v.id, v.version.get()))
        };
        let kind = value(
            "kind",
            d.map_or_else(
                || "nonconformity".into(),
                |v| {
                    if v.kind == QualityKind::Warning {
                        "warning".into()
                    } else {
                        "nonconformity".into()
                    }
                },
            ),
        );
        let retry = self.retrying(&id, "save");
        let fields = self.fields(id.clone(), record.map(|r| r.version), "save");
        let warning = kind == "warning";
        view! {<details open=retry><summary>{if record.is_some(){"Editar em nova revisão"}else{"Registrar ocorrência"}}</summary>
            <form method="post" action="/privado/qualidade/acao" class="record-form">{fields}
                <label class="record-field"><span>"Tipo"</span><select name="kind" required><option value="nonconformity" selected=!warning>"Não conformidade"</option><option value="warning" selected=warning>"Advertência"</option></select></label>
                {text("title","Título",d.map_or_else(String::new,|d|d.title.clone()),"text",true,160)}
                {field("facts","Fatos observados",d.map_or_else(String::new,|d|d.facts.clone()),true,4000)}
                {field("requirement","Requisito de qualidade (obrigatório para não conformidade)",d.map_or_else(String::new,|d|d.requirement.clone()),false,2000)}
                {text("occurred_on","Data do fato",d.map_or_else(String::new,|d|d.occurred_on.to_string()),"date",true,10)}
                {text("due_on","Prazo",d.map_or_else(String::new,|d|d.due_on.to_string()),"date",true,10)}
                <label class="record-field"><span>"Responsável"</span><select name="responsible" required>{people}</select></label>
                <label class="record-field"><span>"Serviço contratado (opcional)"</span><select name="service_id">{services}</select></label>
                <fieldset><legend>"Referências da obra"</legend>
                    {text("project","Projeto e versão (separados por espaço)",reference(d.and_then(|d|d.project)),"text",false,60)}
                    {text("diary","Diário e revisão confirmada (separados por espaço)",reference(d.and_then(|d|d.diary)),"text",false,60)}
                </fieldset>
                <fieldset><legend>"Documentos da obra"</legend>{self.attachments_reference()}
                    {field("evidence_docs","Evidências (obrigatórias para não conformidade)",draft_reference(docs,QualityAttachmentKind::Evidence),false,1300)}
                    {field("photos","Fotografias (uma referência por linha)",draft_reference(docs,QualityAttachmentKind::Photo),false,1300)}
                    {text("report","Relatório PDF (obrigatório antes de enviar advertência)",draft_reference(docs,QualityAttachmentKind::FormalReport),"text",false,60)}
                </fieldset>
                {text("reason","Motivo do registro",String::new(),"text",true,500)}
                <button class="primary-button" type="submit">{if record.is_some(){"Salvar nova revisão"}else{"Registrar ocorrência"}}</button>
            </form>
        </details>}
    }
    fn staff(&self, row: &QualityStaffView) -> impl IntoView + use<> {
        let id = row.id.to_string();
        let d = &row.revision.draft;
        let history = format!("{}&ocorrencia={}", self.base(), row.id);
        let kind = d.kind.label();
        let status = if row.revision.acceptance.is_some() {
            "Encerrada com aceite técnico"
        } else if row.revision.correction.is_some() {
            "Aguardando aceite técnico"
        } else if row.dispatch.is_some() {
            "Advertência publicada para a contratada"
        } else if d.kind == QualityKind::Warning {
            "Advertência não enviada"
        } else {
            "Correção pendente"
        };
        let title = d.title.clone();
        let facts = d.facts.clone();
        let req = d.requirement.clone();
        let recorded = display_instant(&row.recorded_at);
        let due = display_date(d.due_on);
        let occurred = display_date(d.occurred_on);
        let why = row.reason.clone();
        let assigned = row.responsible_name.clone();
        let files = self.file_list(row.id, row.version, &d.attachments);
        let correction=row.revision.correction.as_ref().map(|c|{
            let evidence=self.file_list(row.id,row.version,&c.evidence);
            view!{<h4>"Correção apresentada"</h4><p class="record-prewrap">{c.description.clone()}</p>{evidence}}.into_any()
        });
        let accepted = row.revision.acceptance.as_ref().map(
            |a| view! {<h4>"Decisão de aceite"</h4><p class="record-prewrap">{a.note.clone()}</p>},
        );
        let trace = row.dispatch.as_ref().map(dispatch);
        let edit = row
            .can_edit
            .then(|| self.edit(id.clone(), Some(row)).into_any());
        let correct=row.can_correct.then(||{
            let fields=self.fields(id.clone(),Some(row.version),"correct");
            let value=|key:&str|self.value(&id,"correct",key,String::new());
            view!{<details open=self.retrying(&id,"correct")><summary>"Apresentar correção"</summary>
                <form class="record-form" method="post" action="/privado/qualidade/acao">{fields}
                    {area("O que foi corrigido","correction",value("correction"),true,4000)}
                    {self.attachments_reference()}
                    {area("Evidências da correção","correction_evidence",value("correction_evidence"),false,1300)}
                    {area("Fotos da correção","correction_photos",value("correction_photos"),false,1300)}
                    {text_field("Motivo","reason",value("reason"),"text",true,500)}
                    <button class="primary-button" type="submit">"Salvar correção para conferência"</button>
                </form></details>}.into_any()
        });
        let accept=row.can_accept.then(||{
            let fields=self.fields(id.clone(),Some(row.version),"accept");let value=|key|self.value(&id,"accept",key,String::new());
            view!{<details open=self.retrying(&id,"accept")><summary>"Conferir e encerrar"</summary><form class="record-form" method="post" action="/privado/qualidade/acao">{fields}
                {area("Decisão e evidência conferida","note",value("note"),true,2000)}
                {text_field("Motivo","reason",value("reason"),"text",true,500)}
                <button class="primary-button" type="submit">"Dar aceite técnico e encerrar"</button>
            </form></details>}.into_any()
        });
        let send=row.can_dispatch.then(||{
            let fields=self.fields(id.clone(),Some(row.version),"dispatch");let value=|key|self.value(&id,"dispatch",key,String::new());
            let candidates=choices(&self.ctx.recipients,&value("recipient"),"Selecione o contato da contratada");
            view!{<details open=self.retrying(&id,"dispatch")><summary>"Autorizar envio da advertência"</summary><form class="record-form" method="post" action="/privado/qualidade/acao">{fields}
                <p>"A conta escolhida terá acesso a esta revisão. O e-mail não leva fatos, fotos ou relatório."</p>
                <label class="record-field"><span>"Destinatário"</span><select name="recipient" required>{candidates}</select></label>
                {text_field("Repita o endereço para confirmar","confirmed_email",value("confirmed_email"),"email",true,254)}
                {text_field("Motivo","reason",value("reason"),"text",true,500)}
                <button class="primary-button" type="submit">"Publicar e agendar aviso por e-mail"</button>
            </form></details>}.into_any()
        });
        view! {<article class="record-summary"><p class="record-status">{format!("{kind} · {status}")}</p><h3>{title}</h3>
            <dl><dt>"Prazo"</dt><dd>{due}</dd><dt>"Responsável"</dt><dd>{assigned}</dd><dt>"Data do fato"</dt><dd>{occurred}</dd><dt>"Registro"</dt><dd>{recorded}</dd><dt>"Motivo"</dt><dd>{why}</dd></dl>
            <p class="record-prewrap">{facts}</p>{(!req.is_empty()).then(||view!{<p class="record-prewrap">{format!("Requisito: {req}")}</p>})}{files}
            <p><a href=history>{format!("Histórico da ocorrência · revisão {}",row.version.get())}</a></p>
            {correction}{accepted}{trace}{edit}{correct}{accept}{send}
        </article>}
    }
    fn recipient(&self, row: &QualityRecipientView) -> impl IntoView + use<> {
        let id = row.id.to_string();
        let exact = row.version;
        let history = format!("{}&ocorrencia={}", self.base(), row.id);
        let title = row.title.clone();
        let facts = row.facts.clone();
        let due = display_date(row.due_on);
        let occurred = display_date(row.occurred_on);
        let answer = row.answer.clone();
        let files = self.file_list(row.id, exact, &row.attachments);
        let form = row.can_reply.then(|| {
            let fields = self.fields(id.clone(), Some(exact), "reply");
            let value = self.value(&id, "reply", "answer", String::new());
            view! {<form class="record-form" method="post" action="/privado/qualidade/acao">{fields}
                <input type="hidden" name="reason" value="Resposta da conta destinatária"/>
                {area("Sua resposta a esta revisão","answer",value,true,2000)}
                <button class="primary-button" type="submit">"Enviar resposta"</button>
            </form>}
            .into_any()
        });
        view! {<article class="record-summary"><p class="record-status">{format!("Advertência dirigida à sua conta · revisão {}",exact.get())}</p>
            <h3>{title}</h3><dl><dt>"Data do fato"</dt><dd>{occurred}</dd><dt>"Prazo"</dt><dd>{due}</dd></dl>
            <p class="record-prewrap">{facts}</p>{files}
            <p><a href=history>"Revisões endereçadas à sua conta"</a></p>
            {answer.map(|v|view!{<h4>"Sua resposta registrada"</h4><p class="record-prewrap">{v}</p>})}{form}
        </article>}
    }
}

fn dispatch(trace: &QualityDispatchView) -> impl IntoView + use<> {
    let mail = trace.recipient_email.clone();
    let queued = display_instant(&trace.queued_at);
    let hash = trace.snapshot_hash.clone();
    let report = trace.report_hash.clone();
    let answer = trace.answer.clone();
    let events = trace.delivery.clone();
    view! {<details><summary>"Envio e comprovantes desta revisão"</summary>
        <dl><dt>"Destinatário confirmado"</dt><dd>{mail}</dd><dt>"Envio autorizado em"</dt><dd>{queued}</dd><dt>"SHA-256 da revisão"</dt><dd>{hash}</dd><dt>"SHA-256 do PDF"</dt><dd>{report}</dd></dl>
        <p>"Aceite do provedor não comprova leitura do destinatário."</p>
        <ul class="record-plain-list">{events.into_iter().map(|e|{
            let status=match e.event.as_str(){"started"=>"Tentativa iniciada","provider_accepted"=>"Aceito pelo provedor","unconfirmed"=>"Sem confirmação, aguardando nova tentativa","timed_out"=>"Reserva expirou sem confirmação","expired"=>"Tentativas encerradas","cancelled"=>"Cancelado após revalidar destinatário e autorização",_=>"Situação indisponível"};
            view!{<li>{format!("{} · {} · {}",e.attempt,status,display_instant(&e.at))}{e.provider_receipt.map(|v|view!{<span>{format!(" · Recibo {v}")}</span>})}</li>}
        }).collect_view()}</ul>
        {answer.map(|v|view!{<h4>"Resposta recebida"</h4><p class="record-prewrap">{v}</p>})}
    </details>}
}

pub fn rescued_form(draft: BTreeMap<String, String>) -> String {
    crate::projects::preserved_context_page(
        "Qualidade da obra",
        "empresa da edição original",
        draft,
    )
}

pub fn render(page: QualityPage) -> String {
    if context_changed(&page.draft, page.context.context.as_ref()) {
        return rescued_form(page.draft);
    }
    let Some(scope) = page.context.context.as_ref() else {
        return shell(
            "Qualidade da obra",
            view! {<h1>"Qualidade da obra"</h1><p>"Selecione uma empresa para consultar ocorrências e advertências."</p><a href="/organizacoes">"Abrir seleção de empresas"</a>},
        );
    };
    let company = page.context.organization_name.clone();
    let chosen_work = page.work.map_or_else(String::new, |v| v.to_string());
    let chosen_contract = page.contract.map_or_else(String::new, |v| v.to_string());
    let works = choices(&page.context.works, &chosen_work, "Selecione a obra");
    let contracts = choices(
        &page.context.contracts,
        &chosen_contract,
        "Selecione o contrato",
    );
    let show_contract = page.work.is_some();
    let has_contracts = !page.context.contracts.is_empty();
    let output=page.work.zip(page.contract).map(|(work,contract)|{
        let screen=WorkPage{ctx:&page.context,scope,work,contract,operations:RefCell::new(page.operation_keys.clone()),draft:&page.draft};
        let new=page.context.can_create && page.occurrence.is_none();
        let create=new.then(||{
            let id=if page.draft.get("form_stage").is_some_and(|v|v=="create") {
                page.draft.get("occurrence_id").cloned().unwrap_or(page.new_occurrence.clone())
            }else{page.new_occurrence.clone()};
            screen.edit(id,None).into_any()
        });
        let rows=page.context.rows.iter().map(|row|match row {
            QualityView::Staff(row)=>screen.staff(row).into_any(),QualityView::Recipient(row)=>screen.recipient(row).into_any(),
        }).collect_view();
        let empty=page.context.rows.is_empty();let base=screen.base();
        view!{<section class="foundation-card"><h2>{if page.context.staff {"Ocorrências e prazos"}else{"Advertências da sua conta"}}</h2>
            {page.occurrence.map(|_|view!{<p><a href=base>"Voltar à lista desta obra"</a></p>})}{create}
            {empty.then(||view!{<p>"Nenhum registro disponível neste filtro."</p>})}
            <div class="record-cards">{rows}</div>
        </section>}.into_any()
    });
    let preservation = (page.error.is_some() && !page.draft.is_empty()).then(|| {
        let saved = page.draft.iter().filter(|(k,_)|matches!(k.as_str(),"title"|"facts"|"requirement"|"occurred_on"|"due_on"|"reason"|"project"|"diary"|"evidence_docs"|"photos"|"report"|"correction"|"correction_evidence"|"correction_photos"|"note"|"answer")).map(|(k,v)| {
            let label= match k.as_str(){"title"=>"Título","facts"=>"Fatos observados","requirement"=>"Requisito","occurred_on"=>"Data do fato","due_on"=>"Prazo","reason"=>"Motivo","project"=>"Projeto","diary"=>"Diário","evidence_docs"=>"Evidências","photos"=>"Fotografias","report"=>"Relatório","correction"=>"Correção","correction_evidence"=>"Evidências da correção","correction_photos"=>"Fotografias da correção","note"=>"Decisão",_=>"Resposta"};
            view!{<dt>{label}</dt><dd class="record-prewrap">{v.clone()}</dd>}
        }).collect_view();
        view!{<details class="record-notice"><summary>"Conferir seu preenchimento preservado"</summary><dl>{saved}</dl></details>}
    });
    shell(
        "Qualidade da obra",
        view! {
            <div class="record-heading"><h1>"Qualidade da obra"</h1><p>{company}</p>
                <p>"Registre fatos e ações corretivas ou consulte advertências dirigidas à sua conta. Esses atos não alteram medições, valores, multas ou pagamentos."</p>
            </div>
            {page.error.map(|e|view!{<p class="record-notice" role="alert">{e}</p>})}{preservation}
            <section class="foundation-card"><h2>"Filtrar por obra e contrato"</h2>
                <form method="get" action="/privado/qualidade" class="record-inline-form">
                    <label class="record-field"><span>"Obra"</span><select name="obra" required>{works}</select></label>
                    <button class="secondary-button" type="submit">"Carregar contratos desta obra"</button>
                </form>
                {show_contract.then(||if has_contracts {view!{<form method="get" action="/privado/qualidade" class="record-inline-form">
                    <input type="hidden" name="obra" value=chosen_work/><label class="record-field"><span>"Contrato"</span><select name="contrato" required>{contracts}</select></label>
                    <button class="secondary-button" type="submit">"Consultar qualidade"</button></form>}.into_any()
                }else{view!{<p>"Não há contratos com ocorrências disponíveis para seu acesso nesta obra."</p>}.into_any()})}
            </section>{output}
        },
    )
}

#[cfg(test)]
mod tests;
