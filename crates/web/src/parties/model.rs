//! Estado da tela de cadastros. Campos ficam só na memória desta aba, num único mapa
//! por identificador de campo, e são mantidos quando o servidor recusa, para a pessoa
//! corrigir e enviar de novo.
use crate::prototype::encode_query as encode;
use canteiro_contracts::parties::*;
use canteiro_domain::parties::{
    AccountType, Capability, Council, Cpf, DesignationFunction, PartyKind, TaxId,
};
use leptos::prelude::*;
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

/// Falha pública devolvida pelo servidor, já em português.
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

type Done = Box<dyn FnOnce(Parties, &PartiesResponse)>;

const PARTY_FIELDS: [&str; 12] = [
    "parties-name",
    "parties-trade",
    "parties-email",
    "parties-phone",
    "parties-street",
    "parties-number",
    "parties-complement",
    "parties-district",
    "parties-city",
    "parties-uf",
    "parties-cep",
    "parties-client",
];
const PRO_FIELDS: [&str; 7] = [
    "parties-pro-name",
    "parties-pro-cpf",
    "parties-pro-council",
    "parties-pro-registration",
    "parties-pro-uf",
    "parties-pro-profession",
    "parties-pro-email",
];

#[derive(Clone, Copy)]
pub(super) struct Parties {
    pub state: RwSignal<Option<PartiesState>>,
    pub csrf: RwSignal<String>,
    pub ready: RwSignal<bool>,
    pub busy: RwSignal<bool>,
    pub error: RwSignal<Option<Failure>>,
    pub message: RwSignal<String>,
    pub tab: RwSignal<&'static str>,
    /// Valores dos campos, pelo identificador do campo na tela.
    pub vals: RwSignal<BTreeMap<&'static str, String>>,
    pub open: RwSignal<Option<String>>,
    pub lookup: RwSignal<Option<LookupResult>>,
    pub editing: RwSignal<Option<(String, i64)>>,
    pub bank_target: RwSignal<Option<(String, i64)>>,
    pub pro_editing: RwSignal<Option<(String, i64)>>,
    pub pro_checked: RwSignal<bool>,
    pub preview: RwSignal<Option<ImportPreview>>,
    owner: RwSignal<Option<(String, String)>>,
    key: StoredValue<Option<(String, String)>>,
    active: StoredValue<Arc<AtomicBool>>,
}

impl Parties {
    pub fn new() -> Self {
        let active = Arc::new(AtomicBool::new(true));
        on_cleanup({
            let active = Arc::clone(&active);
            move || active.store(false, Ordering::Release)
        });
        let p = Self {
            state: RwSignal::new(None),
            csrf: RwSignal::new(String::new()),
            ready: RwSignal::new(false),
            busy: RwSignal::new(false),
            error: RwSignal::new(None),
            message: RwSignal::new(String::new()),
            tab: RwSignal::new("parties"),
            vals: RwSignal::new(BTreeMap::new()),
            open: RwSignal::new(None),
            lookup: RwSignal::new(None),
            editing: RwSignal::new(None),
            bank_target: RwSignal::new(None),
            pro_editing: RwSignal::new(None),
            pro_checked: RwSignal::new(false),
            preview: RwSignal::new(None),
            owner: RwSignal::new(None),
            key: StoredValue::new(None),
            active: StoredValue::new(active),
        };
        p.defaults();
        p
    }

    /// Valores iniciais das listas de escolha.
    fn defaults(self) {
        for (id, value) in [
            ("parties-kind", "company"),
            ("parties-bank-type", "checking"),
            ("parties-designation-function", "technical_responsible"),
            ("parties-grant-capability", "parties_view"),
        ] {
            self.set(id, value.into());
        }
    }

