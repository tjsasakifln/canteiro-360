//! Diário de obra, fotos e registros de campo (issue 28). A tela mostra o que o servidor
//! liberou e monta os pedidos; datas permitidas, atos, bloqueios, a coordenada lida do
//! arquivo e o resumo de cada revisão vêm prontos do servidor, que confere tudo de novo.
//! O que foi digitado fica na tela quando o servidor recusa ou a rede falha.
use crate::prototype::encode_query as encode;
use crate::quotations::focus;
use crate::quotations::model::{Failure, later, new_key, request};
use canteiro_contracts::field_diary::*;
use canteiro_contracts::parties::Choice;
use leptos::{ev, prelude::*};
use leptos_meta::Title;
use std::collections::BTreeMap;

#[derive(Clone, Copy)]
struct D {
    state: RwSignal<Option<DiaryState>>,
    csrf: RwSignal<String>,
    ready: RwSignal<bool>,
    busy: RwSignal<bool>,
    error: RwSignal<Option<Failure>>,
    message: RwSignal<String>,
    vals: RwSignal<BTreeMap<String, String>>,
    teams: RwSignal<Vec<TeamInput>>,
    services: RwSignal<Vec<ServiceInput>>,
    people: RwSignal<Vec<String>>,
    /// Folha, revisão e instante pedidos no endereço da consulta.
    query: RwSignal<(String, String, String, String)>,
    progress: RwSignal<Option<u32>>,
    key: StoredValue<Option<(String, String)>>,
    /// Folha e revisão cujo conteúdo está no formulário.
    loaded: StoredValue<(String, i32, i64)>,
    /// A próxima recarga vem de uma recusa: o formulário não é substituído.
    keep: StoredValue<bool>,
    /// O formulário mantém o que foi digitado e o resumo mostra o gravado agora por outra
    /// pessoa (revisão 028, B1).
    kept: RwSignal<bool>,
    /// Enviar com o formulário diferente do gravado pede um segundo clique, depois do
    /// aviso de que o digitado não vai (revisão 028-fix, m-B).
    unsaved_ok: StoredValue<Option<DiaryContent>>,
}

fn d() -> D {
    expect_context::<D>()
}

