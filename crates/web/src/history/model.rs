use super::{focus, network};
use canteiro_contracts::history::*;
use canteiro_domain::concurrency::{FieldComparison, compare};
use leptos::prelude::*;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// Estado da tela. O rascunho fica somente na memória desta aba, isolado por pessoa
/// e empresa; nunca vai para armazenamento do navegador nem para o HTML inicial.
#[derive(Clone, Copy)]
pub(super) struct History {
    pub state: RwSignal<Option<HistoryState>>,
    pub csrf: RwSignal<String>,
    pub ready: RwSignal<bool>,
    pub busy: RwSignal<bool>,
    pub error: RwSignal<Option<HistoryFailure>>,
    pub message: RwSignal<String>,
    pub editing: RwSignal<bool>,
    pub lease: RwSignal<Option<String>>,
    /// Versão a partir da qual o rascunho foi feito.
    pub base: RwSignal<Option<RecordSnapshot>>,
    pub draft_name: RwSignal<String>,
    pub reason: RwSignal<String>,
    /// Versão salva por outra pessoa, devolvida pelo servidor no conflito.
    pub conflict: RwSignal<Option<RecordSnapshot>>,
    owner: RwSignal<Option<(String, String)>>,
    /// Chave reaproveitada somente enquanto o conteúdo enviado for idêntico.
    key: StoredValue<Option<(String, String)>>,
    active: StoredValue<Arc<AtomicBool>>,
}

pub(super) fn field<'a>(record: &'a RecordSnapshot, key: &str) -> &'a str {
    record
        .fields
        .iter()
        .find(|f| f.key == key)
        .map(|f| f.value.as_str())
        .unwrap_or_default()
}

fn later(action: impl FnOnce() + 'static) {
    #[cfg(feature = "hydrate")]
    request_animation_frame(action);
    #[cfg(not(feature = "hydrate"))]
    let _ = action;
}

