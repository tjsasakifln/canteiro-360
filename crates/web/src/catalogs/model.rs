//! Estado da página de catálogos. Campos ficam só na memória desta aba e são mantidos
//! quando o servidor recusa. Situação, avisos, comparação e o que cada pessoa pode fazer
//! vêm prontos do servidor; o navegador só exibe e envia.
use crate::prototype::encode_query as encode;
use canteiro_contracts::catalogs::*;
use canteiro_domain::catalog::{CatalogCapability, LicenseKind, PayrollRegime};
use canteiro_domain::units::MeasureUnit;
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

/// Ato que pede motivo antes de enviar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Act {
    Discard,
    Withdraw,
}

/// O que está aberto: catálogo, edição, comparação e histórico de código.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct View {
    pub catalog: Option<String>,
    pub edition: Option<String>,
    pub text: String,
    pub category: String,
    pub page: u32,
    pub from: Option<String>,
    pub to: Option<String>,
    pub code: Option<String>,
}

#[derive(Clone, Copy)]
pub(super) struct Catalogs {
    pub state: RwSignal<Option<CatalogsState>>,
    pub csrf: RwSignal<String>,
    pub ready: RwSignal<bool>,
    pub busy: RwSignal<bool>,
    pub error: RwSignal<Option<Failure>>,
    pub message: RwSignal<String>,
    pub vals: RwSignal<BTreeMap<&'static str, String>>,
    pub view: RwSignal<View>,
    pub acting: RwSignal<Option<(Act, String, i64)>>,
    /// Revisor marcou que conferiu itens, contagens e comparação.
    pub reviewed: RwSignal<bool>,
    owner: RwSignal<Option<(String, String)>>,
    key: StoredValue<Option<(String, String)>>,
    active: StoredValue<Arc<AtomicBool>>,
}

impl Catalogs {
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
            view: RwSignal::new(View::default()),
            acting: RwSignal::new(None),
            reviewed: RwSignal::new(false),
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

    pub fn with<T>(self, f: impl FnOnce(&CatalogsState) -> T) -> Option<T> {
        self.state.with(|s| s.as_ref().map(f))
    }
    pub fn can(self) -> CatalogPermissions {
        self.with(|s| s.permissions.clone()).unwrap_or_default()
    }
    pub fn catalog(self) -> Option<CatalogDetail> {
        self.state
            .with(|s| s.as_ref().and_then(|s| s.catalog.clone()))
    }
    pub fn edition(self) -> Option<EditionDetail> {
        self.state
            .with(|s| s.as_ref().and_then(|s| s.edition.clone()))
    }

    /// Há algo digitado que se perderia ao sair da página.
    #[cfg_attr(not(feature = "hydrate"), allow(dead_code))]
    pub fn dirty(self) -> bool {
        self.acting.get_untracked().is_some()
            || self.vals.with_untracked(|m| {
                m.iter().any(|(id, v)| {
                    !v.trim().is_empty() && !id.starts_with("ct-find") && !id.starts_with("ct-cmp")
                })
            })
    }

    fn accept(self, response: CatalogsResponse) {
        let state = response.state;
        let owner = state
            .organization
            .as_ref()
            .map(|o| (state.current_user_email.clone(), o.id.clone()));
        if self.owner.get_untracked().is_some() && self.owner.get_untracked() != owner {
            self.vals.set(BTreeMap::new());
            self.acting.set(None);
            self.key.set_value(None);
            self.view.set(View::default());
        }
        self.owner.set(owner);
        let opened = state.edition.as_ref().map(|e| e.summary.id.clone());
        let catalog = state.catalog.as_ref().map(|c| c.id.clone());
        self.view.update(|v| {
            if v.edition != opened {
                self.reviewed.set(false);
            }
            v.edition = opened;
            v.catalog = catalog;
            if state.comparison.is_none() {
                v.from = None;
                v.to = None;
            }
            if state.history.is_none() {
                v.code = None;
            }
        });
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
        if error.code == "catalog_unavailable" {
            self.view.set(View::default());
        }
        if error.code == "catalog_review_mismatch" {
            self.reviewed.set(false);
        }
        let reload = matches!(
            error.code.as_str(),
            "context_changed"
                | "csrf_invalid"
                | "version_conflict"
                | "catalog_unavailable"
                | "catalog_review_mismatch"
                | "catalog_refused"
                | "catalog_state"
        );
        self.message.set(String::new());
        self.error.set(Some(error));
        later(|| super::focus("ct-feedback"));
        if reload {
            // O que estava na tela mudou: a conferência anterior não vale para o novo conteúdo.
            self.reviewed.set(false);
            self.load(false);
        }
    }