    pub fn get(self, id: &'static str) -> String {
        self.vals.with(|m| m.get(id).cloned().unwrap_or_default())
    }
    fn take(self, id: &'static str) -> String {
        self.vals
            .with_untracked(|m| m.get(id).cloned().unwrap_or_default())
    }
    pub fn set(self, id: &'static str, value: String) {
        self.vals.update(|m| {
            m.insert(id, value);
        });
    }
    fn clear(self, ids: &[&'static str]) {
        self.vals.update(|m| {
            for id in ids {
                m.remove(id);
            }
        });
    }
    fn flag(self, id: &'static str) -> bool {
        self.take(id) == "true"
    }

    pub fn kind(self) -> PartyKind {
        if self.get("parties-kind") == "person" {
            PartyKind::Person
        } else {
            PartyKind::Company
        }
    }

    pub fn permissions(self) -> PartyPermissions {
        self.state
            .with(|s| s.as_ref().map(|s| s.permissions.clone()))
            .unwrap_or_default()
    }

    pub fn detail(self) -> Option<PartyDetail> {
        self.state
            .with(|s| s.as_ref().and_then(|s| s.detail.clone()))
    }

    /// Há algo digitado que se perderia ao sair da página.
    #[cfg_attr(not(feature = "hydrate"), allow(dead_code))]
    pub fn dirty(self) -> bool {
        self.vals.with_untracked(|m| {
            m.iter().any(|(id, v)| {
                !v.trim().is_empty()
                    && !matches!(
                        *id,
                        "parties-kind"
                            | "parties-bank-type"
                            | "parties-designation-function"
                            | "parties-grant-capability"
                            | "parties-search"
                            | "parties-role"
                            | "parties-inactive"
                            | "parties-end-date"
                    )
            })
        })
    }

    fn accept(self, response: PartiesResponse) {
        let state = response.state;
        let owner = state
            .organization
            .as_ref()
            .map(|o| (state.current_user_email.clone(), o.id.clone()));
        // Outra conta ou outra empresa: nada do formulário anterior pertence a este contexto.
        if self.owner.get_untracked().is_some() && self.owner.get_untracked() != owner {
            self.vals.set(BTreeMap::new());
            self.defaults();
            self.lookup.set(None);
            self.editing.set(None);
            self.bank_target.set(None);
            self.pro_editing.set(None);
            self.preview.set(None);
            self.key.set_value(None);
        }
        self.owner.set(owner);
        self.open
            .set(state.detail.as_ref().map(|d| d.summary.id.clone()));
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
        let reload = matches!(
            error.code.as_str(),
            "context_changed" | "csrf_invalid" | "version_conflict" | "party_unavailable"
        );
        self.message.set(String::new());
        self.error.set(Some(error));
        later(|| super::focus("parties-feedback"));
        if reload {
            self.load(false);
        }
    }

    /// Filtros no endereço da chamada. O termo de busca vai em cabeçalho próprio
    /// (`search`), para que um documento digitado não fique em endereços nem históricos.
    fn query(self) -> String {
        let mut out = String::new();
        let open = self.open.get_untracked().unwrap_or_default();
        let role = match self.take("parties-role").as_str() {
            "client" => "cliente",
            "supplier" => "fornecedor",
            _ => "",
        };
        let inactive = if self.flag("parties-inactive") {
            "true"
        } else {
            ""
        };
        for (key, value) in [
            ("papel", role.to_owned()),
            ("inativos", inactive.to_owned()),
            ("cadastro", open),
        ] {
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

    fn search(self) -> String {
        encode(&self.take("parties-search"))
    }

    pub fn load(self, announce: bool) {
        let active = self.active.get_value();
        let path = format!("/api/cadastros/contexto{}", self.query());
        let search = self.search();
        self.busy.set(true);
        leptos::task::spawn_local(async move {
            let result = request(&path, &search, None, None, None).await;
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
                            .set("Lista atualizada. Nenhuma operação foi reenviada.".into());
                    }
                }
                Err(error) if error.code == "network_unavailable" && !announce => {
                    self.ready.set(false);
                }
                Err(error) => self.failed(error),
            }
        });
    }

    pub fn open_party(self, id: String) {
        self.open.set(Some(id));
        self.editing.set(None);
        self.bank_target.set(None);
        self.load(false);
        later(|| super::focus("parties-detail-title"));
    }

