//! MF-01, MF-02, RC-01 a RC-03, MED15 a MED19 e OP27. Aceite técnico, saldo de
//! escopo e saldo financeiro são informações independentes.
use crate::{
    CivilDate, EntityId, EntityVersion,
    decimal::{ExactDecimal, Money},
    measurement_review::{EvidenceDocument, VerifiedDocument, valid_text},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum ReceptionError {
    #[error(
        "A obra precisa da medição final definitiva ou do encerramento técnico antes do recebimento."
    )]
    NotCompleted,
    #[error("A data do termo não pode anteceder a conclusão registrada nem estar no futuro.")]
    ProvisionalDate,
    #[error("Confirme que o PDF anexado é o termo assinado por todos os representantes.")]
    Unsigned,
    #[error("Informe de dois a doze representantes, com nome e função.")]
    Representatives,
    #[error(
        "O recebimento definitivo exige o provisório vigente e data igual ou posterior à do termo provisório."
    )]
    DefinitiveDate,
    #[error(
        "Anexe cada documento de entrega ou registre o fundamento e quem decidiu que ele não se aplica."
    )]
    Documents,
    #[error("Informe descrição, responsável e prazos válidos para as pendências e garantias.")]
    Obligations,
    #[error(
        "O recebimento definitivo registrado em {0} depende deste termo provisório. Ele não pode ser cancelado."
    )]
    ProvisionalInUse(CivilDate),
}

/// Fato que comprova o fim da execução desta obra.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CompletionReference {
    FinalMeasurement {
        finalization: EntityId,
        measurement: EntityId,
        version: EntityVersion,
    },
    /// Encerramento sem nova cobrança, para obra já medida.
    Technical { closure: EntityId },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Completion {
    pub reference: CompletionReference,
    pub completed_on: CivilDate,
    /// Escopo contratado e não executado, sem forçar 100%.
    pub scope_balance: Money,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Representative {
    pub name: String,
    pub role: String,
}

pub fn validate_representatives(list: &[Representative]) -> Result<(), ReceptionError> {
    let mut names = BTreeSet::new();
    if !(2..=12).contains(&list.len())
        || list.iter().any(|r| {
            !valid_text(&r.name, 2, 160)
                || !valid_text(&r.role, 2, 120)
                || !names.insert(r.name.trim().to_lowercase())
        })
    {
        return Err(ReceptionError::Representatives);
    }
    Ok(())
}

pub fn validate_provisional(
    completion: &Completion,
    on: CivilDate,
    signed: bool,
    representatives: &[Representative],
    today: CivilDate,
) -> Result<(), ReceptionError> {
    if on < completion.completed_on || on > today {
        return Err(ReceptionError::ProvisionalDate);
    }
    if !signed {
        return Err(ReceptionError::Unsigned);
    }
    validate_representatives(representatives)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryDocumentKind {
    AsBuilt,
    OccupancyPermit,
    Licences,
    MaintenanceManual,
    CompletionEvidence,
}

impl DeliveryDocumentKind {
    pub const ALL: [Self; 5] = [
        Self::AsBuilt,
        Self::OccupancyPermit,
        Self::Licences,
        Self::MaintenanceManual,
        Self::CompletionEvidence,
    ];
    pub const fn key(self) -> &'static str {
        match self {
            Self::AsBuilt => "as_built",
            Self::OccupancyPermit => "occupancy_permit",
            Self::Licences => "licences",
            Self::MaintenanceManual => "maintenance_manual",
            Self::CompletionEvidence => "completion_evidence",
        }
    }
    pub const fn label(self) -> &'static str {
        match self {
            Self::AsBuilt => "Projeto conforme executado",
            Self::OccupancyPermit => "Habite-se",
            Self::Licences => "Licenças de operação",
            Self::MaintenanceManual => "Manual de uso e manutenção",
            Self::CompletionEvidence => "Evidências da vistoria de entrega",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
pub enum DeliveryDocumentInput {
    Attached { document: EvidenceDocument },
    NotApplicable { reason: String, decided_by: String },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
pub enum DeliveryDocument {
    Attached { document: VerifiedDocument },
    NotApplicable { reason: String, decided_by: String },
}

pub fn validate_documents(
    list: &[(DeliveryDocumentKind, DeliveryDocumentInput)],
) -> Result<(), ReceptionError> {
    let kinds = list.iter().map(|(k, _)| *k).collect::<BTreeSet<_>>();
    if list.len() != DeliveryDocumentKind::ALL.len()
        || kinds.len() != list.len()
        || list.iter().any(|(_, item)| match item {
            DeliveryDocumentInput::Attached { .. } => false,
            DeliveryDocumentInput::NotApplicable { reason, decided_by } => {
                !valid_text(reason, 5, 500) || !valid_text(decided_by, 2, 160)
            }
        })
    {
        return Err(ReceptionError::Documents);
    }
    Ok(())
}

/// Garantia privada, com fundamento próprio. O produto não presume um prazo
/// universal para todos os componentes (BR37).
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Warranty {
    pub component: String,
    pub responsible: String,
    pub basis: String,
    pub starts_on: CivilDate,
    pub ends_on: CivilDate,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PendingItem {
    pub description: String,
    pub responsible: String,
    pub due_on: CivilDate,
}

pub fn validate_definitive(
    provisional_on: Option<CivilDate>,
    on: CivilDate,
    today: CivilDate,
    signed: bool,
    representatives: &[Representative],
    warranties: &[Warranty],
    pending: &[PendingItem],
) -> Result<(), ReceptionError> {
    let provisional = provisional_on.ok_or(ReceptionError::DefinitiveDate)?;
    if on < provisional || on > today {
        return Err(ReceptionError::DefinitiveDate);
    }
    if !signed {
        return Err(ReceptionError::Unsigned);
    }
    validate_representatives(representatives)?;
    if warranties.len() > 60
        || pending.len() > 60
        || warranties.iter().any(|w| {
            !valid_text(&w.component, 2, 200)
                || !valid_text(&w.responsible, 2, 160)
                || !valid_text(&w.basis, 2, 300)
                || w.starts_on > w.ends_on
        })
        || pending.iter().any(|p| {
            !valid_text(&p.description, 2, 300)
                || !valid_text(&p.responsible, 2, 160)
                || p.due_on < on
        })
    {
        return Err(ReceptionError::Obligations);
    }
    Ok(())
}

/// Encerramento técnico só existe quando não resta valor a medir por conta
/// da conclusão: a parcela a faturar criada por ele é sempre zero (OP27).
pub fn technical_closure(
    already_measured: Money,
    completed_on: CivilDate,
    last_measurement_end: CivilDate,
    today: CivilDate,
    reason: &str,
) -> Result<(), ReceptionError> {
    if already_measured.value() <= ExactDecimal::ZERO || !valid_text(reason, 2, 500) {
        return Err(ReceptionError::NotCompleted);
    }
    if completed_on < last_measurement_end || completed_on > today {
        return Err(ReceptionError::ProvisionalDate);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
