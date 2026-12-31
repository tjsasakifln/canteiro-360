//! Contratos privados (issue 23). Nenhum campo aqui concede autorização: o servidor
//! revalida empresa, vínculo no contrato, ato, versão, estado, datas, valores, alçada e
//! segregação. Dinheiro e percentual vão como texto decimal com ponto (`1234.56`); datas
//! como `AAAA-MM-DD`.
use crate::organizations::OrganizationSummary;
use crate::parties::Choice;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ContractContext {
    pub organization_id: String,
    pub context_version: i64,
}

/// Capa do contrato como digitada. Campos vazios ficam em branco no rascunho; o envio
/// para formalização exige o que a ficha lista como próximo ato.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CoverInput {
    pub perspective: String,
    pub kind: String,
    pub regime: String,
    pub object: String,
    #[serde(default)]
    pub external_reference: String,
    #[serde(default)]
    pub counterparty_id: String,
    #[serde(default)]
    pub proposal_date: String,
    #[serde(default)]
    pub signature_date: String,
    #[serde(default)]
    pub valid_from: String,
    #[serde(default)]
    pub valid_to: String,
    #[serde(default)]
    pub execution_start: String,
    #[serde(default)]
    pub term_quantity: String,
    #[serde(default)]
    pub term_unit: String,
    #[serde(default)]
    pub declared_value: String,
    #[serde(default)]
    pub readjust_kind: String,
    #[serde(default)]
    pub readjust_index: String,
    #[serde(default)]
    pub readjust_base_date: String,
    #[serde(default)]
    pub readjust_months: String,
    #[serde(default)]
    pub calendar_policy: String,
    #[serde(default)]
    pub retention_percent: String,
    #[serde(default)]
    pub retention_basis: String,
    #[serde(default)]
    pub maintenance_limit: String,
    #[serde(default)]
    pub deliverables: String,
    #[serde(default)]
    pub fee_percent: String,
    #[serde(default)]
    pub fee_base_contract_id: String,
    #[serde(default)]
    pub document_id: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "command", rename_all = "snake_case", deny_unknown_fields)]
