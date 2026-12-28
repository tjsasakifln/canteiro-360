//! Estado da página de orçamentos. Campos, seleção de linhas, área de transferência e
//! percentuais digitados ficam só na memória desta aba e continuam quando o servidor
//! recusa. Totais, numeração, fechamento do cronograma, pendências e o que a pessoa pode
//! fazer vêm prontos do servidor; o navegador só exibe e envia.
use crate::prototype::encode_query as encode;
use canteiro_contracts::budgets::*;
use leptos::prelude::*;
use serde::{Deserialize, de::DeserializeOwned};
use std::{
    collections::{BTreeMap, BTreeSet},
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
        message: "Não foi possível confirmar a resposta do servidor. O que você digitou continua na tela; tente de novo. A mesma operação não é registrada duas vezes.".into(),
    }
}

/// Aviso depois de refazer a prévia (revisão 020, M3).
const PREVIEW_REDONE: &str = "A planilha mudou depois da prévia e nada foi gravado. A prévia foi refeita com a versão atual: confira os valores, marque de novo as confirmações e confirme.";

/// Comando que confirma uma prévia (leva o resumo dela).
fn confirms_preview(command: &BudgetCommand) -> bool {
    match command {
        BudgetCommand::CreateRevision { preview_hash, .. } => !preview_hash.is_empty(),
        BudgetCommand::Sheet {
            change: SheetChange::UpdatePrices { preview_hash, .. },
            ..
        } => !preview_hash.is_empty(),
        _ => false,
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
    pub budget: Option<String>,
    pub revision: Option<String>,
    pub find: Option<String>,
    pub source: Option<String>,
    /// Lote de importação aberto.
    pub import: Option<String>,
}

/// Serviços recortados ou copiados: modo, revisão de origem e linhas.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Clip {
    pub mode: PasteMode,
    pub revision: String,
    pub items: Vec<String>,
}

#[derive(Clone, Copy)]
pub(super) struct Budgets {
    pub state: RwSignal<Option<BudgetsState>>,
    pub csrf: RwSignal<String>,
    pub ready: RwSignal<bool>,
    pub busy: RwSignal<bool>,
    pub error: RwSignal<Option<Failure>>,
    pub message: RwSignal<String>,
    pub vals: RwSignal<BTreeMap<&'static str, String>>,
    pub view: RwSignal<View>,
    /// Serviços marcados na planilha aberta e na revisão de origem.
    pub selected: RwSignal<BTreeSet<String>>,
    pub source_selected: RwSignal<BTreeSet<String>>,
    pub clip: RwSignal<Option<Clip>>,
    /// Percentuais digitados: (grupo, período) para o texto.
    pub cells: RwSignal<BTreeMap<(String, String), String>>,
    /// Serviço cujo formulário de alteração está aberto.
    pub editing: RwSignal<Option<String>>,
    /// Pedido de confirmação pendente: código do servidor e o comando a repetir.
    pub confirm: RwSignal<Option<(String, String)>>,
    /// Prévia de nova revisão ou de atualização de preços e o comando a confirmar.
    pub preview: RwSignal<Option<(ChangePreview, BudgetCommand)>>,
    owner: RwSignal<Option<(String, String)>>,
    key: StoredValue<Option<(String, String)>>,
    pending: StoredValue<Option<BudgetCommand>>,
    active: StoredValue<Arc<AtomicBool>>,
    /// Consulta de acompanhamento agendada enquanto o lote está na fila.
    polling: StoredValue<bool>,
}

impl Budgets {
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
            selected: RwSignal::new(BTreeSet::new()),
            source_selected: RwSignal::new(BTreeSet::new()),
            clip: RwSignal::new(None),
            cells: RwSignal::new(BTreeMap::new()),
            editing: RwSignal::new(None),
            confirm: RwSignal::new(None),
            preview: RwSignal::new(None),
            owner: RwSignal::new(None),
            key: StoredValue::new(None),
            pending: StoredValue::new(None),
            active: StoredValue::new(active),
            polling: StoredValue::new(false),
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
    pub fn with<T>(self, f: impl FnOnce(&BudgetsState) -> T) -> Option<T> {
        self.state.with(|s| s.as_ref().map(f))
    }
    pub fn detail(self) -> Option<BudgetDetail> {
        self.state
            .with(|s| s.as_ref().and_then(|s| s.budget.clone()))
    }
    pub fn revision(self) -> Option<RevisionDetail> {
        self.state.with(|s| {
            s.as_ref()
                .and_then(|s| s.budget.as_ref())
                .and_then(|b| b.revision.clone())
        })
    }
    pub fn can(self) -> BudgetAbilities {
        self.detail().map(|d| d.can).unwrap_or_default()
    }
    /// Reserva de edição própria e vigente da revisão aberta.
    pub fn lease(self) -> Option<String> {
        self.revision()
            .and_then(|r| r.allocation)
            .filter(|a| a.mine)
            .and_then(|a| a.lease_id)
    }
    pub fn editing_sheet(self) -> bool {
        self.lease().is_some() && self.revision().is_some_and(|r| r.editable)
    }

    #[cfg_attr(not(feature = "hydrate"), allow(dead_code))]
    pub fn dirty(self) -> bool {
        self.vals.with_untracked(|m| {
            m.iter()
                .any(|(id, v)| !v.trim().is_empty() && !id.starts_with("ob-find"))
        }) || self.cells.with_untracked(|c| !c.is_empty())
    }

