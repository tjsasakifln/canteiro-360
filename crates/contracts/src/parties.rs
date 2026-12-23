//! Cadastros de clientes, fornecedores e profissionais (issue 11). Nenhum campo aqui
//! concede autorização: o servidor revalida empresa, vínculo, capacidade, versão e
//! valida de novo cada documento com o mesmo código do domínio usado pelo navegador.
use crate::organizations::OrganizationSummary;
use canteiro_domain::parties::{AccountType, Capability, Council, DesignationFunction, PartyKind};
use serde::{Deserialize, Serialize};

/// Empresa e geração da seleção da sessão.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PartiesContext {
    pub organization_id: String,
    pub context_version: i64,
}

/// Dados editáveis de cliente ou fornecedor. Campos vazios ficam sem valor.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PartyInput {
    pub name: String,
    #[serde(default)]
    pub trade_name: String,
    pub client: bool,
    pub supplier: bool,
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub phone: String,
    #[serde(default)]
    pub street: String,
    #[serde(default)]
    pub number: String,
    #[serde(default)]
    pub complement: String,
    #[serde(default)]
    pub district: String,
    #[serde(default)]
    pub city: String,
    #[serde(default)]
    pub uf: String,
    #[serde(default)]
    pub cep: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ProfessionalInput {
    pub name: String,
    #[serde(default)]
    pub cpf: String,
    #[serde(default)]
    pub council: Option<Council>,
    #[serde(default)]
    pub registration: String,
    #[serde(default)]
    pub registration_uf: String,
    #[serde(default)]
    pub profession: String,
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub phone: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "command", rename_all = "snake_case", deny_unknown_fields)]
pub enum PartyCommand {
    /// Consulta o documento antes de cadastrar (OP01). Sem efeito.
    Lookup {
        context: PartiesContext,
        kind: PartyKind,
        tax_id: String,
    },
    CreateParty {
        context: PartiesContext,
        kind: PartyKind,
        tax_id: String,
        party: PartyInput,
    },
    UpdateParty {
        context: PartiesContext,
        party_id: String,
        expected_version: i64,
        party: PartyInput,
    },
    /// Inativa (com motivo) ou reativa. Nada é excluído.
    SetPartyStatus {
        context: PartiesContext,
        party_id: String,
        expected_version: i64,
        active: bool,
        reason: String,
    },
    AddContact {
        context: PartiesContext,
        party_id: String,
        name: String,
        #[serde(default)]
        role_title: String,
        #[serde(default)]
        email: String,
        #[serde(default)]
        phone: String,
    },
    SetContactActive {
        context: PartiesContext,
        contact_id: String,
        expected_version: i64,
        active: bool,
    },
    /// Nova conta (sem `account_id`) ou nova revisão da conta, sempre com motivo.
    SaveBankAccount {
        context: PartiesContext,
        party_id: String,
        #[serde(default)]
        account_id: Option<String>,
        #[serde(default)]
        expected_revision: Option<i64>,
        bank_code: String,
        branch: String,
        account_type: AccountType,
        account_number: String,
        reason: String,
    },
    /// Consulta CPF ou registro do profissional antes de cadastrar (OP01). Sem efeito.
    LookupProfessional {
        context: PartiesContext,
        professional: ProfessionalInput,
    },
    CreateProfessional {
        context: PartiesContext,
        professional: ProfessionalInput,
    },
    UpdateProfessional {
        context: PartiesContext,
        professional_id: String,
        expected_version: i64,
        professional: ProfessionalInput,
    },
    SetProfessionalStatus {
        context: PartiesContext,
        professional_id: String,
        expected_version: i64,
        active: bool,
        reason: String,
    },
    /// Designa o profissional numa obra ou contrato. Não concede acesso ao sistema.
    Designate {
        context: PartiesContext,
        professional_id: String,
        scope_id: String,
        function: DesignationFunction,
        /// AAAA-MM-DD.
        starts_on: String,
        #[serde(default)]
        ends_on: String,
    },
    EndDesignation {
        context: PartiesContext,
        designation_id: String,
        expected_version: i64,
        ends_on: String,
    },
    SetCapability {
        context: PartiesContext,
        user_id: String,
        capability: Capability,
        granted: bool,
        reason: String,
    },
    /// Confere o texto colado e devolve a prévia. Sem efeito.
    ImportPreview {
        context: PartiesContext,
        text: String,
    },
    /// Grava somente as linhas novas da prévia confirmada.
    ImportConfirm {
        context: PartiesContext,
        text: String,
        preview_hash: String,
    },
}

