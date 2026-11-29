//! Diário de obra em HTML nativo, sem depender da hidratação para registrar fatos.
use crate::projects::{area, display_date, display_instant, hidden, shell, text_field};
use canteiro_contracts::{reliability::ReliabilityScope, work_diary::*};
use canteiro_domain::{
    CivilDate, EntityId,
    work_diary::{DiaryInput, DiaryState, FIELD_LIMIT, MAX_PHOTOS},
};
use leptos::prelude::*;
use std::collections::BTreeMap;

const HUB: &str = "/privado/diario";
const COMMAND: &str = "/privado/diario/acao";
const UPLOAD: &str = "/privado/diario/foto";

#[derive(Default)]
pub struct NativeDiaryForm {
    pub fields: BTreeMap<String, String>,
    pub message: Option<String>,
    pub conflict: bool,
    pub pending_upload: Option<String>,
    pub keys: Vec<String>,
}

impl NativeDiaryForm {
    fn saved(&self, action: &str, name: &str) -> Option<String> {
        (self.fields.get("action").is_some_and(|v| v == action))
            .then(|| self.fields.get(name))
            .flatten()
            .cloned()
    }

    fn key(&self, action: &str, index: usize) -> String {
        self.saved(action, "operation_key")
            .or_else(|| self.keys.get(index).cloned())
            .unwrap_or_default()
    }

    fn value(&self, action: &str, name: &str, fallback: &str) -> String {
        self.saved(action, name)
            .unwrap_or_else(|| fallback.to_owned())
    }
}

pub fn day_url(work: EntityId, day: CivilDate, revision: Option<i64>) -> String {
    let version = revision.map_or_else(String::new, |v| format!("&revision={v}"));
    format!("{HUB}?work_id={work}&day={day}{version}")
}

fn copy_url(record: &WorkDiarySummary, document: EntityId, original: bool) -> String {
    format!(
        "/privado/diario/foto/{}/{}/{}/{}{}",
        record.work_id,
        record.day,
        record.revision,
        document,
        if original { "?original=true" } else { "" }
    )
}

fn report_url(record: &WorkDiarySummary) -> String {
    format!(
        "/privado/diario/relatorio/{}/{}/{}",
        record.work_id, record.day, record.revision
    )
}

fn action_name(action: &str) -> &'static str {
    match action {
        "create" => "Diário aberto",
        "save" => "Campos atualizados",
        "attach" => "Foto vinculada",
        "detach" => "Vínculo removido na revisão",
        "confirm" => "Revisão confirmada",
        "revise" => "Nova revisão aberta",
        _ => "Revisão registrada",
    }
}

