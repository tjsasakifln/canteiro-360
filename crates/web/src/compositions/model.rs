//! Estado da página de composições. Campos e linhas ficam só na memória desta aba e são
//! mantidos quando o servidor recusa. Memória de cálculo, preço, prévia, dependentes e o
//! que cada pessoa pode fazer vêm prontos do servidor; o navegador só exibe e envia.
use crate::prototype::encode_query as encode;
use canteiro_contracts::compositions::*;
use canteiro_domain::composition::{ApplyMode, CompositionKind, PriceBasis};
use leptos::prelude::*;
use serde::{Deserialize, de::DeserializeOwned};
use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Failure {
    pub code: String,
    pub message: String,
}

fn unavailable() -> Failure {
    Failure {
        code: "network_unavailable".into(),
        message: "Não foi possível confirmar a resposta do servidor. Os campos continuam preenchidos; tente de novo. A mesma operação não é registrada duas vezes.".into(),
    }
}

pub(super) fn later(action: impl FnOnce() + 'static) {
    #[cfg(feature = "hydrate")]
    request_animation_frame(action);
    #[cfg(not(feature = "hydrate"))]
    let _ = action;
}

/// O que está aberto.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct View {
    pub composition: Option<String>,
    pub item: Option<String>,
}

/// Campos dos parâmetros, na ordem de `ParameterInput`.
pub(super) const NEW_SET_IDS: [&str; 11] = [
    "cp-new-name",
    "cp-new-month",
    "cp-new-label",
    "cp-new-salary",
    "cp-new-hours",
    "cp-new-charges",
    "cp-new-charges-mode",
    "cp-new-bdi",
    "cp-new-bdi-mode",
    "cp-new-discount",
    "cp-new-interest",
];
pub(super) const EDIT_SET_IDS: [&str; 11] = [
    "cp-ed-name",
    "cp-ed-month",
    "cp-ed-label",
    "cp-ed-salary",
    "cp-ed-hours",
    "cp-ed-charges",
    "cp-ed-charges-mode",
    "cp-ed-bdi",
    "cp-ed-bdi-mode",
    "cp-ed-discount",
    "cp-ed-interest",
];

#[derive(Clone, Copy)]
pub(super) struct Compositions {
    pub state: RwSignal<Option<CompositionsState>>,
    pub csrf: RwSignal<String>,
    pub ready: RwSignal<bool>,
    pub busy: RwSignal<bool>,
    pub error: RwSignal<Option<Failure>>,
    pub message: RwSignal<String>,
    pub vals: RwSignal<BTreeMap<&'static str, String>>,
    /// Linhas do rascunho em edição.
    pub rows: RwSignal<Vec<ComponentInput>>,
    pub view: RwSignal<View>,
    /// Conjunto e revisão cujo rascunho está no formulário de parâmetros.
    pub editing_set: RwSignal<Option<(String, i32)>>,
    /// Composição e revisão cujo rascunho está no editor.
    loaded: RwSignal<Option<(String, i32)>>,
    owner: RwSignal<Option<(String, String)>>,
    key: StoredValue<Option<(String, String)>>,
    active: StoredValue<Arc<AtomicBool>>,
}

