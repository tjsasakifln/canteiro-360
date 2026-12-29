//! Estado das páginas de cotação. Campos ficam só na memória desta aba e são mantidos quando
//! o servidor recusa. Quadro, totais, alertas e classificação vêm prontos do servidor; o
//! navegador só exibe e monta os pedidos, que o servidor confere de novo.
use crate::prototype::encode_query as encode;
use canteiro_contracts::forms::{DecimalKind, parse_decimal_pt_br};
use canteiro_contracts::quotations::*;
use canteiro_domain::quotation::{Criterion, EqualizationMethod, LineStatus};
use leptos::prelude::*;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub(crate) struct Failure {
    pub code: String,
    pub message: String,
}

fn unavailable() -> Failure {
    Failure {
        code: "network_unavailable".into(),
        message: "Não foi possível confirmar a resposta do servidor. Os campos continuam preenchidos; tente de novo. A mesma operação não é registrada duas vezes.".into(),
    }
}

pub(crate) fn later(action: impl FnOnce() + 'static) {
    #[cfg(feature = "hydrate")]
    request_animation_frame(action);
    #[cfg(not(feature = "hydrate"))]
    let _ = action;
}

#[derive(Clone, Copy)]
pub(super) struct Q {
    pub supplier_mode: bool,
    pub buyer: RwSignal<Option<QuotationState>>,
    pub supplier: RwSignal<Option<SupplierState>>,
    pub csrf: RwSignal<String>,
    pub ready: RwSignal<bool>,
    pub busy: RwSignal<bool>,
    pub error: RwSignal<Option<Failure>>,
    pub message: RwSignal<String>,
    pub vals: RwSignal<BTreeMap<String, String>>,
    pub budget: RwSignal<String>,
    pub request: RwSignal<String>,
    pub revision: RwSignal<String>,
    key: StoredValue<Option<(String, String)>>,
    active: StoredValue<Arc<AtomicBool>>,
}

impl Q {
    pub fn new(supplier_mode: bool) -> Self {
        let active = Arc::new(AtomicBool::new(true));
        on_cleanup({
            let active = Arc::clone(&active);
            move || active.store(false, Ordering::Release)
        });
        Self {
            supplier_mode,
            buyer: RwSignal::new(None),
            supplier: RwSignal::new(None),
            csrf: RwSignal::new(String::new()),
            ready: RwSignal::new(false),
            busy: RwSignal::new(false),
            error: RwSignal::new(None),
            message: RwSignal::new(String::new()),
            vals: RwSignal::new(BTreeMap::new()),
            budget: RwSignal::new(String::new()),
            request: RwSignal::new(String::new()),
            revision: RwSignal::new(String::new()),
            key: StoredValue::new(None),
            active: StoredValue::new(active),
        }
    }

    pub fn get(self, id: &str) -> String {
        self.vals.with(|m| m.get(id).cloned().unwrap_or_default())
    }
    pub fn take(self, id: &str) -> String {
        self.vals
            .with_untracked(|m| m.get(id).cloned().unwrap_or_default())
    }
    /// Valor digitado ou, sem digitação, o que o servidor tem.
    pub fn take_or(self, id: &str, default: &str) -> String {
        self.vals
            .with_untracked(|m| m.get(id).cloned())
            .unwrap_or_else(|| default.to_owned())
    }
    pub fn set(self, id: String, value: String) {
        self.vals.update(|m| {
            m.insert(id, value);
        });
    }
    fn clear(self, prefix: &str) {
        self.vals
            .update(|m| m.retain(|k, _| !k.starts_with(prefix)));
    }
    pub fn checked(self, id: &str) -> bool {
        self.get(id) == "1"
    }

    pub fn detail(self) -> Option<RequestDetail> {
        self.buyer
            .with(|s| s.as_ref().and_then(|s| s.detail.clone()))
    }
    pub fn company(self) -> bool {
        if self.supplier_mode {
            self.supplier
                .with(|s| s.as_ref().is_some_and(|s| s.organization.is_some()))
        } else {
            self.buyer
                .with(|s| s.as_ref().is_some_and(|s| s.organization.is_some()))
        }
    }

