//! Qualidade, advertências e ações corretivas (issue 29). A tela é descrita pelo servidor:
//! lista, ficha, ações permitidas, campos, bloqueios e efeitos vêm prontos e são conferidos
//! de novo a cada pedido. O navegador só exibe e monta os pedidos. O que foi digitado fica
//! na tela quando o servidor recusa (inclusive por versão antiga) ou a rede falha; só uma
//! gravação concluída limpa o formulário da ação.
use crate::prototype::encode_query as encode;
use crate::quotations::focus;
use crate::quotations::model::{Failure, later, new_key, request};
use canteiro_contracts::quality::*;
use leptos::{ev, prelude::*};
use leptos_meta::Title;
use std::collections::BTreeMap;

#[derive(Clone, Copy)]
struct Q {
    state: RwSignal<Option<QualityState>>,
    csrf: RwSignal<String>,
    ready: RwSignal<bool>,
    busy: RwSignal<bool>,
    error: RwSignal<Option<Failure>>,
    message: RwSignal<String>,
    /// Valores digitados, por ação e campo.
    vals: RwSignal<BTreeMap<String, String>>,
    /// Obra, NC e advertência abertas.
    query: RwSignal<(String, String, String)>,
    key: StoredValue<Option<(String, String)>>,
    /// A ficha foi recarregada depois de uma recusa e o formulário manteve o digitado.
    kept: RwSignal<bool>,
}

fn q() -> Q {
    expect_context::<Q>()
}

fn slot(action: &str, field: &str) -> String {
    format!("{action}.{field}")
}

impl Q {
    fn value(self, action: &str, f: &FieldView) -> String {
        self.vals
            .with_untracked(|m| m.get(&slot(action, &f.id)).cloned())
            .unwrap_or_else(|| f.value.clone())
    }
    fn path(self) -> String {
        let (w, n, a) = self.query.get_untracked();
        let mut p = String::from("/api/qualidade/contexto");
        let mut sep = '?';
        for (k, v) in [("obra", w), ("nc", n), ("advertencia", a)] {
            if !v.is_empty() {
                p.push(sep);
                p.push_str(&format!("{k}={}", encode(&v)));
                sep = '&';
            }
        }
        p
    }
    fn accept(self, r: QualityResponse) {
        self.csrf.set(r.csrf);
        let detail = r
            .state
            .detail
            .as_ref()
            .map(|d| (d.kind.clone(), d.id.clone()));
        let work = r.state.work.as_ref().map(|w| w.work_id.clone());
        self.query.update(|q| {
            if let Some(w) = work {
                q.0 = w;
            }
            match detail {
                Some((k, id)) if k == "nc" => (q.1, q.2) = (id, String::new()),
                Some((_, id)) => (q.1, q.2) = (String::new(), id),
                None => (q.1, q.2) = (String::new(), String::new()),
            }
        });
        self.state.set(Some(r.state));
        self.ready.set(true);
    }
    fn failed(self, e: Failure, reload: bool) {
        if e.code == "session_expired" {
            self.ready.set(false);
        }
        if e.code == "operation_key_reused" {
            self.key.set_value(None);
        }
        self.message.set(String::new());
        self.error.set(Some(e));
        later(|| focus("qa-feedback"));
        if reload {
            self.kept.set(true);
            self.load();
        }
    }
    fn load(self) {
        let path = self.path();
        self.busy.set(true);
        leptos::task::spawn_local(async move {
            let done = request::<QualityResponse>(&path, None, None, None).await;
            self.busy.set(false);
            match done {
                Ok(r) => self.accept(r),
                Err(e) if e.code == "network_unavailable" => self.ready.set(false),
                Err(e) => self.failed(e, false),
            }
        });
    }
    fn open(self, work: String, nc: String, warning: String) {
        self.query.set((work, nc, warning));
        self.error.set(None);
        self.kept.set(false);
        self.load();
    }
    fn post(self, a: &ActionView, target: String, version: i64) {
        if self.busy.get_untracked() {
            return;
        }
        let Some((context, work_id)) = self.state.with_untracked(|s| {
            s.as_ref().and_then(|s| {
                s.organization.as_ref().map(|o| {
                    (
                        QualityContext {
                            organization_id: o.id.clone(),
                            context_version: s.context_version,
                        },
                        s.work
                            .as_ref()
                            .map(|w| w.work_id.clone())
                            .unwrap_or_else(|| {
                                s.detail
                                    .as_ref()
                                    .map(|d| d.work_id.clone())
                                    .unwrap_or_default()
                            }),
                    )
                })
            })
        }) else {
            return;
        };
        let fields = a
            .fields
            .iter()
            .map(|f| (f.id.clone(), self.value(&a.action, f)))
            .collect();
        let command = QualityCommand {
            context,
            action: a.action.clone(),
            work_id,
            target_id: target,
            expected_version: version,
            fields,
        };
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
        let prefix = format!("{}.", a.action);
        self.busy.set(true);
        self.error.set(None);
        self.message.set(String::new());
        let csrf = self.csrf.get_untracked();
        leptos::task::spawn_local(async move {
            let done = request::<QualityResponse>(
                "/api/qualidade/comando",
                Some(body),
                Some(&csrf),
                key.as_deref(),
            )
            .await;
            self.busy.set(false);
            match done {
                Ok(r) => {
                    self.key.set_value(None);
                    self.kept.set(false);
                    self.vals
                        .update(|m| m.retain(|k, _| !k.starts_with(&prefix)));
                    self.message.set(r.message.clone());
                    // A resposta já traz a ficha criada ou alterada agora.
                    self.accept(r);
                    later(|| focus("qa-feedback"));
                }
                Err(e) => {
                    let reload = matches!(
                        e.code.as_str(),
                        "context_changed" | "csrf_invalid" | "version_conflict" | "quality_state"
                    );
                    self.failed(e, reload)
                }
            }
        });
    }
}

