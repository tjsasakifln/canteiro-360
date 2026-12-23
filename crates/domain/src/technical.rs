//! ART, RRT, licenças e obrigações técnicas (issue 14; RT-04, ORC24, ORC25, BR11 a BR13).
//!
//! - cada registro declara as atividades técnicas que cobre (orçamento, projeto, execução,
//!   fiscalização); uma atividade nunca satisfaz outra automaticamente (RT-04);
//! - o registro só compõe um evento na data do evento: período do registro, situação,
//!   documento anexado, profissional ativo e atuação designada que contenha a data;
//!   atuação encerrada só volta a valer por nova atuação (critério 2);
//! - a ausência do campo no formulário histórico do SICOP (SIC-012) é só uma nota; não
//!   aplicabilidade exige norma, cláusula de contrato ou exceção aprovada por outra pessoa
//!   (ORC25, critério 3);
//! - substituir cria outro registro e a ligação com data de efeito; o anterior conserva
//!   número, profissional e período (critério 4);
//! - nada aqui afirma autenticação ou regularidade perante o conselho: consulta ao
//!   conselho é ato humano registrado com fonte, data e evidência.
//!
//! Funções puras, sem relógio nem banco; o servidor avalia e o navegador só exibe.
use crate::CivilDate;
use crate::parties::Council;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Versão do catálogo de fontes e regras; gravada em cada registro, exigência e exceção.
pub const RULESET: &str = "RT-BR-2026.12";
pub const MIN_JUSTIFICATION: usize = 40;
/// Dias de antecedência dos alertas de vencimento.
pub const ALERT_DAYS: i64 = 30;

macro_rules! labelled {
    ($(#[$meta:meta])* $name:ident { $($variant:ident = $wire:literal : $label:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, Hash, Ord, PartialEq, PartialOrd)]
        #[serde(rename_all = "snake_case")]
        pub enum $name { $($variant),+ }
        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];
            pub const fn as_str(self) -> &'static str {
                match self { $(Self::$variant => $wire),+ }
            }
            pub const fn label(self) -> &'static str {
                match self { $(Self::$variant => $label),+ }
            }
            pub fn parse(value: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|v| v.as_str() == value)
            }
        }
    };
}

labelled!(
    /// Natureza do registro técnico.
    RecordKind {
        Art = "art": "ART",
        Rrt = "rrt": "RRT",
        License = "license": "Licença ou alvará",
        Insurance = "insurance": "Seguro",
        Guarantee = "guarantee": "Garantia",
        Cno = "cno": "CNO (dado de apoio)",
    }
);
impl RecordKind {
    /// ART e RRT exigem conselho, profissional e UF do registro.
    pub const fn professional(self) -> bool {
        matches!(self, Self::Art | Self::Rrt)
    }
    /// Conselho que registra o documento: ART no sistema CONFEA/CREA, RRT no CAU.
    pub const fn council(self) -> Option<Council> {
        match self {
            Self::Art => Some(Council::Crea),
            Self::Rrt => Some(Council::Cau),
            _ => None,
        }
    }
    /// Seguro e garantia podem informar o valor segurado ou garantido.
    pub const fn amount(self) -> bool {
        matches!(self, Self::Insurance | Self::Guarantee)
    }
}

labelled!(
    /// Atividade técnica. Uma não substitui a outra.
    Activity {
        Budget = "budget": "Orçamento",
        Design = "design": "Projeto",
        Execution = "execution": "Execução",
        Supervision = "supervision": "Fiscalização",
    }
);

labelled!(
    /// O que a exigência pede.
    Requirement {
        ArtOrRrt = "art_or_rrt": "ART ou RRT",
        Art = "art": "ART",
        Rrt = "rrt": "RRT",
        License = "license": "Licença ou alvará",
        Insurance = "insurance": "Seguro",
        Guarantee = "guarantee": "Garantia",
        Cno = "cno": "CNO",
        Designation = "designation": "Profissional designado para a atividade",
    }
);
impl Requirement {
    pub fn accepts(self, kind: RecordKind) -> bool {
        match self {
            Self::ArtOrRrt => matches!(kind, RecordKind::Art | RecordKind::Rrt),
            Self::Art => kind == RecordKind::Art,
            Self::Rrt => kind == RecordKind::Rrt,
            Self::License => kind == RecordKind::License,
            Self::Insurance => kind == RecordKind::Insurance,
            Self::Guarantee => kind == RecordKind::Guarantee,
            Self::Cno => kind == RecordKind::Cno,
            Self::Designation => false,
        }
    }
}