impl D {
    fn work(self) -> Option<WorkDiary> {
        self.state.with(|s| s.as_ref().and_then(|s| s.work.clone()))
    }
    fn get(self, id: &str) -> String {
        self.vals
            .with_untracked(|m| m.get(id).cloned().unwrap_or_default())
    }
    fn set(self, id: &str, v: String) {
        self.vals.update(|m| {
            m.insert(id.into(), v);
        });
    }
    fn context(self) -> Option<DiaryContext> {
        self.state.with_untracked(|s| {
            s.as_ref().and_then(|s| {
                s.organization.as_ref().map(|o| DiaryContext {
                    organization_id: o.id.clone(),
                    context_version: s.context_version,
                })
            })
        })
    }
    fn path(self) -> String {
        let (w, d, r, at) = self.query.get_untracked();
        let mut p = String::from("/api/diario-obra/contexto");
        let mut sep = '?';
        for (k, v) in [("obra", w), ("diario", d), ("revisao", r), ("em", at)] {
            if !v.is_empty() {
                p.push(sep);
                p.push_str(&format!("{k}={}", encode(&v)));
                sep = '&';
            }
        }
        p
    }
    fn accept(self, r: DiaryResponse) {
        self.csrf.set(r.csrf);
        let fresh = r
            .state
            .work
            .as_ref()
            .and_then(|w| w.detail.as_ref())
            .map(|d| (d.id.clone(), d.shown.number, d.version));
        // Conteúdo novo do servidor substitui o formulário só quando muda a folha, a
        // revisão ou a versão (gravação concluída). Depois de uma recusa, com o rascunho
        // ainda aberto, o formulário fica como a pessoa digitou e o resumo mostra à parte
        // o que foi gravado agora (revisão 028, B1).
        let keep = self.keep.get_value()
            && r.state
                .work
                .as_ref()
                .and_then(|w| w.detail.as_ref())
                .is_some_and(|d| d.actions.iter().any(|a| a == "save"));
        self.keep.set_value(false);
        self.kept
            .set(keep && fresh.is_some() && fresh != Some(self.loaded.get_value()));
        if keep && let Some(f) = fresh.clone() {
            self.loaded.set_value(f);
        } else if let Some(f) = fresh
            && f != self.loaded.get_value()
        {
            let c = r
                .state
                .work
                .as_ref()
                .and_then(|w| w.detail.as_ref())
                .map(|d| d.shown.content.clone())
                .unwrap_or_default();
            self.vals
                .update(|m| m.retain(|k, _| !k.starts_with("fd-c-")));
            self.set("fd-c-wm", c.weather_morning);
            self.set("fd-c-wa", c.weather_afternoon);
            self.set("fd-c-site", c.site_condition);
            self.set("fd-c-notes", c.notes);
            self.set("fd-c-imp", c.impediments.join("\n"));
            self.teams.set(c.teams);
            self.services.set(c.services);
            self.people.set(c.responsibles);
            self.loaded.set_value(f);
        }
        if let Some(w) = &r.state.work {
            let detail = w.detail.as_ref().map(|d| d.id.clone()).unwrap_or_default();
            self.query.update(|q| {
                q.0.clone_from(&w.work_id);
                q.1 = detail;
            });
        }
        self.state.set(Some(r.state));
        self.ready.set(true);
    }
    fn failed(self, e: Failure) {
        if e.code == "session_expired" {
            self.ready.set(false);
        }
        if e.code == "operation_key_reused" {
            self.key.set_value(None);
        }
        let reload = matches!(
            e.code.as_str(),
            "context_changed" | "csrf_invalid" | "version_conflict" | "field_diary_exists"
        );
        self.message.set(String::new());
        self.error.set(Some(e));
        later(|| focus("fd-feedback"));
        if reload {
            self.keep.set_value(true);
            self.load();
        }
    }
    fn load(self) {
        let path = self.path();
        self.busy.set(true);
        leptos::task::spawn_local(async move {
            let done = request::<DiaryResponse>(&path, None, None, None).await;
            self.busy.set(false);
            match done {
                Ok(r) => self.accept(r),
                Err(e) if e.code == "network_unavailable" => self.ready.set(false),
                Err(e) => self.failed(e),
            }
        });
    }
    fn open(self, work: String, diary: String, revision: String, at: String) {
        self.query.set((work, diary, revision, at));
        self.error.set(None);
        self.load();
    }
    fn local(self, message: &str, target: &'static str) {
        self.message.set(String::new());
        self.error.set(Some(Failure {
            code: "invalid_input".into(),
            message: message.into(),
        }));
        later(move || focus(target));
    }
    fn post(self, command: DiaryCommand, clear: &'static str) {
        if self.busy.get_untracked() {
            return;
        }
        let Ok(body) = serde_json::to_string(&command) else {
            return;
        };
        // Repetir o mesmo pedido (tempo esgotado) usa a mesma chave: o servidor não duplica.
        let key = match self.key.get_value() {
            Some((saved, key)) if saved == body => Some(key),
            _ => {
                let key = new_key();
                if let Some(k) = &key {
                    self.key.set_value(Some((body.clone(), k.clone())));
                }
                key
            }
        };
        self.busy.set(true);
        self.error.set(None);
        self.message.set(String::new());
        let csrf = self.csrf.get_untracked();
        leptos::task::spawn_local(async move {
            let done = request::<DiaryResponse>(
                "/api/diario-obra/comando",
                Some(body),
                Some(&csrf),
                key.as_deref(),
            )
            .await;
            self.busy.set(false);
            match done {
                Ok(r) => {
                    self.key.set_value(None);
                    self.vals.update(|m| m.retain(|k, _| !k.starts_with(clear)));
                    self.message.set(r.message.clone());
                    self.query.update(|q| {
                        q.2.clear();
                        q.3.clear();
                    });
                    self.accept(r);
                    later(|| focus("fd-feedback"));
                }
                Err(e) => self.failed(e),
            }
        });
    }
    /// Comando sobre a folha aberta, na versão que a tela mostra.
    fn act(
        self,
        make: impl FnOnce(DiaryContext, String, String, i64) -> DiaryCommand,
        clear: &'static str,
    ) {
        let (Some(ctx), Some(w)) = (self.context(), self.work()) else {
            return;
        };
        let Some(det) = w.detail else {
            return;
        };
        self.post(make(ctx, w.work_id, det.id, det.version), clear);
    }
    fn content(self) -> DiaryContent {
        DiaryContent {
            weather_morning: self.get("fd-c-wm"),
            weather_afternoon: self.get("fd-c-wa"),
            site_condition: self.get("fd-c-site"),
            notes: self.get("fd-c-notes"),
            teams: self.teams.get_untracked(),
            services: self.services.get_untracked(),
            impediments: self
                .get("fd-c-imp")
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(String::from)
                .collect(),
            responsibles: self.people.get_untracked(),
        }
    }
    /// Envia a foto escolhida como documento Fotografia da obra, com progresso, e a anexa.
    fn upload(self) {
        #[cfg(feature = "hydrate")]
        {
            use crate::documents::network;
            use canteiro_contracts::documents::DocumentCommand;
            let Some(file) = network::chosen_file("fd-p-file") else {
                self.local("Escolha a foto a enviar.", "fd-p-file");
                return;
            };
            let (Some(ctx), Some(w)) = (self.context(), self.work()) else {
                return;
            };
            let caption = self.get("fd-p-caption");
            if caption.trim().chars().count() < 3 {
                self.local(
                    "Escreva a legenda da foto, com 3 a 200 caracteres.",
                    "fd-p-caption",
                );
                return;
            }
            let cmd = DocumentCommand::StartUpload {
                context: canteiro_contracts::documents::DocumentsContext {
                    organization_id: ctx.organization_id,
                    context_version: ctx.context_version,
                },
                scope_id: w.work_id,
                document_id: None,
                expected_version: None,
                title: Some(caption.chars().take(160).collect()),
                category: Some("fotografia".into()),
                description: "Foto do diário de obra".into(),
                file_name: file.name(),
                size: file.size() as u64,
            };
            self.busy.set(true);
            self.error.set(None);
            self.message.set("Enviando a foto.".into());
            self.progress.set(Some(0));
            let csrf = self.csrf.get_untracked();
            leptos::task::spawn_local(async move {
                let fail = |e: network::Failure| Failure {
                    code: e.code,
                    message: e.message,
                };
                let started = network::command(&cmd, &csrf, new_key().as_deref()).await;
                let ticket = match started {
                    Ok(r) => r.upload,
                    Err(e) => {
                        self.busy.set(false);
                        self.progress.set(None);
                        return self.failed(fail(e));
                    }
                };
                let Some(ticket) = ticket else {
                    self.busy.set(false);
                    self.progress.set(None);
                    return self.failed(not_opened());
                };
                let progress = self.progress;
                let done =
                    network::transfer(&ticket.url, &file, &csrf, move |p| progress.set(Some(p)))
                        .await;
                self.busy.set(false);
                self.progress.set(None);
                match done {
                    Ok((_, r)) if r.upload.status == "accepted" => {
                        network::clear_file("fd-p-file");
                        self.set("fd-p-upload", r.upload.id);
                        self.attach();
                    }
                    Ok((_, r)) => self.failed(Failure {
                        code: r
                            .upload
                            .rejection
                            .unwrap_or_else(|| r.upload.status.clone()),
                        message: format!("{} A legenda e o local continuam na tela.", r.message),
                    }),
                    Err(e) => self.failed(fail(e)),
                }
            });
        }
    }
    fn attach(self) {
        let photo = PhotoInput {
            document_id: self.get("fd-p-doc"),
            upload_id: if self.get("fd-p-doc").is_empty() {
                self.get("fd-p-upload")
            } else {
                String::new()
            },
            caption: self.get("fd-p-caption"),
            place: self.get("fd-p-place"),
            time: self.get("fd-p-time"),
            service_id: self.get("fd-p-service"),
        };
        if photo.document_id.is_empty() && photo.upload_id.is_empty() {
            return self.local("Escolha a foto já enviada ou envie uma nova.", "fd-p-doc");
        }
        self.act(
            move |context, work_id, diary_id, expected_version| DiaryCommand::AttachPhoto {
                context,
                work_id,
                diary_id,
                expected_version,
                photo,
            },
            "fd-p-",
        );
    }
}

