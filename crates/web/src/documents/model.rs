use super::network::{self, Failure};
use canteiro_contracts::documents::*;
use leptos::prelude::*;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

pub(super) const FILE_INPUT: &str = "documents-file";

/// Estado da tela. Campos do formulário ficam somente na memória desta aba e são
/// mantidos quando o arquivo é recusado, para a pessoa corrigir e enviar outro.
#[derive(Clone, Copy)]
pub(super) struct Documents {
    pub state: RwSignal<Option<DocumentsState>>,
    pub csrf: RwSignal<String>,
    pub ready: RwSignal<bool>,
    pub busy: RwSignal<bool>,
    pub error: RwSignal<Option<Failure>>,
    pub message: RwSignal<String>,
    pub scope: RwSignal<String>,
    /// Documento que receberá nova versão; ausente cria documento novo.
    pub target: RwSignal<Option<DocumentSummary>>,
    pub title: RwSignal<String>,
    pub category: RwSignal<String>,
    pub description: RwSignal<String>,
    pub file_label: RwSignal<String>,
    pub progress: RwSignal<Option<u32>>,
    /// Envio aberto cuja transferência foi interrompida: nova tentativa no mesmo envio.
    pub pending: RwSignal<Option<String>>,
    pub preview: RwSignal<Option<(String, String)>>,
    pub sig_version: RwSignal<String>,
    pub sig_hash: RwSignal<String>,
    pub sig_kind: RwSignal<String>,
    pub sig_name: RwSignal<String>,
    pub sig_role: RwSignal<String>,
    pub sig_date: RwSignal<String>,
    pub withdraw_reason: RwSignal<String>,
    /// Envio suspenso com o descarte pedido, aguardando a confirmação da pessoa
    /// (revisão 010-fix7, m5).
    pub confirm_discard: RwSignal<Option<String>>,
    owner: RwSignal<Option<(String, String)>>,
    key: StoredValue<Option<(String, String)>>,
    active: StoredValue<Arc<AtomicBool>>,
}

pub(super) fn later(action: impl FnOnce() + 'static) {
    #[cfg(feature = "hydrate")]
    request_animation_frame(action);
    #[cfg(not(feature = "hydrate"))]
    let _ = action;
}