    #[cfg_attr(not(feature = "hydrate"), allow(dead_code))]
    pub fn dirty(self) -> bool {
        self.vals.with_untracked(|m| {
            m.iter().any(|(id, v)| {
                !v.trim().is_empty() && id != "qt-budget" && !id.starts_with("qt-crit")
            })
        })
    }

    fn failed(self, error: Failure) {
        if error.code == "session_expired" {
            self.ready.set(false);
        }
        if error.code == "operation_key_reused" {
            self.key.set_value(None);
        }
        if matches!(
            error.code.as_str(),
            "quotation_unavailable" | "quotation_not_found"
        ) {
            self.request.set(String::new());
        }
        let reload = matches!(
            error.code.as_str(),
            "context_changed"
                | "csrf_invalid"
                | "version_conflict"
                | "comparison_changed"
                | "scope_revised"
                | "quotation_unavailable"
                | "quotation_not_found"
                | "quotation_refused"
                | "decision_exists"
        );
        self.message.set(String::new());
        self.error.set(Some(error));
        later(|| super::focus("qt-feedback"));
        if reload {
            self.load(false);
        }
    }

    fn path(self, end: &str) -> String {
        if self.supplier_mode {
            return format!("/api/fornecedor/cotacoes/{end}");
        }
        let mut out = format!("/api/cotacoes/{end}");
        let pairs = [
            ("orcamento", self.budget.get_untracked()),
            ("cotacao", self.request.get_untracked()),
            ("revisao", self.revision.get_untracked()),
        ];
        let mut first = true;
        for (key, value) in pairs {
            if value.is_empty() || end != "contexto" {
                continue;
            }
            out.push(if first { '?' } else { '&' });
            first = false;
            out.push_str(key);
            out.push('=');
            out.push_str(&encode(&value));
        }
        out
    }

    fn take_buyer(self, r: QuotationResponse) {
        if let Some(s) = &r.subject
            && !self.supplier_mode
        {
            self.request.set(s.clone());
        }
        self.budget
            .set(r.state.selected_budget.clone().unwrap_or_default());
        self.request.set(
            r.state
                .detail
                .as_ref()
                .map(|d| d.id.clone())
                .unwrap_or_default(),
        );
        self.csrf.set(r.csrf);
        self.buyer.set(Some(r.state));
        self.ready.set(true);
    }
    fn take_supplier(self, r: SupplierResponse) {
        self.csrf.set(r.csrf);
        self.supplier.set(Some(r.state));
        self.ready.set(true);
    }

    pub fn load(self, announce: bool) {
        let active = self.active.get_value();
        let path = self.path("contexto");
        self.busy.set(true);
        leptos::task::spawn_local(async move {
            let done = if self.supplier_mode {
                request::<SupplierResponse>(&path, None, None, None)
                    .await
                    .map(|r| self.take_supplier(r))
            } else {
                request::<QuotationResponse>(&path, None, None, None)
                    .await
                    .map(|r| self.take_buyer(r))
            };
            if !active.load(Ordering::Acquire) {
                return;
            }
            self.busy.set(false);
            match done {
                Ok(()) if announce => {
                    self.error.set(None);
                    self.message
                        .set("Dados atualizados. Nenhuma operação foi reenviada.".into());
                    later(|| super::focus("qt-feedback"));
                }
                Ok(()) => {}
                Err(e) if e.code == "network_unavailable" && !announce => self.ready.set(false),
                Err(e) => self.failed(e),
            }
        });
    }

    pub fn open_budget(self) {
        let b = self.take("qt-budget");
        if b.is_empty() {
            self.local_error("Escolha o orçamento.", "qt-budget");
            return;
        }
        self.budget.set(b);
        self.request.set(String::new());
        self.revision.set(String::new());
        self.load(false);
    }
    pub fn open_request(self, id: String) {
        self.request.set(id);
        self.load(false);
        later(|| super::focus("qt-detail-heading"));
    }
    pub fn pick_revision(self, id: String) {
        self.set("qt-new-revision".into(), id.clone());
        self.revision.set(id);
        self.load(false);
    }

    pub fn local_error(self, message: &str, target: &'static str) {
        self.message.set(String::new());
        self.error.set(Some(Failure {
            code: "invalid_input".into(),
            message: message.into(),
        }));
        later(move || super::focus(target));
    }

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

