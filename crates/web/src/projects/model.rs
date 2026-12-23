//! Estado da página de projetos. Campos ficam só na memória desta aba e são mantidos
//! quando o servidor recusa, para a pessoa corrigir e enviar de novo. O escopo é conferido
//! com o mesmo código do servidor antes do envio; o servidor confere de novo.
use crate::prototype::encode_query as encode;
use canteiro_contracts::projects::*;
use canteiro_domain::projects::{
    self as rules, ClosureKind, DeliverableInput, Discipline, MilestoneInput, ProjectStatus,
    ScopeInput, StakeholderRole,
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

type Done = Box<dyn FnOnce(Projects, &ProjectResponse)>;

pub(super) const PROJECT_FIELDS: [&str; 9] = [
    "pj-name",
    "pj-code",
    "pj-discipline",
    "pj-discipline-label",
    "pj-objective",
    "pj-work",
    "pj-enterprise",
    "pj-reference",
    "pj-responsible",
];
const STAKEHOLDER_FIELDS: [&str; 5] = [
    "pj-sh-name",
    "pj-sh-role",
    "pj-sh-role-label",
    "pj-sh-party",
    "pj-sh-contact",
];

#[derive(Clone, Copy)]
pub(super) struct Projects {
    pub state: RwSignal<Option<ProjectState>>,
    pub csrf: RwSignal<String>,
    pub ready: RwSignal<bool>,
    pub busy: RwSignal<bool>,
    pub error: RwSignal<Option<Failure>>,
    pub message: RwSignal<String>,
    pub tab: RwSignal<&'static str>,
    pub vals: RwSignal<BTreeMap<&'static str, String>>,
    pub open: RwSignal<Option<String>>,
    /// Revisão anterior consultada, somente leitura.
    pub viewing: RwSignal<Option<i64>>,
    /// Cadastro aberto para o projeto e versão indicados (vazio: criação).
    pub editing: RwSignal<Option<(String, i64)>>,
    /// Escopo em edição e a versão do rascunho de onde partiu (0: novo rascunho).
    pub scope: RwSignal<Option<(ScopeInput, i64)>>,
    /// Muda só quando linhas entram ou saem do editor do escopo. Digitar num campo não
    /// redesenha as linhas, para o foco e o cursor ficarem onde a pessoa está.
    pub rows: RwSignal<u32>,
    /// Critérios conferidos por entrega, na decisão de aceite.
    pub checks: RwSignal<BTreeMap<String, Vec<bool>>>,
    pub notes: RwSignal<BTreeMap<String, String>>,
    pub stakeholder: RwSignal<Option<(String, i64)>>,
    owner: RwSignal<Option<(String, String)>>,
    /// Destino do foco quando a próxima consulta chegar (o detalhe só existe depois dela).
    focus_after: StoredValue<Option<&'static str>>,
    key: StoredValue<Option<(String, String)>>,
    active: StoredValue<Arc<AtomicBool>>,
}

impl Projects {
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
            tab: RwSignal::new("list"),
            vals: RwSignal::new(BTreeMap::new()),
            open: RwSignal::new(None),
            viewing: RwSignal::new(None),
            editing: RwSignal::new(None),
            scope: RwSignal::new(None),
            rows: RwSignal::new(0),
            checks: RwSignal::new(BTreeMap::new()),
            notes: RwSignal::new(BTreeMap::new()),
            stakeholder: RwSignal::new(None),
            owner: RwSignal::new(None),
            focus_after: StoredValue::new(None),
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
    fn clear(self, ids: &[&'static str]) {
        self.vals.update(|m| {
            for id in ids {
                m.remove(id);
            }
        });
    }

    pub fn abilities(self) -> ProjectAbilities {
        self.state
            .with(|s| s.as_ref().map(|s| s.abilities.clone()))
            .unwrap_or_default()
    }
    pub fn detail(self) -> Option<ProjectDetail> {
        self.state
            .with(|s| s.as_ref().and_then(|s| s.detail.clone()))
    }
    pub fn can(self) -> ProjectAbilities {
        self.detail().map(|d| d.abilities).unwrap_or_default()
    }

    /// Há algo digitado que se perderia ao sair da página.
    #[cfg_attr(not(feature = "hydrate"), allow(dead_code))]
    pub fn dirty(self) -> bool {
        self.editing.get_untracked().is_some()
            || self.scope.get_untracked().is_some()
            || self.vals.with_untracked(|m| {
                m.iter()
                    .any(|(id, v)| !v.trim().is_empty() && !id.starts_with("pj-filter"))
            })
    }

    fn accept(self, response: ProjectResponse) {
        let state = response.state;
        let owner = state
            .organization
            .as_ref()
            .map(|o| (state.current_user_email.clone(), o.id.clone()));
        if self.owner.get_untracked().is_some() && self.owner.get_untracked() != owner {
            self.vals.set(BTreeMap::new());
            self.editing.set(None);
            self.scope.set(None);
            self.checks.set(BTreeMap::new());
            self.notes.set(BTreeMap::new());
            self.key.set_value(None);
        }
        self.owner.set(owner);
        let opened = state.detail.as_ref().map(|d| d.row.id.clone());
        if self
            .editing
            .get_untracked()
            .is_some_and(|(id, _)| !id.is_empty() && Some(&id) != opened.as_ref())
        {
            self.editing.set(None);
        }
        let before = self.state.with_untracked(|s| {
            s.as_ref()
                .and_then(|s| s.detail.as_ref().map(|d| d.row.id.clone()))
        });
        if before != opened {
            self.scope.set(None);
            self.stakeholder.set(None);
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
        if error.code == "project_unavailable" {
            self.open.set(None);
            self.viewing.set(None);
        }
        // Recarrega o que mudou; o texto digitado e o escopo em edição ficam na tela.
        let reload = matches!(
            error.code.as_str(),
            "context_changed" | "csrf_invalid" | "version_conflict" | "project_unavailable"
        );
        self.message.set(String::new());
        self.error.set(Some(error));
        later(|| super::focus("pj-feedback"));
        if reload {
            self.load(false);
        }
    }

    fn query(self) -> String {
        let mut out = String::new();
        let pairs = [
            ("busca", self.take("pj-filter-text")),
            ("situacao", self.take("pj-filter-status")),
            ("disciplina", self.take("pj-filter-discipline")),
            ("projeto", self.open.get_untracked().unwrap_or_default()),
            (
                "revisao",
                self.viewing
                    .get_untracked()
                    .map(|v| v.to_string())
                    .unwrap_or_default(),
            ),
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
        let path = format!("/api/projetos/contexto{}", self.query());
        self.busy.set(true);
        leptos::task::spawn_local(async move {
            let result = request::<ProjectResponse>(&path, None, None, None).await;
            if !active.load(Ordering::Acquire) {
                return;
            }
            self.busy.set(false);
            let target = self.focus_after.get_value();
            self.focus_after.set_value(None);
            match result {
                Ok(response) => {
                    self.accept(response);
                    if let Some(target) = target {
                        later(move || super::focus(target));
                    }
                    if announce {
                        self.error.set(None);
                        self.message
                            .set("Projetos atualizados. Nenhuma operação foi reenviada.".into());
                    }
                }
                Err(error) if error.code == "network_unavailable" && !announce => {
                    self.ready.set(false);
                }
                Err(error) => self.failed(error),
            }
        });
    }

    pub fn open_project(self, id: String) {
        self.open.set(Some(id));
        self.viewing.set(None);
        self.editing.set(None);
        self.tab.set("detail");
        self.focus_after.set_value(Some("pj-detail-title"));
        self.load(false);
    }

    pub fn view_revision(self, number: Option<i64>) {
        self.viewing.set(number);
        self.focus_after.set_value(Some(if number.is_some() {
            "pj-viewed-title"
        } else {
            "pj-detail-title"
        }));
        self.load(false);
    }

    fn context(self) -> Option<ProjectContext> {
        self.state.with_untracked(|s| {
            let s = s.as_ref()?;
            Some(ProjectContext {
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
    fn key_for(self, command: &ProjectCommand) -> Option<String> {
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

    fn send(self, command: ProjectCommand, done: Done) {
        if self.busy.get_untracked() {
            return;
        }
        let key = self.key_for(&command);
        self.busy.set(true);
        self.error.set(None);
        let csrf = self.csrf.get_untracked();
        let active = self.active.get_value();
        let path = format!("/api/projetos/comando{}", self.query());
        leptos::task::spawn_local(async move {
            let body = serde_json::to_string(&command).ok();
            let result = request::<ProjectResponse>(&path, body, Some(&csrf), key.as_deref()).await;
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
                        later(|| super::focus("pj-feedback"));
                    }
                }
                Err(error) => self.failed(error),
            }
        });
    }

    fn with_project(self) -> Option<(ProjectContext, ProjectDetail)> {
        Some((self.context()?, self.detail()?))
    }

    fn project_input(self) -> ProjectInput {
        ProjectInput {
            code: self.take("pj-code"),
            discipline: Discipline::parse(&self.take("pj-discipline")),
            discipline_label: self.take("pj-discipline-label"),
            objective: self.take("pj-objective"),
            work_id: self.take("pj-work"),
            enterprise_id: self.take("pj-enterprise"),
            external_reference: self.take("pj-reference"),
            responsible: self.take("pj-responsible"),
        }
    }

    /// Abre o cadastro com os valores gravados, ou vazio para criar.
    pub fn edit_project(self, detail: Option<&ProjectDetail>) {
        self.clear(&PROJECT_FIELDS);
        match detail {
            Some(d) => {
                let i = &d.input;
                for (id, value) in [
                    ("pj-code", i.code.clone()),
                    (
                        "pj-discipline",
                        i.discipline
                            .map(|v| v.as_str().to_owned())
                            .unwrap_or_default(),
                    ),
                    ("pj-discipline-label", i.discipline_label.clone()),
                    ("pj-objective", i.objective.clone()),
                    ("pj-work", i.work_id.clone()),
                    ("pj-enterprise", i.enterprise_id.clone()),
                    ("pj-reference", i.external_reference.clone()),
                    ("pj-responsible", i.responsible.clone()),
                ] {
                    self.set(id, value);
                }
                self.editing.set(Some((d.row.id.clone(), d.version)));
                later(|| super::focus("pj-editor-title"));
            }
            None => self.editing.set(Some((String::new(), 0))),
        }
    }

    pub fn save_project(self) {
        let Some((id, version)) = self.editing.get_untracked() else {
            return;
        };
        let creating = id.is_empty();
        if creating && self.take("pj-name").trim().chars().count() < 2 {
            return self.local_error(
                "Informe o nome do projeto com 2 a 160 caracteres.",
                "pj-name",
            );
        }
        if rules::code(&self.take("pj-code")).is_err() {
            return self.local_error(
                "Use no código de 1 a 30 letras sem acento, números, ponto, hífen ou sublinhado, começando por letra ou número.",
                "pj-code",
            );
        }
        if self.take("pj-discipline").is_empty() {
            return self.local_error("Escolha a disciplina do projeto.", "pj-discipline");
        }
        if self.take("pj-objective").trim().chars().count() < 2 {
            return self.local_error(
                "Descreva o objetivo do projeto com ao menos 2 caracteres.",
                "pj-objective",
            );
        }
        let Some(context) = self.context() else {
            return;
        };
        let command = if creating {
            ProjectCommand::CreateProject {
                context,
                name: self.take("pj-name"),
                project: self.project_input(),
            }
        } else {
            ProjectCommand::UpdateProject {
                context,
                project_id: id,
                expected_version: version,
                project: self.project_input(),
            }
        };
        self.send(
            command,
            Box::new(|p, r| {
                p.clear(&PROJECT_FIELDS);
                p.editing.set(None);
                p.tab.set("detail");
                if r.state.detail.is_none()
                    && let Some(id) = r.subject.clone()
                {
                    later(move || p.open_project(id));
                } else {
                    later(|| super::focus("pj-detail-title"));
                }
            }),
        );
    }

    /// Abre o editor do escopo a partir do rascunho aberto ou da revisão vigente.
    pub fn edit_scope(self) {
        let Some(d) = self.detail() else {
            return;
        };
        let start = match (&d.draft, &d.current) {
            (Some(draft), _) => (draft.scope.clone(), draft.version),
            (None, Some(current)) => {
                let mut scope = current.scope.clone();
                scope.change_reason.clear();
                (scope, 0)
            }
            (None, None) => (ScopeInput::default(), 0),
        };
        self.scope.set(Some(start));
        self.rows.update(|n| *n += 1);
        later(|| super::focus("pj-scope-text"));
    }

    pub fn update_scope(self, change: impl FnOnce(&mut ScopeInput)) {
        self.scope.update(|s| {
            if let Some((scope, _)) = s {
                change(scope);
            }
        });
    }

    /// Inclui ou retira linhas e redesenha a lista.
    pub fn reshape(self, change: impl FnOnce(&mut ScopeInput)) {
        self.update_scope(change);
        self.rows.update(|n| *n += 1);
    }

    pub fn add_deliverable(self) {
        self.reshape(|s| {
            let n = s.deliverables.len() + 1;
            s.deliverables.push(DeliverableInput {
                code: format!("E-{n:02}"),
                ..DeliverableInput::default()
            });
        });
    }
    pub fn add_milestone(self) {
        self.reshape(|s| {
            let n = s.milestones.len() + 1;
            s.milestones.push(MilestoneInput {
                code: format!("M-{n:02}"),
                ..MilestoneInput::default()
            });
        });
    }

    /// Mensagem de conferência local: erro de formato ou o que falta para aprovar.
    pub fn scope_check(self) -> Result<String, String> {
        let Some((scope, _)) = self.scope.get() else {
            return Ok(String::new());
        };
        let parsed = rules::parse_scope(&scope).map_err(|e| e.to_string())?;
        let ready = parsed.deliverables.iter().filter(|d| d.ready()).count();
        Ok(format!(
            "{ready} de {} entregas com responsável e critério de aceite.",
            parsed.deliverables.len()
        ))
    }

    pub fn save_scope(self) {
        let Some((scope, version)) = self.scope.get_untracked() else {
            return;
        };
        if let Err(e) = rules::parse_scope(&scope) {
            return self.local_error(&e.to_string(), "pj-scope-check");
        }
        let Some((context, d)) = self.with_project() else {
            return;
        };
        self.send(
            ProjectCommand::SaveScopeDraft {
                context,
                project_id: d.row.id,
                draft_version: version,
                scope,
            },
            Box::new(|p, _| {
                p.scope.set(None);
                later(|| super::focus("pj-draft-title"));
            }),
        );
    }

    pub fn discard_draft(self) {
        let Some((context, d)) = self.with_project() else {
            return;
        };
        let Some(draft) = d.draft else { return };
        if self.take("pj-discard-reason").trim().chars().count() < 3 {
            return self.local_error(
                "Informe o motivo do descarte com 3 a 500 caracteres.",
                "pj-discard-reason",
            );
        }
        self.send(
            ProjectCommand::DiscardScopeDraft {
                context,
                project_id: d.row.id,
                revision: draft.number,
                draft_version: draft.version,
                reason: self.take("pj-discard-reason"),
            },
            Box::new(|p, _| {
                p.clear(&["pj-discard-reason"]);
                p.scope.set(None);
            }),
        );
    }

    pub fn approve(self) {
        let Some((context, d)) = self.with_project() else {
            return;
        };
        let Some(draft) = d.draft else { return };
        self.send(
            ProjectCommand::ApproveScope {
                context,
                project_id: d.row.id,
                revision: draft.number,
                draft_version: draft.version,
            },
            Box::new(|p, _| {
                p.scope.set(None);
                later(|| super::focus("pj-current-title"));
            }),
        );
    }

    pub fn start_execution(self) {
        let Some((context, d)) = self.with_project() else {
            return;
        };
        self.send(
            ProjectCommand::StartExecution {
                context,
                project_id: d.row.id,
                expected_version: d.version,
            },
            Box::new(|_, _| {}),
        );
    }

    pub fn close(self) {
        let Some((context, d)) = self.with_project() else {
            return;
        };
        let Some(kind) = ClosureKind::parse(&self.take("pj-close-kind")) else {
            return self.local_error("Escolha como o projeto termina.", "pj-close-kind");
        };
        if self.take("pj-close-reason").trim().chars().count() < 5 {
            return self.local_error(
                "Informe o motivo do encerramento com 5 a 500 caracteres.",
                "pj-close-reason",
            );
        }
        self.send(
            ProjectCommand::CloseProject {
                context,
                project_id: d.row.id,
                expected_version: d.version,
                kind,
                reason: self.take("pj-close-reason"),
            },
            Box::new(|p, _| p.clear(&["pj-close-kind", "pj-close-reason"])),
        );
    }

    pub fn progress(self, deliverable: &DeliverableView, to: Progress) {
        let Some((context, d)) = self.with_project() else {
            return;
        };
        self.send(
            ProjectCommand::SetDeliverableProgress {
                context,
                project_id: d.row.id,
                deliverable_id: deliverable.id.clone(),
                expected_version: deliverable.version,
                to,
            },
            Box::new(|_, _| {}),
        );
    }

    pub fn decide(self, deliverable: &DeliverableView, accept: bool) {
        let Some((context, d)) = self.with_project() else {
            return;
        };
        let Some(current) = d.current else { return };
        let checks = self.checks.with_untracked(|c| {
            c.get(&deliverable.id)
                .cloned()
                .unwrap_or_else(|| vec![false; deliverable.criteria.len()])
        });
        if accept && checks.iter().any(|c| !c) {
            return self.local_error(
                "Confirme cada critério de aceite como atendido antes de aceitar. Se algum não foi atendido, devolva a entrega com o motivo.",
                "pj-feedback",
            );
        }
        let note = self
            .notes
            .with_untracked(|n| n.get(&deliverable.id).cloned().unwrap_or_default());
        if !accept && note.trim().chars().count() < 5 {
            return self.local_error(
                "Explique o motivo da devolução com ao menos 5 caracteres.",
                "pj-feedback",
            );
        }
        let id = deliverable.id.clone();
        self.send(
            ProjectCommand::DecideDeliverable {
                context,
                project_id: d.row.id,
                deliverable_id: deliverable.id.clone(),
                expected_version: deliverable.version,
                revision: current.number,
                accept,
                criteria_checks: checks,
                note,
            },
            Box::new(move |p, _| {
                p.checks.update(|c| {
                    c.remove(&id);
                });
                p.notes.update(|n| {
                    n.remove(&id);
                });
            }),
        );
    }

    pub fn edit_stakeholder(self, s: Option<&StakeholderView>) {
        self.clear(&STAKEHOLDER_FIELDS);
        match s {
            Some(s) => {
                for (id, value) in [
                    ("pj-sh-name", s.input.name.clone()),
                    (
                        "pj-sh-role",
                        s.input
                            .role
                            .map(|r| r.as_str().to_owned())
                            .unwrap_or_default(),
                    ),
                    ("pj-sh-role-label", s.input.role_label.clone()),
                    ("pj-sh-party", s.input.party_id.clone()),
                    ("pj-sh-contact", s.input.contact.clone()),
                ] {
                    self.set(id, value);
                }
                self.stakeholder.set(Some((s.id.clone(), s.version)));
            }
            None => self.stakeholder.set(Some((String::new(), 0))),
        }
        later(|| super::focus("pj-sh-name"));
    }

    pub fn save_stakeholder(self) {
        let Some((context, d)) = self.with_project() else {
            return;
        };
        let Some((id, version)) = self.stakeholder.get_untracked() else {
            return;
        };
        if self.take("pj-sh-name").trim().chars().count() < 2 {
            return self.local_error("Informe o nome com 2 a 160 caracteres.", "pj-sh-name");
        }
        if self.take("pj-sh-role").is_empty() {
            return self.local_error("Escolha o papel da parte interessada.", "pj-sh-role");
        }
        self.send(
            ProjectCommand::SaveStakeholder {
                context,
                project_id: d.row.id,
                stakeholder_id: id,
                expected_version: version,
                stakeholder: StakeholderInput {
                    name: self.take("pj-sh-name"),
                    role: StakeholderRole::parse(&self.take("pj-sh-role")),
                    role_label: self.take("pj-sh-role-label"),
                    party_id: self.take("pj-sh-party"),
                    contact: self.take("pj-sh-contact"),
                },
            },
            Box::new(|p, _| {
                p.clear(&STAKEHOLDER_FIELDS);
                p.stakeholder.set(None);
            }),
        );
    }

    pub fn remove_stakeholder(self, s: &StakeholderView) {
        let Some((context, d)) = self.with_project() else {
            return;
        };
        self.send(
            ProjectCommand::DeactivateStakeholder {
                context,
                project_id: d.row.id,
                stakeholder_id: s.id.clone(),
                expected_version: s.version,
            },
            Box::new(|_, _| {}),
        );
    }

    pub fn record_decision(self) {
        let Some((context, d)) = self.with_project() else {
            return;
        };
        if self.take("pj-decision-summary").trim().chars().count() < 5 {
            return self.local_error(
                "Descreva a decisão com ao menos 5 caracteres.",
                "pj-decision-summary",
            );
        }
        if self.take("pj-decision-date").is_empty() {
            return self.local_error("Informe a data da decisão.", "pj-decision-date");
        }
        self.send(
            ProjectCommand::RecordDecision {
                context,
                project_id: d.row.id,
                summary: self.take("pj-decision-summary"),
                decided_on: self.take("pj-decision-date"),
            },
            Box::new(|p, _| p.clear(&["pj-decision-summary", "pj-decision-date"])),
        );
    }

    pub fn is_open(self) -> bool {
        self.detail()
            .is_some_and(|d| d.row.status != ProjectStatus::Closed)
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
