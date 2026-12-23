//! Documentos, envios, versões e assinaturas externas. Nenhum campo aqui concede
//! autorização: o servidor revalida empresa, vínculo, direito na referência e versão.
use crate::organizations::OrganizationSummary;
use serde::{Deserialize, Serialize};

/// Empresa e geração da seleção da sessão.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct DocumentsContext {
    pub organization_id: String,
    pub context_version: i64,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ConflictDecision {
    /// Registrar o arquivo recebido como nova versão, sobre a versão atual.
    Register,
    /// Descartar o envio; nada é registrado.
    Abandon,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "command", rename_all = "snake_case", deny_unknown_fields)]
pub enum DocumentCommand {
    /// Abre um envio. O arquivo segue depois, por `PUT` no endereço devolvido.
    StartUpload {
        context: DocumentsContext,
        scope_id: String,
        /// Documento existente para nova versão; ausente cria documento novo.
        #[serde(default)]
        document_id: Option<String>,
        /// Versão do registro do documento consultada pela pessoa.
        #[serde(default)]
        expected_version: Option<i64>,
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        category: Option<String>,
        description: String,
        file_name: String,
        size: u64,
    },
    ResolveConflict {
        context: DocumentsContext,
        upload_id: String,
        decision: ConflictDecision,
        /// Versão atual do documento que a pessoa conferiu antes de decidir.
        expected_version: i64,
    },
    /// Descarta um envio próprio cuja inspeção foi suspensa por falha do servidor
    /// (revisão 010-fix6, I1). O arquivo sai da quarentena sem ser registrado.
    DiscardUpload {
        context: DocumentsContext,
        upload_id: String,
    },
    RegisterSignature {
        context: DocumentsContext,
        document_id: String,
        version_id: String,
        /// Hash SHA-256 da versão assinada, conferido com o registrado.
        sha256: String,
        kind: String,
        signer_name: String,
        signer_role: String,
        /// Data da assinatura (AAAA-MM-DD), no fuso de Brasília.
        signed_on: String,
    },
    Withdraw {
        context: DocumentsContext,
        document_id: String,
        expected_version: i64,
        reason: String,
    },
    /// Endereço temporário para baixar ou, só para imagens, visualizar uma versão.
    IssueLink {
        context: DocumentsContext,
        version_id: String,
        #[serde(default)]
        preview: bool,
    },
}
impl DocumentCommand {
    pub fn context(&self) -> &DocumentsContext {
        match self {
            Self::StartUpload { context, .. }
            | Self::ResolveConflict { context, .. }
            | Self::DiscardUpload { context, .. }
            | Self::RegisterSignature { context, .. }
            | Self::Withdraw { context, .. }
            | Self::IssueLink { context, .. } => context,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Choice {
    pub value: String,
    pub label: String,
}

/// Obra, contrato ou orçamento consultável pela pessoa.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct ScopeOption {
    pub id: String,
    pub label: String,
    pub can_attach: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct DocumentSummary {
    pub id: String,
    pub title: String,
    pub category_label: String,
    pub active: bool,
    pub status_label: String,
    pub current_number: i32,
    pub current_version_id: String,
    pub media_label: String,
    pub size_label: String,
    pub updated_at: String,
    /// Versão do registro, exigida para substituir ou retirar.
    pub version: i64,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct VersionView {
    pub id: String,
    pub number: i32,
    /// Hash do arquivo enviado (original guardado, sem entrega).
    pub sha256: String,
    /// Hash da cópia segura entregue no lugar do PDF original; ausente em imagens.
    pub served_sha256: Option<String>,
    /// Falso para PDF registrado antes da cópia segura, que não pode ser baixado.
    pub downloadable: bool,
    /// Tamanho do arquivo entregue.
    pub size_label: String,
    pub media_label: String,
    pub original_name: String,
    pub description: String,
    pub author: String,
    pub received_at: String,
    pub accepted_at: String,
    pub active: bool,
    pub previewable: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct SignatureView {
    pub id: String,
    pub version_number: i32,
    pub version_id: String,
    pub sha256: String,
    pub kind_label: String,
    pub signer_name: String,
    pub signer_role: String,
    pub signed_at: String,
    pub recorded_by: String,
    pub recorded_at: String,
    /// A assinatura se refere exatamente à versão ativa.
    pub applies_to_active: bool,
    pub verification_label: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct DocumentDetail {
    pub summary: DocumentSummary,
    pub withdrawn_reason: Option<String>,
    pub versions: Vec<VersionView>,
    pub signatures: Vec<SignatureView>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct UploadView {
    pub id: String,
    pub title: String,
    pub file_name: String,
    pub size_label: String,
    pub status: String,
    pub status_label: String,
    /// Explicação da situação e do que fazer em seguida.
    pub explanation: String,
    pub rejection: Option<String>,
    pub document_id: Option<String>,
    pub version_number: Option<i32>,
    pub created_at: String,
    /// Conflito com versão registrada depois do início do envio.
    pub conflict: bool,
    /// Aguarda o arquivo: o mesmo envio aceita nova tentativa de transferência.
    pub awaiting_file: bool,
    /// Inspeção suspensa por falha do servidor: a pessoa pode descartar o envio.
    #[serde(default)]
    pub discardable: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct DocumentsState {
    pub current_user_email: String,
    pub organization: Option<OrganizationSummary>,
    pub context_version: i64,
    pub scopes: Vec<ScopeOption>,
    pub selected_scope: Option<String>,
    pub documents: Vec<DocumentSummary>,
    pub detail: Option<DocumentDetail>,
    pub uploads: Vec<UploadView>,
    pub categories: Vec<Choice>,
    pub signature_kinds: Vec<Choice>,
    pub max_bytes: u64,
    pub limits_text: String,
    /// Arquivos ficam indisponíveis quando o armazenamento não foi configurado.
    pub storage_ready: bool,
}

/// Envio aberto: o arquivo vai por `PUT` em `url`, com exatamente `size` bytes.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct UploadTicket {
    pub upload_id: String,
    pub url: String,
    pub size: u64,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct DownloadLink {
    pub url: String,
    pub expires_at: String,
    pub preview: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct DocumentsResponse {
    pub state: DocumentsState,
    pub csrf: String,
    pub message: String,
    #[serde(default)]
    pub replayed: bool,
    #[serde(default)]
    pub upload: Option<UploadTicket>,
    #[serde(default)]
    pub link: Option<DownloadLink>,
}

/// Resultado da transferência do arquivo de um envio.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct UploadReceipt {
    pub upload: UploadView,
    pub message: String,
}