    fn query(self) -> String {
        let v = self.view.get_untracked();
        let page = (v.page > 0).then(|| v.page.to_string());
        let pairs = [
            ("catalogo", v.catalog.filter(|_| v.edition.is_none())),
            ("edicao", v.edition),
            ("busca", Some(v.text).filter(|t| !t.is_empty())),
            ("categoria", Some(v.category).filter(|t| !t.is_empty())),
            ("pagina", page),
            ("de", v.from),
            ("para", v.to),
            ("codigo", v.code),
        ];
        let mut out = String::new();
        for (key, value) in pairs {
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
        let path = format!("/api/catalogos/contexto{}", self.query());
        self.busy.set(true);
        leptos::task::spawn_local(async move {
            let result = request::<CatalogsResponse>(&path, None, None, None).await;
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

    /// Abre um catálogo, uma edição ou uma consulta; demais filtros voltam ao início.
    pub fn open(self, change: impl FnOnce(&mut View)) {
        self.view.update(change);
        self.acting.set(None);
        self.load(true);
        later(|| super::focus("ct-feedback"));
    }

    pub fn open_catalog(self, id: String) {
        self.open(|v| {
            *v = View {
                catalog: Some(id),
                ..View::default()
            }
        });
    }
    pub fn open_edition(self, id: String) {
        let catalog = self.view.get_untracked().catalog;
        self.open(|v| {
            *v = View {
                catalog,
                edition: Some(id),
                ..View::default()
            }
        });
    }
    pub fn find(self) {
        let text = self.take("ct-find-text");
        let category = self.take("ct-find-category");
        self.open(|v| {
            v.text = text;
            v.category = category;
            v.page = 0;
            v.from = None;
            v.to = None;
        });
    }
    pub fn page(self, page: u32) {
        self.open(|v| v.page = page);
    }
    pub fn compare(self) {
        let from = self.take("ct-cmp-from");
        let to = self.take("ct-cmp-to");
        if from.is_empty() || to.is_empty() || from == to {
            self.local_error(
                "Escolha duas edições disponíveis e diferentes para comparar.",
                if from.is_empty() {
                    "ct-cmp-from"
                } else {
                    "ct-cmp-to"
                },
            );
            return;
        }
        self.open(|v| {
            v.edition = None;
            v.from = Some(from);
            v.to = Some(to);
            v.page = 0;
        });
    }
    pub fn history(self, code: String) {
        if code.trim().is_empty() {
            self.local_error("Informe o código do item.", "ct-cmp-code");
            return;
        }
        self.open(|v| v.code = Some(code.trim().to_owned()));
    }

    fn context(self) -> Option<CatalogsContext> {
        self.state.with_untracked(|s| {
            let s = s.as_ref()?;
            Some(CatalogsContext {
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

    fn send(self, command: CatalogCommand, clear: Option<&'static str>) {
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
        let path = format!("/api/catalogos/comando{}", self.query());
        leptos::task::spawn_local(async move {
            let result =
                request::<CatalogsResponse>(&path, Some(body), Some(&csrf), key.as_deref()).await;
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
                    self.acting.set(None);
                    self.reviewed.set(false);
                    let message = response.message.clone();
                    let subject = response.subject.clone();
                    let opens_catalog = matches!(command, CatalogCommand::CreateCatalog { .. });
                    let opens_edition = matches!(command, CatalogCommand::CreateEdition { .. });
                    self.accept(response);
                    if let Some(subject) = subject.filter(|_| opens_catalog || opens_edition) {
                        if opens_catalog {
                            self.open_catalog(subject);
                        } else {
                            self.open_edition(subject);
                        }
                    }
                    if !message.is_empty() {
                        self.message.set(message);
                        later(|| super::focus("ct-feedback"));
                    }
                }
                Err(error) => self.failed(error),
            }
        });
    }

    fn catalog_input(self, prefix: &'static [&'static str; 9]) -> CatalogInput {
        CatalogInput {
            name: self.take(prefix[0]),
            source_name: self.take(prefix[1]),
            license_kind: LicenseKind::parse(&self.take(prefix[2])),
            license_holder: self.take(prefix[3]),
            license_reference: self.take(prefix[4]),
            license_url: self.take(prefix[5]),
            license_accessed_on: self.take(prefix[6]),
            license_valid_until: self.take(prefix[7]),
            staleness_months: self.take(prefix[8]),
        }
    }

    pub fn create_catalog(self) {
        let Some(context) = self.context() else {
            return;
        };
        let catalog = self.catalog_input(&super::views::NEW_CATALOG_IDS);
        if catalog.license_kind.is_none() {
            self.local_error(
                "Escolha o tipo de licença de uso da base.",
                "ct-new-license",
            );
            return;
        }
        self.send(
            CatalogCommand::CreateCatalog { context, catalog },
            Some("ct-new-"),
        );
    }

    /// Preenche o formulário de edição do catálogo com o que está gravado.
    pub fn start_edit(self) {
        let Some(c) = self.catalog() else { return };
        let i = c.input;
        let values = [
            i.name,
            i.source_name,
            i.license_kind
                .map(|k| k.as_str().to_owned())
                .unwrap_or_default(),
            i.license_holder,
            i.license_reference,
            i.license_url,
            i.license_accessed_on,
            i.license_valid_until,
            i.staleness_months,
        ];
        for (id, value) in super::views::EDIT_CATALOG_IDS.iter().zip(values) {
            self.set(id, value);
        }
        self.set("ct-edit-open", "1".into());
        later(|| super::focus("ct-edit-name"));
    }

    pub fn update_catalog(self) {
        let Some(context) = self.context() else {
            return;
        };
        let Some(c) = self.catalog() else { return };
        let catalog = self.catalog_input(&super::views::EDIT_CATALOG_IDS);
        self.send(
            CatalogCommand::UpdateCatalog {
                context,
                catalog_id: c.id,
                expected_version: c.version,
                catalog,
            },
            Some("ct-edit-"),
        );
    }

    pub fn create_edition(self) {
        let Some(context) = self.context() else {
            return;
        };
        let Some(c) = self.catalog() else { return };
        let regime = PayrollRegime::parse(&self.take("ct-ed-regime"));
        if regime.is_none() {
            self.local_error("Escolha o regime informado pela fonte.", "ct-ed-regime");
            return;
        }
        self.send(
            CatalogCommand::CreateEdition {
                context,
                edition: EditionInput {
                    catalog_id: c.id,
                    competence: self.take("ct-ed-competence"),
                    uf: self.take("ct-ed-uf"),
                    municipality_code: self.take("ct-ed-municipality"),
                    locality_label: self.take("ct-ed-locality"),
                    regime,
                    source_published_on: self.take("ct-ed-published"),
                },
            },
            Some("ct-ed-"),
        );
    }

    pub fn submit_import(self) {
        let Some(context) = self.context() else {
            return;
        };
        let Some(e) = self.edition() else { return };
        let Some(numeric_convention) = NumericConvention::parse(&self.take("ct-imp-convention"))
        else {
            self.local_error(
                "Escolha como os números estão escritos no arquivo.",
                "ct-imp-convention",
            );
            return;
        };
        #[cfg(feature = "hydrate")]
        {
            let Some(file) = chosen_file("ct-imp-file") else {
                self.local_error("Escolha o arquivo CSV da edição.", "ct-imp-file");
                return;
            };
            if file.size() > 4.0 * 1024.0 * 1024.0 {
                self.local_error(
                    "O arquivo passa de 4 MiB. Divida a base em edições menores.",
                    "ct-imp-file",
                );
                return;
            }
            let name = file.name();
            let active = self.active.get_value();
            self.busy.set(true);
            leptos::task::spawn_local(async move {
                let bytes = read_file(&file).await;
                if !active.load(Ordering::Acquire) {
                    return;
                }
                self.busy.set(false);
                let Some(bytes) = bytes else {
                    self.local_error(
                        "O navegador não conseguiu ler o arquivo. Escolha-o de novo.",
                        "ct-imp-file",
                    );
                    return;
                };
                self.send(
                    CatalogCommand::SubmitImport {
                        context,
                        edition_id: e.summary.id,
                        edition_version: e.summary.version,
                        file_name: name,
                        numeric_convention,
                        content_base64: base64(&bytes),
                    },
                    Some("ct-imp-"),
                );
                clear_file("ct-imp-file");
            });
        }
        #[cfg(not(feature = "hydrate"))]
        let _ = (context, e, numeric_convention);
    }

    pub fn revalidate(self, import: &ImportView) {
        let Some(context) = self.context() else {
            return;
        };
        self.send(
            CatalogCommand::RevalidateImport {
                context,
                import_id: import.id.clone(),
                import_version: import.version,
            },
            None,
        );
    }

    /// Leva a necessidade de conversão ao formulário, para a pessoa informar fator e motivo.
    pub fn prepare_conversion(self, need: &ConversionNeed) {
        self.set("ct-cv-code", need.code.clone());
        self.set("ct-cv-from", need.from_unit.symbol().into());
        self.set("ct-cv-to", need.to_unit.symbol().into());
        later(|| super::focus("ct-cv-factor"));
    }

    pub fn register_conversion(self) {
        let Some(context) = self.context() else {
            return;
        };
        let Some(c) = self.catalog() else { return };
        let from = self.take("ct-cv-from").parse::<MeasureUnit>();
        let to = self.take("ct-cv-to").parse::<MeasureUnit>();
        let (Ok(from_unit), Ok(to_unit)) = (from, to) else {
            self.local_error("Escolha as duas unidades da conversão.", "ct-cv-from");
            return;
        };
        self.send(
            CatalogCommand::RegisterConversion {
                context,
                catalog_id: c.id,
                code: self.take("ct-cv-code"),
                from_unit,
                to_unit,
                factor: self.take("ct-cv-factor"),
                justification: self.take("ct-cv-justification"),
            },
            Some("ct-cv-"),
        );
    }

    pub fn publish(self, import: &ImportView) {
        let Some(context) = self.context() else {
            return;
        };
        let Some(e) = self.edition() else { return };
        if !self.reviewed.get_untracked() {
            self.local_error(
                "Marque que conferiu os itens, as contagens e a comparação antes de disponibilizar.",
                "ct-pub-reviewed",
            );
            return;
        }
        self.send(
            CatalogCommand::PublishEdition {
                context,
                edition_id: e.summary.id,
                edition_version: e.summary.version,
                import_id: import.id.clone(),
                import_version: import.version,
                reviewed_content_hash: import.content_hash.clone(),
            },
            None,
        );
    }

    pub fn start(self, act: Act, id: String, version: i64) {
        self.clear("ct-act-");
        self.acting.set(Some((act, id, version)));
        later(|| super::focus("ct-act-reason"));
    }
    pub fn cancel_act(self) {
        self.acting.set(None);
        self.clear("ct-act-");
    }
    pub fn submit_act(self) {
        let Some((act, id, version)) = self.acting.get_untracked() else {
            return;
        };
        let Some(context) = self.context() else {
            return;
        };
        let reason = self.take("ct-act-reason");
        let command = match act {
            Act::Discard => CatalogCommand::DiscardImport {
                context,
                import_id: id,
                import_version: version,
                reason,
            },
            Act::Withdraw => CatalogCommand::WithdrawEdition {
                context,
                edition_id: id,
                edition_version: version,
                reason,
            },
        };
        self.send(command, Some("ct-act-"));
    }

    pub fn set_capability(self, granted: bool) {
        let Some(context) = self.context() else {
            return;
        };
        let user_id = self.take("ct-perm-person");
        let Some(capability) = CatalogCapability::parse(&self.take("ct-perm-capability")) else {
            self.local_error("Escolha a pessoa e a permissão.", "ct-perm-capability");
            return;
        };
        if user_id.is_empty() {
            self.local_error("Escolha a pessoa e a permissão.", "ct-perm-person");
            return;
        }
        self.send(
            CatalogCommand::SetCapability {
                context,
                user_id,
                capability,
                granted,
                reason: self.take("ct-perm-reason"),
            },
            Some("ct-perm-reason"),
        );
    }
}

/// Base64 padrão, para enviar o arquivo dentro do comando JSON.
#[cfg_attr(not(feature = "hydrate"), allow(dead_code))]
pub(crate) fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(TABLE[((n >> (18 - 6 * i)) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(feature = "hydrate")]
pub(crate) fn chosen_file(id: &str) -> Option<web_sys::File> {
    use wasm_bindgen::JsCast;
    web_sys::window()?
        .document()?
        .get_element_by_id(id)?
        .dyn_into::<web_sys::HtmlInputElement>()
        .ok()?
        .files()?
        .get(0)
}

#[cfg(feature = "hydrate")]
pub(crate) fn clear_file(id: &str) {
    use wasm_bindgen::JsCast;
    if let Some(input) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.get_element_by_id(id))
        .and_then(|e| e.dyn_into::<web_sys::HtmlInputElement>().ok())
    {
        input.set_value("");
    }
}

#[cfg(feature = "hydrate")]
pub(crate) async fn read_file(file: &web_sys::File) -> Option<Vec<u8>> {
    let buffer = wasm_bindgen_futures::JsFuture::from(file.array_buffer())
        .await
        .ok()?;
    Some(js_sys::Uint8Array::new(&buffer).to_vec())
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

#[cfg(test)]
mod tests {
    #[test]
    fn base64_matches_the_standard_alphabet_and_padding() {
        assert_eq!(super::base64(b""), "");
        assert_eq!(super::base64(b"f"), "Zg==");
        assert_eq!(super::base64(b"fo"), "Zm8=");
        assert_eq!(super::base64(b"foo"), "Zm9v");
        assert_eq!(super::base64("preço;1,5".as_bytes()), "cHJlw6dvOzEsNQ==");
    }
}