    fn context(self) -> Option<PartiesContext> {
        self.state.with_untracked(|s| {
            let s = s.as_ref()?;
            Some(PartiesContext {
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
    fn key_for(self, command: &PartyCommand) -> Option<String> {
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

    /// Envio sem tipos genéricos: um único código assíncrono para todos os comandos.
    fn send(self, build: fn(PartiesContext, Parties) -> Option<PartyCommand>, done: Done) {
        if self.busy.get_untracked() {
            return;
        }
        let Some(context) = self.context() else {
            return;
        };
        let Some(command) = build(context, self) else {
            return;
        };
        let key = if command.is_query() {
            None
        } else {
            self.key_for(&command)
        };
        self.busy.set(true);
        self.error.set(None);
        let csrf = self.csrf.get_untracked();
        let active = self.active.get_value();
        let path = format!("/api/cadastros/comando{}", self.query());
        let search = self.search();
        leptos::task::spawn_local(async move {
            let body = serde_json::to_string(&command).ok();
            let result = request(&path, &search, body, Some(&csrf), key.as_deref()).await;
            if !active.load(Ordering::Acquire) {
                return;
            }
            self.busy.set(false);
            match result {
                Ok(response) => {
                    self.key.set_value(None);
                    done(self, &response);
                    let message = response.message.clone();
                    self.accept(response);
                    if !message.is_empty() {
                        self.message.set(message);
                        later(|| super::focus("parties-feedback"));
                    }
                }
                Err(error) => self.failed(error),
            }
        });
    }

    fn party_input(self) -> PartyInput {
        PartyInput {
            name: self.take("parties-name"),
            trade_name: self.take("parties-trade"),
            client: self.flag("parties-client"),
            supplier: self.flag("parties-supplier"),
            email: self.take("parties-email"),
            phone: self.take("parties-phone"),
            street: self.take("parties-street"),
            number: self.take("parties-number"),
            complement: self.take("parties-complement"),
            district: self.take("parties-district"),
            city: self.take("parties-city"),
            uf: self.take("parties-uf"),
            cep: self.take("parties-cep"),
        }
    }

    fn professional_input(self) -> ProfessionalInput {
        ProfessionalInput {
            name: self.take("parties-pro-name"),
            cpf: self.take("parties-pro-cpf"),
            council: Council::parse(&self.take("parties-pro-council")),
            registration: self.take("parties-pro-registration"),
            registration_uf: self.take("parties-pro-uf"),
            profession: self.take("parties-pro-profession"),
            email: self.take("parties-pro-email"),
            phone: String::new(),
        }
    }

    /// Consulta o documento (OP01) com a mesma validação do servidor antes de enviar.
    pub fn check_document(self) {
        match TaxId::parse_for(self.kind(), &self.take("parties-document")) {
            Err(error) => self.local_error(&error.to_string(), "parties-document"),
            Ok(tax) => {
                self.set("parties-document", tax.formatted());
                self.send(
                    |context, p| {
                        Some(PartyCommand::Lookup {
                            context,
                            kind: p.kind(),
                            tax_id: p.take("parties-document"),
                        })
                    },
                    Box::new(|p, r| {
                        p.lookup.set(r.lookup.clone());
                        p.editing.set(None);
                        if r.lookup.as_ref().is_some_and(|l| l.existing.is_none()) {
                            p.clear(&PARTY_FIELDS);
                            p.clear(&["parties-supplier"]);
                            later(|| super::focus("parties-name"));
                        }
                    }),
                );
            }
        }
    }

    pub fn save_party(self) {
        let form = self.party_input();
        if form.name.trim().chars().count() < 2 {
            return self.local_error(
                "Informe o nome ou a razão social com 2 a 200 caracteres.",
                "parties-name",
            );
        }
        if !form.client && !form.supplier {
            return self.local_error(
                "Marque se o cadastro é cliente, fornecedor ou ambos.",
                "parties-client",
            );
        }
        self.send(
            |context, p| {
                Some(match p.editing.get_untracked() {
                    Some((id, version)) => PartyCommand::UpdateParty {
                        context,
                        party_id: id,
                        expected_version: version,
                        party: p.party_input(),
                    },
                    None => PartyCommand::CreateParty {
                        context,
                        kind: p.kind(),
                        tax_id: p.take("parties-document"),
                        party: p.party_input(),
                    },
                })
            },
            Box::new(|p, r| {
                p.clear(&PARTY_FIELDS);
                p.clear(&["parties-supplier", "parties-document"]);
                p.editing.set(None);
                p.lookup.set(None);
                if r.subject.is_some() {
                    p.open.set(r.subject.clone());
                }
            }),
        );
    }

    pub fn edit_party(self, detail: &PartyDetail) {
        let i = &detail.input;
        self.set("parties-kind", detail.summary.kind.as_str().into());
        for (id, value) in [
            ("parties-name", &i.name),
            ("parties-trade", &i.trade_name),
            ("parties-email", &i.email),
            ("parties-phone", &i.phone),
            ("parties-street", &i.street),
            ("parties-number", &i.number),
            ("parties-complement", &i.complement),
            ("parties-district", &i.district),
            ("parties-city", &i.city),
            ("parties-uf", &i.uf),
            ("parties-cep", &i.cep),
        ] {
            self.set(id, value.clone());
        }
        self.set("parties-client", i.client.to_string());
        self.set("parties-supplier", i.supplier.to_string());
        self.editing
            .set(Some((detail.summary.id.clone(), detail.summary.version)));
        self.lookup.set(None);
        later(|| super::focus("parties-name"));
    }

    pub fn set_status(self) {
        if self.take("parties-reason").trim().chars().count() < 3 {
            return self.local_error(
                "Informe o motivo com ao menos 3 caracteres. Ele fica no histórico.",
                "parties-reason",
            );
        }
        self.send(
            |context, p| {
                let d = p.detail()?;
                Some(PartyCommand::SetPartyStatus {
                    context,
                    party_id: d.summary.id,
                    expected_version: d.summary.version,
                    active: !d.summary.active,
                    reason: p.take("parties-reason"),
                })
            },
            Box::new(|p, _| p.clear(&["parties-reason"])),
        );
    }

    pub fn add_contact(self) {
        self.send(
            |context, p| {
                Some(PartyCommand::AddContact {
                    context,
                    party_id: p.open.get_untracked()?,
                    name: p.take("parties-contact-name"),
                    role_title: p.take("parties-contact-role"),
                    email: p.take("parties-contact-email"),
                    phone: p.take("parties-contact-phone"),
                })
            },
            Box::new(|p, _| {
                p.clear(&[
                    "parties-contact-name",
                    "parties-contact-role",
                    "parties-contact-email",
                    "parties-contact-phone",
                ])
            }),
        );
    }

    pub fn save_bank(self) {
        self.send(
            |context, p| {
                let target = p.bank_target.get_untracked();
                Some(PartyCommand::SaveBankAccount {
                    context,
                    party_id: p.open.get_untracked()?,
                    account_id: target.as_ref().map(|t| t.0.clone()),
                    expected_revision: target.map(|t| t.1),
                    bank_code: p.take("parties-bank-code"),
                    branch: p.take("parties-bank-branch"),
                    account_type: AccountType::parse(&p.take("parties-bank-type"))
                        .unwrap_or(AccountType::Checking),
                    account_number: p.take("parties-bank-number"),
                    reason: p.take("parties-bank-reason"),
                })
            },
            Box::new(|p, _| {
                p.clear(&["parties-bank-number", "parties-bank-reason"]);
                p.bank_target.set(None);
            }),
        );
    }

    /// Consulta CPF ou registro antes de cadastrar; depois grava (cadastro ou alteração).
    pub fn submit_professional(self) {
        let cpf = self.take("parties-pro-cpf");
        if !cpf.trim().is_empty()
            && let Err(error) = Cpf::parse(&cpf)
        {
            return self.local_error(&error.to_string(), "parties-pro-cpf");
        }
        if self.pro_editing.get_untracked().is_none() && !self.pro_checked.get_untracked() {
            return self.send(
                |context, p| {
                    Some(PartyCommand::LookupProfessional {
                        context,
                        professional: p.professional_input(),
                    })
                },
                Box::new(|p, r| {
                    let existing = r
                        .lookup
                        .as_ref()
                        .and_then(|l| l.existing_professional.clone());
                    p.pro_checked.set(existing.is_none());
                    if let Some(id) = existing {
                        later(move || super::focus(&format!("parties-pro-{id}")));
                    }
                }),
            );
        }
        self.send(
            |context, p| {
                Some(match p.pro_editing.get_untracked() {
                    Some((id, version)) => PartyCommand::UpdateProfessional {
                        context,
                        professional_id: id,
                        expected_version: version,
                        professional: p.professional_input(),
                    },
                    None => PartyCommand::CreateProfessional {
                        context,
                        professional: p.professional_input(),
                    },
                })
            },
            Box::new(|p, _| p.reset_professional()),
        );
    }

    pub fn reset_professional(self) {
        self.clear(&PRO_FIELDS);
        self.pro_editing.set(None);
        self.pro_checked.set(false);
    }

    pub fn edit_professional(self, view: &ProfessionalView) {
        let i = &view.input;
        for (id, value) in [
            ("parties-pro-name", i.name.clone()),
            ("parties-pro-cpf", i.cpf.clone()),
            (
                "parties-pro-council",
                i.council.map_or("", Council::as_str).into(),
            ),
            ("parties-pro-registration", i.registration.clone()),
            ("parties-pro-uf", i.registration_uf.clone()),
            ("parties-pro-profession", i.profession.clone()),
            ("parties-pro-email", i.email.clone()),
        ] {
            self.set(id, value);
        }
        self.pro_editing.set(Some((view.id.clone(), view.version)));
        later(|| super::focus("parties-pro-name"));
    }

    pub fn designate(self) {
        if [
            "parties-designation-professional",
            "parties-designation-scope",
            "parties-designation-start",
        ]
        .iter()
        .any(|id| self.take(id).is_empty())
        {
            return self.local_error(
                "Escolha o profissional, a obra ou contrato e a data de início.",
                "parties-designation-professional",
            );
        }
        self.send(
            |context, p| {
                Some(PartyCommand::Designate {
                    context,
                    professional_id: p.take("parties-designation-professional"),
                    scope_id: p.take("parties-designation-scope"),
                    function: DesignationFunction::parse(&p.take("parties-designation-function"))
                        .unwrap_or(DesignationFunction::Other),
                    starts_on: p.take("parties-designation-start"),
                    ends_on: String::new(),
                })
            },
            Box::new(|_, _| {}),
        );
    }

    pub fn end_designation(self, id: String, version: i64) {
        if self.take("parties-end-date").is_empty() {
            return self.local_error(
                "Informe a data de encerramento antes de encerrar a designação.",
                "parties-end-date",
            );
        }
        self.set("parties-end-target", format!("{id}|{version}"));
        self.send(
            |context, p| {
                let target = p.take("parties-end-target");
                let (id, version) = target.split_once('|')?;
                Some(PartyCommand::EndDesignation {
                    context,
                    designation_id: id.to_owned(),
                    expected_version: version.parse().ok()?,
                    ends_on: p.take("parties-end-date"),
                })
            },
            Box::new(|_, _| {}),
        );
    }

    pub fn preview_import(self) {
        self.send(
            |context, p| {
                Some(PartyCommand::ImportPreview {
                    context,
                    text: p.take("parties-import-text"),
                })
            },
            Box::new(|p, r| p.preview.set(r.import.clone())),
        );
    }

    pub fn confirm_import(self) {
        self.send(
            |context, p| {
                Some(PartyCommand::ImportConfirm {
                    context,
                    text: p.take("parties-import-text"),
                    preview_hash: p.preview.get_untracked()?.preview_hash,
                })
            },
            Box::new(|p, _| {
                p.preview.set(None);
                p.clear(&["parties-import-text"]);
            }),
        );
    }

    pub fn set_capability(self, granted: bool) {
        if self.take("parties-grant-user").is_empty() {
            return self.local_error("Escolha a pessoa.", "parties-grant-user");
        }
        self.set("parties-grant-mode", granted.to_string());
        self.send(
            |context, p| {
                Some(PartyCommand::SetCapability {
                    context,
                    user_id: p.take("parties-grant-user"),
                    capability: Capability::parse(&p.take("parties-grant-capability"))?,
                    granted: p.flag("parties-grant-mode"),
                    reason: p.take("parties-grant-reason"),
                })
            },
            Box::new(|p, _| p.clear(&["parties-grant-reason"])),
        );
    }
}

/// Identificação única da operação, gerada pelo navegador.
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

async fn request(
    path: &str,
    search: &str,
    body: Option<String>,
    csrf: Option<&str>,
    key: Option<&str>,
) -> Result<PartiesResponse, Failure> {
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
        let mut pairs = vec![("Accept", "application/json"), ("X-Canteiro-Busca", search)];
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
        let _ = (path, search, body, csrf, key);
        Err(unavailable())
    }
}