/// Revisão 028, M5: o servidor respondeu sem abrir o envio (repetição de um envio que já
/// não está aberto); a tela não fica em "Enviando a foto.".
#[cfg_attr(not(feature = "hydrate"), allow(dead_code))]
fn not_opened() -> Failure {
    Failure {
        code: "document_upload_not_open".into(),
        message: "O envio da foto não foi aberto. Nada foi anexado; a legenda e o local continuam na tela. Escolha a foto e envie de novo.".into(),
    }
}

fn field(id: &'static str, label: &'static str, kind: &'static str) -> AnyView {
    let d = d();
    let read = move || d.vals.with(|m| m.get(id).cloned().unwrap_or_default());
    let write = move |e: ev::Event| d.set(id, event_target_value(&e));
    let control = match kind {
        "area" => view! { <textarea id=id rows="4" prop:value=read on:input=write disabled=move || d.busy.get()></textarea> }.into_any(),
        _ => view! { <input id=id type=kind prop:value=read on:input=write disabled=move || d.busy.get()/> }.into_any(),
    };
    view! { <div class="field"><label for=id>{label}</label>{control}</div> }.into_any()
}

fn pick(id: &'static str, label: &'static str, options: Vec<Choice>) -> AnyView {
    let d = d();
    view! {
        <div class="field"><label for=id>{label}</label>
            <select id=id prop:value=move || d.vals.with(|m| m.get(id).cloned().unwrap_or_default())
                disabled=move || d.busy.get() on:change=move |e| d.set(id, event_target_value(&e))>
                <option value="">"Escolha"</option>
                {options.into_iter().map(|c| view! { <option value=c.value>{c.label}</option> }).collect_view()}
            </select></div>
    }
    .into_any()
}