impl Documents {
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
            scope: RwSignal::new(String::new()),
            target: RwSignal::new(None),
            title: RwSignal::new(String::new()),
            category: RwSignal::new("memorial".into()),
            description: RwSignal::new(String::new()),
            file_label: RwSignal::new(String::new()),
            progress: RwSignal::new(None),
            pending: RwSignal::new(None),
            preview: RwSignal::new(None),
            sig_version: RwSignal::new(String::new()),
            sig_hash: RwSignal::new(String::new()),
            sig_kind: RwSignal::new("external_electronic".into()),
            sig_name: RwSignal::new(String::new()),
            sig_role: RwSignal::new(String::new()),
            sig_date: RwSignal::new(String::new()),
            withdraw_reason: RwSignal::new(String::new()),
            confirm_discard: RwSignal::new(None),
            owner: RwSignal::new(None),
            key: StoredValue::new(None),
            active: StoredValue::new(active),
        }
    }

    pub fn detail(self) -> Option<DocumentDetail> {
        self.state.get().and_then(|s| s.detail)
    }

    pub fn can_attach(self) -> bool {
        self.state.with(|s| {
            s.as_ref().is_some_and(|s| {
                s.storage_ready
                    && s.scopes
                        .iter()
                        .any(|o| Some(&o.id) == s.selected_scope.as_ref() && o.can_attach)
            })
        })
    }

    #[cfg_attr(not(feature = "hydrate"), allow(dead_code))]
    pub fn dirty(self) -> bool {
        self.progress.get_untracked().is_some()
            || !self.description.get_untracked().trim().is_empty()
            || !self.sig_name.get_untracked().trim().is_empty()
            || !self.withdraw_reason.get_untracked().trim().is_empty()
    }

    fn clear_forms(self) {
        self.target.set(None);
        self.title.set(String::new());
        self.description.set(String::new());
        self.file_label.set(String::new());
        self.pending.set(None);
        self.preview.set(None);
        self.sig_name.set(String::new());
        self.sig_role.set(String::new());
        self.sig_date.set(String::new());
        self.withdraw_reason.set(String::new());
        self.key.set_value(None);
    }

    fn accept(self, response: DocumentsResponse) {
        let state = response.state;
        let owner = state
            .organization
            .as_ref()
            .map(|o| (state.current_user_email.clone(), o.id.clone()));
        // Outra conta ou outra empresa: nada do formulário anterior pertence a este contexto.
        if self.owner.get_untracked().is_some() && self.owner.get_untracked() != owner {
            self.clear_forms();
        }
        self.owner.set(owner);
        self.scope
            .set(state.selected_scope.clone().unwrap_or_default());
        if let Some(detail) = &state.detail {
            let active = detail.versions.iter().find(|v| v.active);
            if (self.sig_version.get_untracked().is_empty()
                || !detail
                    .versions
                    .iter()
                    .any(|v| v.id == self.sig_version.get_untracked()))
                && let Some(active) = active
            {
                self.sig_version.set(active.id.clone());
                self.sig_hash.set(active.sha256.clone());
            }
        }
        if let Some(target) = self.target.get_untracked() {
            // A versão consultada continua a do momento da escolha; o servidor recusa se mudou.
            if !state.documents.iter().any(|d| d.id == target.id) {
                self.target.set(None);
            }
        }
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
            "context_changed" | "csrf_invalid" | "version_conflict" | "upload_not_waiting"
        );
        self.message.set(String::new());
        self.error.set(Some(error));
        later(|| super::focus("documents-feedback"));
        if reload {
            self.load(self.detail().map(|d| d.summary.id), false);
        }
    }

    pub fn load(self, document: Option<String>, announce: bool) {
        let active = self.active.get_value();
        let scope = Some(self.scope.get_untracked()).filter(|s| !s.is_empty());
        self.busy.set(true);
        leptos::task::spawn_local(async move {
            let result = network::context(scope, document).await;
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

    pub fn choose_scope(self, scope: String) {
        self.scope.set(scope);
        self.target.set(None);
        self.preview.set(None);
        self.load(None, false);
    }

    pub fn open_document(self, id: String) {
        self.preview.set(None);
        self.sig_version.set(String::new());
        self.load(Some(id), false);
        later(|| super::focus("documents-detail-title"));
    }

    pub fn context(self) -> Option<DocumentsContext> {
        self.state.with_untracked(|s| {
            let s = s.as_ref()?;
            Some(DocumentsContext {
                organization_id: s.organization.as_ref()?.id.clone(),
                context_version: s.context_version,
            })
        })
    }

    fn local_error(self, message: &str, target: &'static str) {
        self.message.set(String::new());
        self.error.set(Some(Failure {
            code: "invalid_input".into(),
            message: message.into(),
        }));
        later(move || super::focus(target));
    }

    /// Repete a chave somente para o mesmo conteúdo (nova tentativa após falha de rede).
    fn key_for(self, command: &DocumentCommand) -> Option<String> {
        let body = serde_json::to_string(command).ok()?;
        if let Some((saved, key)) = self.key.get_value()
            && saved == body
        {
            return Some(key);
        }
        let key = network::new_key()?;
        self.key.set_value(Some((body, key.clone())));
        Some(key)
    }

    pub fn send(
        self,
        command: DocumentCommand,
        keyed: bool,
        done: impl FnOnce(Documents, &DocumentsResponse) + 'static,
    ) {
        if self.busy.get_untracked() {
            return;
        }
        let key = if keyed { self.key_for(&command) } else { None };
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
                    self.key.set_value(None);
                    done(self, &response);
                    let message = response.message.clone();
                    self.accept(response);
                    if !message.is_empty() {
                        self.message.set(message);
                        later(|| super::focus("documents-feedback"));
                    }
                }
                Err(error) => self.failed(error),
            }
        });
    }

    /// Abre o envio e transfere o arquivo escolhido, mostrando o progresso.
    pub fn upload(self) {
        #[cfg(feature = "hydrate")]
        {
            let Some(file) = network::chosen_file(FILE_INPUT) else {
                self.local_error("Escolha o arquivo a enviar.", FILE_INPUT);
                return;
            };
            if let Some(url) = self.pending.get_untracked() {
                self.transfer(url, file);
                return;
            }
            let Some(context) = self.context() else {
                return;
            };
            let size = file.size() as u64;
            let max = self
                .state
                .with_untracked(|s| s.as_ref().map_or(0, |s| s.max_bytes));
            if size == 0 || size > max {
                self.local_error(
                    "O arquivo está vazio ou passa do limite informado acima. Escolha outro arquivo.",
                    FILE_INPUT,
                );
                return;
            }
            if self.description.get_untracked().trim().chars().count() < 2 {
                self.local_error(
                    "Descreva o arquivo antes de enviar.",
                    "documents-description",
                );
                return;
            }
            let target = self.target.get_untracked();
            if target.is_none() && self.title.get_untracked().trim().chars().count() < 2 {
                self.local_error("Informe o título do documento.", "documents-title");
                return;
            }
            let command = DocumentCommand::StartUpload {
                context,
                scope_id: self.scope.get_untracked(),
                document_id: target.as_ref().map(|d| d.id.clone()),
                expected_version: target.as_ref().map(|d| d.version),
                title: target.is_none().then(|| self.title.get_untracked()),
                category: target.is_none().then(|| self.category.get_untracked()),
                description: self.description.get_untracked(),
                file_name: file.name(),
                size,
            };
            self.send(command, true, move |me, response| {
                if let Some(ticket) = &response.upload {
                    me.pending.set(Some(ticket.url.clone()));
                    let url = ticket.url.clone();
                    later(move || me.transfer(url, file));
                }
            });
        }
    }

    #[cfg(feature = "hydrate")]
    fn transfer(self, url: String, file: web_sys::File) {
        if self.busy.get_untracked() {
            return;
        }
        self.busy.set(true);
        self.error.set(None);
        self.progress.set(Some(0));
        self.message.set("Enviando o arquivo.".into());
        let csrf = self.csrf.get_untracked();
        let active = self.active.get_value();
        let progress = self.progress;
        leptos::task::spawn_local(async move {
            let result =
                network::transfer(&url, &file, &csrf, move |p| progress.set(Some(p))).await;
            if !active.load(Ordering::Acquire) {
                return;
            }
            self.busy.set(false);
            self.progress.set(None);
            match result {
                Ok((_, receipt)) => {
                    let accepted = receipt.upload.status == "accepted";
                    let waiting = receipt.upload.awaiting_file;
                    if !waiting {
                        self.pending.set(None);
                    }
                    if accepted {
                        let document = self.target.get_untracked().map(|d| d.id);
                        self.target.set(None);
                        self.title.set(String::new());
                        self.description.set(String::new());
                        self.file_label.set(String::new());
                        network::clear_file(FILE_INPUT);
                        self.message.set(receipt.message);
                        self.load(document, false);
                    } else if receipt.upload.status == "quarantined"
                        || receipt.upload.status == "conflict"
                    {
                        self.message.set(receipt.message);
                        self.load(None, false);
                    } else {
                        // Recusado: os campos ficam; a pessoa escolhe outro arquivo.
                        self.error.set(Some(Failure {
                            code: receipt.upload.rejection.unwrap_or_default(),
                            message: format!(
                                "{} Os campos foram mantidos; escolha outro arquivo e envie de novo.",
                                receipt.message
                            ),
                        }));
                        self.load(None, false);
                    }
                    later(|| super::focus("documents-feedback"));
                }
                Err(error) => {
                    if error.code != "document_interrupted" && error.code != "network_unavailable" {
                        self.pending.set(None);
                    }
                    self.failed(error);
                }
            }
        });
    }

    pub fn start_version(self, document: DocumentSummary) {
        self.target.set(Some(document));
        self.pending.set(None);
        self.key.set_value(None);
        later(|| super::focus("documents-description"));
    }

    pub fn cancel_version(self) {
        self.target.set(None);
        self.pending.set(None);
        self.key.set_value(None);
    }

    pub fn link(self, version: String, preview: bool, label: String) {
        let Some(context) = self.context() else {
            return;
        };
        self.send(
            DocumentCommand::IssueLink {
                context,
                version_id: version,
                preview,
            },
            false,
            move |me, response| {
                if let Some(link) = &response.link {
                    if link.preview {
                        me.preview.set(Some((link.url.clone(), label)));
                    } else {
                        network::open(&link.url);
                    }
                }
            },
        );
    }

    pub fn resolve(self, upload: String, decision: ConflictDecision, expected: i64) {
        let Some(context) = self.context() else {
            return;
        };
        self.send(
            DocumentCommand::ResolveConflict {
                context,
                upload_id: upload,
                decision,
                expected_version: expected,
            },
            true,
            |_, _| {},
        );
    }

    /// Pede o descarte: só mostra a confirmação, nada é enviado (revisão 010-fix7, m5).
    pub fn ask_discard(self, upload: String) {
        self.confirm_discard.set(Some(upload));
        later(|| super::focus("documents-discard-confirm"));
    }

    /// Desiste do descarte e devolve o foco ao título da seção de envios.
    pub fn keep_upload(self) {
        self.confirm_discard.set(None);
        later(|| super::focus("documents-uploads-title"));
    }

    /// Descarta o próprio envio com a inspeção suspensa (revisão 010-fix6, I1), depois da
    /// confirmação.
    pub fn discard(self, upload: String) {
        let Some(context) = self.context() else {
            return;
        };
        self.send(
            DocumentCommand::DiscardUpload {
                context,
                upload_id: upload,
            },
            true,
            |me, _| me.confirm_discard.set(None),
        );
    }

    pub fn sign(self) {
        let (Some(context), Some(detail)) = (self.context(), self.detail()) else {
            return;
        };
        if self.sig_name.get_untracked().trim().is_empty()
            || self.sig_role.get_untracked().trim().is_empty()
            || self.sig_date.get_untracked().is_empty()
        {
            self.local_error(
                "Preencha quem assinou, a função e a data da assinatura.",
                "documents-sig-name",
            );
            return;
        }
        self.send(
            DocumentCommand::RegisterSignature {
                context,
                document_id: detail.summary.id,
                version_id: self.sig_version.get_untracked(),
                sha256: self.sig_hash.get_untracked(),
                kind: self.sig_kind.get_untracked(),
                signer_name: self.sig_name.get_untracked(),
                signer_role: self.sig_role.get_untracked(),
                signed_on: self.sig_date.get_untracked(),
            },
            true,
            |me, _| {
                me.sig_name.set(String::new());
                me.sig_role.set(String::new());
                me.sig_date.set(String::new());
            },
        );
    }

    pub fn withdraw(self) {
        let (Some(context), Some(detail)) = (self.context(), self.detail()) else {
            return;
        };
        if self.withdraw_reason.get_untracked().trim().chars().count() < 3 {
            self.local_error("Informe o motivo da retirada.", "documents-withdraw-reason");
            return;
        }
        self.send(
            DocumentCommand::Withdraw {
                context,
                document_id: detail.summary.id,
                expected_version: detail.summary.version,
                reason: self.withdraw_reason.get_untracked(),
            },
            true,
            |me, _| me.withdraw_reason.set(String::new()),
        );
    }
}