pub enum ContractCommand {
    /// Abre o rascunho na referência de contrato já cadastrada.
    Create {
        context: ContractContext,
        contract_id: String,
        perspective: String,
        kind: String,
        regime: String,
        object: String,
    },
    SaveCover {
        context: ContractContext,
        contract_id: String,
        expected_version: i64,
        cover: Box<CoverInput>,
    },
    AddWork {
        context: ContractContext,
        contract_id: String,
        expected_version: i64,
        work_id: String,
        budget_id: String,
        base_kind: String,
        base_id: String,
    },
    RemoveWork {
        context: ContractContext,
        contract_id: String,
        expected_version: i64,
        link_id: String,
    },
    AddManager {
        context: ContractContext,
        contract_id: String,
        expected_version: i64,
        email: String,
    },
    /// Inativa um gestor; com `replacement`, indica o substituto na mesma operação.
    RemoveManager {
        context: ContractContext,
        contract_id: String,
        expected_version: i64,
        user_id: String,
        #[serde(default)]
        replacement: String,
        reason: String,
    },
    Submit {
        context: ContractContext,
        contract_id: String,
        expected_version: i64,
    },
    Return {
        context: ContractContext,
        contract_id: String,
        expected_version: i64,
        reason: String,
    },
    Discard {
        context: ContractContext,
        contract_id: String,
        expected_version: i64,
        reason: String,
    },
    Formalize {
        context: ContractContext,
        contract_id: String,
        expected_version: i64,
    },
    /// Abre a pendência administrativa ou a encerra, voltando à situação anterior.
    RecordStatus {
        context: ContractContext,
        contract_id: String,
        expected_version: i64,
        target: String,
        effective_on: String,
        justification: String,
    },
    /// Corrige a data eficaz de um evento, preservando o original.
    CorrectStatus {
        context: ContractContext,
        contract_id: String,
        expected_version: i64,
        event_id: String,
        effective_on: String,
        justification: String,
    },
    /// Issue 24: justifica a origem digitada dos itens indicados, no rascunho.
    JustifyOrigins {
        context: ContractContext,
        contract_id: String,
        expected_version: i64,
        service_ids: Vec<String>,
        note: String,
    },
    /// Issue 24: inclui (sem `incidence_id`) ou grava nova versão da incidência percentual.
    SaveIncidence {
        context: ContractContext,
        contract_id: String,
        expected_version: i64,
        #[serde(default)]
        incidence_id: String,
        incidence: Box<IncidenceInput>,
    },
    RemoveIncidence {
        context: ContractContext,
        contract_id: String,
        expected_version: i64,
        incidence_id: String,
    },
    /// Issue 24: dimensão da obra numa unidade; quantidade vazia retira.
    SaveDimension {
        context: ContractContext,
        contract_id: String,
        expected_version: i64,
        link_id: String,
        unit: String,
        #[serde(default)]
        quantity: String,
    },
    /// Issue 25: critério de entrega da etapa do preço global, no rascunho.
    SaveStageCriterion {
        context: ContractContext,
        contract_id: String,
        expected_version: i64,
        stage_id: String,
        stage_version: i64,
        criterion: String,
    },
    /// Issue 26: abre o cronograma zero (campos vazios) ou a reprogramação da versão
    /// vigente, com término, vigência, motivo e, se o término muda, instrumento e memória.
    OpenSchedule {
        context: ContractContext,
        contract_id: String,
        expected_version: i64,
        #[serde(default)]
        end_date: String,
        #[serde(default)]
        effective_from: String,
        #[serde(default)]
        reason: String,
        #[serde(default)]
        document_id: String,
        #[serde(default)]
        memory: String,
    },
    /// Issue 26: percentuais de um grupo por período (um por período, em ordem) ou
    /// distribuição pelos dias (`linear`, sem percentuais).
    SaveScheduleGroup {
        context: ContractContext,
        contract_id: String,
        expected_version: i64,
        schedule_id: String,
        schedule_version: i64,
        group_id: String,
        #[serde(default)]
        percents: Vec<String>,
        #[serde(default)]
        linear: bool,
    },
    ApproveSchedule {
        context: ContractContext,
        contract_id: String,
        expected_version: i64,
        schedule_id: String,
        schedule_version: i64,
    },
    DiscardSchedule {
        context: ContractContext,
        contract_id: String,
        expected_version: i64,
        schedule_id: String,
        schedule_version: i64,
        reason: String,
    },
    /// Issue 27: prepara a ordem de início com a data de emissão, o início da execução e o
    /// documento formal assinado. Prazo, término, escopo, partes e valor vêm do contrato
    /// formalizado e do cronograma aprovado, gravados pelo banco.
    PrepareStartOrder {
        context: ContractContext,
        contract_id: String,
        expected_version: i64,
        issued_on: String,
        start_date: String,
        document_id: String,
    },
    /// Issue 27: autoriza o início; a situação passa a Em andamento uma única vez.
    AuthorizeStartOrder {
        context: ContractContext,
        contract_id: String,
        expected_version: i64,
        order_id: String,
        order_version: i64,
    },
    DiscardStartOrder {
        context: ContractContext,
        contract_id: String,
        expected_version: i64,
        order_id: String,
        order_version: i64,
        reason: String,
    },
    /// Issue 30: prepara a ordem de paralisação de uma frente (contrato inteiro com
    /// `group_code` vazio, ou um grupo do cronograma aprovado), com termo assinado próprio e
    /// foto histórica. Percentual físico em texto decimal exato.
    PreparePause {
        context: ContractContext,
        contract_id: String,
        expected_version: i64,
        pause: Box<PauseInput>,
    },
    /// Issue 30: autoriza, decide ou descarta um ato da paralisação. `act` é authorize_pause,
    /// discard_pause, authorize_resume, discard_resume, approve_adjustment, apply_adjustment
    /// ou discard_adjustment; `target_id` e `target_version` são do registro do ato.
    DecidePause {
        context: ContractContext,
        contract_id: String,
        expected_version: i64,
        act: String,
        target_id: String,
        target_version: i64,
        #[serde(default)]
        reason: String,
    },
    /// Issue 30: prepara a ordem de retomada da paralisação autorizada.
    PrepareResume {
        context: ContractContext,
        contract_id: String,
        expected_version: i64,
        pause_id: String,
        pause_version: i64,
        resume: Box<ResumeInput>,
    },
    /// Issue 30: prepara o registro de ajuste de prazo da paralisação retomada; dias, datas e
    /// memória são calculados e gravados pelo banco.
    PrepareAdjustment {
        context: ContractContext,
        contract_id: String,
        expected_version: i64,
        pause_id: String,
        pause_version: i64,
        justification: String,
        document_id: String,
    },
    /// Issue 30: ocorrência factual de execução irregular durante a paralisação; não libera
    /// cobrança.
    RecordIrregular {
        context: ContractContext,
        contract_id: String,
        expected_version: i64,
        pause_id: String,
        pause_version: i64,
        occurred_on: String,
        description: String,
        #[serde(default)]
        document_id: String,
    },
    /// Issue 31: prepara a capa da medição (rascunho) com contrato e obra, tipo, período,
    /// situação do cronograma, ritmo, percentual físico acumulado e evidências existentes.
    /// Número, competência e anterior são do banco; quantitativos e valores são da issue 32.
    PrepareMeasurement {
        context: ContractContext,
        contract_id: String,
        expected_version: i64,
        measurement: Box<MeasurementInput>,
    },
    /// Issue 31: grava o rascunho da capa. Mudar contrato ou obra com evidências escolhidas
    /// exige `confirm_context_change`; as evidências são conferidas de novo no novo contexto.
    SaveMeasurement {
        context: ContractContext,
        contract_id: String,
        expected_version: i64,
        measurement_id: String,
        measurement_version: i64,
        measurement: Box<MeasurementInput>,
        #[serde(default)]
        confirm_context_change: bool,
    },
    /// Issue 31: `act` é register (consolida o Sem avanço), reopen (com motivo) ou discard
    /// (rascunho nunca consolidado, com motivo).
    DecideMeasurement {
        context: ContractContext,
        contract_id: String,
        expected_version: i64,
        act: String,
        target_id: String,
        target_version: i64,
        #[serde(default)]
        reason: String,
    },
}