labelled!(
    /// Evento em que a exigência é conferida. Os módulos de orçamento, execução, medição
    /// e aceite (issues 18, 21, 34, 39) chamam a avaliação no próprio evento.
    Gate {
        BudgetFinalize = "budget_finalize": "Finalizar orçamento",
        BudgetApprove = "budget_approve": "Aprovar orçamento",
        ExecutionStart = "execution_start": "Início da execução",
        Measurement = "measurement": "Medição",
        TechnicalAccept = "technical_accept": "Aceite técnico",
    }
);

labelled!(
    /// Origem da exigência. Referência do SICOP não é origem de obrigação em contrato
    /// privado: a empresa define a exigência por norma, contrato ou política própria.
    Origin {
        LegalReference = "legal_reference": "Norma",
        Contract = "contract": "Contrato",
        InternalPolicy = "internal_policy": "Política da empresa",
    }
);

labelled!(
    /// Fundamento da não aplicabilidade.
    BasisKind {
        LegalNotApplicable = "legal_not_applicable": "A norma não exige nesta atividade",
        ContractNotApplicable = "contract_not_applicable": "O contrato não exige",
        PrivateException = "private_exception": "Exceção aprovada pela empresa",
    }
);

labelled!(RecordStatus {
    Active = "active": "Em vigor",
    Ended = "ended": "Encerrado",
    Invalidated = "invalidated": "Invalidado",
});

labelled!(
    /// Ligação entre registros (BR11): substituição, corresponsabilidade, participação
    /// técnica e subcontratação.
    Relation {
        Substitutes = "substitutes": "Substitui",
        CoResponsibility = "co_responsibility": "Corresponsabilidade",
        Participation = "participation": "Participação técnica",
        Subcontract = "subcontract": "Subcontratação",
    }
);

labelled!(ExceptionStatus {
    Requested = "requested": "Aguardando aprovação",
    Approved = "approved": "Aprovada",
    Rejected = "rejected": "Recusada",
    Revoked = "revoked": "Revogada",
});

labelled!(
    /// Natureza da fonte registrada no catálogo.
    SourceNature {
        LegalNorm = "legal_norm": "Norma",
        OfficialRegistry = "official_registry": "Cadastro oficial",
        SicopReference = "sicop_reference": "Referência SICOP (formulário)",
        ProductPolicy = "product_policy": "Política do Canteiro 360",
    }
);

/// Fonte registrada. `verified` diz se o texto foi conferido na fonte oficial nesta
/// versão do catálogo; a localização sem conferência vem da matriz de rastreabilidade.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Source {
    pub code: &'static str,
    pub issuer: &'static str,
    pub act: &'static str,
    pub location: &'static str,
    pub url: &'static str,
    pub nature: SourceNature,
    pub verified: bool,
}