    fn accept(self, response: BudgetsResponse) {
        let state = response.state;
        let owner = state
            .organization
            .as_ref()
            .map(|o| (state.current_user_email.clone(), o.id.clone()));
        if self.owner.get_untracked().is_some() && self.owner.get_untracked() != owner {
            self.vals.set(BTreeMap::new());
            self.cells.set(BTreeMap::new());
            self.selected.set(BTreeSet::new());
            self.clip.set(None);
            self.key.set_value(None);
            self.view.set(View::default());
        }
        self.owner.set(owner);
        let budget = state.budget.as_ref().map(|b| b.id.clone());
        let revision = state
            .budget
            .as_ref()
            .and_then(|b| b.revision.as_ref())
            .map(|r| r.id.clone());
        if revision != self.view.get_untracked().revision {
            self.selected.set(BTreeSet::new());
            self.cells.set(BTreeMap::new());
            self.editing.set(None);
        }
        self.view.update(|v| {
            v.budget = budget;
            v.revision = revision;
        });
        let queued = state
            .budget
            .as_ref()
            .and_then(|b| b.revision.as_ref())
            .and_then(|r| r.import.as_ref())
            .is_some_and(|i| i.status == "queued");
        self.csrf.set(response.csrf);
        self.state.set(Some(state));
        self.ready.set(true);
        // Acompanha o lote na fila; o servidor guarda o lote mesmo se a pessoa sair.
        if queued && !self.polling.get_value() {
            self.polling.set_value(true);
            #[cfg(feature = "hydrate")]
            set_timeout(
                move || {
                    self.polling.set_value(false);
                    if self.active.get_value().load(Ordering::Acquire) {
                        self.load(false);
                    }
                },
                std::time::Duration::from_secs(2),
            );
        }
    }

    fn failed(self, error: Failure, command: Option<BudgetCommand>) {
        if error.code == "session_expired" {
            self.ready.set(false);
            self.state.set(None);
        }
        if error.code == "operation_key_reused" {
            self.key.set_value(None);
        }
        if error.code == "budget_unavailable" {
            self.view.set(View::default());
        }
        if error.code == "preview_changed" {
            self.preview.set(None);
        }
        // Revisão 020, M3 (decisão 0018, R8): a confirmação recusada porque a planilha
        // mudou depois da prévia refaz a prévia com a versão atual, com as confirmações
        // desmarcadas; nada foi gravado.
        let redo = command
            .as_ref()
            .filter(|_| matches!(error.code.as_str(), "preview_changed" | "version_conflict"))
            .filter(|c| confirms_preview(c))
            .cloned();
        if let Some(command) = redo {
            self.preview.set(None);
            self.vals
                .update(|m| m.retain(|k, _| !k.starts_with("ob-pv-")));
            self.message.set(String::new());
            self.error.set(Some(error));
            later(|| super::focus("ob-feedback"));
            self.redo_preview(command);
            return;
        }
        if canteiro_contracts::budgets::CONFIRMATION_CODES.contains(&error.code.as_str()) {
            self.pending.set_value(command);
            self.confirm
                .set(Some((error.code.clone(), error.message.clone())));
        }
        let reload = matches!(
            error.code.as_str(),
            "context_changed"
                | "csrf_invalid"
                | "version_conflict"
                | "budget_unavailable"
                | "budget_refused"
                | "edit_lost"
                | "edit_allocated"
                | "revision_locked"
                | "budget_forbidden"
                | "undo_unavailable"
                | "preview_changed"
                | "revision_in_preparation"
                | "review_changed"
                | "review_blocked"
                | "review_state"
                | "approval_signed"
                | "approval_conflict"
                | "approval_limit"
                | "policy_required"
        );
        self.message.set(String::new());
        self.error.set(Some(error));
        later(|| super::focus("ob-feedback"));
        if reload {
            self.load(false);
        }
    }

    /// Recarrega a tela e pede de novo a prévia do comando cuja confirmação foi recusada,
    /// com a versão atual da revisão e sem o resumo da prévia antiga.
    fn redo_preview(self, command: BudgetCommand) {
        let active = self.active.get_value();
        let path = format!("/api/orcamentos/contexto{}", self.query());
        self.busy.set(true);
        leptos::task::spawn_local(async move {
            let result = request::<BudgetsResponse>(&path, None, None, None).await;
            if !active.load(Ordering::Acquire) {
                return;
            }
            self.busy.set(false);
            match result {
                Ok(response) => self.accept(response),
                Err(error) => return self.failed(error, None),
            }
            let Some(r) = self.revision() else {
                return;
            };
            let fresh = match command {
                BudgetCommand::CreateRevision {
                    context,
                    source_revision_id,
                    mode,
                    edition_id,
                    reason,
                    ..
                } if source_revision_id == r.id => BudgetCommand::CreateRevision {
                    context: self.context().unwrap_or(context),
                    source_revision_id,
                    expected_version: r.version,
                    mode,
                    edition_id,
                    reason,
                    preview_hash: String::new(),
                },
                BudgetCommand::Sheet {
                    context,
                    revision_id,
                    lease_id,
                    change:
                        SheetChange::UpdatePrices {
                            basis,
                            factor,
                            index_name,
                            index_base,
                            index_current,
                            base_month,
                            reference_month,
                            reason,
                            scope,
                            item_ids,
                            ..
                        },
                    ..
                } if revision_id == r.id => BudgetCommand::Sheet {
                    context: self.context().unwrap_or(context),
                    revision_id,
                    lease_id: self.lease().unwrap_or(lease_id),
                    expected_version: r.version,
                    change: SheetChange::UpdatePrices {
                        basis,
                        factor,
                        index_name,
                        index_base,
                        index_current,
                        base_month,
                        reference_month,
                        reason,
                        scope,
                        item_ids,
                        confirm_all: false,
                        confirm_accumulate: false,
                        preview_hash: String::new(),
                    },
                },
                _ => return,
            };
            self.send(
                fresh,
                None,
                Some(|t: Self| later(move || t.message.set(PREVIEW_REDONE.into()))),
            );
        });
    }