fn button(
    id: &'static str,
    label: &'static str,
    primary: bool,
    act: impl Fn() + 'static,
) -> AnyView {
    let d = d();
    view! {
        <button type="button" id=id class=if primary { "primary-button" } else { "secondary-button" }
            disabled=move || d.busy.get() on:click=move |_| act()>{label}</button>
    }
    .into_any()
}

/// Linhas de equipe: função e quantidade, com inclusão e retirada.
fn teams() -> AnyView {
    let d = d();
    let rows = move || {
        d.teams.get().into_iter().enumerate().map(|(i, t)| {
            let (rid, qid) = (format!("fd-t-role-{i}"), format!("fd-t-qty-{i}"));
            view! {
                <div class="fd-row">
                    <div class="field"><label for=rid.clone()>{format!("Função {}", i + 1)}</label>
                        <input id=rid type="text" prop:value=t.role disabled=move || d.busy.get()
                            on:input=move |e| d.teams.update(|v| if let Some(r) = v.get_mut(i) { r.role = event_target_value(&e) })/></div>
                    <div class="field"><label for=qid.clone()>"Pessoas"</label>
                        <input id=qid type="number" min="1" max="999" inputmode="numeric" prop:value=t.quantity disabled=move || d.busy.get()
                            on:input=move |e| d.teams.update(|v| if let Some(r) = v.get_mut(i) { r.quantity = event_target_value(&e) })/></div>
                    <button type="button" class="text-link" disabled=move || d.busy.get()
                        on:click=move |_| d.teams.update(|v| { v.remove(i); })>"Retirar"</button>
                </div>
            }
        }).collect_view()
    };
    view! {
        <fieldset><legend>"Equipes no canteiro"</legend>{rows}
            <button type="button" id="fd-t-add" class="secondary-button" disabled=move || d.busy.get()
                on:click=move |_| d.teams.update(|v| v.push(TeamInput::default()))>"Incluir equipe"</button></fieldset>
    }
    .into_any()
}

/// Serviços executados: item com preço do contrato e observação.
fn services(options: Vec<Choice>) -> AnyView {
    let d = d();
    let rows = move || {
        let options = options.clone();
        d.services.get().into_iter().enumerate().map(move |(i, s)| {
            let (sid, nid) = (format!("fd-s-item-{i}"), format!("fd-s-note-{i}"));
            let current = s.service_id.clone();
            view! {
                <div class="fd-row">
                    <div class="field"><label for=sid.clone()>{format!("Serviço {}", i + 1)}</label>
                        <select id=sid prop:value=current disabled=move || d.busy.get()
                            on:change=move |e| d.services.update(|v| if let Some(r) = v.get_mut(i) { r.service_id = event_target_value(&e) })>
                            <option value="">"Escolha"</option>
                            {options.iter().map(|c| view! { <option value=c.value.clone() selected=c.value == s.service_id>{c.label.clone()}</option> }).collect_view()}
                        </select></div>
                    <div class="field"><label for=nid.clone()>"Observação"</label>
                        <input id=nid type="text" prop:value=s.note disabled=move || d.busy.get()
                            on:input=move |e| d.services.update(|v| if let Some(r) = v.get_mut(i) { r.note = event_target_value(&e) })/></div>
                    <button type="button" class="text-link" disabled=move || d.busy.get()
                        on:click=move |_| d.services.update(|v| { v.remove(i); })>"Retirar"</button>
                </div>
            }
        }).collect_view()
    };
    view! {
        <fieldset><legend>"Serviços executados"</legend>{rows}
            <button type="button" id="fd-s-add" class="secondary-button" disabled=move || d.busy.get()
                on:click=move |_| d.services.update(|v| v.push(ServiceInput::default()))>"Incluir serviço"</button></fieldset>
    }
    .into_any()
}

fn responsibles(people: Vec<Choice>) -> AnyView {
    let d = d();
    view! {
        <fieldset><legend>"Responsáveis pelo registro"</legend>
            {people.into_iter().enumerate().map(|(i, p)| {
                let (id, for_id) = (format!("fd-r-{i}"), format!("fd-r-{i}"));
                let (v1, v2) = (p.value.clone(), p.value.clone());
                view! { <label class="fd-check" for=for_id><input id=id type="checkbox" disabled=move || d.busy.get()
                    prop:checked=move || d.people.with(|l| l.contains(&v1))
                    on:change=move |e| { let on = event_target_checked(&e); let v = v2.clone(); d.people.update(|l| { l.retain(|x| *x != v); if on { l.push(v); } }); }/>
                    {p.label}</label> }
            }).collect_view()}
        </fieldset>
    }
    .into_any()
}

