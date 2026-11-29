//! Caderno gerado da posição financeira definitiva. O estado retrata o corte da solicitação.
use crate::{measurement_review::ReviewTarget, reliability::ReliabilityScope};
use canteiro_domain::{CivilDate, EntityId, EntityVersion, decimal::Money};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BookRevision {
    pub target: ReviewTarget,
    pub version: EntityVersion,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BookRequest {
    pub context: ReliabilityScope,
    pub revision: BookRevision,
    pub retry_of: Option<EntityId>,
    pub operation_key: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BookPayment {
    Released,
    Pending,
    AwaitingFinalReceipt,
}

impl BookPayment {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Released => {
                "Parcela liberada para solicitação. O caderno não comprova pagamento."
            }
            Self::Pending => "Sem parcela liberada até o corte.",
            Self::AwaitingFinalReceipt => {
                "Aguardando recebimento final. Nenhuma parcela foi liberada."
            }
        }
    }

    pub const fn key(self) -> &'static str {
        match self {
            Self::Released => "released",
            Self::Pending => "pending",
            Self::AwaitingFinalReceipt => "awaiting_final_receipt",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BookStage {
    Queued,
    Processing,
    Ready,
    Failed,
}

impl BookStage {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Queued => "Aguardando geração",
            Self::Processing => "Gerando os dois arquivos",
            Self::Ready => "PDF e planilha disponíveis",
            Self::Failed => "Geração interrompida",
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct BookStatus {
    pub id: EntityId,
    pub requested_at: String,
    pub attempt: i16,
    pub stage: BookStage,
    pub reason: Option<String>,
    pub payment: BookPayment,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct BookPreview {
    pub work_label: String,
    pub contract_label: String,
    pub sequence: i64,
    pub starts_on: CivilDate,
    pub ends_on: CivilDate,
    pub purpose: String,
    pub base: Money,
    pub adjustment: Money,
    pub period: Money,
    pub accumulated: Money,
    pub remaining: Money,
    pub payment: BookPayment,
    pub group_count: usize,
    pub line_count: usize,
    pub photo_count: usize,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct BookPage {
    pub context: Option<ReliabilityScope>,
    pub csrf: String,
    pub organization: String,
    pub revision: Option<BookRevision>,
    pub preview: Option<BookPreview>,
    pub jobs: Vec<BookStatus>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BookFormat {
    Pdf,
    Xlsx,
}

impl BookFormat {
    pub const fn key(self) -> &'static str {
        match self {
            Self::Pdf => "pdf",
            Self::Xlsx => "xlsx",
        }
    }

    pub const fn content_type(self) -> &'static str {
        match self {
            Self::Pdf => "application/pdf",
            Self::Xlsx => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        }
    }
}