fn control(action: String, f: FieldView) -> AnyView {
    let q = q();
    let id = format!("qa-{}-{}", action, f.id);
    let key = slot(&action, &f.id);
    let initial = f.value.clone();
    let read = {
        let key = key.clone();
        move || {
            q.vals
                .with(|m| m.get(&key).cloned())
                .unwrap_or_else(|| initial.clone())
        }
    };
    let write = move |e: ev::Event| {
        let v = event_target_value(&e);
        q.vals.update(|m| {
            m.insert(key.clone(), v);
        });
    };
    let busy = move || q.busy.get();
    let hint_id = format!("{id}-hint");
    let described = (!f.hint.is_empty()).then(|| hint_id.clone());
    let input = match f.kind.as_str() {
        "area" => view! { <textarea id=id.clone() rows="4" required=f.required aria-describedby=described
            prop:value=read on:input=write disabled=busy></textarea> }
        .into_any(),
        "select" => view! {
            <select id=id.clone() required=f.required aria-describedby=described prop:value=read on:change=write disabled=busy>
                <option value="">"Escolha"</option>
                {f.options.into_iter().map(|c| view! { <option value=c.value>{c.label}</option> }).collect_view()}
            </select>
        }
        .into_any(),
        kind => {
            let kind = if kind == "date" { "date" } else { "text" };
            view! { <input id=id.clone() type=kind required=f.required aria-describedby=described
                prop:value=read on:input=write disabled=busy/> }
            .into_any()
        }
    };
    view! {
        <div class="field"><label for=id>{f.label}</label>{input}
            <p id=hint_id class="qa-muted" hidden=f.hint.is_empty()>{f.hint.clone()}</p></div>
    }
    .into_any()
}

fn action_form(a: ActionView, target: String, version: i64) -> AnyView {
    let q = q();
    let id = format!("qa-do-{}", a.action);
    let label = a.label.clone();
    let primary = a.primary;
    let fields = a
        .fields
        .iter()
        .cloned()
        .map(|f| control(a.action.clone(), f))
        .collect_view();
    let note = a.note.clone();
    let go = a.clone();
    view! {
        <form class="qa-form" on:submit=move |e: ev::SubmitEvent| {
            e.prevent_default();
            q.post(&go, target.clone(), version);
        }>
            <fieldset><legend>{label.clone()}</legend>
                <p class="qa-muted" hidden=note.is_empty()>{note.clone()}</p>
                {fields}
                <div class="form-actions"><button type="submit" id=id
                    class=if primary { "primary-button" } else { "secondary-button" }
                    disabled=move || q.busy.get()>{label}</button></div>
            </fieldset>
        </form>
    }
    .into_any()
}