fn photos(det: &DiaryDetail, w: &WorkDiary) -> AnyView {
    let d = d();
    let editable = det.actions.iter().any(|a| a == "photo");
    let list = det.shown.photos.iter().map(|p| {
        let pid = p.id.clone();
        let remove = move || {
            let photo_id = pid.clone();
            d.act(move |context, work_id, diary_id, expected_version| DiaryCommand::RemovePhoto { context, work_id, diary_id, expected_version, photo_id }, "fd-x-");
        };
        view! {
            <li class="fd-photo"><strong>{p.caption.clone()}</strong>
                <span>{format!("Local: {}{}", p.place, if p.time.is_empty() { String::new() } else { format!(" · {}", p.time) })}</span>
                <span hidden=p.service.is_empty()>{format!("Serviço: {}", p.service)}</span>
                <span class="fd-coord">{p.coordinate.clone()}</span><span class="fd-muted">{p.file.clone()}</span>
                {editable.then(|| view! { <button type="button" class="secondary-button" disabled=move || d.busy.get() on:click=move |_| remove()>"Retirar do rascunho"</button> })}</li>
        }
    }).collect_view();
    let upload = w.can_upload;
    let form = editable.then(|| view! {
        <div class="form-grid fd-photo-form">
            <h4>"Anexar foto"</h4>
            {field("fd-p-caption", "Legenda", "text")}
            {field("fd-p-place", "Local descritivo (ex.: Bloco A, fundação)", "text")}
            {field("fd-p-time", "Hora da foto (opcional)", "time")}
            {pick("fd-p-service", "Serviço da foto (opcional)", w.services.clone())}
            <div class="field" hidden=!upload><label for="fd-p-file">"Foto (PNG ou JPEG)"</label>
                <input id="fd-p-file" type="file" accept="image/png,image/jpeg" capture="environment" disabled=move || d.busy.get()/></div>
            <div class="fd-progress" hidden=move || d.progress.get().is_none() role="status">
                <progress id="fd-p-progress" max="100" value=move || d.progress.get().unwrap_or(0).to_string()></progress>
                <span>{move || format!("Enviando a foto: {}%", d.progress.get().unwrap_or(0))}</span></div>
            <div class="form-actions" hidden=!upload>{button("fd-p-send", "Enviar e anexar foto", true, move || d.upload())}</div>
            <p hidden=upload>"Enviar foto nova exige o ato Anexar documentos na obra. Você pode anexar uma foto já enviada aos documentos da obra."</p>
            {pick("fd-p-doc", "Ou escolha uma foto já enviada aos documentos da obra", w.photos.clone())}
            <div class="form-actions">{button("fd-p-attach", "Anexar foto escolhida", false, move || d.attach())}</div>
            <p class="fd-muted">"A coordenada só é preenchida quando o próprio arquivo a traz; o servidor lê o arquivo guardado. Sem coordenada no arquivo, nada é preenchido."</p>
        </div>
    });
    view! {
        <section class="parties-part" aria-labelledby="fd-photos-h"><h3 id="fd-photos-h">"Fotos"</h3>
            <p hidden=!det.shown.photos.is_empty()>"Nenhuma foto nesta revisão."</p>
            <ul class="fd-photos">{list}</ul>{form}</section>
    }
    .into_any()
}

/// Impressão pelo navegador; o estilo de impressão esconde formulários e navegação.
fn print() {
    #[cfg(feature = "hydrate")]
    {
        if let Some(w) = web_sys::window() {
            let _ = w.print();
        }
    }
}