/// Catálogo da versão [`RULESET`]. Mudança de norma cria nova versão, sem reescrever o
/// que já foi gravado.
pub const SOURCES: &[Source] = &[
    Source {
        code: "CONFEA-1137-2023",
        issuer: "CONFEA",
        act: "Resolução 1.137/2023 (ART)",
        location: "arts. 2º e 27 a 30, conforme a matriz; texto pendente de conferência",
        url: "https://normativos.confea.org.br/Ementas/Visualizar?id=76099",
        nature: SourceNature::LegalNorm,
        verified: false,
    },
    Source {
        code: "CAU-91-184-2019",
        issuer: "CAU/BR",
        act: "Resolução 91, consolidada pela Resolução 184/2019 (RRT)",
        location: "art. 2º, conforme a matriz; texto pendente de conferência",
        url: "https://transparencia.caubr.gov.br/resolucao91/",
        nature: SourceNature::LegalNorm,
        verified: false,
    },
    Source {
        code: "RFB-CNO",
        issuer: "Receita Federal",
        act: "Cadastro Nacional de Obras",
        location: "informações da obra e dos responsáveis",
        url: "https://www.gov.br/receitafederal/pt-br/assuntos/construcao-civil/cno/cno",
        nature: SourceNature::OfficialRegistry,
        verified: false,
    },
    Source {
        code: "SIC-012",
        issuer: "SICOP/SC",
        act: "Orientação de cadastro no módulo de Orçamentos",
        location: "pp. 1-2",
        url: "https://www.sicop.sc.gov.br/download/sicop/Modulo_de_Orcamento_Orientacao_de_preenchimento.pdf",
        nature: SourceNature::SicopReference,
        verified: true,
    },
    Source {
        code: "SIC-013",
        issuer: "SICOP/SC",
        act: "Orientação de cadastro de ART e RRT",
        location: "pp. 1-3",
        url: "https://www.sicop.sc.gov.br/download/sicop/passo_a_passo_cadastro_de_arts.pdf",
        nature: SourceNature::SicopReference,
        verified: true,
    },
    Source {
        code: "SIC-048",
        issuer: "SICOP/SC",
        act: "Pacote de alteração 01/2016",
        location: "p. 4 física, exigência na aprovação do orçamento",
        url: "https://www.sicop.sc.gov.br/download/sicop/Evolucao_01_2016.pdf",
        nature: SourceNature::SicopReference,
        verified: true,
    },
    Source {
        code: "C360-RT04",
        issuer: "Canteiro 360",
        act: "Regra RT-04 do produto",
        location: "docs/regras/contratos.md, RT-04",
        url: "",
        nature: SourceNature::ProductPolicy,
        verified: true,
    },
    Source {
        code: "C360-ORC25",
        issuer: "Canteiro 360",
        act: "Regra ORC25 do produto",
        location: "docs/regras/orcamentos-medicoes.md, ORC25",
        url: "",
        nature: SourceNature::ProductPolicy,
        verified: true,
    },
];

pub fn source(code: &str) -> Option<&'static Source> {
    SOURCES.iter().find(|s| s.code == code)
}

/// Fonte que pode fundamentar a origem informada.
pub fn origin_accepts(origin: Origin, source: &Source) -> bool {
    match origin {
        Origin::LegalReference => matches!(
            source.nature,
            SourceNature::LegalNorm | SourceNature::OfficialRegistry
        ),
        // Contrato e política própria citam a cláusula ou a regra interna; a fonte do
        // catálogo é opcional e nunca é do SICOP.
        Origin::Contract | Origin::InternalPolicy => source.nature != SourceNature::SicopReference,
    }
}

#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum TechnicalError {
    #[error("{0}")]
    Text(&'static str),
    #[error(
        "O número informado parece provisório ou de teste. Informe o número que consta no documento emitido."
    )]
    PlaceholderNumber,
    #[error(
        "Use no número de 4 a 40 letras sem acento, números, ponto, barra ou hífen, como consta no documento."
    )]
    NumberFormat,
    #[error(
        "ART é registrada no sistema CONFEA/CREA e RRT no CAU. Escolha um profissional com registro no conselho correspondente."
    )]
    CouncilMismatch,
    #[error("Informe a UF do conselho em que o registro foi feito.")]
    CouncilUf,
    #[error("Escolha ao menos uma atividade coberta pelo registro.")]
    Activities,
    #[error("A data final não pode ser anterior à inicial.")]
    Period,
    #[error(
        "A ausência do campo no formulário do SICOP não dispensa a obrigação. Informe a norma, a cláusula do contrato ou peça uma exceção aprovada pela empresa."
    )]
    SicopNotLegalBasis,
    #[error(
        "Explique, com ao menos 40 caracteres, por que a obrigação não se aplica a esta atividade e indique o fundamento. Textos como \"não se aplica\" ou \"dispensado\" não bastam."
    )]
    GenericJustification,
    #[error(
        "Para norma, escolha a fonte no catálogo e informe o artigo ou o trecho; para contrato, escolha o documento do contrato e informe a cláusula."
    )]
    Basis,
    #[error(
        "A fonte escolhida não serve para esta origem. Fontes do SICOP não criam nem dispensam obrigação."
    )]
    SourceNature,
    #[error("Informe o valor com até duas casas decimais, sem sinal negativo.")]
    Amount,
    #[error("Valor segurado ou garantido só se aplica a seguro e garantia.")]
    AmountKind,
}