impl History {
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
            editing: RwSignal::new(false),
            lease: RwSignal::new(None),
            base: RwSignal::new(None),
            draft_name: RwSignal::new(String::new()),
            reason: RwSignal::new(String::new()),
            conflict: RwSignal::new(None),
            owner: RwSignal::new(None),
            key: StoredValue::new(None),
            active: StoredValue::new(active),
        }
    }

    #[cfg_attr(not(feature = "hydrate"), allow(dead_code))]
    pub fn dirty(self) -> bool {
        self.editing.get_untracked()
            && self.base.with_untracked(|b| {
                b.as_ref().is_some_and(|b| {
                    field(b, "name") != self.draft_name.get_untracked()
                        || !self.reason.get_untracked().trim().is_empty()
                })
            })
    }

    pub fn comparison(self) -> Vec<FieldComparison> {
        let (Some(base), Some(saved)) = (self.base.get(), self.conflict.get()) else {
            return vec![];
        };
        let mut draft = base.fields.clone();
        if let Some(name) = draft.iter_mut().find(|f| f.key == "name") {
            name.value = self.draft_name.get().trim().to_owned();
        }
        compare(&base.fields, &saved.fields, &draft)
    }

    fn clear_draft(self) {
        self.editing.set(false);
        self.lease.set(None);
        self.base.set(None);
        self.conflict.set(None);
        self.draft_name.set(String::new());
        self.reason.set(String::new());
        self.key.set_value(None);
    }

    fn accept(self, response: HistoryResponse) {
        let state = response.state;
        let owner = state
            .organization
            .as_ref()
            .map(|o| (state.current_user_id.clone(), o.id.clone()));
        // Outra conta ou outra empresa: o rascunho anterior não pertence a este contexto.
        if self.owner.get_untracked().is_some() && self.owner.get_untracked() != owner {
            self.clear_draft();
        }
        self.owner.set(owner);
        if self.editing.get_untracked() {
            let mine = state
                .allocation
                .as_ref()
                .filter(|a| a.mine)
                .and_then(|a| a.lease_id.clone());
            if mine.is_none() && self.lease.get_untracked().is_some() {
                self.message.set(
                    "Sua reserva de edição terminou. O rascunho continua abaixo; reabra a edição para conferir a versão atual."
                        .into(),
                );
            }
            self.lease.set(mine);
            if !state.can_edit {
                self.clear_draft();
            }
        }
        self.csrf.set(response.csrf);
        self.state.set(Some(state));
        self.ready.set(true);
    }

    fn failed(self, error: HistoryFailure) {
        match error.code.as_str() {
            "session_expired" => {
                self.ready.set(false);
                self.state.set(None);
            }
            "edit_lost" => self.lease.set(None),
            "version_conflict" if error.current.is_some() => {
                self.conflict.set(error.current.clone().map(|c| *c));
                self.key.set_value(None);
            }
            "operation_key_reused" => self.key.set_value(None),
            _ => {}
        }
        let reload = matches!(
            error.code.as_str(),
            "context_changed"
                | "csrf_invalid"
                | "edit_allocated"
                | "version_conflict"
                | "edit_lost"
        );
        self.message.set(String::new());
        self.error.set(Some(error));
        let target = if self.conflict.get_untracked().is_some() {
            "history-conflict-title"
        } else {
            "history-feedback"
        };
        // O painel de comparação aparece depois desta atualização; o foco vem em seguida.
        later(move || focus(target));
        if reload {
            self.load(None, false);
        }
    }

    pub fn load(self, offset: Option<i64>, announce: bool) {
        self.fetch(offset, announce, false);
    }

    /// Confere o encadeamento completo da auditoria, somente quando a pessoa pede.
    pub fn verify_chain(self) {
        if self.busy.get_untracked() {
            return;
        }
        let offset = self.state.with_untracked(|s| s.as_ref().map(|s| s.offset));
        self.fetch(offset, false, true);
    }

    fn fetch(self, offset: Option<i64>, announce: bool, verify: bool) {
        let active = self.active.get_value();
        self.busy.set(true);
        leptos::task::spawn_local(async move {
            let result = network::context(offset, verify).await;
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
                            .set("Histórico atualizado. Nenhuma operação foi reenviada.".into());
                    }
                }
                Err(error) if error.code == "network_unavailable" && !announce => {
                    self.ready.set(false);
                }
                Err(error) => self.failed(error),
            }
        });
    }

    fn context(self) -> Option<HistoryContext> {
        self.state.with_untracked(|s| {
            let s = s.as_ref()?;
            Some(HistoryContext {
                organization_id: s.organization.as_ref()?.id.clone(),
                context_version: s.context_version,
            })
        })
    }

    fn send(
        self,
        command: HistoryCommand,
        key: Option<String>,
        done: impl FnOnce(&HistoryResponse) + 'static,
    ) {
        if self.busy.get_untracked() {
            return;
        }
        self.busy.set(true);
        self.error.set(None);
        let csrf = self.csrf.get_untracked();
        let active = self.active.get_value();
        leptos::task::spawn_local(async move {
            let result = network::command(&command, &csrf, key.as_deref()).await;
            if !active.load(Ordering::Acquire) {
                return;
            }
            self.busy.set(false);
            match result {
                Ok(response) => {
                    done(&response);
                    let message = response.message.clone();
                    self.accept(response);
                    if !message.is_empty() {
                        self.message.set(message);
                    }
                }
                Err(error) => self.failed(error),
            }
        });
    }

    pub fn start_edit(self) {
        let Some(context) = self.context() else {
            return;
        };
        self.send(HistoryCommand::StartEdit { context }, None, move |r| {
            let Some(record) = r.state.record.clone() else {
                return;
            };
            // Ao reabrir, o rascunho e a versão de origem são mantidos para comparação.
            if self.base.get_untracked().is_none() {
                self.draft_name.set(field(&record, "name").to_owned());
                self.base.set(Some(record));
            }
            self.editing.set(true);
            later(|| focus("history-name"));
        });
    }

    #[cfg_attr(not(feature = "hydrate"), allow(dead_code))]
    pub fn renew(self) {
        let (Some(context), Some(lease_id)) = (self.context(), self.lease.get_untracked()) else {
            return;
        };
        if self.busy.get_untracked() {
            return;
        }
        self.send(
            HistoryCommand::RenewEdit { context, lease_id },
            None,
            |_| {},
        );
    }

    pub fn cancel(self) {
        let lease = self.lease.get_untracked();
        let context = self.context();
        self.clear_draft();
        if let (Some(context), Some(lease_id)) = (context, lease) {
            self.send(
                HistoryCommand::CancelEdit { context, lease_id },
                None,
                |_| {},
            );
        } else {
            self.message
                .set("Rascunho descartado. Nada foi gravado.".into());
        }
        focus("history-edit");
    }

    fn local_error(self, message: &str, target: &str) {
        self.message.set(String::new());
        self.error.set(Some(HistoryFailure {
            code: "invalid_input".into(),
            message: message.into(),
            current: None,
        }));
        focus(target);
    }

    pub fn save(self) {
        let (Some(context), Some(base)) = (self.context(), self.base.get_untracked()) else {
            return;
        };
        if self.conflict.get_untracked().is_some() {
            self.local_error(
                "Antes de salvar, escolha abaixo se mantém seu rascunho sobre a versão salva ou se usa a versão salva.",
                "history-conflict-title",
            );
            return;
        }
        let Some(lease_id) = self.lease.get_untracked() else {
            self.local_error(
                "Sua reserva de edição terminou. Reabra a edição; o rascunho será mantido.",
                "history-reopen",
            );
            return;
        };
        let name = self.draft_name.get_untracked();
        let reason = self.reason.get_untracked();
        if name.trim().chars().count() < 2 {
            self.local_error(
                "Informe o nome da empresa, com ao menos 2 caracteres.",
                "history-name",
            );
            return;
        }
        if reason.trim().chars().count() < 3 {
            self.local_error(
                "Informe o motivo da alteração. Ele fica registrado no histórico.",
                "history-reason",
            );
            return;
        }
        let command = HistoryCommand::SaveOrganization {
            context,
            lease_id,
            expected_version: base.version,
            name,
            reason,
        };
        // A mesma tentativa reenviada após falha de conexão usa a mesma chave.
        let payload = serde_json::to_string(&command).unwrap_or_default();
        let key = match self.key.get_value() {
            Some((stored, key)) if stored == payload => Some(key),
            _ => network::new_key(),
        };
        if let Some(key) = &key {
            self.key.set_value(Some((payload, key.clone())));
        }
        self.send(command, key, move |_| {
            self.clear_draft();
            later(|| focus("history-feedback"));
        });
    }

    /// Mantém o rascunho e passa a partir da versão salva; nada é gravado ainda.
    pub fn keep_draft(self) {
        let Some(saved) = self.conflict.get_untracked() else {
            return;
        };
        self.message.set(format!(
            "Seu rascunho agora parte da versão {} salva. Confira o nome e salve para gravar.",
            saved.version
        ));
        self.error.set(None);
        self.base.set(Some(saved));
        self.conflict.set(None);
        focus("history-name");
    }

    /// Descarta o rascunho e passa a editar a versão salva.
    pub fn use_saved(self) {
        let Some(saved) = self.conflict.get_untracked() else {
            return;
        };
        self.draft_name.set(field(&saved, "name").to_owned());
        self.message.set(format!(
            "Rascunho descartado. A edição agora mostra a versão {} salva.",
            saved.version
        ));
        self.error.set(None);
        self.base.set(Some(saved));
        self.conflict.set(None);
        focus("history-name");
    }

    pub fn retry(self, message_id: String, message_version: i64) {
        let Some(context) = self.context() else {
            return;
        };
        self.send(
            HistoryCommand::RetryDelivery {
                context,
                message_id,
                message_version,
            },
            None,
            |_| focus("history-feedback"),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use canteiro_domain::concurrency::{ComparisonState, FieldValue};

    fn record(version: i64, name: &str) -> RecordSnapshot {
        RecordSnapshot {
            entity_type: "organization".into(),
            entity_id: "x".into(),
            version,
            fields: vec![FieldValue {
                key: "name".into(),
                label: "Nome da empresa".into(),
                value: name.into(),
            }],
            saved_by: Some("pessoa@example.test".into()),
            saved_at: None,
        }
    }

    #[test]
    fn conflict_keeps_the_draft_and_can_rebase_or_discard_it() {
        let owner = Owner::new();
        owner.with(|| {
            let h = History::new();
            h.editing.set(true);
            h.base.set(Some(record(1, "Aurora")));
            h.draft_name.set("Aurora Norte".into());
            // Resposta de conflito do servidor: a versão salva chega junto da recusa.
            h.conflict.set(Some(record(2, "Aurora Sul")));
            assert_eq!(h.draft_name.get_untracked(), "Aurora Norte");
            let comparison = h.comparison();
            assert_eq!(comparison[0].state, ComparisonState::Conflict);
            assert_eq!(comparison[0].base, "Aurora");
            assert_eq!(comparison[0].saved, "Aurora Sul");
            h.keep_draft();
            assert_eq!(h.base.get_untracked().unwrap().version, 2);
            assert_eq!(h.draft_name.get_untracked(), "Aurora Norte");
            assert!(h.conflict.get_untracked().is_none());
            h.conflict.set(Some(record(3, "Aurora Leste")));
            h.use_saved();
            assert_eq!(h.draft_name.get_untracked(), "Aurora Leste");
            assert_eq!(h.base.get_untracked().unwrap().version, 3);
        });
    }

    #[test]
    fn another_account_or_company_clears_the_draft() {
        let owner = Owner::new();
        owner.with(|| {
            let h = History::new();
            let state = |user: &str| HistoryState {
                current_user_id: user.into(),
                current_user_email: String::new(),
                organization: Some(canteiro_contracts::organizations::OrganizationSummary {
                    id: "empresa".into(),
                    name: "Aurora".into(),
                    role: canteiro_contracts::organizations::OrganizationRole::Administrator,
                    version: 1,
                    valid_until: None,
                }),
                context_version: 1,
                mfa_verified: true,
                full_history: true,
                can_edit: true,
                record: Some(record(1, "Aurora")),
                allocation: None,
                events: vec![],
                total_events: 0,
                offset: 0,
                chain: None,
                communications: vec![],
                notices: vec![],
            };
            let response = |user: &str| HistoryResponse {
                state: state(user),
                csrf: String::new(),
                message: String::new(),
                replayed: false,
            };
            h.accept(response("a"));
            h.editing.set(true);
            h.base.set(Some(record(1, "Aurora")));
            h.draft_name.set("Rascunho".into());
            h.accept(response("a"));
            assert_eq!(h.draft_name.get_untracked(), "Rascunho");
            h.accept(response("b"));
            assert!(h.draft_name.get_untracked().is_empty() && !h.editing.get_untracked());
        });
    }
}