    fn post<C: Serialize>(self, command: &C, clear: &'static str) {
        if self.busy.get_untracked() {
            return;
        }
        let Ok(body) = serde_json::to_string(command) else {
            return;
        };
        let key = self.key_for(&body);
        self.busy.set(true);
        self.error.set(None);
        let csrf = self.csrf.get_untracked();
        let active = self.active.get_value();
        let path = self.path("comando");
        leptos::task::spawn_local(async move {
            let done = if self.supplier_mode {
                request::<SupplierResponse>(&path, Some(body), Some(&csrf), key.as_deref())
                    .await
                    .map(|r| {
                        let m = r.message.clone();
                        self.take_supplier(r);
                        m
                    })
            } else {
                request::<QuotationResponse>(&path, Some(body), Some(&csrf), key.as_deref())
                    .await
                    .map(|r| {
                        let m = r.message.clone();
                        self.take_buyer(r);
                        m
                    })
            };
            if !active.load(Ordering::Acquire) {
                return;
            }
            self.busy.set(false);
            match done {
                Ok(message) => {
                    self.key.set_value(None);
                    if !clear.is_empty() {
                        self.clear(clear);
                    }
                    self.message.set(message);
                    later(|| super::focus("qt-feedback"));
                }
                Err(e) => self.failed(e),
            }
        });
    }

    pub fn context(self) -> Option<QuotationContext> {
        let pick = |org: Option<String>, v: i64| {
            org.map(|organization_id| QuotationContext {
                organization_id,
                context_version: v,
            })
        };
        if self.supplier_mode {
            self.supplier.with_untracked(|s| {
                let s = s.as_ref()?;
                pick(
                    s.organization.as_ref().map(|o| o.id.clone()),
                    s.context_version,
                )
            })
        } else {
            self.buyer.with_untracked(|s| {
                let s = s.as_ref()?;
                pick(
                    s.organization.as_ref().map(|o| o.id.clone()),
                    s.context_version,
                )
            })
        }
    }

    fn opened(self) -> Option<(QuotationContext, String, i64)> {
        let d = self.buyer.with_untracked(|s| s.as_ref()?.detail.clone())?;
        Some((self.context()?, d.id, d.version))
    }

    pub fn create(self) {
        let Some(context) = self.context() else {
            return;
        };
        let revision_id = self.take("qt-new-revision");
        if revision_id.is_empty() {
            return self.local_error(
                "Escolha a revisão finalizada ou aprovada.",
                "qt-new-revision",
            );
        }
        let item_ids = self.vals.with_untracked(|m| {
            m.iter()
                .filter(|(k, v)| k.starts_with("qt-new-item-") && *v == "1")
                .map(|(k, _)| k.trim_start_matches("qt-new-item-").to_owned())
                .collect()
        });
        self.post(
            &QuotationCommand::Create {
                context,
                budget_id: self.budget.get_untracked(),
                revision_id,
                title: self.take("qt-new-title"),
                criteria: self.take("qt-new-criteria"),
                requested_days: self.take("qt-new-days"),
                hide_internal_prices: self.take("qt-new-show") != "1",
                item_ids,
            },
            "qt-new-",
        );
    }

    pub fn edit(self) {
        let Some((context, request_id, expected_version)) = self.opened() else {
            return;
        };
        let d = self.detail().unwrap();
        let days = d.requested_days.map(|v| v.to_string()).unwrap_or_default();
        self.post(
            &QuotationCommand::EditDraft {
                context,
                request_id,
                expected_version,
                title: self.take_or("qt-ed-title", &d.title),
                criteria: self.take_or("qt-ed-criteria", &d.criteria),
                requested_days: self.take_or("qt-ed-days", &days),
                hide_internal_prices: self
                    .take_or("qt-ed-show", if d.hide_internal_prices { "0" } else { "1" })
                    != "1",
            },
            "qt-ed-",
        );
    }

    pub fn invite(self) {
        let Some((context, request_id, expected_version)) = self.opened() else {
            return;
        };
        let supplier_id = self.take("qt-inv-supplier");
        if supplier_id.is_empty() {
            return self.local_error("Escolha o fornecedor do cadastro.", "qt-inv-supplier");
        }
        self.post(
            &QuotationCommand::Invite {
                context,
                request_id,
                expected_version,
                supplier_id,
                responder_email: self.take("qt-inv-email"),
            },
            "qt-inv-",
        );
    }