fn print_content(record: &WorkDiaryView, private: bool) -> impl IntoView + use<> {
    let body = &record.body;
    let facts = [
        ("Responsável pelo registro", &body.input.responsible),
        ("Equipes e frentes de trabalho", &body.input.crews),
        ("Serviços executados", &body.input.services),
        ("Condições de trabalho e do tempo", &body.input.conditions),
        ("Impedimentos", &body.input.impediments),
    ]
    .into_iter()
    .map(|(label, value)| {
        let value = if value.is_empty() {
            "Não informado".to_owned()
        } else {
            value.to_string()
        };
        view! { <dt>{label}</dt><dd class="record-prewrap">{value}</dd> }
    })
    .collect_view();
    let photos = body.photos.iter().map(|photo| {
        let details = &photo.details;
        let sanitized = copy_url(&record.reference, photo.document_id, false);
        let original = private.then(||copy_url(&record.reference, photo.document_id, true));
        let caption = details.caption.clone();
        let place = details.place.clone();
        let day = display_date(details.captured_on);
        let subject = (!details.group.is_empty() || !details.service_id.is_empty()).then(|| {
            let group = (!details.group.is_empty()).then(||format!("Grupo {}",details.group));
            let service = (!details.service_id.is_empty()).then(||format!("Serviço {}",details.service_id));
            [group,service].into_iter().flatten().collect::<Vec<_>>().join(" · ")
        });
        let coordinate = private.then(||photo.coordinates.map(|c| {
            format!("Coordenadas do original: {}, {} (EXIF)", c.latitude, c.longitude)
        }).unwrap_or_else(||"Original sem coordenadas utilizáveis.".into()));
        let identity = private.then(||format!("Original: {} · SHA-256 {}",photo.file_name,photo.sha256));
        view! {
            <li><h3>{caption}</h3>
                <p>{format!("{place} · {day}")}</p>
                {subject.map(|text|view!{<p>{text}</p>})}
                {coordinate.map(|text|view!{<p>{text}</p>})}
                {identity.map(|text|view!{<p class="document-hash">{text}</p>})}
                <div class="history-actions">
                    <a class="secondary-button" href=sanitized>"Baixar cópia sem metadados"</a>
                    {original.map(|href|view!{<a class="secondary-button" href=href>"Baixar original privado"</a>})}
                </div>
            </li>
        }
    }).collect_view();
    let has_photos = !body.photos.is_empty();
    view! {
        <section class="section-card" aria-labelledby="diary-facts">
            <h2 id="diary-facts">"O que aconteceu no dia"</h2>
            <dl class="record-facts">{facts}</dl>
        </section>
        <section class="section-card" aria-labelledby="diary-photos">
            <h2 id="diary-photos">"Fotos desta revisão"</h2>
            {if has_photos {view!{<ul class="record-list">{photos}</ul>}.into_any()}
              else {view!{<p>"Nenhuma foto vinculada a esta revisão."</p>}.into_any()}}
        </section>
    }
}

pub fn report(data: &WorkDiaryPage) -> Option<String> {
    let work = data.work.as_ref()?;
    let view = data.view.as_ref()?;
    let record = &view.reference;
    let heading = format!("Diário de {} em {}", work.name, display_date(record.day));
    let link = day_url(record.work_id, record.day, Some(record.revision));
    let status = format!("Revisão {} · {}", record.revision, record.state.label());
    let contract = data
        .contracts
        .iter()
        .find(|c| c.id == record.contract_id)
        .map_or_else(|| "Contrato vinculado".to_owned(), |c| c.name.clone());
    let body = print_content(view, false);
    Some(shell(
        "Relatório diário",
        view! {
            <section class="section-card">
                <a href=link>"Voltar à revisão registrada"</a>
                <h1>{heading}</h1>
                <p>{contract}</p>
                <p>{status}</p>
            <p>"Os campos registrados e as fotos correspondem à revisão indicada."</p>
            </section>
            {body}
        },
    ))
}

fn base_fields(
    scope: &ReliabilityScope,
    data: &WorkDiaryPage,
    form: &NativeDiaryForm,
    record: &WorkDiarySummary,
    action: &str,
    index: usize,
) -> impl IntoView + use<> {
    let credential = hidden(scope, &data.csrf, &form.key(action, index));
    let expected = form.value(action, "expected_version", &record.revision.to_string());
    view! {
        {credential}
        <input type="hidden" name="work_id" value=record.work_id.to_string()/>
        <input type="hidden" name="day" value=record.day.to_string()/>
        <input type="hidden" name="contract_id" value=record.contract_id.to_string()/>
        <input type="hidden" name="expected_version" value=expected/>
        <input type="hidden" name="action" value=action.to_string()/>
    }
}

fn source_fields(
    values: &DiaryInput,
    form: &NativeDiaryForm,
    action: &str,
) -> impl IntoView + use<> {
    view! {
        {text_field("Responsável pelo registro","responsible",form.value(action,"responsible",&values.responsible),"text",false,180)}
        {area("Equipes e frentes de trabalho","crews",form.value(action,"crews",&values.crews),false,FIELD_LIMIT)}
        {area("Serviços executados","services",form.value(action,"services",&values.services),false,FIELD_LIMIT)}
        {area("Condições de trabalho e do tempo","conditions",form.value(action,"conditions",&values.conditions),false,FIELD_LIMIT)}
        {area("Impedimentos","impediments",form.value(action,"impediments",&values.impediments),false,FIELD_LIMIT)}
    }
}