fn editor(det: &DiaryDetail, w: &WorkDiary, s: &DiaryState) -> AnyView {
    let d = d();
    let can = |a: &str| det.actions.iter().any(|x| x == a);
    let save = move || {
        let content = d.content();
        d.act(
            move |context, work_id, diary_id, expected_version| DiaryCommand::Save {
                context,
                work_id,
                diary_id,
                expected_version,
                content,
            },
            "fd-x-",
        );
    };
    let saved = det.shown.content.clone();
    let submit = move || {
        // Revisão 028-fix, m-B: o envio usa o gravado. Com o formulário diferente, avisa
        // e mantém o digitado; um segundo clique confirma o envio sem as alterações.
        let typed = d.content();
        if typed != saved && d.unsaved_ok.get_value().as_ref() != Some(&typed) {
            d.unsaved_ok.set_value(Some(typed));
            d.local(
                "O formulário tem alterações não gravadas. Enviar manda para conferência o que está gravado na folha, sem essas alterações, e o formulário passa a mostrar o gravado. Para incluí-las, clique em Gravar rascunho antes de enviar; para enviar sem elas, clique em Enviar para conferência de novo.",
                "fd-save",
            );
            return;
        }
        d.unsaved_ok.set_value(None);
        d.act(
            |context, work_id, diary_id, expected_version| DiaryCommand::Submit {
                context,
                work_id,
                diary_id,
                expected_version,
            },
            "fd-x-",
        )
    };
    let confirm = move || {
        d.act(
            |context, work_id, diary_id, expected_version| DiaryCommand::Confirm {
                context,
                work_id,
                diary_id,
                expected_version,
            },
            "fd-x-",
        )
    };
    let back = move || {
        let reason = d.get("fd-a-return");
        d.act(
            move |context, work_id, diary_id, expected_version| DiaryCommand::Return {
                context,
                work_id,
                diary_id,
                expected_version,
                reason,
            },
            "fd-a-",
        );
    };
    let revise = move || {
        let reason = d.get("fd-a-reason");
        d.act(
            move |context, work_id, diary_id, expected_version| DiaryCommand::OpenRevision {
                context,
                work_id,
                diary_id,
                expected_version,
                reason,
            },
            "fd-a-",
        );
    };
    let report = format!(
        "/api/diario-obra/relatorio?obra={}&diario={}&revisao={}",
        encode(&w.work_id),
        encode(&det.id),
        det.shown.number
    );
    view! {
        {can("save").then(|| view! {
            <section class="form-grid fd-form" aria-labelledby="fd-form-h"><h3 id="fd-form-h">"Registro do dia"</h3>
                {pick("fd-c-wm", "Tempo pela manhã", s.weather.clone())}
                {pick("fd-c-wa", "Tempo à tarde", s.weather.clone())}
                {pick("fd-c-site", "Condição do terreno", s.sites.clone())}
                {teams()}
                {services(w.services.clone())}
                {field("fd-c-imp", "Impedimentos (um por linha)", "area")}
                {responsibles(w.people.clone())}
                {field("fd-c-notes", "Observações", "area")}
                <div class="form-actions">{button("fd-save", "Gravar rascunho", false, save)}{button("fd-submit", "Enviar para conferência", true, submit)}</div>
                <p class="fd-muted">"Enviar usa o que já foi gravado. Grave o rascunho antes de enviar."</p>
            </section>
        })}
        {can("return").then(|| view! {
            <div class="form-grid">{field("fd-a-return", "Motivo para devolver ao rascunho", "text")}
                <div class="form-actions">{button("fd-return", "Devolver ao rascunho", false, back)}</div></div>
        })}
        {can("confirm").then(|| view! {
            <div class="form-actions"><p>"Confirmar torna esta revisão definitiva. Correções depois disso abrem nova revisão com motivo."</p>
                {button("fd-confirm", "Confirmar revisão", true, confirm)}</div>
        })}
        {can("open_revision").then(|| view! {
            <div class="form-grid">{field("fd-a-reason", "Motivo da nova revisão", "text")}
                <div class="form-actions">{button("fd-revise", "Abrir nova revisão", false, revise)}</div></div>
        })}
        {det.report.then(|| view! {
            <div class="form-actions fd-noprint"><a id="fd-report" class="secondary-button" href=report>{format!("Baixar relatório da revisão {}", det.shown.number)}</a>
                {button("fd-print", "Imprimir", false, print)}</div>
        })}
    }
    .into_any()
}

