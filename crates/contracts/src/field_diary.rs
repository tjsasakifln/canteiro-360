//! Diário de obra, fotos e registros de campo (issue 28). Nenhum campo aqui concede
//! autorização: o servidor revalida empresa, vínculo na obra, ato, versão e situação.
//! Datas vão como texto AAAA-MM-DD; quantidades como texto inteiro; a coordenada de uma
//! foto nunca vem do cliente: o servidor a lê do próprio arquivo.
use crate::organizations::OrganizationSummary;
use crate::parties::Choice;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct DiaryContext {
    pub organization_id: String,
    pub context_version: i64,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TeamInput {
    pub role: String,
    pub quantity: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ServiceInput {
    pub service_id: String,
    #[serde(default)]
    pub note: String,
}

/// Conteúdo do rascunho como digitado (as fotos têm comandos próprios).
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct DiaryContent {
    #[serde(default)]
    pub weather_morning: String,
    #[serde(default)]
    pub weather_afternoon: String,
    #[serde(default)]
    pub site_condition: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub teams: Vec<TeamInput>,
    #[serde(default)]
    pub services: Vec<ServiceInput>,
    #[serde(default)]
    pub impediments: Vec<String>,
    #[serde(default)]
    pub responsibles: Vec<String>,
}

/// Foto da obra a anexar: documento já enviado (categoria Fotografia, na obra).
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PhotoInput {
    /// Documento já enviado; vazio quando a foto acabou de ser enviada pela tela.
    #[serde(default)]
    pub document_id: String,
    /// Envio aceito da própria pessoa, quando a foto acabou de ser enviada pela tela.
    #[serde(default)]
    pub upload_id: String,
    pub caption: String,
    pub place: String,
    #[serde(default)]
    pub time: String,
    #[serde(default)]
    pub service_id: String,
}

/// Toda mutação leva a versão da folha vista na tela.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "command", rename_all = "snake_case", deny_unknown_fields)]
pub enum DiaryCommand {
    Create {
        context: DiaryContext,
        work_id: String,
        date: String,
    },
    Save {
        context: DiaryContext,
        work_id: String,
        diary_id: String,
        expected_version: i64,
        content: DiaryContent,
    },
    Submit {
        context: DiaryContext,
        work_id: String,
        diary_id: String,
        expected_version: i64,
    },
    Return {
        context: DiaryContext,
        work_id: String,
        diary_id: String,
        expected_version: i64,
        reason: String,
    },
    Confirm {
        context: DiaryContext,
        work_id: String,
        diary_id: String,
        expected_version: i64,
    },
    OpenRevision {
        context: DiaryContext,
        work_id: String,
        diary_id: String,
        expected_version: i64,
        reason: String,
    },
    AttachPhoto {
        context: DiaryContext,
        work_id: String,
        diary_id: String,
        expected_version: i64,
        photo: PhotoInput,
    },
    RemovePhoto {
        context: DiaryContext,
        work_id: String,
        diary_id: String,
        expected_version: i64,
        photo_id: String,
    },
}

impl DiaryCommand {
    pub fn context(&self) -> &DiaryContext {
        match self {
            Self::Create { context, .. }
            | Self::Save { context, .. }
            | Self::Submit { context, .. }
            | Self::Return { context, .. }
            | Self::Confirm { context, .. }
            | Self::OpenRevision { context, .. }
            | Self::AttachPhoto { context, .. }
            | Self::RemovePhoto { context, .. } => context,
        }
    }

    pub fn work_id(&self) -> &str {
        match self {
            Self::Create { work_id, .. }
            | Self::Save { work_id, .. }
            | Self::Submit { work_id, .. }
            | Self::Return { work_id, .. }
            | Self::Confirm { work_id, .. }
            | Self::OpenRevision { work_id, .. }
            | Self::AttachPhoto { work_id, .. }
            | Self::RemovePhoto { work_id, .. } => work_id,
        }
    }

    /// Folha da operação (vazio na criação).
    pub fn diary_id(&self) -> &str {
        match self {
            Self::Create { .. } => "",
            Self::Save { diary_id, .. }
            | Self::Submit { diary_id, .. }
            | Self::Return { diary_id, .. }
            | Self::Confirm { diary_id, .. }
            | Self::OpenRevision { diary_id, .. }
            | Self::AttachPhoto { diary_id, .. }
            | Self::RemovePhoto { diary_id, .. } => diary_id,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct DiaryRow {
    pub id: String,
    pub date: String,
    pub date_label: String,
    pub state_label: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct PhotoView {
    pub id: String,
    pub caption: String,
    pub place: String,
    pub time: String,
    pub service: String,
    /// Origem e valor da coordenada: lida do arquivo, ou sem coordenada.
    pub coordinate: String,
    /// Arquivo e resumo SHA-256 abreviado.
    pub file: String,
}

/// Revisão mostrada (aberta, confirmada escolhida ou como estava num instante).
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct RevisionView {
    pub number: i32,
    pub state: String,
    pub state_label: String,
    /// Motivo da revisão (vazio na primeira) e da última devolução.
    pub reason: String,
    pub return_reason: String,
    pub content: DiaryContent,
    /// Rótulos legíveis do conteúdo, para leitura e impressão.
    pub summary: Vec<String>,
    /// Quem abriu, enviou e confirmou, com data e hora.
    pub trail: Vec<String>,
    pub photos: Vec<PhotoView>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct DiaryDetail {
    pub id: String,
    pub date: String,
    pub date_label: String,
    pub version: i64,
    /// Revisões da folha: valor = número, rótulo = número, situação e data.
    pub revisions: Vec<Choice>,
    pub shown: RevisionView,
    /// A revisão mostrada é a aberta (rascunho ou em revisão).
    pub open: bool,
    /// Atos permitidos agora: save, submit, return, confirm, open_revision, photo.
    pub actions: Vec<String>,
    /// Por que um ato esperado não está disponível, e como resolver.
    pub blockers: Vec<String>,
    /// "Como estava em ...": revisão vigente no instante consultado.
    pub as_of: String,
    /// Relatório disponível (revisão confirmada mostrada).
    pub report: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct WorkDiary {
    pub work_id: String,
    pub work_label: String,
    /// Início autorizado mais antigo da execução (DD/MM/AAAA), vazio sem contrato Em
    /// andamento.
    pub first_start: String,
    pub first_start_iso: String,
    pub can_record: bool,
    pub can_review: bool,
    /// Envia foto nova (Anexar documentos na obra); sem isso, escolhe entre as já enviadas.
    pub can_upload: bool,
    /// Por que não se abre folha nesta obra, e como resolver.
    pub notice: String,
    pub diaries: Vec<DiaryRow>,
    pub detail: Option<DiaryDetail>,
    pub services: Vec<Choice>,
    pub people: Vec<Choice>,
    /// Fotos da obra ainda fora da revisão aberta.
    pub photos: Vec<Choice>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct DiaryState {
    pub current_user_email: String,
    pub organization: Option<OrganizationSummary>,
    pub context_version: i64,
    /// Obras que a pessoa consulta.
    pub works: Vec<Choice>,
    pub work: Option<WorkDiary>,
    pub weather: Vec<Choice>,
    pub sites: Vec<Choice>,
    pub ruleset: String,
    pub today: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct DiaryResponse {
    pub state: DiaryState,
    pub csrf: String,
    pub message: String,
    pub replayed: bool,
    pub subject: Option<String>,
}
