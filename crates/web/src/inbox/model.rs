//! Estado da caixa de pendências. Prioridade, textos e quem pode receber um
//! encaminhamento vêm prontos do servidor; o navegador só exibe e envia o pedido, que o
//! servidor confere de novo.
use canteiro_contracts::inbox::*;
use leptos::prelude::*;
use serde::{Deserialize, de::DeserializeOwned};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Failure {
    pub code: String,
    pub message: String,
}

fn unavailable() -> Failure {
    Failure {
        code: "network_unavailable".into(),
        message: "Não foi possível confirmar a resposta do servidor. Tente de novo; a mesma operação não é registrada duas vezes.".into(),
    }
}

pub(super) fn later(action: impl FnOnce() + 'static) {
    #[cfg(feature = "hydrate")]
    request_animation_frame(action);
    #[cfg(not(feature = "hydrate"))]
    let _ = action;
}

pub(super) fn focus(id: &str) {
    #[cfg(feature = "hydrate")]
    {
        use wasm_bindgen::JsCast;
        if let Some(e) = web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.get_element_by_id(id))
            .and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok())
        {
            let _ = e.focus();
        }
    }
    #[cfg(not(feature = "hydrate"))]
    let _ = id;
}

/// Encaminhamento aberto: item, versão, título e pessoas que o servidor ofereceu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Forwarding {
    pub id: String,
    pub version: i64,
    pub title: String,
    pub candidates: Vec<(String, String)>,
}

#[derive(Clone, Copy)]
pub(super) struct Inbox {
    pub state: RwSignal<Option<InboxState>>,
    pub csrf: RwSignal<String>,
    pub ready: RwSignal<bool>,
    pub busy: RwSignal<bool>,
    pub error: RwSignal<Option<Failure>>,
    pub message: RwSignal<String>,
    /// Item aberto pelo link: organização e item pedidos e o item, quando liberado.
    pub linked: RwSignal<Option<(String, String)>>,
    pub focused: RwSignal<Option<InboxItemView>>,
    pub focus_error: RwSignal<Option<Failure>>,
    pub forwarding: RwSignal<Option<Forwarding>>,
    pub forward_to: RwSignal<String>,
    pub forward_note: RwSignal<String>,
    key: StoredValue<Option<(String, String)>>,
    active: StoredValue<Arc<AtomicBool>>,
}

impl Inbox {
    pub fn new() -> Self {
        let active = Arc::new(AtomicBool::new(true));
        on_cleanup({
            let active = Arc::clone(&active);
            move || active.store(false, Ordering::Release)
        });
        Self {
            state: RwSignal::new(None),
            csrf: RwSignal::new(String::new()),
            ready: RwSignal::new(false),
            busy: RwSignal::new(false),
            error: RwSignal::new(None),
            message: RwSignal::new(String::new()),
            linked: RwSignal::new(None),
            focused: RwSignal::new(None),
            focus_error: RwSignal::new(None),
            forwarding: RwSignal::new(None),
            forward_to: RwSignal::new(String::new()),
            forward_note: RwSignal::new(String::new()),
            key: StoredValue::new(None),
            active: StoredValue::new(active),
        }
    }

    pub fn load(self, announce: bool) {
        let active = self.active.get_value();
        self.busy.set(true);
        leptos::task::spawn_local(async move {
            let result =
                request::<InboxResponse>("/api/pendencias/contexto", None, None, None).await;
            if !active.load(Ordering::Acquire) {
                return;
            }
            self.busy.set(false);
            match result {
                Ok(response) => {
                    self.accept(response);
                    if announce {
                        self.error.set(None);
                        self.message
                            .set("Caixa atualizada. Nenhuma operação foi reenviada.".into());
                        later(|| focus("inbox-feedback"));
                    }
                    self.load_linked();
                }
                Err(error) if error.code == "network_unavailable" && !announce => {
                    self.ready.set(false);
                }
                Err(error) => self.failed(error),
            }
        });
    }