/// Texto de uma linha entre `min` e `max` caracteres, sem controles.
pub fn line(
    value: &str,
    min: usize,
    max: usize,
    message: &'static str,
) -> Result<String, TechnicalError> {
    let value = value.trim();
    if !(min..=max).contains(&value.chars().count()) || value.chars().any(char::is_control) {
        return Err(TechnicalError::Text(message));
    }
    Ok(value.to_owned())
}

/// Número do documento: como digitado (maiúsculas, sem espaços nas pontas) e a forma
/// normalizada, só letras e números, usada para encontrar duplicidade.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RecordNumber {
    pub shown: String,
    pub normalized: String,
}

const PLACEHOLDER_WORDS: [&str; 9] = [
    "TESTE",
    "TEST",
    "XXX",
    "EXEMPLO",
    "FICTICIO",
    "PROVISORIO",
    "SEMNUMERO",
    "PENDENTE",
    "AGUARDANDO",
];

fn sequential(digits: &[u8]) -> bool {
    digits.len() >= 4
        && (digits.windows(2).all(|w| w[1] == w[0] + 1)
            || digits.windows(2).all(|w| w[0] == w[1] + 1))
}

/// Recusa marcadores: só um caractere repetido, sequência simples, palavras de teste e
/// números curtos demais. Não promete detectar fraude: impede o atalho óbvio.
pub fn record_number(value: &str) -> Result<RecordNumber, TechnicalError> {
    let shown: String = value
        .trim()
        .to_uppercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("");
    if !(4..=40).contains(&shown.len())
        || !shown
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'/' | b'-'))
    {
        return Err(TechnicalError::NumberFormat);
    }
    let normalized: String = shown.chars().filter(char::is_ascii_alphanumeric).collect();
    if normalized.len() < 4 {
        return Err(TechnicalError::NumberFormat);
    }
    let bytes = normalized.as_bytes();
    let digits: Vec<u8> = bytes
        .iter()
        .filter(|b| b.is_ascii_digit())
        .map(|b| b - b'0')
        .collect();
    let same = bytes.iter().all(|b| *b == bytes[0]);
    let only_digits = digits.len() == bytes.len();
    // Todos os dígitos iguais, ou todos menos um (0000000001), com poucas letras.
    let dominant = (0..10u8)
        .map(|d| digits.iter().filter(|x| **x == d).count())
        .max()
        .unwrap_or(0);
    let repeated_digits = !digits.is_empty()
        && (dominant == digits.len() || (digits.len() >= 6 && dominant + 1 >= digits.len()));
    if same
        || (only_digits && sequential(&digits))
        || (repeated_digits && digits.len() + 4 >= bytes.len() && digits.len() >= 4)
        || PLACEHOLDER_WORDS.iter().any(|w| normalized.contains(w))
        || ["NA", "SN", "NAOSEAPLICA"].contains(&normalized.as_str())
    {
        return Err(TechnicalError::PlaceholderNumber);
    }
    Ok(RecordNumber { shown, normalized })
}

const GENERIC: [&str; 12] = [
    "nao se aplica",
    "n/a",
    "na",
    "dispensado",
    "dispensada",
    "conforme sicop",
    "ok",
    "sem necessidade",
    "nao precisa",
    "nao e necessario",
    "isento",
    "nao exigido",
];

fn fold(value: &str) -> String {
    value
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' | 'Á' | 'À' | 'Â' | 'Ã' => 'a',
            'é' | 'ê' | 'É' | 'Ê' => 'e',
            'í' | 'Í' => 'i',
            'ó' | 'ô' | 'õ' | 'Ó' | 'Ô' | 'Õ' => 'o',
            'ú' | 'Ú' => 'u',
            'ç' | 'Ç' => 'c',
            other => other.to_ascii_lowercase(),
        })
        .collect()
}

/// Justificativa de exceção: ao menos 40 caracteres e não só uma frase genérica.
pub fn justification(value: &str) -> Result<String, TechnicalError> {
    let value = value.trim();
    if value.chars().any(|c| c.is_control() && c != '\n')
        || value.chars().count() > 2000
        || value.chars().count() < MIN_JUSTIFICATION
    {
        return Err(TechnicalError::GenericJustification);
    }
    let folded = fold(value);
    let mut words: Vec<&str> = folded
        .split(|c: char| !c.is_alphanumeric() && c != '/')
        .filter(|w| !w.is_empty())
        .collect();
    words.dedup();
    let rest = format!(" {} ", words.join(" "));
    let stripped = GENERIC.iter().fold(rest, |acc, g| {
        let pattern = format!(" {g} ");
        let mut acc = acc;
        while acc.contains(&pattern) {
            acc = acc.replace(&pattern, " ");
        }
        acc
    });
    let meaningful = stripped
        .split_whitespace()
        .filter(|w| w.chars().count() > 3)
        .count();
    if meaningful < 5 {
        return Err(TechnicalError::GenericJustification);
    }
    Ok(value.replace("\r\n", "\n"))
}

