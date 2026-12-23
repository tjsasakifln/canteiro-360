//! Estado da página de obrigações técnicas. Campos ficam só na memória desta aba e são
//! mantidos quando o servidor recusa, para a pessoa corrigir e enviar de novo. A
//! avaliação das exigências vem pronta do servidor; o navegador só exibe.
use crate::prototype::encode_query as encode;
use canteiro_contracts::technical::*;
use canteiro_domain::technical::{
    Activity, BasisKind, Gate, Origin, RecordKind, Relation, Requirement,
};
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

/// Ato aberto sobre um item da lista: o formulário de ação é um só.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Act {
    Attach,
    End,
    Invalidate,
    Check,
    Relate,
    EndDesignation,
    Retire,
    Decide,
    Revoke,
}

#[derive(Clone, Copy)]
pub(super) struct Technical {
    pub state: RwSignal<Option<TechnicalState>>,
    pub csrf: RwSignal<String>,
    pub ready: RwSignal<bool>,
    pub busy: RwSignal<bool>,
    pub error: RwSignal<Option<Failure>>,
    pub message: RwSignal<String>,
    pub tab: RwSignal<&'static str>,
    pub vals: RwSignal<BTreeMap<&'static str, String>>,
    /// Atividades marcadas no registro novo.
    pub activities: RwSignal<Vec<Activity>>,
    pub open: RwSignal<Option<String>>,
    /// Ato aberto: qual, sobre qual item (identificador e versão) e o rótulo do item.
    pub acting: RwSignal<Option<(Act, String, i64, String)>>,
    owner: RwSignal<Option<(String, String)>>,
    key: StoredValue<Option<(String, String)>>,
    active: StoredValue<Arc<AtomicBool>>,
}

impl Technical {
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
            tab: RwSignal::new("pending"),
            vals: RwSignal::new(BTreeMap::new()),
            activities: RwSignal::new(Vec::new()),
            open: RwSignal::new(None),
            acting: RwSignal::new(None),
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

    pub fn detail(self) -> Option<TechnicalDetail> {
        self.state
            .with(|s| s.as_ref().and_then(|s| s.detail.clone()))
    }
    pub fn can(self) -> TechnicalAbilities {
        self.detail().map(|d| d.abilities).unwrap_or_default()
    }

    /// Há algo digitado que se perderia ao sair da página.
    #[cfg_attr(not(feature = "hydrate"), allow(dead_code))]
    pub fn dirty(self) -> bool {
        self.acting.get_untracked().is_some()
            || !self.activities.get_untracked().is_empty()
            || self.vals.with_untracked(|m| {
                m.iter().any(|(id, v)| {
                    !v.trim().is_empty() && !id.starts_with("tc-eval") && *id != "tc-scope"
                })
            })
    }

    fn accept(self, response: TechnicalResponse) {
        let state = response.state;
        let owner = state
            .organization
            .as_ref()
            .map(|o| (state.current_user_email.clone(), o.id.clone()));
        if self.owner.get_untracked().is_some() && self.owner.get_untracked() != owner {
            self.vals.set(BTreeMap::new());
            self.activities.set(Vec::new());
            self.acting.set(None);
            self.key.set_value(None);
        }
        self.owner.set(owner);
        let opened = state.detail.as_ref().map(|d| d.scope_id.clone());
        if self.open.get_untracked() != opened {
            self.acting.set(None);
        }
        self.open.set(opened);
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
        if error.code == "technical_unavailable" {
            self.open.set(None);
        }
        let reload = matches!(
            error.code.as_str(),
            "context_changed" | "csrf_invalid" | "version_conflict" | "technical_unavailable"
        );
        self.message.set(String::new());
        self.error.set(Some(error));
        later(|| super::focus("tc-feedback"));
        if reload {
            self.load(false);
        }
    }

    fn query(self) -> String {
        let mut out = String::new();
        let pairs = [
            ("referencia", self.open.get_untracked().unwrap_or_default()),
            ("data", self.take("tc-eval-date")),
            ("evento", self.take("tc-eval-gate")),
        ];
        for (key, value) in pairs {
            if value.is_empty() {
                continue;
            }
            out.push(if out.is_empty() { '?' } else { '&' });
            out.push_str(key);
            out.push('=');
            out.push_str(&encode(&value));
        }
        out
    }