/// Issue 31: capa da medição como digitada. `target` é `contrato:obra`; datas AAAA-MM-DD;
/// percentual com vírgula ou ponto e até duas casas; evidências `tipo:identificador`.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct MeasurementInput {
    pub target: String,
    pub kind: String,
    pub stage: String,
    pub period_start: String,
    pub period_end: String,
    pub schedule_status: String,
    #[serde(default)]
    pub delay_reason: String,
    pub pace: String,
    #[serde(default)]
    pub physical_percent: String,
    #[serde(default)]
    pub justification: String,
    #[serde(default)]
    pub evidence: Vec<String>,
}

/// Issue 30: conteúdo da ordem de paralisação como digitado (frente vazia é o contrato
/// inteiro; percentual com vírgula ou ponto e até duas casas).
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PauseInput {
    pub group_code: String,
    pub issued_on: String,
    pub start_on: String,
    #[serde(default)]
    pub estimated_resume_on: String,
    pub cause: String,
    pub justification: String,
    pub responsible_id: String,
    pub physical_percent: String,
    pub communication: String,
    pub document_id: String,
    pub photos: Vec<PausePhotoInput>,
}

/// Issue 30: conteúdo da ordem de retomada como digitado.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ResumeInput {
    pub issued_on: String,
    pub resume_on: String,
    pub justification: String,
    pub document_id: String,
    #[serde(default)]
    pub photos: Vec<PausePhotoInput>,
}

/// Foto anexada à paralisação: documento da categoria Fotografia do contrato, legenda e data.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PausePhotoInput {
    pub document_id: String,
    pub caption: String,
    pub taken_on: String,
}