/// Fundamento da não aplicabilidade, conferido antes da aprovação.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Basis<'a> {
    pub kind: BasisKind,
    pub source_code: Option<&'a str>,
    pub location: &'a str,
    pub document: bool,
}

pub fn validate_basis(basis: &Basis<'_>) -> Result<(), TechnicalError> {
    let source = basis.source_code.filter(|c| !c.is_empty());
    if let Some(code) = source {
        let found = self::source(code).ok_or(TechnicalError::Basis)?;
        if found.nature == SourceNature::SicopReference || code.starts_with("SIC-") {
            return Err(TechnicalError::SicopNotLegalBasis);
        }
    }
    let location = basis.location.trim().chars().count();
    match basis.kind {
        BasisKind::LegalNotApplicable => {
            let found = source.and_then(self::source).ok_or(TechnicalError::Basis)?;
            if found.nature != SourceNature::LegalNorm || !(3..=200).contains(&location) {
                return Err(TechnicalError::Basis);
            }
        }
        BasisKind::ContractNotApplicable => {
            if !basis.document || !(3..=200).contains(&location) {
                return Err(TechnicalError::Basis);
            }
        }
        BasisKind::PrivateException => {
            if location > 200 {
                return Err(TechnicalError::Basis);
            }
        }
    }
    Ok(())
}

