//! Cronograma do projeto: previsão corrente, linha de base e realizado.
use crate::reliability::ReliabilityScope;
use canteiro_domain::{CivilDate, EntityId, project_schedule::*};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum PlanChange {
    /// Início, corte e calendário, com as tarefas mantidas.
    Settings {
        starts_on: CivilDate,
        status_on: CivilDate,
        calendar: WorkCalendar,
        /// Primeira tarefa, exigida só na criação do cronograma.
        first: Option<Task>,
    },
    /// Inclui ou substitui uma tarefa. Mudar o código corrige as dependências.
    SaveTask {
        replaces: Option<String>,
        task: Task,
    },
    RemoveTask {
        code: String,
    },
    /// Fixa a versão atual como linha de base.
    Approve,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanCommand {
    pub context: ReliabilityScope,
    pub project: EntityId,
    pub expected_version: i64,
    pub operation_key: String,
    pub reason: String,
    pub change: PlanChange,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct PlanReceipt {
    pub version: i64,
    pub repeated: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Baseline {
    pub sequence: i64,
    pub schedule_version: i64,
    pub approved_by: String,
    pub recorded_at: String,
    pub reason: String,
    pub plan: SchedulePlan,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PlanStep {
    pub version: i64,
    pub ends_on: CivilDate,
    pub author: String,
    pub reason: String,
    pub recorded_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PlanDetail {
    pub project: EntityId,
    pub label: String,
    pub today: CivilDate,
    pub version: i64,
    pub input: Option<ScheduleInput>,
    pub plan: Option<SchedulePlan>,
    pub baselines: Vec<Baseline>,
    pub history: Vec<PlanStep>,
    pub may_edit: bool,
    pub may_approve: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PlanPage {
    pub context: Option<ReliabilityScope>,
    pub csrf: String,
    pub organization: String,
    pub projects: Vec<(EntityId, String)>,
    pub detail: Option<PlanDetail>,
}