/// Incidência percentual como digitada (taxa e percentuais com ponto decimal).
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct IncidenceInput {
    pub title_code: String,
    pub title_name: String,
    pub code: String,
    pub description: String,
    #[serde(default)]
    pub unit: String,
    pub rate: String,
    pub titles: Vec<String>,
    #[serde(default)]
    pub excluded: Vec<String>,
    #[serde(default)]
    pub included: Vec<String>,
    pub shares: Vec<ShareInput>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ShareInput {
    pub work_id: String,
    pub percent: String,
}

impl ContractCommand {
    pub fn context(&self) -> &ContractContext {
        match self {
            Self::Create { context, .. }
            | Self::SaveCover { context, .. }
            | Self::AddWork { context, .. }
            | Self::RemoveWork { context, .. }
            | Self::AddManager { context, .. }
            | Self::RemoveManager { context, .. }
            | Self::Submit { context, .. }
            | Self::Return { context, .. }
            | Self::Discard { context, .. }
            | Self::Formalize { context, .. }
            | Self::RecordStatus { context, .. }
            | Self::CorrectStatus { context, .. }
            | Self::JustifyOrigins { context, .. }
            | Self::SaveIncidence { context, .. }
            | Self::RemoveIncidence { context, .. }
            | Self::SaveDimension { context, .. }
            | Self::SaveStageCriterion { context, .. }
            | Self::OpenSchedule { context, .. }
            | Self::SaveScheduleGroup { context, .. }
            | Self::ApproveSchedule { context, .. }
            | Self::DiscardSchedule { context, .. }
            | Self::PrepareStartOrder { context, .. }
            | Self::AuthorizeStartOrder { context, .. }
            | Self::DiscardStartOrder { context, .. }
            | Self::PreparePause { context, .. }
            | Self::DecidePause { context, .. }
            | Self::PrepareResume { context, .. }
            | Self::PrepareAdjustment { context, .. }
            | Self::RecordIrregular { context, .. }
            | Self::PrepareMeasurement { context, .. }
            | Self::SaveMeasurement { context, .. }
            | Self::DecideMeasurement { context, .. } => context,
        }
    }
    pub fn contract_id(&self) -> &str {
        match self {
            Self::Create { contract_id, .. }
            | Self::SaveCover { contract_id, .. }
            | Self::AddWork { contract_id, .. }
            | Self::RemoveWork { contract_id, .. }
            | Self::AddManager { contract_id, .. }
            | Self::RemoveManager { contract_id, .. }
            | Self::Submit { contract_id, .. }
            | Self::Return { contract_id, .. }
            | Self::Discard { contract_id, .. }
            | Self::Formalize { contract_id, .. }
            | Self::RecordStatus { contract_id, .. }
            | Self::CorrectStatus { contract_id, .. }
            | Self::JustifyOrigins { contract_id, .. }
            | Self::SaveIncidence { contract_id, .. }
            | Self::RemoveIncidence { contract_id, .. }
            | Self::SaveDimension { contract_id, .. }
            | Self::SaveStageCriterion { contract_id, .. }
            | Self::OpenSchedule { contract_id, .. }
            | Self::SaveScheduleGroup { contract_id, .. }
            | Self::ApproveSchedule { contract_id, .. }
            | Self::DiscardSchedule { contract_id, .. }
            | Self::PrepareStartOrder { contract_id, .. }
            | Self::AuthorizeStartOrder { contract_id, .. }
            | Self::DiscardStartOrder { contract_id, .. }
            | Self::PreparePause { contract_id, .. }
            | Self::DecidePause { contract_id, .. }
            | Self::PrepareResume { contract_id, .. }
            | Self::PrepareAdjustment { contract_id, .. }
            | Self::RecordIrregular { contract_id, .. }
            | Self::PrepareMeasurement { contract_id, .. }
            | Self::SaveMeasurement { contract_id, .. }
            | Self::DecideMeasurement { contract_id, .. } => contract_id,
        }
    }
    pub fn expected_version(&self) -> Option<i64> {
        match self {
            Self::Create { .. } => None,
            Self::SaveCover {
                expected_version, ..
            }
            | Self::AddWork {
                expected_version, ..
            }
            | Self::RemoveWork {
                expected_version, ..
            }
            | Self::AddManager {
                expected_version, ..
            }
            | Self::RemoveManager {
                expected_version, ..
            }
            | Self::Submit {
                expected_version, ..
            }
            | Self::Return {
                expected_version, ..
            }
            | Self::Discard {
                expected_version, ..
            }
            | Self::Formalize {
                expected_version, ..
            }
            | Self::RecordStatus {
                expected_version, ..
            }
            | Self::CorrectStatus {
                expected_version, ..
            }
            | Self::JustifyOrigins {
                expected_version, ..
            }
            | Self::SaveIncidence {
                expected_version, ..
            }
            | Self::RemoveIncidence {
                expected_version, ..
            }
            | Self::SaveDimension {
                expected_version, ..
            }
            | Self::SaveStageCriterion {
                expected_version, ..
            }
            | Self::OpenSchedule {
                expected_version, ..
            }
            | Self::SaveScheduleGroup {
                expected_version, ..
            }
            | Self::ApproveSchedule {
                expected_version, ..
            }
            | Self::DiscardSchedule {
                expected_version, ..
            }
            | Self::PrepareStartOrder {
                expected_version, ..
            }
            | Self::AuthorizeStartOrder {
                expected_version, ..
            }
            | Self::DiscardStartOrder {
                expected_version, ..
            }
            | Self::PreparePause {
                expected_version, ..
            }
            | Self::DecidePause {
                expected_version, ..
            }
            | Self::PrepareResume {
                expected_version, ..
            }
            | Self::PrepareAdjustment {
                expected_version, ..
            }
            | Self::RecordIrregular {
                expected_version, ..
            }
            | Self::PrepareMeasurement {
                expected_version, ..
            }
            | Self::SaveMeasurement {
                expected_version, ..
            }
            | Self::DecideMeasurement {
                expected_version, ..
            } => Some(*expected_version),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct ContractAbilities {
    /// Gerir contrato vigente nesta referência.
    pub manage: bool,
    /// Gestor ativo, com Gerir contrato.
    pub manager: bool,
    /// Formalizar contrato vigente nesta referência.
    pub formalize: bool,
    /// Pode escolher a outra parte e ver os documentos do cadastro.
    pub registry: bool,
    /// Vê o documento completo de pessoa física.
    pub personal_data: bool,
    /// Segundo fator confirmado nesta sessão.
    pub mfa: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct ContractSummary {
    pub id: String,
    pub code: String,
    pub object: String,
    pub kind: String,
    pub state: String,
    pub state_label: String,
    pub execution_label: String,
    pub counterparty: String,
    pub declared_value: String,
}

/// Parte do cadastro como a pessoa pode vê-la: documento e e-mail só com a consulta ao
/// cadastro; CPF completo só com a capacidade de dados pessoais.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct PartyView {
    pub id: String,
    pub name: String,
    pub document: Option<String>,
    pub email: Option<String>,
    pub roles: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct WorkView {
    pub id: String,
    pub work: String,
    pub budget: String,
    pub base_kind: String,
    pub base_label: String,
    pub amount: String,
    pub amount_label: String,
    /// A base continua aprovada, com o mesmo valor.
    pub current: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct BaseOption {
    pub work_id: String,
    pub work: String,
    pub budget_id: String,
    pub budget: String,
    pub base_kind: String,
    pub base_id: String,
    pub label: String,
    pub amount: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct ManagerView {
    pub user_id: String,
    /// E-mail só ao administrador com segundo fator e aos gestores; os demais veem a função.
    pub label: String,
    pub active: bool,
    pub since: String,
    pub until: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct StatusEventView {
    pub id: String,
    pub sequence: i32,
    pub correction: bool,
    pub from_label: String,
    pub to_label: String,
    pub effective_on: String,
    pub justification: String,
    pub author: String,
    pub recorded_at: String,
    /// Sequência do evento corrigido, quando for correção.
    pub corrects: Option<i32>,
    /// Data eficaz em vigor, considerando a correção mais recente.
    pub effective_now: String,
    /// Issue 27: o evento aceita correção (o início pela ordem de início não aceita).
    #[serde(default)]
    pub correctable: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct ValuesView {
    pub declared: String,
    pub calculated: String,
    pub difference: String,
    pub consolidable: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct DocumentChoice {
    pub id: String,
    pub label: String,
    pub signed: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct ContractDetail {
    pub id: String,
    pub code: String,
    pub version: i64,
    pub state: String,
    pub state_label: String,
    pub execution_status: String,
    pub execution_label: String,
    /// Só o contrato formalizado autoriza executar, medir e faturar.
    pub operable: bool,
    pub cover: CoverInput,
    pub perspective_label: String,
    pub kind_label: String,
    pub regime_label: String,
    pub counterparty: Option<PartyView>,
    pub execution_end: String,
    pub term_days: String,
    pub values: ValuesView,
    pub works: Vec<WorkView>,
    pub managers: Vec<ManagerView>,
    pub events: Vec<StatusEventView>,
    /// O que falta para formalizar, em ordem.
    pub missing: Vec<String>,
    pub next_step: String,
    pub document_label: String,
    pub return_reason: String,
    pub discard_reason: String,
    pub formalized_label: String,
    pub created_label: String,
    /// Situação a que a pendência administrativa aberta volta.
    pub resume_label: String,
    pub base_options: Vec<BaseOption>,
    pub documents: Vec<DocumentChoice>,
    pub fee_bases: Vec<Choice>,
    pub can_edit: bool,
    pub can_submit: bool,
    pub can_return: bool,
    pub can_discard: bool,
    pub can_formalize: bool,
    /// Motivo de quem tem Formalizar contrato não poder formalizar agora.
    pub formalize_blocker: String,
    pub can_record_status: bool,
    /// Gestor ativo, ou administrador com verificação em duas etapas quando não resta
    /// gestor com Gerir contrato vigente.
    pub can_add_manager: bool,
    /// Aviso quando a base de valor de um contrato formalizado deixou de valer.
    pub base_warning: String,
    /// Issue 24: serviços contratados, incidências, rateios e saldo.
    #[serde(default)]
    pub services: ServicesView,
    /// Issue 25: estrutura do preço global por etapas (em caixa, para não crescer a ficha
    /// copiada em cada passo).
    #[serde(default)]
    pub stages: Box<StagesView>,
    /// Issue 26: cronograma contratual e versões de planejamento.
    #[serde(default)]
    pub schedule: Box<ScheduleView>,
    /// Issue 27: ordem de início e autorização da execução.
    #[serde(default)]
    pub start_order: Box<StartOrderView>,
    /// Issue 30: paralisação, retomada e ajuste de prazo.
    #[serde(default)]
    pub pause: Box<PauseView>,
    /// Issue 31: capa e cronologia das medições.
    #[serde(default)]
    pub measurement: Box<MeasurementView>,
}

/// Capa e cronologia das medições (issue 31). Textos já formatados; o servidor decide cada
/// ato. Reaproveita as linhas, escolhas e botões da paralisação.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct MeasurementView {
    /// A execução começou pela ordem de início: a medição existe a partir daqui.
    pub available: bool,
    pub note: String,
    /// Próximo período da cronologia, como texto, para orientar.
    pub next_label: String,
    /// Medições, da mais recente para a mais antiga.
    pub items: Vec<MeasurementItemView>,
    pub can_prepare: bool,
    pub prepare_blocker: String,
    /// Rascunho aberto que a pessoa pode editar (identificador e versão em `draft_id`).
    pub can_edit: bool,
    pub draft_id: String,
    pub draft_version: i64,
    /// Valores do formulário: do rascunho aberto ou sugeridos para a nova capa.
    pub form: MeasurementInput,
    /// O rascunho tem evidências escolhidas: mudar contrato ou obra pede confirmação.
    pub draft_has_evidence: bool,
    /// Contrato e obra possíveis (`contrato:obra`).
    pub targets: Vec<PauseChoice>,
    pub kinds: Vec<PauseChoice>,
    pub stages: Vec<PauseChoice>,
    pub schedules: Vec<PauseChoice>,
    pub paces: Vec<PauseChoice>,
    /// Evidências existentes do contexto e do período do formulário.
    pub evidences: Vec<PauseChoice>,
    pub ruleset: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct MeasurementItemView {
    pub id: String,
    pub version: i64,
    pub number: i32,
    pub title: String,
    /// draft, consolidated, discarded.
    pub state: String,
    pub state_label: String,
    pub lines: Vec<PauseLine>,
    pub evidence: Vec<String>,
    /// O que impede o próximo ato agora, com a saída real.
    pub pending: Vec<String>,
    /// Botões: `act` de DecideMeasurement.
    pub actions: Vec<PauseActionView>,
}

/// Paralisação, retomada e ajuste de prazo (issue 30). Textos já formatados; datas do
/// formulário no formato do calendário (AAAA-MM-DD). A ficha mostra linhas prontas para não
/// repetir regra no navegador; o servidor decide cada ato.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct PauseView {
    /// A execução começou pela ordem de início: paralisação existe a partir daqui.
    pub available: bool,
    pub note: String,
    /// Linha do tempo por frente: dias parados, prazo formal, projeção e vigência.
    pub fronts: Vec<PauseFrontView>,
    /// Paralisações, da mais recente para a mais antiga, com retomada, ajuste e ocorrências.
    pub items: Vec<PauseItemView>,
    pub can_prepare: bool,
    pub prepare_blocker: String,
    /// Frentes que podem parar: valor vazio é o contrato inteiro.
    pub groups: Vec<PauseChoice>,
    pub causes: Vec<PauseChoice>,
    pub responsibles: Vec<PauseChoice>,
    /// Termos da categoria Contrato, assinados, ainda sem ato.
    pub documents: Vec<DocumentChoice>,
    /// Fotos da categoria Fotografia do contrato.
    pub photos: Vec<DocumentChoice>,
    /// Documentos ativos do contrato que servem de evidência da ocorrência.
    pub evidences: Vec<DocumentChoice>,
    pub today: String,
    pub ruleset: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct PauseChoice {
    pub value: String,
    pub label: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct PauseFrontView {
    pub label: String,
    /// Em execução, Paralisada (desde DD/MM/AAAA) ou com dias a consolidar.
    pub state_label: String,
    pub lines: Vec<PauseLine>,
    /// A projeção passa do fim da vigência: retomada e consolidação ficam bloqueadas.
    pub beyond_validity: bool,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct PauseLine {
    pub label: String,
    pub value: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct PauseItemView {
    pub id: String,
    pub version: i64,
    pub number: i32,
    pub title: String,
    /// draft, paused, resumed, discarded.
    pub state: String,
    pub state_label: String,
    pub lines: Vec<PauseLine>,
    /// Retomada, ajuste e ocorrências, cada um como bloco de linhas.
    pub acts: Vec<PauseActView>,
    /// O que impede o próximo ato agora, para qualquer pessoa, com a saída real.
    pub pending: Vec<String>,
    /// Botões dos atos que a pessoa pode fazer agora.
    pub actions: Vec<PauseActionView>,
    pub can_resume: bool,
    pub resume_blocker: String,
    pub can_adjust: bool,
    pub adjust_blocker: String,
    pub can_irregular: bool,
    pub irregular_blocker: String,
    /// Sugestão para a data de retomada (estimativa da ordem).
    pub suggested_resume: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct PauseActView {
    pub title: String,
    pub state_label: String,
    pub lines: Vec<PauseLine>,
    pub pending: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct PauseActionView {
    /// Valor de `act` do comando DecidePause.
    pub act: String,
    pub target_id: String,
    pub target_version: i64,
    pub label: String,
    pub primary: bool,
    /// O descarte pede motivo.
    pub needs_reason: bool,
    /// Por que o botão não serve agora; vazio quando serve.
    pub blocker: String,
}

/// Ordem de início (issue 27). Datas e valores já formatados; datas do formulário no
/// formato do calendário (AAAA-MM-DD); os ids servem aos comandos.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct StartOrderView {
    /// O contrato está formalizado: a ordem de início existe a partir daqui.
    pub available: bool,
    pub note: String,
    pub orders: Vec<StartOrderItemView>,
    pub can_prepare: bool,
    /// Por que não dá para preparar agora e como resolver.
    pub prepare_blocker: String,
    /// Documentos da categoria Contrato, assinados, que podem sustentar a ordem.
    pub documents: Vec<DocumentChoice>,
    /// Prazo pactuado no contrato, como foi escrito.
    pub term: String,
    /// Início do cronograma aprovado, sugerido para o início da execução.
    pub planned_start: String,
    pub today: String,
    pub ruleset: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct StartOrderItemView {
    pub id: String,
    pub version: i64,
    pub number: i32,
    pub title: String,
    /// draft, authorized, discarded.
    pub state: String,
    pub state_label: String,
    pub issued_on: String,
    pub start: String,
    pub end: String,
    /// Prazo pactuado e dias corridos equivalentes.
    pub term: String,
    /// Contrato e cronograma que a ordem autoriza, com código e versão.
    pub scope: String,
    pub parties: Vec<String>,
    pub value: String,
    pub validity: String,
    pub document: String,
    /// O que impede autorizar agora, cada item com a saída real.
    pub pending: Vec<String>,
    pub can_authorize: bool,
    pub authorize_blocker: String,
    pub can_discard: bool,
    pub prepared: String,
    pub decided: String,
    pub discard_reason: String,
}

/// Cronograma contratual (issue 26). Valores e datas já formatados; percentuais das células
/// também em texto com ponto, para o formulário; os ids servem aos comandos.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct ScheduleView {
    /// O contrato está formalizado: o cronograma contratual existe a partir daqui.
    pub available: bool,
    pub note: String,
    /// Política de calendário do contrato, dita antes das datas.
    pub calendar: String,
    pub versions: Vec<ScheduleVersionView>,
    /// Original, vigente e proposta lado a lado, por período.
    pub comparison: Vec<ComparisonRow>,
    pub comparison_heads: Vec<String>,
    pub can_open: bool,
    /// Abrir agora é o cronograma zero.
    pub open_zero: bool,
    pub open_blocker: String,
    /// Instrumentos assinados da referência que podem sustentar novo término.
    pub documents: Vec<DocumentChoice>,
    /// Datas no formato do calendário (AAAA-MM-DD) para o formulário da reprogramação.
    pub current_end: String,
    pub valid_to: String,
    pub today: String,
    pub ruleset: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct ScheduleVersionView {
    pub id: String,
    pub version: i64,
    pub number: i32,
    pub title: String,
    /// original_current, original, current, superseded, zero_draft, proposal, discarded.
    pub role: String,
    pub role_label: String,
    pub calendar: String,
    pub start: String,
    pub end: String,
    pub days: String,
    pub effective_from: String,
    pub reason: String,
    pub memory: String,
    pub instrument: String,
    /// Contrato e versão em que a versão foi aberta.
    pub reference: String,
    pub base_total: String,
    pub periods: Vec<SchedulePeriodView>,
    pub groups: Vec<ScheduleGroupView>,
    pub milestones: Vec<String>,
    pub issues: Vec<String>,
    pub opened: String,
    pub decided: String,
    pub can_edit: bool,
    pub can_approve: bool,
    pub approve_blocker: String,
    pub can_discard: bool,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct SchedulePeriodView {
    pub label: String,
    pub start: String,
    pub end: String,
    pub days: i32,
    pub residual: bool,
    /// Encerrado até a vigência da reprogramação: fica como na versão anterior.
    pub frozen: bool,
    pub total: String,
    /// Percentual financeiro acumulado, com duas casas.
    pub cumulative: String,
    /// O mesmo, em texto com ponto, para o gráfico.
    pub cumulative_value: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct ScheduleGroupView {
    pub id: String,
    pub title: String,
    pub base: String,
    pub closure: String,
    pub closed: bool,
    pub cells: Vec<ScheduleCellView>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct ScheduleCellView {
    /// Percentual com ponto, para o formulário.
    pub percent: String,
    pub percent_label: String,
    pub amount: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct ComparisonRow {
    pub period: String,
    /// Uma coluna por versão comparada, na ordem de `comparison_heads`.
    pub values: Vec<String>,
}

/// Estrutura do preço global (issue 25). Valores já formatados; os ids servem aos comandos.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct StagesView {
    /// O regime do contrato é preço global.
    pub global: bool,
    /// Como o regime mede, dito antes de qualquer percentual.
    pub regime_note: String,
    pub groups: Vec<StageGroupView>,
    /// Soma exata dos valores-base das etapas.
    pub total: String,
    /// Soma dos serviços contratados, para conferência.
    pub contract_total: String,
    pub closes: bool,
    /// O que impede habilitar a medição por etapas.
    pub issues: Vec<String>,
    /// Congelamento depois da primeira medição e caminho do suplemento formal.
    pub freeze_note: String,
    pub can_edit: bool,
    pub ruleset: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct StageGroupView {
    pub work: String,
    pub title: String,
    pub base: String,
    /// Soma dos pesos das etapas do grupo.
    pub weight: String,
    pub stages: Vec<StageView>,
    /// Itens ligados direto ao grupo, sem etapa: impedem a medição.
    pub loose_items: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct StageView {
    pub id: String,
    pub version: i64,
    pub title: String,
    pub base: String,
    /// Peso no preço global, com duas casas.
    pub weight: String,
    /// O peso desta etapa recebeu o resíduo do arredondamento (cálculos 10).
    pub weight_residual: bool,
    pub criterion: String,
    pub items: Vec<StageItemView>,
    pub issues: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct StageItemView {
    pub code: String,
    pub description: String,
    pub total: String,
    /// Participação informativa do item na etapa; não soma ao contrato.
    pub share: String,
    pub share_residual: bool,
}

/// Serviços contratados (issue 24). Valores já formatados para exibição; os ids servem
/// aos comandos.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct ServicesView {
    pub works: Vec<WorkServices>,
    pub incidences: Vec<IncidenceView>,
    /// Títulos com itens com preço: valor = código, rótulo = código e nome.
    pub titles: Vec<Choice>,
    pub units: Vec<String>,
    pub total: String,
    pub executed: String,
    pub balance: String,
    /// Itens digitados sem justificativa.
    pub pending_notes: Vec<String>,
    /// Somas das dimensões por unidade (CT-08).
    pub dimension_totals: Vec<String>,
    pub ruleset: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct WorkServices {
    pub link_id: String,
    pub work_id: String,
    pub work: String,
    pub total: String,
    pub base: String,
    pub reconciled: bool,
    pub participation: String,
    /// A participação desta obra recebeu o resíduo do arredondamento (cálculos 10).
    #[serde(default)]
    pub participation_residual: bool,
    pub dimensions: Vec<DimensionView>,
    pub items: Vec<ServiceView>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct DimensionView {
    pub unit: String,
    pub quantity: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct ServiceView {
    pub id: String,
    pub title: String,
    pub code: String,
    pub description: String,
    pub unit: String,
    pub quantity: String,
    pub unit_price: String,
    pub total: String,
    pub price_date: String,
    /// De onde veio o item: orçamento e revisão, ou proposta, e a origem do preço.
    pub origin: String,
    pub note: String,
    pub issues: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct IncidenceView {
    pub id: String,
    pub version: i64,
    pub list_version: i32,
    pub input: IncidenceInput,
    pub rate_label: String,
    pub base: String,
    pub total: String,
    pub shares: Vec<ShareView>,
    pub issues: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct ShareView {
    pub work: String,
    pub percent: String,
    pub amount: String,
    /// Esta parcela recebeu o centavo que sobrou do rateio (cálculos 10).
    #[serde(default)]
    pub residual: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct ContractState {
    pub current_user_email: String,
    pub organization: Option<OrganizationSummary>,
    pub context_version: i64,
    pub contracts: Vec<ContractSummary>,
    /// Referências de contrato em que a pessoa gere e ainda não há contrato.
    pub creatable: Vec<Choice>,
    pub selected: Option<String>,
    pub abilities: ContractAbilities,
    pub detail: Option<ContractDetail>,
    pub parties: Vec<PartyView>,
    pub perspectives: Vec<Choice>,
    pub kinds: Vec<Choice>,
    pub regimes: Vec<Choice>,
    pub term_units: Vec<Choice>,
    pub readjust_kinds: Vec<Choice>,
    pub calendar_policies: Vec<Choice>,
    pub ruleset: String,
    pub today: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct ContractResponse {
    pub state: ContractState,
    pub csrf: String,
    pub message: String,
    pub replayed: bool,
    pub subject: Option<String>,
}