    fn query(self) -> String {
        let v = self.view.get_untracked();
        let mut out = String::new();
        for (key, value) in [
            ("orcamento", v.budget),
            ("revisao", v.revision),
            ("busca", v.find),
            ("origem", v.source),
            ("importacao", v.import),
        ] {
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
        let path = format!("/api/orcamentos/contexto{}", self.query());
        self.busy.set(true);
        leptos::task::spawn_local(async move {
            let result = request::<BudgetsResponse>(&path, None, None, None).await;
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
                Err(error) => self.failed(error, None),
            }
        });
    }

    pub fn open(self, id: String) {
        self.view.set(View {
            budget: Some(id),
            ..View::default()
        });
        self.load(true);
        later(|| super::focus("ob-detail-title"));
    }
    pub fn close(self) {
        self.view.set(View::default());
        self.load(true);
        later(|| super::focus("ob-list-title"));
    }
    pub fn find(self) {
        let term = self.take("ob-find").trim().to_owned();
        self.view
            .update(|v| v.find = (!term.is_empty()).then_some(term));
        self.load(true);
    }
    pub fn show_source(self) {
        let source = self.take("ob-source").trim().to_owned();
        self.source_selected.set(BTreeSet::new());
        self.view
            .update(|v| v.source = (!source.is_empty()).then_some(source));
        self.load(true);
    }