fn detail(s: &DiaryState, w: &WorkDiary, det: &DiaryDetail) -> AnyView {
    let d = d();
    let (wid, did, wid2, did2) = (
        w.work_id.clone(),
        det.id.clone(),
        w.work_id.clone(),
        det.id.clone(),
    );
    let revisions = det.revisions.clone();
    let shown = det.shown.number.to_string();
    view! {
        <section class="parties-part fd-detail" aria-labelledby="fd-detail-h">
            <h2 id="fd-detail-h">{format!("Revisão {}: {}", det.shown.number, det.shown.state_label)}</h2>
            <p id="fd-as-of" hidden=det.as_of.is_empty()>{det.as_of.clone()}</p>
            <div class="permission-notice" hidden=det.blockers.is_empty()><ul>{det.blockers.iter().map(|b| view! { <li>{b.clone()}</li> }).collect_view()}</ul></div>
            <p hidden=det.shown.reason.is_empty()>{format!("Motivo desta revisão: {}", det.shown.reason)}</p>
            <p id="fd-theirs" class="permission-notice" hidden=move || !d.kept.get()>"Gravado agora na folha: o resumo abaixo é o conteúdo que outra pessoa gravou. O formulário mantém o que você digitou, ainda não gravado; compare e grave de novo para substituir."</p>
            <ul class="fd-summary">{det.shown.summary.iter().map(|l| view! { <li>{l.clone()}</li> }).collect_view()}</ul>
            <ul class="fd-muted">{det.shown.trail.iter().map(|l| view! { <li>{l.clone()}</li> }).collect_view()}</ul>
            <div class="fd-row fd-noprint">
                <div class="field"><label for="fd-rev">"Revisão"</label>
                    <select id="fd-rev" disabled=move || d.busy.get()
                        on:change=move |e| d.open(wid.clone(), did.clone(), event_target_value(&e), String::new())>
                        {revisions.into_iter().map(|c| { let sel = c.value == shown; view! { <option value=c.value selected=sel>{c.label}</option> } }).collect_view()}
                    </select></div>
                {field("fd-at", "Como estava em (data e hora)", "datetime-local")}
                {button("fd-at-go", "Consultar", false, move || d.open(wid2.clone(), did2.clone(), String::new(), d.get("fd-at")))}
            </div>
            {editor(det, w, s)}
            {photos(det, w)}
        </section>
    }
    .into_any()
}

fn work_view(s: &DiaryState, w: &WorkDiary) -> AnyView {
    let d = d();
    let wid = w.work_id.clone();
    let create = move || {
        let date = d.get("fd-new-date");
        let date = if date.is_empty() {
            d.state
                .with_untracked(|s| s.as_ref().map(|s| s.today.clone()).unwrap_or_default())
        } else {
            date
        };
        let (Some(context), work_id) = (d.context(), wid.clone()) else {
            return;
        };
        d.post(
            DiaryCommand::Create {
                context,
                work_id,
                date,
            },
            "fd-new-",
        );
    };
    let can_create = w.can_record && !w.first_start.is_empty();
    let days = w.diaries.iter().map(|r| {
        let (wid, id) = (w.work_id.clone(), r.id.clone());
        let current = w.detail.as_ref().is_some_and(|x| x.id == r.id);
        view! { <li class:selected-row=current><button type="button" class="text-link"
            on:click=move |_| d.open(wid.clone(), id.clone(), String::new(), String::new())>{r.date_label.clone()}</button>
            <span class="fd-muted">{r.state_label.clone()}</span></li> }
    }).collect_view();
    view! {
        <p id="fd-notice" class="permission-notice" hidden=w.notice.is_empty()>{w.notice.clone()}</p>
        <p hidden=w.first_start.is_empty()>{format!("Diário a partir de {} (início autorizado da execução) até hoje.", w.first_start)}</p>
        {can_create.then(|| view! {
            <div class="fd-row fd-noprint">
                <div class="field"><label for="fd-new-date">"Dia do registro"</label>
                    <input id="fd-new-date" type="date" min=w.first_start_iso.clone() max=s.today.clone()
                        prop:value=move || d.vals.with(|m| m.get("fd-new-date").cloned().unwrap_or_else(|| d.state.with(|s| s.as_ref().map(|s| s.today.clone()).unwrap_or_default())))
                        on:input=move |e| d.set("fd-new-date", event_target_value(&e)) disabled=move || d.busy.get()/></div>
                {button("fd-new", "Abrir folha do dia", true, create)}
            </div>
        })}
        <section class="fd-noprint" aria-labelledby="fd-days-h"><h2 id="fd-days-h">"Dias registrados"</h2>
            <p hidden=!w.diaries.is_empty()>"Nenhum dia registrado nesta obra."</p>
            <ul class="fd-days">{days}</ul></section>
        {w.detail.as_ref().map(|det| detail(s, w, det))}
    }
    .into_any()
}