fn rows(items: Vec<ItemRow>, label: &'static str) -> AnyView {
    let q = q();
    let list = items
        .into_iter()
        .map(|r| {
            let current = q.query.with_untracked(|x| x.1 == r.id || x.2 == r.id);
            let (w, id, nc) = (r.work_id.clone(), r.id.clone(), r.kind == "nc");
            view! {
                <li class:selected-row=current class:qa-urgent=r.urgent>
                    <button type="button" class="text-link" on:click=move |_| {
                        if nc { q.open(w.clone(), id.clone(), String::new()) } else { q.open(w.clone(), String::new(), id.clone()) }
                    }>{r.title}</button>
                    <span class="qa-muted">{r.state_label}</span>
                    <span class="qa-muted" hidden=r.due_label.is_empty()>{r.due_label.clone()}</span>
                    <strong hidden=r.attention.is_empty()>{r.attention.clone()}</strong>
                </li>
            }
        })
        .collect_view();
    view! { <ul class="qa-list" aria-label=label>{list}</ul> }.into_any()
}

fn detail_view(d: ItemDetail) -> AnyView {
    let q = q();
    let sections = d
        .sections
        .into_iter()
        .map(|s| {
            view! {
                <section class="qa-section"><h3>{s.title}</h3>
                    <ul class="qa-lines">{s.lines.into_iter().map(|l| view! { <li>{l}</li> }).collect_view()}</ul>
                    <ul class="qa-lines" hidden=s.files.is_empty()>{s.files.clone().into_iter().map(|f| view! {
                        <li><a class="text-link" href=f.href download="">{f.label}</a></li> }).collect_view()}</ul>
                </section>
            }
        })
        .collect_view();
    let blockers = d.blockers.clone();
    let (id, version) = (d.id.clone(), d.version);
    let actions = d
        .actions
        .into_iter()
        .map(|a| action_form(a, id.clone(), version))
        .collect_view();
    view! {
        <article id="qa-detail" class="qa-detail" aria-labelledby="qa-detail-h">
            <h2 id="qa-detail-h">{d.title}</h2>
            <p><strong>{d.state_label}</strong></p>
            <p class="permission-notice" hidden=move || !q.kept.get()>
                "O formulário mantém o que você digitou. A ficha abaixo mostra o que está gravado agora; confira e envie de novo se ainda fizer sentido."</p>
            {sections}
            <ul class="qa-blockers" hidden=blockers.is_empty()>{blockers.clone().into_iter().map(|b| view! { <li>{b}</li> }).collect_view()}</ul>
            <div class="qa-actions">{actions}</div>
        </article>
    }
    .into_any()
}