    pub fn withdraw_invitation(self, invitation_id: String, invitation_version: i64) {
        let Some((context, request_id, expected_version)) = self.opened() else {
            return;
        };
        let reason = self.take(&format!("qt-wd-{invitation_id}"));
        self.post(
            &QuotationCommand::Withdraw {
                context,
                request_id,
                expected_version,
                invitation_id,
                invitation_version,
                reason,
            },
            "qt-wd-",
        );
    }

    pub fn open_request_for_bids(self, extend: bool) {
        let Some((context, request_id, expected_version)) = self.opened() else {
            return;
        };
        let deadline = self.take("qt-deadline");
        if deadline.is_empty() {
            return self.local_error("Informe a data e a hora do prazo de envio.", "qt-deadline");
        }
        let c = if extend {
            QuotationCommand::Extend {
                context,
                request_id,
                expected_version,
                deadline,
            }
        } else {
            QuotationCommand::Open {
                context,
                request_id,
                expected_version,
                deadline,
            }
        };
        self.post(&c, "qt-deadline");
    }

    pub fn close(self) {
        let Some((context, request_id, expected_version)) = self.opened() else {
            return;
        };
        self.post(
            &QuotationCommand::Close {
                context,
                request_id,
                expected_version,
            },
            "",
        );
    }

    pub fn cancel(self) {
        let Some((context, request_id, expected_version)) = self.opened() else {
            return;
        };
        self.post(
            &QuotationCommand::Cancel {
                context,
                request_id,
                expected_version,
                reason: self.take("qt-cancel"),
            },
            "qt-cancel",
        );
    }

    /// Proposta digitada com o prefixo do formulário.
    pub fn proposal(self, prefix: &str, items: &[ItemView]) -> ProposalInput {
        let f = |name: &str| self.take(&format!("{prefix}-{name}"));
        ProposalInput {
            valid_until: f("valid"),
            execution_days: f("days"),
            payment_terms: f("payment"),
            exclusions: f("exclusions"),
            declared_total: dec(&f("declared"), DecimalKind::Money),
            lines: items
                .iter()
                .map(|i| {
                    let status = match f(&format!("st-{}", i.id)).as_str() {
                        "excluded" => LineStatus::Excluded,
                        "omitted" => LineStatus::Omitted,
                        _ => LineStatus::Quoted,
                    };
                    LineInput {
                        item_id: i.id.clone(),
                        status,
                        unit_price: if status == LineStatus::Quoted {
                            dec(&f(&format!("pu-{}", i.id)), DecimalKind::UnitPrice)
                        } else {
                            String::new()
                        },
                        note: f(&format!("nt-{}", i.id)),
                    }
                })
                .collect(),
        }
    }

    pub fn record(self) {
        let Some((context, request_id, expected_version)) = self.opened() else {
            return;
        };
        let d = self.detail().unwrap();
        let invitation_id = self.take("qt-rec-inv");
        let Some(inv) = d.invitations.iter().find(|i| i.id == invitation_id) else {
            return self.local_error("Escolha o convidado que enviou a proposta.", "qt-rec-inv");
        };
        let document_ids = self.vals.with_untracked(|m| {
            m.iter()
                .filter(|(k, v)| k.starts_with("qt-rec-doc-") && *v == "1")
                .map(|(k, _)| k.trim_start_matches("qt-rec-doc-").to_owned())
                .collect()
        });
        self.post(
            &QuotationCommand::Record {
                context,
                request_id,
                expected_version,
                invitation_id,
                expected_number: inv.current_number,
                proposal: self.proposal("qt-rec", &d.items),
                document_ids,
            },
            "qt-rec",
        );
    }

    pub fn equalize(self, proposal_id: String, item_id: String) {
        let Some((context, request_id, expected_version)) = self.opened() else {
            return;
        };
        let base = format!("qt-eq-{proposal_id}-{item_id}");
        let method = match self.take(&format!("{base}-m")).as_str() {
            "internal_price" => EqualizationMethod::InternalPrice,
            "manual" => EqualizationMethod::Manual,
            _ => EqualizationMethod::HighestQuoted,
        };
        self.post(
            &QuotationCommand::Equalize {
                context,
                request_id,
                expected_version,
                proposal_id,
                item_id,
                method,
                amount: dec(&self.take(&format!("{base}-v")), DecimalKind::Money),
                reason: self.take(&format!("{base}-r")),
            },
            "qt-eq-",
        );
    }