fn preserved_fields(
    form: &NativeDiaryForm,
    work: Option<EntityId>,
    day: Option<CivilDate>,
) -> impl IntoView + use<> {
    let reopen = work.zip(day).map(|(work, day)| day_url(work, day, None));
    let action = form.fields.get("action").map_or("", String::as_str);
    let fields = if matches!(action, "create" | "save") {
        &[
            ("Responsável", "responsible"),
            ("Equipes", "crews"),
            ("Serviços", "services"),
            ("Condições", "conditions"),
            ("Impedimentos", "impediments"),
        ][..]
    } else if action == "upload" {
        &[
            ("Legenda", "caption"),
            ("Local", "place"),
            ("Data da captura", "captured_on"),
            ("Grupo", "group"),
            ("Serviço", "service_id"),
        ][..]
    } else {
        &[]
    };
    let items = fields
        .iter()
        .filter_map(|(label, name)| {
            form.saved(action, name).filter(|value| !value.is_empty()).map(|value| {
                (*label, crate::projects::textarea_content(&value))
            })
        })
        .map(|(label, content)| view! {
            <label class="record-field"><span>{label}</span><textarea readonly rows="2">{content}</textarea></label>
        })
        .collect_view();
    (form.conflict && !fields.is_empty()).then(|| view! {
        <details class="section-card" open>
            <summary>"Recuperar os campos enviados"</summary>
            <p>"Abra a versão atual em outra aba. Compare o conteúdo e copie os campos que ainda devem ser aplicados. Esses dados não foram salvos."</p>
            {reopen.map(|href| view! { <a class="secondary-button" href=href target="_blank" rel="noopener">"Abrir revisão atual em outra aba"</a> })}
            {items}
        </details>
    })
}

fn opening_form(
    scope: &ReliabilityScope,
    data: &WorkDiaryPage,
    form: &NativeDiaryForm,
    work: EntityId,
    day: CivilDate,
) -> impl IntoView + use<> {
    let credential = hidden(scope, &data.csrf, &form.key("create", 0));
    let selected = form.value("create", "contract_id", "");
    let contracts = data
        .contracts
        .iter()
        .map(|c| {
            let chosen = c.id.to_string() == selected;
            view! { <option value=c.id.to_string() selected=chosen>{c.name.clone()}</option> }
        })
        .collect_view();
    let fields = source_fields(&DiaryInput::default(), form, "create");
    view! {
        <form class="section-card record-form" method="post" action=COMMAND>
            <h2>"Abrir rascunho do dia"</h2>
            {credential}
            <input type="hidden" name="work_id" value=work.to_string()/>
            <input type="hidden" name="day" value=day.to_string()/>
            <input type="hidden" name="expected_version" value="0"/>
            <input type="hidden" name="action" value="create"/>
            <label class="record-field"><span>"Contrato com início autorizado"</span>
                <select name="contract_id" required><option value="">"Selecione o contrato"</option>{contracts}</select>
            </label>
            {fields}
            <button class="primary-button" type="submit">"Abrir rascunho"</button>
        </form>
    }
}