#[component]
pub fn QualityPage() -> impl IntoView {
    let q = Q {
        state: RwSignal::new(None),
        csrf: RwSignal::new(String::new()),
        ready: RwSignal::new(false),
        busy: RwSignal::new(false),
        error: RwSignal::new(None),
        message: RwSignal::new(String::new()),
        vals: RwSignal::new(BTreeMap::new()),
        query: RwSignal::new(Default::default()),
        key: StoredValue::new(None),
        kept: RwSignal::new(false),
    };
    provide_context(q);
    let query = leptos_router::hooks::use_query_map();
    let pick = |v: Option<String>| v.filter(|v| v.len() == 36).unwrap_or_default();
    q.query.set(query.with_untracked(|x| {
        (
            pick(x.get("obra")),
            pick(x.get("nc")),
            pick(x.get("advertencia")),
        )
    }));
    Effect::new(move |_| q.load());
    let company = move || {
        q.state
            .with(|s| s.as_ref().is_some_and(|s| s.organization.is_some()))
    };
    let works = move || {
        q.state
            .with(|s| s.as_ref().map(|s| s.works.clone()).unwrap_or_default())
    };
    let received = move || {
        q.state
            .with(|s| s.as_ref().map(|s| s.received.clone()).unwrap_or_default())
    };
    let work = move || {
        q.state.with(|s| s.as_ref().and_then(|s| s.work.clone())).map(|w| {
            let actions = w
                .actions
                .into_iter()
                .map(|a| action_form(a, String::new(), 0))
                .collect_view();
            view! {
                <section aria-labelledby="qa-work-h"><h2 id="qa-work-h">{w.work_label}</h2>
                    <p class="permission-notice" hidden=w.notice.is_empty()>{w.notice.clone()}</p>
                    <p hidden=!w.items.is_empty()>"Nenhuma não conformidade ou advertência registrada nesta obra."</p>
                    {rows(w.items, "Ocorrências da obra")}
                    <div class="qa-actions">{actions}</div>
                </section>
            }
        })
    };
    let detail = move || {
        q.state
            .with(|s| s.as_ref().and_then(|s| s.detail.clone()))
            .map(detail_view)
    };
    view! {
        <Title text="Qualidade | Canteiro 360"/>
        <section class="prototype-shell parties-page qa-page" aria-labelledby="qa-heading"
            data-quality-ready=move || q.ready.get().to_string() data-quality-busy=move || q.busy.get().to_string()>
            <div class="access-heading"><div><p class="eyebrow">"Registros de campo"</p><h1 id="qa-heading">"Qualidade e advertências"</h1>
                <p>"Registre não conformidades com evidência, acompanhe a correção e dê o aceite. Prepare advertências contratuais, emita por outra pessoa gestora e acompanhe o envio. O sistema não calcula multa nem aplica sanção."</p></div></div>
            <div id="qa-feedback" tabindex="-1"
                class=move || if q.error.get().is_some() { "permission-notice error" } else { "permission-notice" }
                role=move || if q.error.get().is_some() { "alert" } else { "status" }
                aria-live="polite" aria-atomic="true" hidden=move || q.error.get().is_none() && q.message.get().is_empty()>
                <p>{move || q.error.get().map(|e| e.message).unwrap_or_else(|| q.message.get())}</p>
            </div>
            <div class="parties-part" hidden=move || q.ready.get()>
                <div class="permission-empty"><h2>"Confirme seu acesso"</h2>
                    <p>"Entre na sua conta e selecione uma empresa. Ao voltar, atualize esta página."</p>
                    <div class="form-actions"><a class="primary-button" href="/acesso">"Entrar"</a><a class="text-link" href="/organizacoes">"Escolher empresa"</a></div>
                    <noscript><p>"Ative os scripts do navegador para usar esta página. Nada é gravado enquanto a interação estiver indisponível."</p></noscript></div>
            </div>
            <div class="parties-part" hidden=move || !(q.ready.get() && !company())>
                <div class="permission-empty"><h2>"Selecione uma empresa"</h2><p>"Os registros de qualidade pertencem às obras da empresa ativa da sua sessão."</p>
                    <a class="primary-button" href="/organizacoes">"Escolher empresa"</a></div>
            </div>
            <div class="parties-part qa-grid" hidden=move || !(q.ready.get() && company())>
                <div>
                    <div class="field"><label for="qa-work">"Obra"</label>
                        <select id="qa-work" disabled=move || q.busy.get() prop:value=move || q.query.with(|x| x.0.clone())
                            on:change=move |e| q.open(event_target_value(&e), String::new(), String::new())>
                            <option value="">"Escolha a obra"</option>
                            {move || works().into_iter().map(|c| view! { <option value=c.value>{c.label}</option> }).collect_view()}
                        </select></div>
                    <p hidden=move || !works().is_empty()>"Nenhuma obra visível. Você vê só as obras em que tem o acesso Consultar; peça ao administrador da empresa."</p>
                    {work}
                    <section aria-labelledby="qa-received-h" hidden=move || received().is_empty()>
                        <h2 id="qa-received-h">"Advertências recebidas"</h2>
                        {move || rows(received(), "Advertências recebidas")}
                    </section>
                </div>
                <div>{detail}</div>
            </div>
        </section>
    }
    .into_any()
}