impl PartyCommand {
    pub fn context(&self) -> &PartiesContext {
        match self {
            Self::Lookup { context, .. }
            | Self::CreateParty { context, .. }
            | Self::UpdateParty { context, .. }
            | Self::SetPartyStatus { context, .. }
            | Self::AddContact { context, .. }
            | Self::SetContactActive { context, .. }
            | Self::SaveBankAccount { context, .. }
            | Self::LookupProfessional { context, .. }
            | Self::CreateProfessional { context, .. }
            | Self::UpdateProfessional { context, .. }
            | Self::SetProfessionalStatus { context, .. }
            | Self::Designate { context, .. }
            | Self::EndDesignation { context, .. }
            | Self::SetCapability { context, .. }
            | Self::ImportPreview { context, .. }
            | Self::ImportConfirm { context, .. } => context,
        }
    }
    /// Consultas sem efeito não exigem chave de operação.
    pub fn is_query(&self) -> bool {
        matches!(
            self,
            Self::Lookup { .. } | Self::LookupProfessional { .. } | Self::ImportPreview { .. }
        )
    }
}

/// O que a pessoa pode fazer agora nesta empresa.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct PartyPermissions {
    pub view: bool,
    pub manage: bool,
    pub personal_data: bool,
    pub bank_view: bool,
    pub bank_manage: bool,
    pub administer: bool,
    pub mfa: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct PartySummary {
    pub id: String,
    pub kind: PartyKind,
    /// Documento formatado; CPF mascarado sem a permissão de dados pessoais.
    pub document: String,
    pub name: String,
    pub trade_name: Option<String>,
    pub roles_label: String,
    pub client: bool,
    pub supplier: bool,
    pub active: bool,
    pub city_label: String,
    pub version: i64,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct ContactView {
    pub id: String,
    pub name: String,
    pub role_title: String,
    pub email: String,
    pub phone: String,
    pub active: bool,
    pub version: i64,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct BankRevisionView {
    pub revision: i64,
    pub bank_code: String,
    pub branch: String,
    pub account_type_label: String,
    /// Número completo: só enviado a quem tem a capacidade de consultar contas.
    pub account_number: String,
    pub holder: String,
    pub reason: String,
    pub author: String,
    pub created_at: String,
    pub current: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct BankAccountView {
    pub id: String,
    pub current_revision: i64,
    pub summary: String,
    pub revisions: Vec<BankRevisionView>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct PartyDetail {
    pub summary: PartySummary,
    pub input: PartyInput,
    pub status_reason: Option<String>,
    pub updated_at: String,
    pub contacts: Vec<ContactView>,
    /// Ausente sem a capacidade bancária: a tela não indica se há conta.
    pub bank_accounts: Option<Vec<BankAccountView>>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct DesignationView {
    pub id: String,
    pub scope_label: String,
    pub function_label: String,
    pub period: String,
    pub active: bool,
    pub version: i64,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct ProfessionalView {
    pub id: String,
    pub name: String,
    pub cpf: String,
    pub registration_label: String,
    pub profession: String,
    pub active: bool,
    pub status_reason: Option<String>,
    pub version: i64,
    pub input: ProfessionalInput,
    pub designations: Vec<DesignationView>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Choice {
    pub value: String,
    pub label: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct CapabilityMember {
    pub user_id: String,
    pub email: String,
    pub administrator: bool,
    /// Capacidades concedidas e vigentes (valores de `Capability`).
    pub granted: Vec<Capability>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct PartiesState {
    pub current_user_email: String,
    pub organization: Option<OrganizationSummary>,
    pub context_version: i64,
    pub permissions: PartyPermissions,
    pub query: String,
    pub parties: Vec<PartySummary>,
    pub total: i64,
    pub detail: Option<PartyDetail>,
    pub professionals: Vec<ProfessionalView>,
    /// Obras e contratos para designação.
    pub scopes: Vec<Choice>,
    /// Só para administradores com verificação em duas etapas.
    pub members: Vec<CapabilityMember>,
}

/// Resultado da consulta pelo documento.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct LookupResult {
    /// Documento normalizado e formatado, para o formulário seguinte.
    pub document: String,
    /// Cadastro existente nesta empresa. Outra empresa nunca é consultada.
    pub existing: Option<PartySummary>,
    pub existing_professional: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct ImportLine {
    pub line: usize,
    /// `new`, `pending` (pessoa física conferida só na confirmação, para quem não tem Ver
    /// CPF completo; conta em `pending_count`), `existing` ou `invalid`.
    pub status: String,
    pub name: String,
    pub explanation: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct ImportPreview {
    pub lines: Vec<ImportLine>,
    pub new_count: usize,
    /// Pessoas físicas a conferir na confirmação. Não diz quantas já existem.
    #[serde(default)]
    pub pending_count: usize,
    pub existing_count: usize,
    pub invalid_count: usize,
    pub preview_hash: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PartiesResponse {
    pub state: PartiesState,
    pub csrf: String,
    pub message: String,
    #[serde(default)]
    pub replayed: bool,
    #[serde(default)]
    pub lookup: Option<LookupResult>,
    #[serde(default)]
    pub import: Option<ImportPreview>,
    /// Cadastro criado ou alterado, para abrir em seguida.
    #[serde(default)]
    pub subject: Option<String>,
}
