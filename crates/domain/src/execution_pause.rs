//! PA-01 e PA-02: uma ordem suspende atos ordinários, mas não encerra o contrato.
//! O prazo do instrumento, a projeção e o ajuste efetivamente aplicado são fatos distintos.
use crate::{
    ActorId, CivilDate, EntityId,
    calendar::{CalendarError, days_between, execution_end},
    decimal::Percent,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct PauseEvidence {
    pub document: EntityId,
    pub version: i64,
    pub sha256: String,
    pub label: String,
    pub captured_on: Option<CivilDate>,
    pub diary: Option<EntityId>,
    pub diary_version: Option<i64>,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct PauseOrder {
    pub on: CivilDate,
    pub estimated_restart: Option<CivilDate>,
    pub reason: String,
    pub physical_percent: Percent,
    pub responsible: ActorId,
    pub authorized_by: ActorId,
    pub instrument: PauseEvidence,
    pub communication: PauseEvidence,
    pub photos: Vec<PauseEvidence>,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct ResumeOrder {
    pub on: CivilDate,
    pub reason: String,
    pub responsible: ActorId,
    pub authorized_by: ActorId,
    pub instrument: PauseEvidence,
    pub communication: PauseEvidence,
    pub photos: Vec<PauseEvidence>,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AdjustedSchedule {
    ContractVersion { version: i64 },
    WorkInstrument { document: PauseEvidence },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct AdjustmentMemory {
    pub original_end: CivilDate,
    pub before: CivilDate,
    pub after: CivilDate,
    pub valid_to: CivilDate,
    pub previously_applied_days: u32,
    pub additional_days: u32,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct PauseAdjustment {
    pub memory: AdjustmentMemory,
    pub schedule: AdjustedSchedule,
    pub instrument: PauseEvidence,
    pub reason: String,
    pub proposed_by: ActorId,
    pub approved_by: Option<ActorId>,
    pub approval_reason: Option<String>,
    pub applied_by: Option<ActorId>,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct ExecutionPause {
    pub id: EntityId,
    /// Uma obra vinculada à ordem é uma frente deste contrato. Ausência indica o contrato todo.
    pub work: Option<EntityId>,
    pub pause: PauseOrder,
    pub resume: Option<ResumeOrder>,
    pub adjustment: Option<PauseAdjustment>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct PauseProjection {
    pub original_end: CivilDate,
    pub formal_end: CivilDate,
    pub projected_end: CivilDate,
    pub valid_to: CivilDate,
    pub formally_applied_days: u32,
    pub closed_days: u32,
    pub elapsed_open_days: u32,
    pub paused_on_reference: bool,
    pub within_validity: bool,
}

#[derive(Debug, PartialEq, thiserror::Error)]
pub enum PauseError {
    #[error("A data da paralisação precisa estar dentro do período autorizado da execução.")]
    OutsideExecution,
    #[error("Informe o percentual físico entre 0 e 100.")]
    PhysicalPercent,
    #[error("Confira as datas. O reinício ou a estimativa não pode anteceder a paralisação.")]
    Dates,
    #[error("A paralisação coincide com outra ordem que afeta a mesma frente ou o contrato.")]
    Overlap,
    #[error("A paralisação já tem ordem de reinício. Consulte a versão registrada.")]
    AlreadyResumed,
    #[error("Registre a ordem de reinício e confirme o intervalo encerrado antes do ajuste.")]
    NotResumed,
    #[error(
        "A projeção ultrapassa a vigência do contrato. Registre um aditivo de vigência antes de autorizar esse prazo."
    )]
    BeyondValidity,
    #[error("Sem dias de paralisação, não há prazo adicional para aplicar.")]
    NoDays,
    #[error("Este ajuste já foi aplicado. Nenhum dia será acrescentado novamente.")]
    AlreadyApplied,
    #[error("O prazo de referência mudou. Prepare o ajuste novamente e confira a nova memória.")]
    AdjustmentChanged,
    #[error("A aprovação do ajuste deve ser dada por outra pessoa autorizada.")]
    RequiresIndependentApproval,
    #[error("Ainda falta uma aprovação válida para aplicar o ajuste.")]
    ApprovalRequired,
    #[error(transparent)]
    Calendar(#[from] CalendarError),
}

impl ExecutionPause {
    pub fn restart_on(&self) -> Option<CivilDate> {
        self.resume.as_ref().map(|r| r.on)
    }

    pub fn applies_to(&self, work: Option<EntityId>) -> bool {
        self.work.is_none() || self.work == work
    }

    pub fn contains(&self, day: CivilDate) -> bool {
        self.intersects(day, day)
    }

    /// A janela de consulta é inclusiva. A pausa não inclui o próprio dia de reinício.
    pub fn intersects(&self, from: CivilDate, to: CivilDate) -> bool {
        from <= to
            && self.pause.on <= to
            && self
                .restart_on()
                .is_none_or(|r| self.pause.on < r && r > from)
    }

    pub fn overlaps(&self, other: &Self) -> bool {
        if self.work.is_some() && other.work.is_some() && self.work != other.work {
            return false;
        }
        let l = self.restart_on();
        let r = other.restart_on();
        l.is_none_or(|date| date > self.pause.on && date > other.pause.on)
            && r.is_none_or(|date| date > other.pause.on && date > self.pause.on)
    }

    pub fn check_new(
        &self,
        execution_start: CivilDate,
        execution_end: CivilDate,
        valid_to: CivilDate,
        previous: &[Self],
    ) -> Result<(), PauseError> {
        if self.pause.physical_percent.value() > "100".parse().expect("constant") {
            return Err(PauseError::PhysicalPercent);
        }
        if self.pause.on < execution_start
            || self.pause.on > execution_end
            || self.pause.on > valid_to
        {
            return Err(PauseError::OutsideExecution);
        }
        if self
            .pause
            .estimated_restart
            .is_some_and(|day| day < self.pause.on)
        {
            return Err(PauseError::Dates);
        }
        if previous.iter().any(|p| self.overlaps(p)) {
            return Err(PauseError::Overlap);
        }
        Ok(())
    }

    pub fn with_resume(&self, order: ResumeOrder) -> Result<Self, PauseError> {
        if self.resume.is_some() {
            return Err(PauseError::AlreadyResumed);
        }
        if order.on < self.pause.on {
            return Err(PauseError::Dates);
        }
        let mut candidate = self.clone();
        candidate.resume = Some(order);
        Ok(candidate)
    }

    pub fn adjustment_memory(
        &self,
        original_end: CivilDate,
        valid_to: CivilDate,
        formally_applied_days: u32,
        today: CivilDate,
    ) -> Result<AdjustmentMemory, PauseError> {
        if self
            .adjustment
            .as_ref()
            .is_some_and(|a| a.applied_by.is_some())
        {
            return Err(PauseError::AlreadyApplied);
        }
        let restart = self
            .restart_on()
            .filter(|on| *on <= today)
            .ok_or(PauseError::NotResumed)?;
        let additional_days = days_between(self.pause.on, restart)?;
        if additional_days == 0 {
            return Err(PauseError::NoDays);
        }
        let before = execution_end(original_end, formally_applied_days)?;
        let after = execution_end(before, additional_days)?;
        if after > valid_to {
            return Err(PauseError::BeyondValidity);
        }
        Ok(AdjustmentMemory {
            original_end,
            before,
            after,
            valid_to,
            previously_applied_days: formally_applied_days,
            additional_days,
        })
    }
}

/// Somar dias somente na frente selecionada, mais ordens globais aplicáveis.
/// Uma projeção do contrato inteiro não incorpora paralisações de frentes.
pub fn project_pauses(
    entries: &[ExecutionPause],
    work: Option<EntityId>,
    original_end: CivilDate,
    valid_to: CivilDate,
    as_of: CivilDate,
) -> Result<PauseProjection, PauseError> {
    let mut formally_applied_days = 0_u32;
    let mut closed_days = 0_u32;
    let mut elapsed_open_days = 0_u32;
    let mut paused_on_reference = false;
    for entry in entries.iter().filter(|e| e.applies_to(work)) {
        paused_on_reference |= entry.contains(as_of);
        let start = entry.pause.on;
        let add = |x: &mut u32, n| -> Result<(), CalendarError> {
            *x = x.checked_add(n).ok_or(CalendarError::DateRange)?;
            Ok(())
        };
        if let Some(restart) = entry.restart_on() {
            let days = days_between(start, restart)?;
            add(&mut closed_days, days)?;
            if entry
                .adjustment
                .as_ref()
                .is_some_and(|a| a.applied_by.is_some())
            {
                add(&mut formally_applied_days, days)?;
            }
        } else if as_of > start {
            add(&mut elapsed_open_days, days_between(start, as_of)?)?;
        }
    }
    let formal_end = execution_end(original_end, formally_applied_days)?;
    let projected_end = execution_end(
        original_end,
        closed_days
            .checked_add(elapsed_open_days)
            .ok_or(CalendarError::DateRange)?,
    )?;
    Ok(PauseProjection {
        original_end,
        formal_end,
        projected_end,
        valid_to,
        formally_applied_days,
        closed_days,
        elapsed_open_days,
        paused_on_reference,
        within_validity: projected_end <= valid_to,
    })
}

#[cfg(test)]
mod tests;