fn photo_form(
    scope: &ReliabilityScope,
    data: &WorkDiaryPage,
    form: &NativeDiaryForm,
    record: &WorkDiarySummary,
) -> impl IntoView + use<> {
    let target = base_fields(scope, data, form, record, "upload", 4);
    let pending = form.pending_upload.clone();
    let opened = form
        .fields
        .get("action")
        .is_some_and(|action| action == "upload");
    let group = form.value("upload", "group", "");
    let service = form.value("upload", "service_id", "");
    let show_subject = !group.is_empty() || !service.is_empty();
    let verb = if pending.is_some() {
        "Verificar novamente e vincular"
    } else {
        "Enviar para verificação"
    };
    let file = pending.clone().map_or_else(
        || view!{
            <label class="record-field"><span>"Foto original em JPEG ou PNG (até 5 MiB)"</span>
                <input type="file" name="file" accept="image/jpeg,image/png" required/>
            </label>
        }.into_any(),
        |id| view!{
            <input type="hidden" name="upload_id" value=id/>
            <p role="status">"Foto recebida. A verificação precisa terminar antes de vinculá-la ao diário."</p>
        }.into_any(),
    );
    view! {
        <details class="section-card diary-photo" open=opened>
            <summary>"Adicionar foto"</summary>
            <form class="record-form" method="post" action=UPLOAD enctype="multipart/form-data">
                {target}
                <p>"O arquivo é verificado antes do vínculo. A cópia para consulta não leva metadados da câmera."</p>
                {text_field("Legenda","caption",form.value("upload","caption",""),"text",true,500)}
                {text_field("Local na obra","place",form.value("upload","place",""),"text",true,180)}
                {text_field("Data da captura","captured_on",form.value("upload","captured_on",&record.day.to_string()),"date",true,10)}
                <details class="diary-extra" open=show_subject>
                    <summary>"Vincular grupo ou serviço (opcional)"</summary>
                    {text_field("Grupo","group",group,"text",false,250)}
                    {text_field("Identificador do serviço contratado","service_id",service,"text",false,120)}
                </details>
                {file}
                <button type="submit" class="primary-button">{verb}</button>
            </form>
        </details>
    }
}

fn current_actions(
    scope: &ReliabilityScope,
    data: &WorkDiaryPage,
    form: &NativeDiaryForm,
    record: &WorkDiaryView,
) -> impl IntoView + use<> {
    if !record.current {
        return ().into_any();
    }
    let summary = &record.reference;
    if summary.state == DiaryState::Confirmed {
        return data.may_edit.then(|| {
            let auth = base_fields(scope,data,form,summary,"revise",3);
            view! {
                <form class="section-card record-form" method="post" action=COMMAND>
                    <h2>"Corrigir por nova revisão"</h2>
                    <p>"A revisão confirmada e suas fotos continuam preservadas."</p>
                    {auth}
                    {text_field("Motivo da revisão","reason",form.value("revise","reason",""),"text",true,500)}
                    <button type="submit" class="secondary-button">"Abrir nova revisão"</button>
                </form>
            }
        }).into_any();
    }
    let editor = data.may_edit.then(|| {
        let auth = base_fields(scope, data, form, summary, "save", 1);
        let fields = source_fields(&record.body.input, form, "save");
        view! {
            <form class="section-card record-form" method="post" action=COMMAND>
                <h2>"Editar rascunho"</h2>
                {auth}
                {fields}
                <button type="submit" class="primary-button">"Salvar rascunho"</button>
            </form>
        }
    });
    let attach = (data.may_edit && record.body.photos.len() < MAX_PHOTOS)
        .then(|| photo_form(scope, data, form, summary));
    let detach = data.may_edit.then(||record.body.photos.iter().enumerate().map(|(i,photo)| {
        let auth = hidden(scope, &data.csrf, form.keys.get(5+i).map_or("",String::as_str));
        let document = photo.document_id.to_string();
        view! {
            <form class="record-form" method="post" action=COMMAND>
                {auth}
                <input type="hidden" name="work_id" value=summary.work_id.to_string()/>
                <input type="hidden" name="day" value=summary.day.to_string()/>
                <input type="hidden" name="contract_id" value=summary.contract_id.to_string()/>
                <input type="hidden" name="expected_version" value=summary.revision.to_string()/>
                <input type="hidden" name="action" value="detach"/>
                <input type="hidden" name="document_id" value=document/>
                <button type="submit" class="secondary-button">{format!("Remover vínculo: {}",photo.details.caption)}</button>
            </form>
        }
    }).collect_view());
    let confirmation = data.may_confirm.then(||{
        let auth = base_fields(scope,data,form,summary,"confirm",2);
        view! {
            <form class="section-card record-form" method="post" action=COMMAND>
                <h2>"Confirmar o diário"</h2>
                <p>"Confira a versão salva. A confirmação preserva os campos e os vínculos atuais. Ela não representa medição ou autorização de cobrança."</p>
                {auth}
                <button type="submit" class="primary-button">"Confirmar revisão salva"</button>
            </form>
        }
    });
    view! { {editor} {attach} {detach} {confirmation} }.into_any()
}

