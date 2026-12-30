//! Qualidade, advertências e ações corretivas (issue 29). Nenhum campo aqui concede
//! autorização: o servidor revalida empresa, vínculo, ato, versão e situação. A tela é
//! descrita pelo servidor (linhas, ações e campos), para que a regra fique em um só lugar;
//! datas vão como texto AAAA-MM-DD.
use crate::organizations::OrganizationSummary;
use crate::parties::Choice;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct QualityContext {
    pub organization_id: String,
    pub context_version: i64,
}

/// Comando da tela. `action` é uma das ações oferecidas pelo servidor; `target_id` é a NC
/// ou a advertência; `expected_version` é a versão vista na tela (zero ao criar).
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct QualityCommand {
    pub context: QualityContext,
    pub action: String,
    pub work_id: String,
    #[serde(default)]
    pub target_id: String,
    #[serde(default)]
    pub expected_version: i64,
    #[serde(default)]
    pub fields: BTreeMap<String, String>,
}

/// Campo de uma ação: `kind` é text, area, date ou select.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct FieldView {
    pub id: String,
    pub label: String,
    pub kind: String,
    #[serde(default)]
    pub options: Vec<Choice>,
    #[serde(default)]
    pub value: String,
    #[serde(default)]
    pub hint: String,
    #[serde(default)]
    pub required: bool,
}

/// Ação permitida agora, com o efeito explicado em `note`.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct ActionView {
    pub action: String,
    pub label: String,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub primary: bool,
    #[serde(default)]
    pub fields: Vec<FieldView>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct ItemRow {
    pub id: String,
    /// nc ou warning.
    pub kind: String,
    pub work_id: String,
    pub title: String,
    pub state_label: String,
    #[serde(default)]
    pub due_label: String,
    #[serde(default)]
    pub attention: String,
    #[serde(default)]
    pub urgent: bool,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct FileRow {
    pub label: String,
    pub href: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct Section {
    pub title: String,
    #[serde(default)]
    pub lines: Vec<String>,
    #[serde(default)]
    pub files: Vec<FileRow>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct ItemDetail {
    pub id: String,
    pub kind: String,
    pub work_id: String,
    pub title: String,
    pub state_label: String,
    pub version: i64,
    #[serde(default)]
    pub sections: Vec<Section>,
    #[serde(default)]
    pub actions: Vec<ActionView>,
    /// O que impede o próximo passo e como resolver.
    #[serde(default)]
    pub blockers: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct WorkQuality {
    pub work_id: String,
    pub work_label: String,
    #[serde(default)]
    pub notice: String,
    #[serde(default)]
    pub items: Vec<ItemRow>,
    #[serde(default)]
    pub actions: Vec<ActionView>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct QualityState {
    pub current_user_email: String,
    pub organization: Option<OrganizationSummary>,
    pub context_version: i64,
    #[serde(default)]
    pub today: String,
    #[serde(default)]
    pub works: Vec<Choice>,
    pub work: Option<WorkQuality>,
    /// Advertências dos contratos que a pessoa consulta, inclusive fora das obras que ela
    /// vê (por exemplo, o fornecedor que recebe).
    #[serde(default)]
    pub received: Vec<ItemRow>,
    pub detail: Option<ItemDetail>,
    pub ruleset: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct QualityResponse {
    pub state: QualityState,
    pub csrf: String,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub replayed: bool,
    pub subject: Option<String>,
}