/// Registro como gravado, para avaliar um evento.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RecordFacts {
    pub id: Uuid,
    pub kind: RecordKind,
    pub number: String,
    pub professional: Option<Uuid>,
    pub council: Option<Council>,
    pub activities: Vec<Activity>,
    pub valid_from: CivilDate,
    pub valid_until: Option<CivilDate>,
    pub registered_on: Option<CivilDate>,
    pub status: RecordStatus,
    pub ended_on: Option<CivilDate>,
    pub document: bool,
    /// Data a partir da qual outro registro o substitui.
    pub substituted_on: Option<(CivilDate, Uuid)>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DesignationFacts {
    pub id: Uuid,
    pub professional: Uuid,
    pub activity: Activity,
    pub starts_on: CivilDate,
    pub ends_on: Option<CivilDate>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProfessionalFacts {
    pub id: Uuid,
    pub active: bool,
    pub council: Option<Council>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ObligationFacts {
    pub id: Uuid,
    pub version: i64,
    pub requirement: Requirement,
    pub activity: Activity,
    pub gate: Gate,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExceptionFacts {
    pub id: Uuid,
    pub obligation: Uuid,
    pub obligation_version: i64,
    pub status: ExceptionStatus,
    pub valid_until: Option<CivilDate>,
    /// Dia da decisão (São Paulo): a exceção não vale para datas anteriores a ele.
    pub decided_on: Option<CivilDate>,
    /// Dia da revogação: a exigência volta a valer para datas a partir dele.
    pub revoked_on: Option<CivilDate>,
}

/// O que falta para a exigência valer na data do evento.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum Gap {
    MissingRecord,
    ActivityMismatch(Vec<Activity>),
    OutOfPeriod,
    RecordEnded(CivilDate),
    RecordInvalidated,
    Substituted(CivilDate),
    DocumentMissing,
    CouncilMismatch,
    ProfessionalInactive,
    MissingDesignation,
    DesignationEnded(CivilDate),
    ExceptionExpired(CivilDate),
}

impl Gap {
    /// Frase acionável: o que falta e como resolver.
    pub fn text(&self, activity: Activity) -> String {
        let a = activity.label().to_lowercase();
        match self {
            Self::MissingRecord => format!(
                "Não há registro para a atividade {a}. Cadastre o documento técnico com essa atividade."
            ),
            Self::ActivityMismatch(found) => format!(
                "O registro existente cobre {}. A exigência é de {a}; uma atividade não substitui a outra. Cadastre o registro da atividade correta.",
                activities_text(found)
            ),
            Self::OutOfPeriod => "A data do evento está fora do período do registro. Cadastre o registro que cobre essa data.".into(),
            Self::RecordEnded(on) => format!(
                "O registro foi encerrado em {}. Cadastre o registro que vale a partir dessa data.",
                show_date(*on)
            ),
            Self::RecordInvalidated => "O registro foi invalidado e não comprova a exigência. Cadastre o registro correto.".into(),
            Self::Substituted(on) => format!(
                "O registro foi substituído a partir de {}. A exigência passa a depender do registro substituto.",
                show_date(*on)
            ),
            Self::DocumentMissing => "O registro está sem o documento anexado. Anexe o arquivo aceito na página de documentos e vincule-o ao registro.".into(),
            Self::CouncilMismatch => "O conselho do profissional não corresponde ao tipo do registro. ART é do sistema CONFEA/CREA e RRT do CAU.".into(),
            Self::ProfessionalInactive => "O profissional do registro está inativo no cadastro. Reative o cadastro ou registre outro profissional.".into(),
            Self::MissingDesignation => format!(
                "Nenhum profissional está designado para {a} nesta data. Designe a atuação do profissional responsável."
            ),
            Self::DesignationEnded(on) => format!(
                "A atuação do profissional terminou em {}. Crie uma nova atuação para usá-lo a partir dessa data.",
                show_date(*on)
            ),
            Self::ExceptionExpired(on) => format!(
                "A exceção aprovada valeu até {}. A exigência voltou a valer; peça nova exceção ou cumpra a exigência.",
                show_date(*on)
            ),
        }
    }
}

pub fn activities_text(list: &[Activity]) -> String {
    let labels: Vec<String> = list.iter().map(|a| a.label().to_lowercase()).collect();
    match labels.len() {
        0 => "nenhuma atividade".into(),
        1 => labels[0].clone(),
        _ => {
            let (last, rest) = labels.split_last().unwrap_or((&labels[0], &[]));
            format!("{} e {last}", rest.join(", "))
        }
    }
}

pub fn show_date(date: CivilDate) -> String {
    date.as_naive_date().format("%d/%m/%Y").to_string()
}

/// Aviso do prazo de registro (BR12), sem bloquear nem apagar.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Timeliness {
    Timely,
    /// Registrado depois da data do evento de início.
    Late(CivilDate),
    /// Prazo depende do grupo de atividade da norma do CAU; o sistema não calcula.
    NotComputed(&'static str),
    /// Registro gravado sem a data de registro (antes da revisão 014, M-3).
    NotChecked,
}

pub fn timeliness(record: &RecordFacts, activity: Activity, event_on: CivilDate) -> Timeliness {
    let starts = record.kind == RecordKind::Art
        || (record.kind == RecordKind::Rrt && activity == Activity::Execution);
    if record.kind == RecordKind::Rrt && activity != Activity::Execution {
        return Timeliness::NotComputed("CAU-91-184-2019");
    }
    match record.registered_on {
        Some(on) if starts && on > event_on => Timeliness::Late(on),
        None if starts => Timeliness::NotChecked,
        _ => Timeliness::Timely,
    }
}

impl Timeliness {
    pub fn text(&self) -> Option<String> {
        match self {
            Self::Timely => None,
            Self::Late(on) => Some(format!(
                "Registrado em {}, depois do início da atividade. O registro continua guardado; confira a regularização com o conselho.",
                show_date(*on)
            )),
            Self::NotChecked => Some(
                "Data de registro não informada; não foi possível conferir a tempestividade. Confira a data no documento do conselho.".into(),
            ),
            Self::NotComputed(_) => Some(
                "O prazo do RRT desta atividade segue as condições do art. 2º da Resolução CAU 91 (texto pendente de conferência). Confira na fonte.".into(),
            ),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Outcome {
    Satisfied {
        record: Option<Uuid>,
        designation: Option<Uuid>,
        notice: Option<String>,
    },
    Excepted(Uuid),
    Pending(Vec<Gap>),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Evaluated {
    pub obligation: Uuid,
    pub outcome: Outcome,
    /// Bloqueia o evento; senão é aviso (exigência de evento posterior, ORC25).
    pub blocking: bool,
}

/// Tudo o que a avaliação de uma referência considera.
#[derive(Clone, Debug, Default)]
pub struct Facts {
    pub obligations: Vec<ObligationFacts>,
    pub records: Vec<RecordFacts>,
    pub designations: Vec<DesignationFacts>,
    pub professionals: Vec<ProfessionalFacts>,
    pub exceptions: Vec<ExceptionFacts>,
}

fn designation_gaps(
    facts: &Facts,
    professional: Option<Uuid>,
    activity: Activity,
    on: CivilDate,
) -> Result<Uuid, Gap> {
    let mut ended = None;
    for d in facts
        .designations
        .iter()
        .filter(|d| d.activity == activity && professional.is_none_or(|p| p == d.professional))
    {
        if d.starts_on <= on && d.ends_on.is_none_or(|e| on <= e) {
            let active = facts
                .professionals
                .iter()
                .find(|p| p.id == d.professional)
                .is_some_and(|p| p.active);
            if active {
                return Ok(d.id);
            }
        } else if let Some(e) = d.ends_on.filter(|e| *e < on) {
            ended = Some(ended.map_or(e, |x: CivilDate| x.max(e)));
        }
    }
    Err(ended.map_or(Gap::MissingDesignation, Gap::DesignationEnded))
}

fn record_gaps(
    facts: &Facts,
    r: &RecordFacts,
    activity: Activity,
    on: CivilDate,
) -> (Vec<Gap>, Option<Uuid>) {
    let mut gaps = Vec::new();
    if !r.activities.contains(&activity) {
        gaps.push(Gap::ActivityMismatch(r.activities.clone()));
    }
    if r.status == RecordStatus::Invalidated {
        gaps.push(Gap::RecordInvalidated);
    }
    if on < r.valid_from || r.valid_until.is_some_and(|u| u < on) {
        gaps.push(Gap::OutOfPeriod);
    }
    if let Some(end) = r.ended_on.filter(|e| *e < on) {
        gaps.push(Gap::RecordEnded(end));
    }
    if let Some((from, _)) = r.substituted_on.filter(|(from, _)| *from <= on) {
        gaps.push(Gap::Substituted(from));
    }
    if !r.document {
        gaps.push(Gap::DocumentMissing);
    }
    let mut designation = None;
    if r.kind.professional() {
        let professional = facts
            .professionals
            .iter()
            .find(|p| Some(p.id) == r.professional);
        match professional {
            Some(p) if p.council != r.kind.council() || r.council != r.kind.council() => {
                gaps.push(Gap::CouncilMismatch)
            }
            Some(p) if !p.active => gaps.push(Gap::ProfessionalInactive),
            Some(_) => {}
            None => gaps.push(Gap::ProfessionalInactive),
        }
        match designation_gaps(facts, r.professional, activity, on) {
            Ok(id) => designation = Some(id),
            Err(gap) => gaps.push(gap),
        }
    }
    (gaps, designation)
}

fn evaluate_one(facts: &Facts, o: &ObligationFacts, on: CivilDate) -> Outcome {
    let mut expired = None;
    // A exceção vale do dia da decisão até a véspera da revogação (revisão 014, M-2):
    // aprovar hoje não muda o que valia ontem; revogar hoje vale para hoje em diante.
    for e in facts.exceptions.iter().filter(|e| {
        e.obligation == o.id
            && e.obligation_version == o.version
            && match e.status {
                ExceptionStatus::Approved => true,
                ExceptionStatus::Revoked => e.revoked_on.is_some_and(|r| on < r),
                _ => false,
            }
            && e.decided_on.is_none_or(|d| d <= on)
    }) {
        match e.valid_until {
            Some(until) if until < on => {
                expired = Some(expired.map_or(until, |x: CivilDate| x.max(until)))
            }
            _ => return Outcome::Excepted(e.id),
        }
    }
    let mut gaps = if o.requirement == Requirement::Designation {
        match designation_gaps(facts, None, o.activity, on) {
            Ok(id) => {
                return Outcome::Satisfied {
                    record: None,
                    designation: Some(id),
                    notice: None,
                };
            }
            Err(gap) => vec![gap],
        }
    } else {
        let mut best: Option<Vec<Gap>> = None;
        for r in facts
            .records
            .iter()
            .filter(|r| o.requirement.accepts(r.kind))
        {
            let (gaps, designation) = record_gaps(facts, r, o.activity, on);
            if gaps.is_empty() {
                let notice = if o.gate == Gate::ExecutionStart || r.kind == RecordKind::Rrt {
                    timeliness(r, o.activity, on).text()
                } else {
                    None
                };
                return Outcome::Satisfied {
                    record: Some(r.id),
                    designation,
                    notice,
                };
            }
            // Mostra o registro mais próximo: primeiro o da atividade exigida, depois o
            // que tem menos pendências.
            let rank = |g: &[Gap]| {
                (
                    g.iter().any(|x| matches!(x, Gap::ActivityMismatch(_))),
                    g.len(),
                )
            };
            if best.as_ref().is_none_or(|b| rank(&gaps) < rank(b)) {
                best = Some(gaps);
            }
        }
        best.unwrap_or_else(|| vec![Gap::MissingRecord])
    };
    if let Some(until) = expired {
        gaps.insert(0, Gap::ExceptionExpired(until));
    }
    Outcome::Pending(gaps)
}

/// Exigências conferidas no evento, na data informada. Ao finalizar o orçamento, as
/// exigências da aprovação aparecem como aviso (ORC25): podem estar pendentes agora,
/// mas impedem a aprovação.
pub fn evaluate(facts: &Facts, gate: Gate, on: CivilDate) -> Vec<Evaluated> {
    let mut out: Vec<Evaluated> = facts
        .obligations
        .iter()
        .filter_map(|o| {
            let blocking = o.gate == gate;
            let warning = gate == Gate::BudgetFinalize && o.gate == Gate::BudgetApprove;
            (blocking || warning).then(|| Evaluated {
                obligation: o.id,
                outcome: evaluate_one(facts, o, on),
                blocking,
            })
        })
        .collect();
    out.sort_by_key(|e| (!e.blocking, e.obligation));
    out
}

/// Cada exigência no próprio evento, na data informada (lista de pendências).
pub fn evaluate_all(facts: &Facts, on: CivilDate) -> Vec<Evaluated> {
    facts
        .obligations
        .iter()
        .map(|o| Evaluated {
            obligation: o.id,
            outcome: evaluate_one(facts, o, on),
            blocking: true,
        })
        .collect()
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GateDecision {
    pub allowed: bool,
    pub blockers: usize,
    pub warnings: usize,
}

pub fn gate_allows(evaluation: &[Evaluated]) -> GateDecision {
    let pending = |e: &&Evaluated| matches!(e.outcome, Outcome::Pending(_));
    let blockers = evaluation
        .iter()
        .filter(pending)
        .filter(|e| e.blocking)
        .count();
    let warnings = evaluation
        .iter()
        .filter(pending)
        .filter(|e| !e.blocking)
        .count();
    GateDecision {
        allowed: blockers == 0,
        blockers,
        warnings,
    }
}

/// Alerta de vencimento ou substituição, sem afirmar autenticação pelo conselho.
pub fn expiry_text(what: &str, until: CivilDate, today: CivilDate) -> Option<String> {
    let days = (until.as_naive_date() - today.as_naive_date()).num_days();
    if days > ALERT_DAYS {
        return None;
    }
    Some(if days < 0 {
        format!(
            "{what} venceu em {}. Envie o documento renovado ou registre a substituição.",
            show_date(until)
        )
    } else if days == 0 {
        format!(
            "{what} vence hoje ({}). Envie o documento renovado ou registre a substituição.",
            show_date(until)
        )
    } else {
        format!(
            "{what} vence em {} ({days} dias). Envie o documento renovado ou registre a substituição.",
            show_date(until)
        )
    })
}

/// Período coerente; a data final é opcional.
pub fn period(from: CivilDate, until: Option<CivilDate>) -> Result<(), TechnicalError> {
    if until.is_some_and(|u| u < from) {
        return Err(TechnicalError::Period);
    }
    Ok(())
}

/// Conselho do profissional coerente com o tipo do registro.
pub fn council_matches(
    kind: RecordKind,
    professional: Option<Council>,
) -> Result<(), TechnicalError> {
    match kind.council() {
        Some(c) if professional != Some(c) => Err(TechnicalError::CouncilMismatch),
        _ => Ok(()),
    }
}