    /// O link do item só lê: confere sessão, empresa e acesso no servidor a cada abertura.
    fn load_linked(self) {
        let Some((organization, item)) = self.linked.get_untracked() else {
            return;
        };
        let active = self.active.get_value();
        let path = format!(
            "/api/pendencias/item?empresa={}&item={}",
            crate::prototype::encode_query(&organization),
            crate::prototype::encode_query(&item)
        );
        leptos::task::spawn_local(async move {
            let result = request::<InboxItemResponse>(&path, None, None, None).await;
            if !active.load(Ordering::Acquire) {
                return;
            }
            match result {
                Ok(response) => {
                    self.focus_error.set(None);
                    self.focused.set(Some(response.item));
                }
                Err(error) => {
                    self.focused.set(None);
                    self.focus_error.set(Some(error));
                }
            }
        });
    }

    fn accept(self, response: InboxResponse) {
        self.csrf.set(response.csrf);
        let state = response.state;
        // Encaminhamento aberto segue a versão atual do item, se ele continua aberto e
        // encaminhável; o recado digitado é mantido.
        if let Some(open) = self.forwarding.get_untracked() {
            let current = state
                .groups
                .iter()
                .flat_map(|g| g.items.iter())
                .find(|i| i.id == open.id && i.can_forward && !i.forward_candidates.is_empty());
            match current {
                Some(item) => self.forwarding.set(Some(Forwarding {
                    id: item.id.clone(),
                    version: item.version,
                    title: item.title.clone(),
                    candidates: item
                        .forward_candidates
                        .iter()
                        .map(|c| (c.value.clone(), c.label.clone()))
                        .collect(),
                })),
                None => self.forwarding.set(None),
            }
        }
        self.state.set(Some(state));
        self.ready.set(true);
    }

    fn failed(self, error: Failure) {
        if error.code == "session_expired" {
            self.ready.set(false);
            self.state.set(None);
        }
        if error.code == "operation_key_reused" {
            self.key.set_value(None);
        }
        let reload = matches!(
            error.code.as_str(),
            "context_changed" | "csrf_invalid" | "version_conflict" | "inbox_unavailable"
        );
        self.message.set(String::new());
        self.error.set(Some(error));
        later(|| focus("inbox-feedback"));
        if reload {
            self.load(false);
        }
    }

    fn context(self) -> Option<InboxContext> {
        self.state.with_untracked(|s| {
            let s = s.as_ref()?;
            Some(InboxContext {
                organization_id: s.organization.as_ref()?.id.clone(),
                context_version: s.context_version,
            })
        })
    }

    /// Repete a chave somente para o mesmo conteúdo (nova tentativa após falha de rede).
    fn key_for(self, command: &InboxCommand) -> Option<String> {
        let body = serde_json::to_string(command).ok()?;
        if let Some((saved, key)) = self.key.get_value()
            && saved == body
        {
            return Some(key);
        }
        let key = new_key()?;
        self.key.set_value(Some((body, key.clone())));
        Some(key)
    }

    fn send(self, command: InboxCommand) {
        if self.busy.get_untracked() {
            return;
        }
        let key = self.key_for(&command);
        self.busy.set(true);
        self.error.set(None);
        let csrf = self.csrf.get_untracked();
        let active = self.active.get_value();
        leptos::task::spawn_local(async move {
            let body = serde_json::to_string(&command).ok();
            let result = request::<InboxResponse>(
                "/api/pendencias/comando",
                body,
                Some(&csrf),
                key.as_deref(),
            )
            .await;
            if !active.load(Ordering::Acquire) {
                return;
            }
            self.busy.set(false);
            match result {
                Ok(response) => {
                    self.key.set_value(None);
                    let message = response.message.clone();
                    self.forwarding.set(None);
                    self.accept(response);
                    self.load_linked();
                    self.message.set(message);
                    later(|| focus("inbox-feedback"));
                }
                Err(error) => self.failed(error),
            }
        });
    }

    pub fn mute(self, id: String, version: i64, on: bool) {
        let Some(context) = self.context() else {
            return;
        };
        self.send(if on {
            InboxCommand::Mute {
                context,
                item_id: id,
                item_version: version,
            }
        } else {
            InboxCommand::Unmute {
                context,
                item_id: id,
                item_version: version,
            }
        });
    }