impl Compositions {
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
            vals: RwSignal::new(BTreeMap::new()),
            rows: RwSignal::new(vec![]),
            view: RwSignal::new(View::default()),
            editing_set: RwSignal::new(None),
            loaded: RwSignal::new(None),
            owner: RwSignal::new(None),
            key: StoredValue::new(None),
            active: StoredValue::new(active),
        }
    }

    pub fn get(self, id: &'static str) -> String {
        self.vals.with(|m| m.get(id).cloned().unwrap_or_default())
    }
    pub fn take(self, id: &'static str) -> String {
        self.vals
            .with_untracked(|m| m.get(id).cloned().unwrap_or_default())
    }
    pub fn set(self, id: &'static str, value: String) {
        self.vals.update(|m| {
            m.insert(id, value);
        });
    }
    fn clear(self, prefix: &str) {
        self.vals
            .update(|m| m.retain(|k, _| !k.starts_with(prefix)));
    }
    pub fn with<T>(self, f: impl FnOnce(&CompositionsState) -> T) -> Option<T> {
        self.state.with(|s| s.as_ref().map(f))
    }
    pub fn can(self) -> CompositionPermissions {
        self.with(|s| s.permissions.clone()).unwrap_or_default()
    }
    pub fn detail(self) -> Option<CompositionDetail> {
        self.state
            .with(|s| s.as_ref().and_then(|s| s.composition.clone()))
    }
    /// Rascunho da composição aberta, se houver.
    pub fn draft(self) -> Option<RevisionView> {
        self.detail()?
            .revisions
            .into_iter()
            .find(|r| r.status == "draft")
    }

    #[cfg_attr(not(feature = "hydrate"), allow(dead_code))]
    pub fn dirty(self) -> bool {
        self.vals.with_untracked(|m| {
            m.iter()
                .any(|(id, v)| !v.trim().is_empty() && !id.starts_with("cp-use"))
        })
    }

    /// Carrega no editor o rascunho aberto quando muda a composição ou a revisão. O que a
    /// pessoa digitou continua quando o servidor recusa ou outra pessoa altera a versão.
    fn load_draft(self, state: &CompositionsState) {
        let draft = state.composition.as_ref().and_then(|c| {
            c.revisions
                .iter()
                .find(|r| r.status == "draft")
                .map(|r| ((c.id.clone(), r.revision), r.draft.clone()))
        });
        let key = draft.as_ref().map(|(k, _)| k.clone());
        if key == self.loaded.get_untracked() {
            return;
        }
        self.loaded.set(key);
        self.clear("cp-dr-");
        if let Some((_, d)) = draft {
            self.set("cp-dr-edition", d.edition_id);
            self.set("cp-dr-informed", if d.informed { "1" } else { "" }.into());
            self.set("cp-dr-cost", d.informed_cost);
            self.set(
                "cp-dr-basis",
                d.informed_basis
                    .map(|b| b.as_str().to_owned())
                    .unwrap_or_default(),
            );
            self.set("cp-dr-origin", d.informed_origin);
            self.set("cp-dr-productivity", d.productivity);
            self.rows.set(d.components);
        } else {
            self.rows.set(vec![]);
        }
    }

    fn accept(self, response: CompositionsResponse) {
        let state = response.state;
        let owner = state
            .organization
            .as_ref()
            .map(|o| (state.current_user_email.clone(), o.id.clone()));
        if self.owner.get_untracked().is_some() && self.owner.get_untracked() != owner {
            self.vals.set(BTreeMap::new());
            self.rows.set(vec![]);
            self.loaded.set(None);
            self.editing_set.set(None);
            self.key.set_value(None);
            self.view.set(View::default());
        }
        self.owner.set(owner);
        let opened = state.composition.as_ref().map(|c| c.id.clone());
        let item = state.item_uses.as_ref().map(|(code, _)| code.clone());
        self.view.update(|v| {
            v.composition = opened;
            v.item = item;
        });
        self.load_draft(&state);
        self.csrf.set(response.csrf);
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
        if error.code == "composition_unavailable" {
            self.view.set(View::default());
        }
        let reload = matches!(
            error.code.as_str(),
            "context_changed"
                | "csrf_invalid"
                | "version_conflict"
                | "composition_unavailable"
                | "composition_refused"
                | "composition_state"
        );
        self.message.set(String::new());
        self.error.set(Some(error));
        later(|| super::focus("cp-feedback"));
        if reload {
            self.load(false);
        }
    }

    fn query(self) -> String {
        let v = self.view.get_untracked();
        let mut out = String::new();
        for (key, value) in [("composicao", v.composition), ("item", v.item)] {
            let Some(value) = value else { continue };
            out.push(if out.is_empty() { '?' } else { '&' });
            out.push_str(key);
            out.push('=');
            out.push_str(&encode(&value));
        }
        out
    }

    pub fn load(self, announce: bool) {
        let active = self.active.get_value();
        let path = format!("/api/composicoes/contexto{}", self.query());
        self.busy.set(true);
        leptos::task::spawn_local(async move {
            let result = request::<CompositionsResponse>(&path, None, None, None).await;
            if !active.load(Ordering::Acquire) {
                return;
            }
            self.busy.set(false);
            match result {
                Ok(response) => {
                    self.accept(response);
                    if announce {
                        self.error.set(None);
                        self.message.set(String::new());
                    }
                }
                Err(error) if error.code == "network_unavailable" && !announce => {
                    self.ready.set(false);
                }
                Err(error) => self.failed(error),
            }
        });
    }

    pub fn open(self, id: String) {
        self.view.update(|v| v.composition = Some(id));
        self.load(true);
        later(|| super::focus("cp-detail-title"));
    }
    pub fn close(self) {
        self.view.update(|v| v.composition = None);
        self.load(true);
        later(|| super::focus("cp-list-title"));
    }
    pub fn uses(self) {
        let code = self.take("cp-use-code").trim().to_owned();
        if code.is_empty() {
            self.local_error("Informe o código do item.", "cp-use-code");
            return;
        }
        self.view.update(|v| v.item = Some(code));
        self.load(true);
    }

    fn context(self) -> Option<CompositionsContext> {
        self.state.with_untracked(|s| {
            let s = s.as_ref()?;
            Some(CompositionsContext {
                organization_id: s.organization.as_ref()?.id.clone(),
                context_version: s.context_version,
            })
        })
    }

    pub fn local_error(self, message: &str, target: &'static str) {
        self.message.set(String::new());
        self.error.set(Some(Failure {
            code: "invalid_input".into(),
            message: message.into(),
        }));
        later(move || super::focus(target));
    }

    /// Repete a chave somente para o mesmo conteúdo (nova tentativa após falha de rede).
    fn key_for(self, body: &str) -> Option<String> {
        if let Some((saved, key)) = self.key.get_value()
            && saved == body
        {
            return Some(key);
        }
        let key = new_key()?;
        self.key.set_value(Some((body.to_owned(), key.clone())));
        Some(key)
    }

    fn send(self, command: CompositionCommand, clear: Option<&'static str>) {
        if self.busy.get_untracked() {
            return;
        }
        let Ok(body) = serde_json::to_string(&command) else {
            return;
        };
        let key = self.key_for(&body);
        self.busy.set(true);
        self.error.set(None);
        let csrf = self.csrf.get_untracked();
        let active = self.active.get_value();
        let opens = matches!(command, CompositionCommand::CreateComposition { .. });
        let path = format!("/api/composicoes/comando{}", self.query());
        leptos::task::spawn_local(async move {
            let result =
                request::<CompositionsResponse>(&path, Some(body), Some(&csrf), key.as_deref())
                    .await;
            if !active.load(Ordering::Acquire) {
                return;
            }
            self.busy.set(false);
            match result {
                Ok(response) => {
                    self.key.set_value(None);
                    if let Some(prefix) = clear {
                        self.clear(prefix);
                    }
                    let message = response.message.clone();
                    let subject = response.subject.clone();
                    self.accept(response);
                    // Abre o que foi criado sem apagar a mensagem do resultado.
                    if let Some(subject) = subject.filter(|_| opens) {
                        self.view.update(|v| v.composition = Some(subject));
                        self.load(false);
                    }
                    if !message.is_empty() {
                        self.message.set(message);
                        later(|| super::focus("cp-feedback"));
                    }
                }
                Err(error) => self.failed(error),
            }
        });
    }

    fn parameters(self, ids: &[&'static str; 11]) -> ParameterInput {
        ParameterInput {
            base_month: self.take(ids[1]),
            reference_label: self.take(ids[2]),
            reference_salary: self.take(ids[3]),
            hours_per_month: self.take(ids[4]),
            charges_percent: self.take(ids[5]),
            charges_mode: ApplyMode::parse(&self.take(ids[6])),
            bdi_percent: self.take(ids[7]),
            bdi_mode: ApplyMode::parse(&self.take(ids[8])),
            discount_percent: self.take(ids[9]),
            equipment_interest_percent: self.take(ids[10]),
        }
    }

    pub fn create_set(self) {
        let Some(context) = self.context() else {
            return;
        };
        let parameters = self.parameters(&NEW_SET_IDS);
        if parameters.charges_mode.is_none() || parameters.bdi_mode.is_none() {
            self.local_error(
                "Escolha se encargos e BDI são aplicados ou já estão incorporados na fonte.",
                if parameters.charges_mode.is_none() {
                    "cp-new-charges-mode"
                } else {
                    "cp-new-bdi-mode"
                },
            );
            return;
        }
        self.send(
            CompositionCommand::CreateParameterSet {
                context,
                name: self.take(NEW_SET_IDS[0]),
                parameters,
            },
            Some("cp-new-"),
        );
    }

    /// Preenche o formulário com o rascunho gravado do conjunto.
    pub fn edit_set(self, set: &ParameterSetView, r: &ParameterRevisionView) {
        let i = &r.input;
        let mode = |m: Option<ApplyMode>| m.map(|m| m.as_str().to_owned()).unwrap_or_default();
        let values = [
            set.name.clone(),
            i.base_month.clone(),
            i.reference_label.clone(),
            i.reference_salary.clone(),
            i.hours_per_month.clone(),
            i.charges_percent.clone(),
            mode(i.charges_mode),
            i.bdi_percent.clone(),
            mode(i.bdi_mode),
            i.discount_percent.clone(),
            i.equipment_interest_percent.clone(),
        ];
        for (id, value) in EDIT_SET_IDS.iter().zip(values) {
            self.set(id, value);
        }
        self.editing_set.set(Some((set.id.clone(), r.revision)));
        later(|| super::focus("cp-ed-month"));
    }

    pub fn save_set(self) {
        let Some(context) = self.context() else {
            return;
        };
        let Some((set_id, revision)) = self.editing_set.get_untracked() else {
            return;
        };
        let version = self.with(|s| {
            s.parameter_sets
                .iter()
                .find(|x| x.id == set_id)
                .and_then(|x| x.revisions.iter().find(|r| r.revision == revision))
                .map(|r| r.version)
        });
        let Some(Some(expected_version)) = version else {
            return;
        };
        let parameters = self.parameters(&EDIT_SET_IDS);
        self.editing_set.set(None);
        self.send(
            CompositionCommand::SaveParameterDraft {
                context,
                set_id,
                revision,
                expected_version,
                parameters,
            },
            Some("cp-ed-"),
        );
    }

    pub fn publish_set(self, set_id: String, revision: i32, expected_version: i64) {
        let Some(context) = self.context() else {
            return;
        };
        self.send(
            CompositionCommand::PublishParameterRevision {
                context,
                set_id,
                revision,
                expected_version,
            },
            None,
        );
    }

    pub fn derive_set(self, set_id: String, expected_version: i64) {
        let Some(context) = self.context() else {
            return;
        };
        self.send(
            CompositionCommand::DeriveParameterRevision {
                context,
                set_id,
                expected_version,
            },
            None,
        );
    }

    pub fn create_composition(self) {
        let Some(context) = self.context() else {
            return;
        };
        let kind = CompositionKind::parse(&self.take("cp-cc-kind"));
        if kind.is_none() {
            self.local_error("Escolha se é serviço ou transporte.", "cp-cc-kind");
            return;
        }
        self.send(
            CompositionCommand::CreateComposition {
                context,
                code: self.take("cp-cc-code"),
                description: self.take("cp-cc-description"),
                unit: self.take("cp-cc-unit"),
                kind,
                edition_id: self.take("cp-cc-edition"),
            },
            Some("cp-cc-"),
        );
    }

    pub fn add_row(self, kind: ComponentKind) {
        self.rows.update(|r| {
            r.push(ComponentInput {
                kind: Some(kind),
                distance_unit: if kind == ComponentKind::Transport {
                    "km".into()
                } else {
                    String::new()
                },
                ..ComponentInput::default()
            })
        });
        let n = self.rows.with_untracked(Vec::len);
        later(move || super::focus(&format!("cp-row-{n}-first")));
    }
    pub fn remove_row(self, index: usize) {
        self.rows.update(|r| {
            if index < r.len() {
                r.remove(index);
            }
        });
        later(|| super::focus("cp-rows-title"));
    }
    pub fn edit_row(self, index: usize, change: impl FnOnce(&mut ComponentInput)) {
        self.rows.update(|r| {
            if let Some(row) = r.get_mut(index) {
                change(row);
            }
        });
    }

    pub fn save_draft(self) {
        let Some(context) = self.context() else {
            return;
        };
        let (Some(d), Some(r)) = (self.detail(), self.draft()) else {
            return;
        };
        let informed = !self.take("cp-dr-informed").is_empty();
        let basis = PriceBasis::parse(&self.take("cp-dr-basis"));
        if informed && basis.is_none() {
            self.local_error(
                "Diga se o custo informado é custo direto ou preço de venda.",
                "cp-dr-basis",
            );
            return;
        }
        self.send(
            CompositionCommand::SaveDraft {
                context,
                composition_id: d.id,
                revision: r.revision,
                expected_version: r.version,
                draft: DraftInput {
                    edition_id: self.take("cp-dr-edition"),
                    informed,
                    informed_cost: self.take("cp-dr-cost"),
                    informed_basis: basis,
                    informed_origin: self.take("cp-dr-origin"),
                    productivity: self.take("cp-dr-productivity"),
                    components: self.rows.get_untracked(),
                },
            },
            None,
        );
    }

    pub fn publish(self, revision: i32, expected_version: i64) {
        let Some(context) = self.context() else {
            return;
        };
        let Some(d) = self.detail() else { return };
        self.send(
            CompositionCommand::PublishRevision {
                context,
                composition_id: d.id,
                revision,
                expected_version,
            },
            None,
        );
    }

    pub fn derive(self) {
        let Some(context) = self.context() else {
            return;
        };
        let Some(d) = self.detail() else { return };
        self.send(
            CompositionCommand::DeriveRevision {
                context,
                composition_id: d.id,
                expected_version: d.version,
            },
            None,
        );
    }

    pub fn archive(self) {
        let Some(context) = self.context() else {
            return;
        };
        let Some(d) = self.detail() else { return };
        self.send(
            CompositionCommand::Archive {
                context,
                composition_id: d.id,
                expected_version: d.version,
                reason: self.take("cp-ar-reason"),
            },
            Some("cp-ar-"),
        );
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
        options.set_signal(Some(&web_sys::AbortSignal::timeout_with_u32(60_000)));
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