    fn context(self) -> Option<BudgetsContext> {
        self.state.with_untracked(|s| {
            let s = s.as_ref()?;
            Some(BudgetsContext {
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

    fn send(self, command: BudgetCommand, clear: Option<&'static str>, after: Option<fn(Self)>) {
        self.send_at("/api/orcamentos/comando", command, clear, after);
    }

    fn send_at(
        self,
        endpoint: &'static str,
        command: BudgetCommand,
        clear: Option<&'static str>,
        after: Option<fn(Self)>,
    ) {
        if self.busy.get_untracked() {
            return;
        }
        let Ok(body) = serde_json::to_string(&command) else {
            return;
        };
        let renew = matches!(command, BudgetCommand::RenewEdit { .. });
        let key = if renew { None } else { self.key_for(&body) };
        self.busy.set(true);
        if !renew {
            self.error.set(None);
            self.confirm.set(None);
        }
        let csrf = self.csrf.get_untracked();
        let active = self.active.get_value();
        let opens = matches!(command, BudgetCommand::CreateBudget { .. });
        let imports = matches!(command, BudgetCommand::Import { .. });
        let creates = matches!(&command, BudgetCommand::CreateRevision { preview_hash, .. } if !preview_hash.is_empty());
        let path = format!("{endpoint}{}", self.query());
        leptos::task::spawn_local(async move {
            let result =
                request::<BudgetsResponse>(&path, Some(body), Some(&csrf), key.as_deref()).await;
            if !active.load(Ordering::Acquire) {
                return;
            }
            self.busy.set(false);
            match result {
                Ok(response) => {
                    if !renew {
                        self.key.set_value(None);
                    }
                    if let Some(prefix) = clear {
                        self.clear(prefix);
                    }
                    let message = response.message.clone();
                    let subject = response.subject.clone();
                    let preview = response.preview.clone();
                    self.accept(response);
                    let previewed = preview.is_some();
                    self.preview.set(preview.map(|p| (*p, command.clone())));
                    if previewed {
                        later(|| super::focus("ob-preview-title"));
                    }
                    if let Some(subject) = subject.clone().filter(|_| creates) {
                        self.view.update(|v| v.revision = Some(subject));
                        self.load(false);
                    }
                    if let Some(after) = after {
                        after(self);
                    }
                    if let Some(subject) = subject.clone().filter(|_| imports) {
                        self.view.update(|v| v.import = Some(subject));
                        self.load(false);
                    }
                    if let Some(subject) = subject.filter(|_| opens) {
                        self.view.set(View {
                            budget: Some(subject),
                            ..View::default()
                        });
                        self.load(false);
                    }
                    if !message.is_empty() {
                        self.message.set(message);
                        later(|| super::focus("ob-feedback"));
                    }
                }
                Err(error) => self.failed(error, Some(command)),
            }
        });
    }

    /// Repete o comando recusado com a confirmação pedida pelo servidor.
    pub fn confirm_pending(self) {
        let Some(command) = self.pending.get_value() else {
            return;
        };
        self.pending.set_value(None);
        let command = match command {
            BudgetCommand::Sheet {
                context,
                revision_id,
                lease_id,
                expected_version,
                change,
            } => {
                let change = match change {
                    SheetChange::DeleteItems { item_ids, .. } => SheetChange::DeleteItems {
                        item_ids,
                        keep_copies: true,
                    },
                    SheetChange::SetSchedule {
                        start,
                        duration_days,
                        policy,
                        civil_reason,
                        ..
                    } => SheetChange::SetSchedule {
                        start,
                        duration_days,
                        policy,
                        civil_reason,
                        confirm_reset: true,
                    },
                    other => other,
                };
                BudgetCommand::Sheet {
                    context,
                    revision_id,
                    lease_id,
                    expected_version,
                    change,
                }
            }
            other => other,
        };
        let clears_cells = matches!(
            &command,
            BudgetCommand::Sheet {
                change: SheetChange::SetSchedule { .. },
                ..
            }
        );
        self.send(
            command,
            None,
            Some(if clears_cells {
                |t: Self| t.cells.set(BTreeMap::new())
            } else {
                |t: Self| t.selected.set(BTreeSet::new())
            }),
        );
    }
    // Nova revisão e atualização de preços: prévia do servidor, depois confirmação.

    pub fn preview_revision(self, mode: &'static str) {
        let (Some(context), Some(r)) = (self.context(), self.revision()) else {
            return;
        };
        let edition_id = if mode == "update" {
            let e = self.take("ob-nr-edition");
            if e.is_empty() {
                self.local_error(
                    "Escolha a edição de catálogo com os preços novos.",
                    "ob-nr-edition",
                );
                return;
            }
            e
        } else {
            String::new()
        };
        self.send(
            BudgetCommand::CreateRevision {
                context,
                source_revision_id: r.id,
                expected_version: r.version,
                mode: mode.into(),
                edition_id,
                reason: self.take("ob-nr-reason"),
                preview_hash: String::new(),
            },
            None,
            None,
        );
    }
    pub fn preview_prices(self) {
        let basis = Some(self.take("ob-pu-basis"))
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| "factor".into());
        let scope = Some(self.take("ob-pu-scope"))
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| "selection".into());
        let item_ids: Vec<String> = if scope == "selection" {
            self.selected.get_untracked().into_iter().collect()
        } else {
            vec![]
        };
        if scope == "selection" && item_ids.is_empty() {
            self.local_error(
                "Marque na planilha os serviços a atualizar ou escolha todos os serviços da revisão.",
                "ob-pu-scope",
            );
            return;
        }
        self.sheet(
            SheetChange::UpdatePrices {
                basis,
                factor: self.take("ob-pu-factor"),
                index_name: self.take("ob-pu-index"),
                index_base: self.take("ob-pu-base"),
                index_current: self.take("ob-pu-current"),
                base_month: self.take("ob-pu-base-month"),
                reference_month: self.take("ob-pu-month"),
                reason: self.take("ob-pu-reason"),
                scope,
                item_ids,
                confirm_all: false,
                confirm_accumulate: false,
                preview_hash: String::new(),
            },
            None,
            None,
        );
    }
    pub fn confirm_preview(self) {
        let Some((p, command)) = self.preview.get_untracked() else {
            return;
        };
        let all = self.take("ob-pv-all") == "1";
        let accumulate = self.take("ob-pv-acc") == "1";
        let command = match command {
            BudgetCommand::CreateRevision {
                context,
                source_revision_id,
                expected_version,
                mode,
                edition_id,
                reason,
                ..
            } => BudgetCommand::CreateRevision {
                context,
                source_revision_id,
                expected_version,
                mode,
                edition_id,
                reason,
                preview_hash: p.hash.clone(),
            },
            BudgetCommand::Sheet {
                context,
                revision_id,
                lease_id,
                expected_version,
                change:
                    SheetChange::UpdatePrices {
                        basis,
                        factor,
                        index_name,
                        index_base,
                        index_current,
                        base_month,
                        reference_month,
                        reason,
                        scope,
                        item_ids,
                        ..
                    },
            } => BudgetCommand::Sheet {
                context,
                revision_id,
                lease_id,
                expected_version,
                change: SheetChange::UpdatePrices {
                    basis,
                    factor,
                    index_name,
                    index_base,
                    index_current,
                    base_month,
                    reference_month,
                    reason,
                    scope,
                    item_ids,
                    confirm_all: all,
                    confirm_accumulate: accumulate,
                    preview_hash: p.hash.clone(),
                },
            },
            _ => return,
        };
        self.send(
            command,
            Some("ob-pv-"),
            Some(|t: Self| {
                t.clear("ob-pu-");
                t.clear("ob-nr-");
                t.selected.set(BTreeSet::new());
            }),
        );
    }
    pub fn cancel_preview(self) {
        self.preview.set(None);
        self.vals
            .update(|m| m.retain(|k, _| !k.starts_with("ob-pv-")));
        self.error.set(None);
        self.message
            .set("Nada foi gravado. A planilha continua como estava.".into());
        later(|| super::focus("ob-feedback"));
    }
    pub fn cancel_pending(self) {
        self.pending.set_value(None);
        self.confirm.set(None);
        self.error.set(None);
        self.message
            .set("Nada foi gravado. A planilha continua como estava.".into());
        later(|| super::focus("ob-feedback"));
    }

    // Empresa e cabeçalho.

    pub fn create_service_group(self) {
        let Some(context) = self.context() else {
            return;
        };
        self.send(
            BudgetCommand::CreateServiceGroup {
                context,
                code: self.take("ob-sg-code"),
                name: self.take("ob-sg-name"),
            },
            Some("ob-sg-"),
            None,
        );
    }
    pub fn create_budget(self) {
        let Some(context) = self.context() else {
            return;
        };
        for (id, text) in [
            ("ob-new-scope", "Escolha a referência do orçamento."),
            ("ob-new-nature", "Escolha a natureza do orçamento."),
            ("ob-new-work", "Escolha a obra da primeira variação."),
        ] {
            if self.take(id).is_empty() {
                self.local_error(text, id);
                return;
            }
        }
        self.send(
            BudgetCommand::CreateBudget {
                context,
                scope_id: self.take("ob-new-scope"),
                nature: self.take("ob-new-nature"),
                title: self.take("ob-new-title"),
                work_id: self.take("ob-new-work"),
                variation_name: self.take("ob-new-variation"),
            },
            Some("ob-new-"),
            None,
        );
    }
    /// Preenche o cabeçalho com o que está gravado.
    pub fn edit_header(self) {
        let Some(d) = self.detail() else { return };
        self.set("ob-hd-title", d.title);
        self.set("ob-hd-nature", d.nature);
        self.set("ob-hd-professional", d.technical_professional_id);
        later(|| super::focus("ob-hd-title"));
    }
    pub fn save_header(self) {
        let Some(context) = self.context() else {
            return;
        };
        let Some(d) = self.detail() else { return };
        let professional = self.take("ob-hd-professional");
        self.send(
            BudgetCommand::UpdateHeader {
                context,
                budget_id: d.id,
                expected_version: d.version,
                title: self.take("ob-hd-title"),
                nature: self.take("ob-hd-nature"),
                technical_professional_id: (!professional.is_empty()).then_some(professional),
            },
            Some("ob-hd-"),
            None,
        );
    }
    pub fn add_manager(self) {
        let Some(context) = self.context() else {
            return;
        };
        let Some(d) = self.detail() else { return };
        self.send(
            BudgetCommand::AddManager {
                context,
                budget_id: d.id,
                user_email: self.take("ob-mg-email"),
            },
            Some("ob-mg-"),
            None,
        );
    }
    pub fn inactivate_manager(self, user_id: String) {
        let Some(context) = self.context() else {
            return;
        };
        let Some(d) = self.detail() else { return };
        let reason = self.take("ob-mi-reason");
        if reason.trim().chars().count() < 3 {
            self.local_error(
                "Informe o motivo da inativação antes de confirmar.",
                "ob-mi-reason",
            );
            return;
        }
        self.send(
            BudgetCommand::InactivateManager {
                context,
                budget_id: d.id,
                user_id,
                reason,
            },
            Some("ob-mi-"),
            None,
        );
    }
    pub fn create_variation(self) {
        let Some(context) = self.context() else {
            return;
        };
        let Some(d) = self.detail() else { return };
        if self.take("ob-var-work").is_empty() {
            self.local_error("Escolha a obra da variação.", "ob-var-work");
            return;
        }
        self.send(
            BudgetCommand::CreateVariation {
                context,
                budget_id: d.id,
                work_id: self.take("ob-var-work"),
                name: self.take("ob-var-name"),
            },
            Some("ob-var-"),
            None,
        );
    }
    pub fn select_revision(self, revision_id: String) {
        let Some(context) = self.context() else {
            return;
        };
        let Some(d) = self.detail() else { return };
        self.view.update(|v| {
            v.revision = Some(revision_id.clone());
            v.find = None;
            v.source = None;
        });
        self.send(
            BudgetCommand::SelectRevision {
                context,
                budget_id: d.id,
                revision_id,
            },
            None,
            Some(|_| later(|| super::focus("ob-sheet-title"))),
        );
    }

    // Conferência e aprovação (issue 21).

    fn review(self, step: ReviewStep, clear: Option<&'static str>) {
        let (Some(context), Some(r)) = (self.context(), self.revision()) else {
            return;
        };
        self.send(
            BudgetCommand::Review {
                context,
                revision_id: r.id,
                expected_version: r.version,
                step,
            },
            clear,
            Some(|_| later(|| super::focus("ob-review-title"))),
        );
    }
    fn seen(self) -> Option<(String, Vec<String>)> {
        let v = self.revision()?.review?;
        Some((v.hash, v.sections.into_iter().map(|s| s.hash).collect()))
    }
    pub fn finalize(self) {
        let Some((review_hash, sections)) = self.seen() else {
            return;
        };
        self.review(
            ReviewStep::Finalize {
                review_hash,
                sections,
            },
            None,
        );
    }
    pub fn approve(self) {
        let Some((review_hash, sections)) = self.seen() else {
            return;
        };
        self.review(
            ReviewStep::Approve {
                review_hash,
                sections,
            },
            None,
        );
    }
    pub fn return_revision(self) {
        let reason = self.take("ob-rv-return-reason");
        if reason.trim().chars().count() < 10 {
            self.local_error(
                "Escreva o motivo da devolução, com 10 a 500 caracteres, dizendo o que ajustar.",
                "ob-rv-return-reason",
            );
            return;
        }
        self.review(ReviewStep::Return { reason }, Some("ob-rv-return-"));
    }
    pub fn unapprove(self) {
        let reason = self.take("ob-rv-unapprove-reason");
        if reason.trim().chars().count() < 10 {
            self.local_error(
                "Escreva o motivo da desaprovação, com 10 a 500 caracteres.",
                "ob-rv-unapprove-reason",
            );
            return;
        }
        self.review(ReviewStep::Unapprove { reason }, Some("ob-rv-unapprove-"));
    }
    /// Leva o foco ao lugar onde se corrige o que a conferência apontou (ORC20).
    pub fn go_to(self, kind: &str, id: &str) {
        let target = match kind {
            "item" => format!("ob-row-{id}"),
            "group" => format!("ob-sg-{id}"),
            "header" => "ob-detail-title".to_owned(),
            "managers" => "ob-managers-title".to_owned(),
            "schedule" => "ob-schedule-title".to_owned(),
            "revision" => "ob-variations-title".to_owned(),
            _ => "ob-sheet-title".to_owned(),
        };
        super::focus(&target);
    }

    // Reserva de edição.

    pub fn open_edit(self) {
        let Some(context) = self.context() else {
            return;
        };
        let Some(r) = self.revision() else { return };
        self.send(
            BudgetCommand::OpenEdit {
                context,
                revision_id: r.id,
            },
            None,
            Some(|_| later(|| super::focus("ob-tools-title"))),
        );
    }
    #[cfg_attr(not(feature = "hydrate"), allow(dead_code))]
    pub fn renew_edit(self) {
        let (Some(context), Some(r), Some(lease)) = (self.context(), self.revision(), self.lease())
        else {
            return;
        };
        self.send(
            BudgetCommand::RenewEdit {
                context,
                revision_id: r.id,
                lease_id: lease,
            },
            None,
            None,
        );
    }
    pub fn release_edit(self) {
        let (Some(context), Some(r), Some(lease)) = (self.context(), self.revision(), self.lease())
        else {
            return;
        };
        self.send(
            BudgetCommand::ReleaseEdit {
                context,
                revision_id: r.id,
                lease_id: lease,
            },
            None,
            Some(|t| {
                t.clip.set(None);
                later(|| super::focus("ob-sheet-title"));
            }),
        );
    }

    // Planilha.

    fn sheet(self, change: SheetChange, clear: Option<&'static str>, after: Option<fn(Self)>) {
        let (Some(context), Some(r)) = (self.context(), self.revision()) else {
            return;
        };
        let Some(lease) = self.lease() else {
            self.local_error(
                "A planilha está em consulta. Clique em Editar planilha antes de alterar.",
                "ob-edit",
            );
            return;
        };
        self.send(
            BudgetCommand::Sheet {
                context,
                revision_id: r.id,
                lease_id: lease,
                expected_version: r.version,
                change,
            },
            clear,
            after,
        );
    }
    fn optional(self, id: &'static str) -> Option<String> {
        let v = self.take(id);
        (!v.is_empty()).then_some(v)
    }
    pub fn add_node(self) {
        let kind = self.take("ob-nd-kind");
        if kind.is_empty() {
            self.local_error("Escolha o nível: grupo, etapa ou subetapa.", "ob-nd-kind");
            return;
        }
        self.sheet(
            SheetChange::AddNode {
                kind,
                parent_id: self.optional("ob-nd-parent"),
                title: self.take("ob-nd-title"),
                service_group_id: self.optional("ob-nd-group"),
            },
            Some("ob-nd-title"),
            None,
        );
    }
    pub fn rename_node(self) {
        if self.take("ob-rn-node").is_empty() {
            self.local_error("Escolha o nível a renomear.", "ob-rn-node");
            return;
        }
        self.sheet(
            SheetChange::RenameNode {
                node_id: self.take("ob-rn-node"),
                title: self.take("ob-rn-title"),
            },
            Some("ob-rn-"),
            None,
        );
    }
    pub fn move_node(self) {
        if self.take("ob-mv-node").is_empty() {
            self.local_error("Escolha o nível a mover.", "ob-mv-node");
            return;
        }
        self.sheet(
            SheetChange::MoveNode {
                node_id: self.take("ob-mv-node"),
                parent_id: self.optional("ob-mv-parent"),
            },
            Some("ob-mv-"),
            None,
        );
    }
    pub fn delete_node(self) {
        if self.take("ob-dn-node").is_empty() {
            self.local_error("Escolha o nível vazio a excluir.", "ob-dn-node");
            return;
        }
        self.sheet(
            SheetChange::DeleteNode {
                node_id: self.take("ob-dn-node"),
            },
            Some("ob-dn-"),
            None,
        );
    }
    pub fn add_item(self) {
        if self.take("ob-it-node").is_empty() {
            self.local_error("Escolha onde incluir o serviço.", "ob-it-node");
            return;
        }
        self.sheet(
            SheetChange::AddItem {
                node_id: self.take("ob-it-node"),
                code: self.take("ob-it-code"),
                description: self.take("ob-it-description"),
                unit: self.take("ob-it-unit"),
                quantity: self.take("ob-it-quantity"),
                unit_price: self.take("ob-it-price"),
            },
            Some("ob-it-"),
            Some(|_| later(|| super::focus("ob-it-code"))),
        );
    }
    pub fn add_catalog_item(self) {
        for (id, text) in [
            ("ob-ci-node", "Escolha onde incluir o item."),
            ("ob-ci-edition", "Escolha a edição do catálogo."),
        ] {
            if self.take(id).is_empty() {
                self.local_error(text, id);
                return;
            }
        }
        self.sheet(
            SheetChange::AddCatalogItem {
                node_id: self.take("ob-ci-node"),
                edition_id: self.take("ob-ci-edition"),
                code: self.take("ob-ci-code"),
                quantity: self.take("ob-ci-quantity"),
            },
            Some("ob-ci-code"),
            None,
        );
    }
    pub fn paste_rows(self) {
        if self.take("ob-pr-node").is_empty() {
            self.local_error("Escolha onde colar as linhas.", "ob-pr-node");
            return;
        }
        self.sheet(
            SheetChange::PasteRows {
                node_id: self.take("ob-pr-node"),
                text: self.take("ob-pr-text"),
            },
            Some("ob-pr-text"),
            None,
        );
    }
    pub fn start_edit_item(self, row: &SheetRow) {
        self.set("ob-ed-description", row.title.clone());
        self.set("ob-ed-quantity", row.quantity.replace('.', ","));
        self.set("ob-ed-price", row.unit_price.replace('.', ","));
        self.editing.set(Some(row.id.clone()));
        later(|| super::focus("ob-ed-quantity"));
    }
    pub fn save_item(self) {
        let Some(item) = self.editing.get_untracked() else {
            return;
        };
        self.sheet(
            SheetChange::EditItem {
                item_id: item,
                description: self.take("ob-ed-description"),
                quantity: self.take("ob-ed-quantity"),
                unit_price: self.take("ob-ed-price"),
            },
            Some("ob-ed-"),
            Some(|t| {
                t.editing.set(None);
                later(|| super::focus("ob-sheet-title"));
            }),
        );
    }
    pub fn toggle(self, id: String) {
        self.selected.update(|s| {
            if !s.remove(&id) {
                s.insert(id);
            }
        });
    }
    pub fn toggle_source(self, id: String) {
        self.source_selected.update(|s| {
            if !s.remove(&id) {
                s.insert(id);
            }
        });
    }
    /// Guarda a seleção para colar: recortar só vale dentro da mesma revisão.
    pub fn take_clip(self, mode: PasteMode, from_source: bool) {
        let items: Vec<String> = if from_source {
            self.source_selected.get_untracked().into_iter().collect()
        } else {
            self.selected.get_untracked().into_iter().collect()
        };
        let revision = if from_source {
            self.view.get_untracked().source
        } else {
            self.revision().map(|r| r.id)
        };
        let Some(revision) = revision.filter(|_| !items.is_empty()) else {
            self.local_error("Marque os serviços primeiro.", "ob-sheet-title");
            return;
        };
        let count = items.len();
        self.clip.set(Some(Clip {
            mode,
            revision,
            items,
        }));
        self.error.set(None);
        self.message.set(format!(
            "{count} serviço(s) {}. Escolha o destino e clique em Colar aqui.",
            if mode == PasteMode::Move {
                "recortado(s)"
            } else {
                "copiado(s)"
            }
        ));
        later(|| super::focus("ob-paste-node"));
    }
    pub fn paste(self) {
        let Some(clip) = self.clip.get_untracked() else {
            return;
        };
        if self.take("ob-paste-node").is_empty() {
            self.local_error("Escolha onde colar.", "ob-paste-node");
            return;
        }
        self.sheet(
            SheetChange::Paste {
                node_id: self.take("ob-paste-node"),
                mode: clip.mode,
                source_revision_id: clip.revision,
                item_ids: clip.items,
            },
            None,
            Some(|t| {
                t.clip.set(None);
                t.selected.set(BTreeSet::new());
                t.source_selected.set(BTreeSet::new());
            }),
        );
    }
    pub fn delete_items(self) {
        let items: Vec<String> = self.selected.get_untracked().into_iter().collect();
        if items.is_empty() {
            self.local_error("Marque os serviços a excluir.", "ob-sheet-title");
            return;
        }
        self.sheet(
            SheetChange::DeleteItems {
                item_ids: items,
                keep_copies: false,
            },
            None,
            Some(|t| t.selected.set(BTreeSet::new())),
        );
    }
    pub fn undo(self, operation_id: String) {
        self.sheet(SheetChange::Undo { operation_id }, None, None);
    }

    // Cronograma.

    pub fn set_schedule(self) {
        let policy = self.take("ob-sc-policy");
        self.sheet(
            SheetChange::SetSchedule {
                start: self.take("ob-sc-start"),
                duration_days: self.take("ob-sc-days"),
                policy: if policy.is_empty() {
                    "DIAS_FIXOS_SICOP".into()
                } else {
                    policy
                },
                civil_reason: self.take("ob-sc-reason"),
                confirm_reset: false,
            },
            None,
            Some(|t| t.cells.set(BTreeMap::new())),
        );
    }
    pub fn fill_schedule(self) {
        let Some(s) = self.revision().and_then(|r| r.schedule) else {
            return;
        };
        self.set("ob-sc-start", s.start);
        self.set("ob-sc-days", s.duration_days.to_string());
        self.set("ob-sc-policy", s.policy);
        self.set("ob-sc-reason", s.civil_reason);
    }
    pub fn cell(self, group: &str, period: &str, saved: &str) -> String {
        self.cells.with(|c| {
            c.get(&(group.to_owned(), period.to_owned()))
                .cloned()
                .unwrap_or_else(|| saved.replace('.', ","))
        })
    }
    pub fn set_cell(self, group: String, period: String, value: String) {
        self.cells.update(|c| {
            c.insert((group, period), value);
        });
    }
    pub fn save_percents(self) {
        let cells: Vec<CellInput> = self.cells.with_untracked(|c| {
            c.iter()
                .map(|((g, p), v)| CellInput {
                    group_id: g.clone(),
                    period_id: p.clone(),
                    percent: v.clone(),
                })
                .collect()
        });
        if cells.is_empty() {
            self.local_error("Altere ao menos um percentual.", "ob-schedule-title");
            return;
        }
        self.sheet(
            SheetChange::SetPercents { cells },
            None,
            Some(|t| t.cells.set(BTreeMap::new())),
        );
    }
    pub fn linearize(self, groups: Vec<String>) {
        self.sheet(
            SheetChange::Linearize { group_ids: groups },
            None,
            Some(|t| t.cells.set(BTreeMap::new())),
        );
    }
    pub fn zero(self, groups: Vec<String>) {
        self.sheet(
            SheetChange::ZeroSchedule { group_ids: groups },
            None,
            Some(|t| t.cells.set(BTreeMap::new())),
        );
    }
    // Importação e exportação de planilha (issue 19).

    fn import_command(self, step: ImportStep) -> Option<BudgetCommand> {
        let (context, r) = (self.context()?, self.revision()?);
        Some(BudgetCommand::Import {
            context,
            revision_id: r.id,
            lease_id: self.lease().unwrap_or_default(),
            expected_version: r.version,
            step,
        })
    }

    fn import_step(self, step: ImportStep, needs_lease: bool) {
        if needs_lease && self.lease().is_none() {
            self.local_error(
                "A planilha está em consulta. Clique em Editar planilha antes de importar.",
                "ob-edit",
            );
            return;
        }
        let clear = matches!(step, ImportStep::SetMapping { .. }).then_some("ob-map-");
        if let Some(command) = self.import_command(step) {
            self.send_at("/api/orcamentos/planilha/comando", command, clear, None);
        }
    }

    pub fn open_import(self, id: String) {
        self.view.update(|v| v.import = Some(id));
        self.load(true);
        later(|| super::focus("ob-imp-title"));
    }

    pub fn upload_sheet(self) {
        if self.lease().is_none() {
            self.local_error(
                "A planilha está em consulta. Clique em Editar planilha antes de importar.",
                "ob-edit",
            );
            return;
        }
        let convention = self.take("ob-imp-convention");
        let convention = if convention.is_empty() {
            "pt_br".to_owned()
        } else {
            convention
        };
        #[cfg(feature = "hydrate")]
        {
            use crate::catalogs::model::{base64, chosen_file, clear_file, read_file};
            let Some(file) = chosen_file("ob-imp-file") else {
                self.local_error("Escolha o arquivo XLSX ou CSV da planilha.", "ob-imp-file");
                return;
            };
            if file.size() > 10.0 * 1024.0 * 1024.0 {
                self.local_error(
                    "O arquivo passa de 10 MiB. Divida a planilha ou remova abas e imagens que não fazem parte do orçamento.",
                    "ob-imp-file",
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
                        "ob-imp-file",
                    );
                    return;
                };
                self.view.update(|v| v.import = None);
                self.import_step(
                    ImportStep::Upload {
                        file_name: name,
                        numeric_convention: convention,
                        content_base64: base64(&bytes),
                    },
                    true,
                );
                clear_file("ob-imp-file");
            });
        }
        #[cfg(not(feature = "hydrate"))]
        let _ = convention;
    }

    pub fn save_mapping(self, preview: &ImportPreview) {
        let mapping = preview
            .fields
            .iter()
            .map(|f| {
                let id = mapping_id(&f.field);
                let chosen = self
                    .vals
                    .with_untracked(|m| m.get(id).cloned())
                    .unwrap_or_else(|| f.column.map(|c| c.to_string()).unwrap_or_default());
                MappingInput {
                    field: f.field.clone(),
                    column: chosen.parse().ok(),
                }
            })
            .collect();
        let convention = self
            .vals
            .with_untracked(|m| m.get("ob-map-convention").cloned())
            .unwrap_or_else(|| preview.numeric_convention.clone());
        self.import_step(
            ImportStep::SetMapping {
                import_id: preview.id.clone(),
                mapping,
                numeric_convention: convention,
            },
            true,
        );
    }

    pub fn exclude_lines(self, import_id: String, lines: Vec<u32>, excluded: bool) {
        self.import_step(
            ImportStep::Exclude {
                import_id,
                lines,
                excluded,
            },
            true,
        );
    }

    /// Exclui de uma vez todas as linhas rejeitadas mostradas na prévia.
    pub fn exclude_rejected(self, preview: &ImportPreview) {
        let lines: Vec<u32> = preview
            .lines
            .iter()
            .filter(|l| l.action == "rejected")
            .map(|l| l.line)
            .collect();
        if lines.is_empty() {
            return;
        }
        self.exclude_lines(preview.id.clone(), lines, true);
    }

    pub fn confirm_import(self, preview: &ImportPreview) {
        if preview.version != self.revision().map(|r| r.version).unwrap_or_default() {
            self.load(false);
            return;
        }
        self.import_step(
            ImportStep::Confirm {
                import_id: preview.id.clone(),
                preview_hash: preview.preview_hash.clone(),
            },
            true,
        );
    }

    pub fn discard_import(self, import_id: String) {
        self.import_step(ImportStep::Discard { import_id }, false);
    }
}

/// Campo do mapeamento para o identificador do controle na tela.
pub(super) fn mapping_id(field: &str) -> &'static str {
    match field {
        "item" => "ob-map-item",
        "level" => "ob-map-level",
        "code" => "ob-map-code",
        "description" => "ob-map-description",
        "unit" => "ob-map-unit",
        "quantity" => "ob-map-quantity",
        "unit_price" => "ob-map-unit_price",
        "total" => "ob-map-total",
        "service_group" => "ob-map-service_group",
        "origin" => "ob-map-origin",
        _ => "ob-map-id",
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