    pub fn dismiss(self, id: String, version: i64) {
        let Some(context) = self.context() else {
            return;
        };
        self.send(InboxCommand::Dismiss {
            context,
            item_id: id,
            item_version: version,
        });
    }

    pub fn start_forward(self, item: &InboxItemView) {
        self.forward_to.set(String::new());
        self.forward_note.set(String::new());
        self.forwarding.set(Some(Forwarding {
            id: item.id.clone(),
            version: item.version,
            title: item.title.clone(),
            candidates: item
                .forward_candidates
                .iter()
                .map(|c| (c.value.clone(), c.label.clone()))
                .collect(),
        }));
        later(|| focus("inbox-forward-heading"));
    }

    pub fn forward(self) {
        let Some(open) = self.forwarding.get_untracked() else {
            return;
        };
        let to = self.forward_to.get_untracked();
        if to.is_empty() {
            self.message.set(String::new());
            self.error.set(Some(Failure {
                code: "invalid_input".into(),
                message: "Escolha a pessoa que vai receber a pendência.".into(),
            }));
            later(|| focus("inbox-forward-to"));
            return;
        }
        let Some(context) = self.context() else {
            return;
        };
        self.send(InboxCommand::Forward {
            context,
            item_id: open.id,
            item_version: open.version,
            to_user_id: to,
            note: self.forward_note.get_untracked().trim().to_owned(),
        });
    }

    pub fn set_quiet(self, category: String, quiet: bool, version: i64) {
        let Some(context) = self.context() else {
            return;
        };
        self.send(InboxCommand::SetPreference {
            context,
            category,
            quiet,
            expected_version: version,
        });
    }
}

fn new_key() -> Option<String> {
    #[cfg(feature = "hydrate")]
    {
        web_sys::window()
            .and_then(|w| w.crypto().ok())
            .map(|c| c.random_uuid())
    }
    #[cfg(not(feature = "hydrate"))]
    {
        None
    }
}

async fn request<T: DeserializeOwned>(
    path: &str,
    body: Option<String>,
    csrf: Option<&str>,
    key: Option<&str>,
) -> Result<T, Failure> {
    #[cfg(feature = "hydrate")]
    {
        use wasm_bindgen::{JsCast, JsValue};
        use wasm_bindgen_futures::JsFuture;
        let window = web_sys::window().ok_or_else(unavailable)?;
        let options = web_sys::RequestInit::new();
        options.set_method(if body.is_some() { "POST" } else { "GET" });
        options.set_credentials(web_sys::RequestCredentials::SameOrigin);
        options.set_signal(Some(&web_sys::AbortSignal::timeout_with_u32(20_000)));
        let headers = web_sys::Headers::new().map_err(|_| unavailable())?;
        let mut pairs = vec![("Accept", "application/json")];
        if body.is_some() {
            pairs.push(("Content-Type", "application/json"));
        }
        if let Some(csrf) = csrf {
            pairs.push(("X-CSRF-Token", csrf));
        }
        if let Some(key) = key {
            pairs.push(("Idempotency-Key", key));
        }
        for (name, value) in pairs {
            headers.set(name, value).map_err(|_| unavailable())?;
        }
        if let Some(body) = &body {
            options.set_body(&JsValue::from_str(body));
        }
        options.set_headers(&headers);
        let response = JsFuture::from(window.fetch_with_str_and_init(path, &options))
            .await
            .map_err(|_| unavailable())?
            .dyn_into::<web_sys::Response>()
            .map_err(|_| unavailable())?;
        let text = JsFuture::from(response.text().map_err(|_| unavailable())?)
            .await
            .map_err(|_| unavailable())?
            .as_string()
            .ok_or_else(unavailable)?;
        if response.ok() {
            serde_json::from_str(&text).map_err(|_| unavailable())
        } else {
            Err(serde_json::from_str(&text).unwrap_or_else(|_| unavailable()))
        }
    }
    #[cfg(not(feature = "hydrate"))]
    {
        let _ = (path, body, csrf, key);
        Err(unavailable())
    }
}