#[component]
pub fn FieldDiaryPage() -> impl IntoView {
    let d = D {
        state: RwSignal::new(None),
        csrf: RwSignal::new(String::new()),
        ready: RwSignal::new(false),
        busy: RwSignal::new(false),
        error: RwSignal::new(None),
        message: RwSignal::new(String::new()),
        vals: RwSignal::new(BTreeMap::new()),
        teams: RwSignal::new(vec![]),
        services: RwSignal::new(vec![]),
        people: RwSignal::new(vec![]),
        query: RwSignal::new(Default::default()),
        progress: RwSignal::new(None),
        key: StoredValue::new(None),
        loaded: StoredValue::new((String::new(), 0, 0)),
        keep: StoredValue::new(false),
        kept: RwSignal::new(false),
        unsaved_ok: StoredValue::new(None),
    };
    provide_context(d);
    let q = leptos_router::hooks::use_query_map();
    let pick_id = |v: Option<String>| v.filter(|v| v.len() == 36).unwrap_or_default();
    d.query.set(q.with_untracked(|q| {
        (
            pick_id(q.get("obra")),
            pick_id(q.get("diario")),
            String::new(),
            String::new(),
        )
    }));
    Effect::new(move |_| d.load());
    let company = move || {
        d.state
            .with(|s| s.as_ref().is_some_and(|s| s.organization.is_some()))
    };
    let bar = move || {
        d.work()
            .map(|w| {
                let day = w
                    .detail
                    .as_ref()
                    .map(|x| {
                        format!(
                            " · Dia {} · Revisão {} ({})",
                            x.date_label, x.shown.number, x.shown.state_label
                        )
                    })
                    .unwrap_or_default();
                format!("{}{day}", w.work_label)
            })
            .unwrap_or_else(|| "Escolha a obra".into())
    };
    let works = move || {
        d.state
            .with(|s| s.as_ref().map(|s| s.works.clone()).unwrap_or_default())
    };
    let body = move || {
        d.state.with(|s| {
            s.as_ref()
                .and_then(|s| s.work.as_ref().map(|w| work_view(s, w)))
        })
    };
    view! {
        <Title text="Diário de obra | Canteiro 360"/>
        <section class="prototype-shell parties-page fd-page" aria-labelledby="fd-heading"
            data-diary-ready=move || d.ready.get().to_string() data-diary-busy=move || d.busy.get().to_string()>
            <div id="fd-bar" class="fd-bar" aria-live="polite">{bar}</div>
            <div class="access-heading fd-noprint"><div><p class="eyebrow">"Registros de campo"</p><h1 id="fd-heading">"Diário de obra"</h1>
                <p>"Registre o dia da obra: tempo, equipes, serviços, impedimentos e fotos. Depois de conferida e confirmada, a revisão é definitiva; correções abrem nova revisão e a anterior continua consultável."</p></div></div>
            <div id="fd-feedback" tabindex="-1"
                class=move || if d.error.get().is_some() { "permission-notice error" } else { "permission-notice" }
                role=move || if d.error.get().is_some() { "alert" } else { "status" }
                aria-live="polite" aria-atomic="true" hidden=move || d.error.get().is_none() && d.message.get().is_empty()>
                <p>{move || d.error.get().map(|e| e.message).unwrap_or_else(|| d.message.get())}</p>
            </div>
            <div class="parties-part" hidden=move || d.ready.get()>
                <div class="permission-empty"><h2>"Confirme seu acesso"</h2>
                    <p>"Entre na sua conta e selecione uma empresa. Ao voltar, atualize esta página."</p>
                    <div class="form-actions"><a class="primary-button" href="/acesso">"Entrar"</a><a class="text-link" href="/organizacoes">"Escolher empresa"</a></div>
                    <noscript><p>"Ative os scripts do navegador para usar o diário. Nada é gravado enquanto a interação estiver indisponível."</p></noscript></div>
            </div>
            <div class="parties-part" hidden=move || !(d.ready.get() && !company())>
                <div class="permission-empty"><h2>"Selecione uma empresa"</h2><p>"O diário pertence às obras da empresa ativa da sua sessão."</p>
                    <a class="primary-button" href="/organizacoes">"Escolher empresa"</a></div>
            </div>
            <div class="parties-part" hidden=move || !(d.ready.get() && company())>
                <div class="field fd-noprint"><label for="fd-work">"Obra"</label>
                    <select id="fd-work" disabled=move || d.busy.get() prop:value=move || d.query.with(|q| q.0.clone())
                        on:change=move |e| d.open(event_target_value(&e), String::new(), String::new(), String::new())>
                        <option value="">"Escolha a obra"</option>
                        {move || works().into_iter().map(|c| view! { <option value=c.value>{c.label}</option> }).collect_view()}
                    </select></div>
                <p hidden=move || !works().is_empty()>"Nenhuma obra visível. Você vê só as obras em que tem o acesso Consultar; peça ao administrador da empresa."</p>
                {body}
            </div>
        </section>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    #[test]
    fn upload_not_opened_keeps_the_caption_and_offers_a_real_exit() {
        let f = super::not_opened();
        assert_eq!(f.code, "document_upload_not_open");
        assert!(f.message.contains("Nada foi anexado"));
        assert!(f.message.contains("envie de novo"));
        assert!(!f.message.contains('\u{2014}') && !f.message.contains('\u{2013}'));
    }
}