pub fn page(data: &WorkDiaryPage, form: &NativeDiaryForm) -> String {
    let feedback = form.message.as_ref().map(
        |message| view! { <p class="notice record-prewrap" role="status">{message.clone()}</p> },
    );
    let Some(scope) = data.context.as_ref() else {
        return shell(
            "Diário de obra",
            view! {
                <section class="section-card"><h1>"Diário de obra"</h1>{feedback}
                    <p>"Escolha a empresa antes de consultar as obras autorizadas."</p>
                    <a href="/organizacoes">"Escolher empresa"</a>
                </section>
            },
        );
    };
    let work = data.work.as_ref();
    let rescue = preserved_fields(form, work.map(|work| work.id), data.query.day);
    let work_options = data.works.iter().map(|option|{
        let selected = work.is_some_and(|w|w.id==option.id);
        view! {<option value=option.id.to_string() selected=selected>{option.name.clone()}</option>}
    }).collect_view();
    let title = work.map_or_else(
        || "Diário de obra".to_owned(),
        |work| format!("Diário de {}", work.name),
    );
    let filters = work.map(|work| {
        let shown = data.query.day.map(|d| d.to_string()).unwrap_or_default();
        let from = data.query.from.map(|d| d.to_string()).unwrap_or_default();
        let to = data.query.to.map(|d| d.to_string()).unwrap_or_default();
        view! {
            <section class="section-card" aria-labelledby="diary-find">
                <h2 id="diary-find">"Consultar o período ou abrir um dia"</h2>
                <form class="record-form" action=HUB method="get">
                    <input type="hidden" name="work_id" value=work.id.to_string()/>
                    {text_field("De","from",from,"date",false,10)}
                    {text_field("Até","to",to,"date",false,10)}
                    <button class="secondary-button" type="submit">"Filtrar período"</button>
                </form>
                <form class="record-form" action=HUB method="get">
                    <input type="hidden" name="work_id" value=work.id.to_string()/>
                    {text_field("Dia da obra","day",shown,"date",true,10)}
                    <button class="secondary-button" type="submit">"Abrir dia"</button>
                </form>
            </section>
        }
    });
    let daily = if let Some(record) = data.view.as_ref() {
        let title = format!(
            "{} · revisão {}",
            display_date(record.reference.day),
            record.reference.revision
        );
        let heading = record.reference.state.label();
        let report = report_url(&record.reference);
        let history = record.history.iter().map(|item|{
            let href = day_url(record.reference.work_id,record.reference.day,Some(item.revision));
            let author = item.actor.map(|id|format!("Conta {id}"));
            let why = item.reason.clone();
            let history_label = format!("Revisão {} · {}",item.revision,item.state.label());
            let date = display_instant(&item.recorded_at);
            view! { <li><a href=href>{history_label}</a> <span>{format!("{} · {date}",action_name(&item.action))}</span>
                {author.map(|author|view!{<span>{author}</span>})}
                {why.map(|text|view!{<p>{text}</p>})}
            </li> }
        }).collect_view();
        let older = record.previous_history.map(|version| {
            format!(
                "{}&history_before={version}",
                day_url(
                    record.reference.work_id,
                    record.reference.day,
                    Some(record.reference.revision)
                )
            )
        });
        let actions = current_actions(scope, data, form, record);
        let content = print_content(record, data.may_read_original);
        let back = (!record.current)
            .then(|| day_url(record.reference.work_id, record.reference.day, None));
        view! {
            <section class="section-card">
                <h2>{title}</h2><p><strong>{heading}</strong></p>
                <div class="history-actions">
                    <a class="secondary-button" href=report>"Abrir relatório desta revisão"</a>
                    {back.map(|href|view!{<a class="secondary-button" href=href>"Ver revisão atual"</a>})}
                </div>
            </section>
            {content}
            {actions}
            <section class="section-card">
                <h2>"Histórico de revisões"</h2>
                <ul class="record-list">{history}</ul>
                {older.map(|href|view!{<a href=href>"Ver revisões anteriores"</a>})}
            </section>
        }.into_any()
    } else if let Some((work, day)) = work.zip(data.query.day) {
        let can_open = data.may_edit && !data.contracts.is_empty();
        let form = can_open.then(|| opening_form(scope, data, form, work.id, day));
        view! {
            <section class="section-card"><h2>{display_date(day)}</h2><p>
                {if can_open { "Nenhum diário acessível neste dia. Você pode abrir um rascunho." }
                 else { "Não há diário publicado para esta seleção. Para abrir um rascunho, confira a ordem de início e suas permissões." }}
            </p></section>
            {form}
        }.into_any()
    } else {
        ().into_any()
    };
    let listing = work.map(|work| {
        let items = data.rows.iter().map(|row|{
            let href = day_url(row.work_id,row.day,None);
            view!{<li><a href=href>{display_date(row.day)}</a><span>{format!(" · {} · revisão {}",row.state.label(),row.revision)}</span></li>}
        }).collect_view();
        let next = data.next_before.map(|before|{
            let mut url = format!("{HUB}?work_id={}&before={before}",work.id);
            if let Some(from) = data.query.from { url.push_str(&format!("&from={from}")); }
            if let Some(to) = data.query.to { url.push_str(&format!("&to={to}")); }
            url
        });
        view!{
            <section class="section-card"><h2>"Registros por data"</h2>
                {if data.rows.is_empty() {view!{<p>"Nenhum registro disponível no período."</p>}.into_any()}
                 else {view!{<ul class="record-list">{items}</ul>}.into_any()}}
                {next.map(|href|view!{<a class="secondary-button" href=href>"Ver datas anteriores"</a>})}
            </section>
        }
    });
    let sticky = work.zip(data.query.day).map(|(work,day)| {
        let date = display_date(day);
        let name = work.name.clone();
        let reference = data.view.as_ref().map(|view| format!(" · revisão {}", view.reference.revision)).unwrap_or_default();
        view! { <aside class="diary-current" aria-label="Contexto do diário"><strong>{name}</strong><span>{format!("{date}{reference}")}</span></aside> }
    });
    shell(
        "Diário de obra",
        view! {
        <style>{include_str!("../../../style/work_diary.css")}</style>
        <div class="work-diary">
            <section class="section-card">
                <h1>{title}</h1><p>{data.organization_name.clone()}</p>
            <p>"Abra um diário por obra e dia. Cada revisão confirmada preserva os fatos e as fotos registrados."</p>
                {feedback}
                <form class="record-form" action=HUB method="get">
                    <label class="record-field"><span>"Obra"</span>
                        <select name="work_id" required><option value="">"Selecione a obra"</option>{work_options}</select>
                    </label>
                    <button class="secondary-button" type="submit">"Trocar obra"</button>
                </form>
            </section>
        {sticky}
            {filters}
        {rescue}
            {daily}
            {listing}
        </div>
        },
    )
}