    fn hash(self) -> String {
        self.detail()
            .and_then(|d| d.comparison)
            .map(|c| c.hash)
            .unwrap_or_default()
    }

    pub fn confirm(self) {
        let Some((context, request_id, expected_version)) = self.opened() else {
            return;
        };
        self.post(
            &QuotationCommand::Confirm {
                context,
                request_id,
                expected_version,
                comparison_hash: self.hash(),
            },
            "",
        );
    }

    pub fn propose(self) {
        let Some((context, request_id, expected_version)) = self.opened() else {
            return;
        };
        let proposal_id = self.take("qt-pick");
        if proposal_id.is_empty() {
            return self.local_error("Escolha a proposta.", "qt-pick");
        }
        let criteria = Criterion::ALL
            .into_iter()
            .filter(|c| self.take(&format!("qt-crit-{}", c.as_str())) == "1")
            .collect();
        self.post(
            &QuotationCommand::Propose {
                context,
                request_id,
                expected_version,
                comparison_hash: self.hash(),
                proposal_id,
                criteria,
                reasons: self.take("qt-pick-reasons"),
                not_lowest_reason: self.take("qt-pick-notlow"),
                single_reason: self.take("qt-pick-single"),
            },
            "qt-pick",
        );
    }

    pub fn decide(self, decision: DecisionView, approve: bool) {
        let Some((context, request_id, _)) = self.opened() else {
            return;
        };
        self.post(
            &QuotationCommand::Decide {
                context,
                request_id,
                decision_id: decision.id.clone(),
                expected_version: decision.version,
                approve,
                reason: self.take("qt-reject"),
                comparison_hash: self.hash(),
            },
            "qt-reject",
        );
    }

    pub fn new_round(self) {
        let Some((context, request_id, expected_version)) = self.opened() else {
            return;
        };
        let revision_id = self.take("qt-round-rev");
        if revision_id.is_empty() {
            return self.local_error("Escolha a revisão da nova rodada.", "qt-round-rev");
        }
        self.post(
            &QuotationCommand::NewRound {
                context,
                request_id,
                expected_version,
                revision_id,
                reason: self.take("qt-round-reason"),
            },
            "qt-round",
        );
    }

    pub fn submit(self, inv: SupplierInvitation) {
        let Some(context) = self.context() else {
            return;
        };
        let prefix = format!("sp-{}", inv.invitation_id);
        let proposal = self.proposal(&prefix, &inv.items);
        self.post(
            &SupplierCommand::Submit {
                context,
                invitation_id: inv.invitation_id,
                expected_number: inv.current_number,
                proposal,
            },
            "sp-",
        );
    }
    pub fn withdraw_proposal(self, inv: SupplierInvitation) {
        let Some(context) = self.context() else {
            return;
        };
        self.post(
            &SupplierCommand::Withdraw {
                context,
                invitation_id: inv.invitation_id,
                expected_number: inv.current_number,
            },
            "",
        );
    }
    pub fn decline(self, inv: SupplierInvitation) {
        let Some(context) = self.context() else {
            return;
        };
        let reason = self.take(&format!("sp-decline-{}", inv.invitation_id));
        self.post(
            &SupplierCommand::Decline {
                context,
                invitation_id: inv.invitation_id,
                expected_version: inv.version,
                reason,
            },
            "sp-decline",
        );
    }
}

/// Valor digitado em pt-BR no formato canônico; o que não for número segue como está e o
/// servidor explica a recusa.
fn dec(value: &str, kind: DecimalKind) -> String {
    let v = value.trim();
    if v.is_empty() {
        return String::new();
    }
    parse_decimal_pt_br(v, kind)
        .map(|d| d.canonical)
        .unwrap_or_else(|_| v.to_owned())
}

pub(crate) fn new_key() -> Option<String> {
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

pub(crate) async fn request<T: DeserializeOwned>(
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