    pub fn load(self, announce: bool) {
        let active = self.active.get_value();
        let path = format!("/api/obrigacoes-tecnicas/contexto{}", self.query());
        self.busy.set(true);
        leptos::task::spawn_local(async move {
            let result = request::<TechnicalResponse>(&path, None, None, None).await;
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
                            .set("Avaliação atualizada. Nenhuma operação foi reenviada.".into());
                        later(|| super::focus("tc-feedback"));
                    }
                }
                Err(error) if error.code == "network_unavailable" && !announce => {
                    self.ready.set(false);
                }
                Err(error) => self.failed(error),
            }
        });
    }

    pub fn open_scope(self) {
        let chosen = self.take("tc-scope");
        if chosen.is_empty() {
            self.local_error(
                "Escolha a obra, o contrato, o orçamento ou o projeto.",
                "tc-scope",
            );
            return;
        }
        self.open.set(Some(chosen));
        self.acting.set(None);
        self.tab.set("pending");
        self.load(false);
    }

    fn context(self) -> Option<TechnicalContext> {
        self.state.with_untracked(|s| {
            let s = s.as_ref()?;
            Some(TechnicalContext {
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
    fn key_for(self, command: &TechnicalCommand) -> Option<String> {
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

    fn send(self, command: TechnicalCommand, clear: Option<&'static str>) {
        if self.busy.get_untracked() {
            return;
        }
        let key = self.key_for(&command);
        self.busy.set(true);
        self.error.set(None);
        let csrf = self.csrf.get_untracked();
        let active = self.active.get_value();
        let path = format!("/api/obrigacoes-tecnicas/comando{}", self.query());
        leptos::task::spawn_local(async move {
            let body = serde_json::to_string(&command).ok();
            let result =
                request::<TechnicalResponse>(&path, body, Some(&csrf), key.as_deref()).await;
            if !active.load(Ordering::Acquire) {
                return;
            }
            self.busy.set(false);
            match result {
                Ok(response) => {
                    self.key.set_value(None);
                    if let Some(prefix) = clear {
                        self.clear(prefix);
                        if prefix == "tc-rec-" {
                            self.activities.set(Vec::new());
                        }
                    }
                    self.acting.set(None);
                    let message = response.message.clone();
                    self.accept(response);
                    if !message.is_empty() {
                        self.message.set(message);
                        later(|| super::focus("tc-feedback"));
                    }
                }
                Err(error) => self.failed(error),
            }
        });
    }

    fn scope(self) -> Option<(TechnicalContext, String)> {
        Some((self.context()?, self.open.get_untracked()?))
    }

    pub fn create_record(self) {
        let Some((context, scope_id)) = self.scope() else {
            return;
        };
        let kind = RecordKind::parse(&self.take("tc-rec-kind"));
        if kind.is_none() {
            self.local_error("Escolha o tipo do registro.", "tc-rec-kind");
            return;
        }
        let mut activities = self.activities.get_untracked();
        activities.sort();
        if activities.is_empty() {
            self.local_error(
                "Marque ao menos uma atividade coberta pelo registro.",
                "tc-rec-activity-budget",
            );
            return;
        }
        self.send(
            TechnicalCommand::CreateRecord {
                context,
                scope_id,
                record: RecordInput {
                    kind,
                    number: self.take("tc-rec-number"),
                    council_uf: self.take("tc-rec-uf"),
                    professional_id: self.take("tc-rec-professional"),
                    issuer: self.take("tc-rec-issuer"),
                    description: self.take("tc-rec-description"),
                    activities,
                    amount: self.take("tc-rec-amount"),
                    registered_on: self.take("tc-rec-registered"),
                    valid_from: self.take("tc-rec-from"),
                    valid_until: self.take("tc-rec-until"),
                    document_version_id: self.take("tc-rec-document"),
                },
            },
            Some("tc-rec-"),
        );
    }

    pub fn designate(self) {
        let Some((context, scope_id)) = self.scope() else {
            return;
        };
        let activity = Activity::parse(&self.take("tc-des-activity"));
        if activity.is_none() {
            self.local_error("Escolha a atividade da atuação.", "tc-des-activity");
            return;
        }
        self.send(
            TechnicalCommand::Designate {
                context,
                scope_id,
                designation: DesignationInput {
                    professional_id: self.take("tc-des-professional"),
                    activity,
                    position: self.take("tc-des-position"),
                    party_id: self.take("tc-des-party"),
                    starts_on: self.take("tc-des-starts"),
                },
            },
            Some("tc-des-"),
        );
    }

    pub fn define_obligation(self) {
        let Some((context, scope_id)) = self.scope() else {
            return;
        };
        let requirement = Requirement::parse(&self.take("tc-obl-requirement"));
        let activity = Activity::parse(&self.take("tc-obl-activity"));
        let gate = Gate::parse(&self.take("tc-obl-gate"));
        let origin = Origin::parse(&self.take("tc-obl-origin"));
        for (missing, target, text) in [
            (
                requirement.is_none(),
                "tc-obl-requirement",
                "Escolha o que é exigido.",
            ),
            (
                activity.is_none(),
                "tc-obl-activity",
                "Escolha a atividade.",
            ),
            (
                gate.is_none(),
                "tc-obl-gate",
                "Escolha o evento em que é exigido.",
            ),
            (
                origin.is_none(),
                "tc-obl-origin",
                "Escolha a origem da exigência.",
            ),
        ] {
            if missing {
                self.local_error(text, target);
                return;
            }
        }
        self.send(
            TechnicalCommand::DefineObligation {
                context,
                scope_id,
                obligation: ObligationInput {
                    requirement,
                    activity,
                    gate,
                    origin,
                    source_code: self.take("tc-obl-source"),
                    source_location: self.take("tc-obl-location"),
                    note: self.take("tc-obl-note"),
                },
            },
            Some("tc-obl-"),
        );
    }

    pub fn request_exception(self) {
        let Some((context, scope_id)) = self.scope() else {
            return;
        };
        let obligation = self.take("tc-exc-obligation");
        let version = self
            .detail()
            .and_then(|d| d.obligations.into_iter().find(|o| o.id == obligation))
            .map(|o| o.version)
            .unwrap_or_default();
        let basis_kind = BasisKind::parse(&self.take("tc-exc-kind"));
        if obligation.is_empty() || basis_kind.is_none() {
            self.local_error(
                "Escolha a exigência e o tipo de fundamento.",
                if obligation.is_empty() {
                    "tc-exc-obligation"
                } else {
                    "tc-exc-kind"
                },
            );
            return;
        }
        let justification = self.take("tc-exc-justification");
        if justification.trim().chars().count() < 40 {
            self.local_error(
                "Explique, com ao menos 40 caracteres, por que a obrigação não se aplica a esta atividade e indique o fundamento.",
                "tc-exc-justification",
            );
            return;
        }
        self.send(
            TechnicalCommand::RequestException {
                context,
                scope_id,
                exception: ExceptionInput {
                    obligation_id: obligation,
                    obligation_version: version,
                    basis_kind,
                    basis_source_code: self.take("tc-exc-source"),
                    basis_location: self.take("tc-exc-location"),
                    basis_document_version_id: self.take("tc-exc-document"),
                    justification,
                    valid_until: self.take("tc-exc-until"),
                },
            },
            Some("tc-exc-"),
        );
    }

    pub fn start(self, act: Act, id: String, version: i64, label: String) {
        self.clear("tc-act-");
        self.acting.set(Some((act, id, version, label)));
        later(|| super::focus("tc-act-title"));
    }

    pub fn cancel_act(self) {
        self.acting.set(None);
        self.clear("tc-act-");
    }

    /// Envia o ato aberto. `approve` só vale para a decisão de exceção.
    pub fn submit_act(self, approve: bool) {
        let Some((act, target, version, _)) = self.acting.get_untracked() else {
            return;
        };
        let Some((context, scope_id)) = self.scope() else {
            return;
        };
        let reason = self.take("tc-act-reason");
        let date = self.take("tc-act-date");
        let command = match act {
            Act::Attach => TechnicalCommand::AttachDocument {
                context,
                scope_id,
                record_id: target,
                expected_version: version,
                document_version_id: self.take("tc-act-document"),
            },
            Act::End => TechnicalCommand::EndRecord {
                context,
                scope_id,
                record_id: target,
                expected_version: version,
                ended_on: date,
                reason,
            },
            Act::Invalidate => TechnicalCommand::InvalidateRecord {
                context,
                scope_id,
                record_id: target,
                expected_version: version,
                reason,
            },
            Act::Check => TechnicalCommand::RecordCheck {
                context,
                scope_id,
                record_id: target,
                checked_on: date,
                source: self.take("tc-act-source"),
                evidence_version_id: self.take("tc-act-document"),
                note: reason,
            },
            Act::Relate => {
                let Some(relation) = Relation::parse(&self.take("tc-act-relation")) else {
                    self.local_error("Escolha o tipo de ligação.", "tc-act-relation");
                    return;
                };
                TechnicalCommand::RelateRecords {
                    context,
                    scope_id,
                    from_record: self.take("tc-act-other"),
                    to_record: target,
                    relation,
                    effective_on: date,
                    reason,
                }
            }
            Act::EndDesignation => TechnicalCommand::EndDesignation {
                context,
                scope_id,
                designation_id: target,
                expected_version: version,
                ends_on: date,
                reason,
            },
            Act::Retire => TechnicalCommand::RetireObligation {
                context,
                scope_id,
                obligation_id: target,
                expected_version: version,
                reason,
            },
            Act::Decide => TechnicalCommand::DecideException {
                context,
                scope_id,
                exception_id: target,
                expected_version: version,
                approve,
                note: reason,
            },
            Act::Revoke => TechnicalCommand::RevokeException {
                context,
                scope_id,
                exception_id: target,
                expected_version: version,
                reason,
            },
        };
        self.send(command, Some("tc-act-"));
    }

    pub fn toggle_activity(self, activity: Activity, on: bool) {
        self.activities.update(|list| {
            list.retain(|a| *a != activity);
            if on {
                list.push(activity);
            }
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
