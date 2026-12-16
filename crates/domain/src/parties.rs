//! Partes (clientes e fornecedores), profissionais e identificadores fiscais (issue 11).
//!
//! - CNPJ com 14 posições: as 12 primeiras em `0-9A-Z`, as 2 finais numéricas, com
//!   dígitos verificadores pelo valor `código ASCII - 48` (BR01, IN RFB 2.229/2024).
//!   CNPJs numéricos existentes continuam válidos. Nunca convertido em número.
//! - CPF com 11 dígitos e zeros iniciais preservados (BR02).
//! - Os erros não repetem o valor informado: documentos não aparecem em mensagens.
//!
//! O mesmo código valida no navegador, no servidor, na importação e na exportação.
use serde::{Deserialize, Serialize};
use std::fmt;

/// Falhas de validação em português, sem ecoar o documento informado.
#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum IdentityError {
    #[error(
        "CNPJ inválido. Confira as 14 posições: as 12 primeiras podem ter letras e números; as 2 últimas são números."
    )]
    CnpjFormat,
    #[error(
        "CNPJ inválido. Os dígitos verificadores não correspondem às demais posições; confira a digitação."
    )]
    CnpjCheckDigits,
    #[error("CPF inválido. Informe os 11 números do CPF.")]
    CpfFormat,
    #[error(
        "CPF inválido. Os dígitos verificadores não correspondem aos demais números; confira a digitação."
    )]
    CpfCheckDigits,
    #[error("Este documento é uma sequência sem inscrição possível. Confira a digitação.")]
    Trivial,
    #[error("Selecione a UF pela sigla de duas letras.")]
    Uf,
    #[error("Informe o CEP com 8 números, ou deixe em branco se não houver CEP.")]
    Cep,
    #[error("Informe o registro no conselho com até 30 letras, números, ponto, barra ou hífen.")]
    Registration,
    #[error("Informe o código do banco com 3 números (código de compensação).")]
    BankCode,
    #[error("Informe a agência com até 5 números e, se houver, o dígito após o hífen.")]
    Branch,
    #[error("Informe o número da conta com até 20 números e o dígito verificador, que pode ser X.")]
    Account,
}

fn compact(value: &str) -> String {
    value
        .trim()
        .chars()
        .filter(|c| !matches!(c, '.' | '/' | '-' | ' '))
        .collect()
}

fn check_digit(values: &[u32], first_weight: u32) -> u32 {
    // Pesos do CNPJ: 5..2 e 9..2 (DV1) ou 6..2 e 9..2 (DV2), da esquerda para a direita.
    let mut weight = first_weight;
    let sum: u32 = values
        .iter()
        .map(|v| {
            let current = weight;
            weight = if weight == 2 { 9 } else { weight - 1 };
            v * current
        })
        .sum();
    match sum % 11 {
        0 | 1 => 0,
        r => 11 - r,
    }
}

/// CNPJ normalizado: 14 posições sem pontuação, letras maiúsculas.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Cnpj(String);

impl Cnpj {
    pub fn parse(value: &str) -> Result<Self, IdentityError> {
        let text = compact(value);
        if !text.is_ascii() {
            return Err(IdentityError::CnpjFormat);
        }
        let text = text.to_ascii_uppercase();
        let bytes = text.as_bytes();
        if bytes.len() != 14
            || !bytes[..12]
                .iter()
                .all(|b| b.is_ascii_digit() || b.is_ascii_uppercase())
            || !bytes[12..].iter().all(u8::is_ascii_digit)
        {
            return Err(IdentityError::CnpjFormat);
        }
        let values: Vec<u32> = bytes.iter().map(|b| u32::from(*b) - 48).collect();
        let first = check_digit(&values[..12], 5);
        let second = check_digit(&values[..13], 6);
        if values[12] != first || values[13] != second {
            return Err(IdentityError::CnpjCheckDigits);
        }
        if bytes.iter().all(|b| *b == b'0') {
            return Err(IdentityError::Trivial);
        }
        Ok(Self(text))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
    /// Contém letras: inscrição no formato alfanumérico.
    pub fn is_alphanumeric(&self) -> bool {
        self.0.bytes().any(|b| b.is_ascii_uppercase())
    }
    /// `12.ABC.345/01DE-35`.
    pub fn formatted(&self) -> String {
        let s = &self.0;
        format!(
            "{}.{}.{}/{}-{}",
            &s[0..2],
            &s[2..5],
            &s[5..8],
            &s[8..12],
            &s[12..14]
        )
    }
}

/// CPF normalizado: 11 dígitos, zeros iniciais preservados.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Cpf(String);

impl Cpf {
    pub fn parse(value: &str) -> Result<Self, IdentityError> {
        let text = compact(value);
        if text.len() != 11 || !text.bytes().all(|b| b.is_ascii_digit()) {
            return Err(IdentityError::CpfFormat);
        }
        let digits: Vec<u32> = text.bytes().map(|b| u32::from(b - b'0')).collect();
        let dv = |count: usize| {
            let sum: u32 = digits[..count]
                .iter()
                .zip((2..=u32::try_from(count + 1).unwrap_or(11)).rev())
                .map(|(d, w)| d * w)
                .sum();
            match sum % 11 {
                0 | 1 => 0,
                r => 11 - r,
            }
        };
        if digits[9] != dv(9) || digits[10] != dv(10) {
            return Err(IdentityError::CpfCheckDigits);
        }
        if digits.iter().all(|d| *d == digits[0]) {
            return Err(IdentityError::Trivial);
        }
        Ok(Self(text))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
    /// `529.982.247-25`.
    pub fn formatted(&self) -> String {
        let s = &self.0;
        format!("{}.{}.{}-{}", &s[0..3], &s[3..6], &s[6..9], &s[9..11])
    }
    /// `***.982.247-**`: mostra só o miolo, como nas publicações oficiais.
    pub fn masked(&self) -> String {
        let s = &self.0;
        format!("***.{}.{}-**", &s[3..6], &s[6..9])
    }
}

/// Pessoa física ou jurídica.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, PartialEq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum PartyKind {
    Person,
    Company,
}

impl PartyKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Person => "person",
            Self::Company => "company",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "person" => Some(Self::Person),
            "company" => Some(Self::Company),
            _ => None,
        }
    }
    pub const fn label(self) -> &'static str {
        match self {
            Self::Person => "Pessoa física",
            Self::Company => "Empresa",
        }
    }
    pub const fn document_label(self) -> &'static str {
        match self {
            Self::Person => "CPF",
            Self::Company => "CNPJ",
        }
    }
}

/// Documento da parte, conforme o tipo.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub enum TaxId {
    Cpf(Cpf),
    Cnpj(Cnpj),
}

impl TaxId {
    pub fn parse_for(kind: PartyKind, value: &str) -> Result<Self, IdentityError> {
        match kind {
            PartyKind::Person => Cpf::parse(value).map(Self::Cpf),
            PartyKind::Company => Cnpj::parse(value).map(Self::Cnpj),
        }
    }
    /// Lê um documento gravado (texto normalizado) pelo tipo da parte.
    pub fn stored(kind: PartyKind, value: &str) -> Result<Self, IdentityError> {
        Self::parse_for(kind, value)
    }
    pub fn kind(&self) -> PartyKind {
        match self {
            Self::Cpf(_) => PartyKind::Person,
            Self::Cnpj(_) => PartyKind::Company,
        }
    }
    pub fn as_str(&self) -> &str {
        match self {
            Self::Cpf(v) => v.as_str(),
            Self::Cnpj(v) => v.as_str(),
        }
    }
    pub fn formatted(&self) -> String {
        match self {
            Self::Cpf(v) => v.formatted(),
            Self::Cnpj(v) => v.formatted(),
        }
    }
    /// CNPJ é dado público da empresa; CPF só aparece inteiro com a permissão própria.
    pub fn display(&self, personal_data: bool) -> String {
        match self {
            Self::Cpf(v) if !personal_data => v.masked(),
            other => other.formatted(),
        }
    }
    /// Texto sem pontuação para exportação; CPF mascarado sem a permissão.
    pub fn export(&self, personal_data: bool) -> String {
        match self {
            Self::Cpf(v) if !personal_data => v.masked(),
            other => other.as_str().to_owned(),
        }
    }
}

impl fmt::Display for TaxId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.formatted())
    }
}

pub const UFS: [&str; 27] = [
    "AC", "AL", "AM", "AP", "BA", "CE", "DF", "ES", "GO", "MA", "MG", "MS", "MT", "PA", "PB", "PE",
    "PI", "PR", "RJ", "RN", "RO", "RR", "RS", "SC", "SE", "SP", "TO",
];

/// Sigla de UF em maiúsculas, ou erro.
pub fn uf(value: &str) -> Result<&'static str, IdentityError> {
    let upper = value.trim().to_ascii_uppercase();
    UFS.iter()
        .find(|u| **u == upper)
        .copied()
        .ok_or(IdentityError::Uf)
}

/// CEP opcional: vazio vira ausente; caso contrário 8 dígitos.
pub fn cep(value: &str) -> Result<Option<String>, IdentityError> {
    let text = compact(value);
    if text.is_empty() {
        return Ok(None);
    }
    if text.len() == 8 && text.bytes().all(|b| b.is_ascii_digit()) {
        Ok(Some(text))
    } else {
        Err(IdentityError::Cep)
    }
}

/// Conselho profissional do responsável técnico.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Council {
    Crea,
    Cau,
    Cft,
    Other,
}

impl Council {
    pub const ALL: [Self; 4] = [Self::Crea, Self::Cau, Self::Cft, Self::Other];
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Crea => "crea",
            Self::Cau => "cau",
            Self::Cft => "cft",
            Self::Other => "other",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.as_str() == value)
    }
    pub const fn label(self) -> &'static str {
        match self {
            Self::Crea => "CREA",
            Self::Cau => "CAU",
            Self::Cft => "CFT",
            Self::Other => "Outro conselho",
        }
    }
}

/// Número de registro no conselho, normalizado em maiúsculas.
pub fn registration(value: &str) -> Result<String, IdentityError> {
    let text = value.trim().to_ascii_uppercase();
    if (1..=30).contains(&text.len())
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'/' | b'-'))
        && text.bytes().any(|b| b.is_ascii_alphanumeric())
    {
        Ok(text)
    } else {
        Err(IdentityError::Registration)
    }
}

/// Função do profissional designado numa obra ou contrato.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum DesignationFunction {
    TechnicalResponsible,
    Inspector,
    Manager,
    Other,
}

impl DesignationFunction {
    pub const ALL: [Self; 4] = [
        Self::TechnicalResponsible,
        Self::Inspector,
        Self::Manager,
        Self::Other,
    ];
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TechnicalResponsible => "technical_responsible",
            Self::Inspector => "inspector",
            Self::Manager => "manager",
            Self::Other => "other",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.as_str() == value)
    }
    pub const fn label(self) -> &'static str {
        match self {
            Self::TechnicalResponsible => "Responsável técnico",
            Self::Inspector => "Fiscal",
            Self::Manager => "Gestor da obra",
            Self::Other => "Outra função",
        }
    }
    /// Responsável técnico precisa de conselho, registro e UF.
    pub const fn requires_registration(self) -> bool {
        matches!(self, Self::TechnicalResponsible)
    }
}

/// Permissões de cadastro no nível da empresa, concedidas por pessoa.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, PartialEq, Ord, PartialOrd)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    PartiesView,
    PartiesManage,
    PersonalDataView,
    BankView,
    BankManage,
}

impl Capability {
    pub const ALL: [Self; 5] = [
        Self::PartiesView,
        Self::PartiesManage,
        Self::PersonalDataView,
        Self::BankView,
        Self::BankManage,
    ];
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PartiesView => "parties_view",
            Self::PartiesManage => "parties_manage",
            Self::PersonalDataView => "personal_data_view",
            Self::BankView => "bank_view",
            Self::BankManage => "bank_manage",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.as_str() == value)
    }
    pub const fn label(self) -> &'static str {
        match self {
            Self::PartiesView => "Consultar cadastros",
            Self::PartiesManage => "Cadastrar e alterar",
            Self::PersonalDataView => "Ver CPF completo",
            Self::BankView => "Consultar contas bancárias",
            Self::BankManage => "Alterar contas bancárias",
        }
    }
    /// Administrador consulta os cadastros; cadastrar e alterar exige também a verificação
    /// em duas etapas.
    /// Dados pessoais completos e contas bancárias nunca são implícitos (decisão 0006).
    pub const fn implicit_for_administrator(self) -> bool {
        matches!(self, Self::PartiesView | Self::PartiesManage)
    }
}

/// Capacidades efetivas de uma pessoa, já resolvidas (concedidas e implícitas).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Capabilities {
    pub view: bool,
    pub manage: bool,
    pub personal_data: bool,
    pub bank_view: bool,
    pub bank_manage: bool,
}

impl Capabilities {
    /// `granted`: capacidades vigentes concedidas; `administrator`: papel na empresa.
    pub fn resolve(granted: &[Capability], administrator: bool, mfa: bool) -> Self {
        let has = |c: Capability| {
            granted.contains(&c) || (administrator && mfa && c.implicit_for_administrator())
        };
        let bank_manage = has(Capability::BankManage);
        let manage = has(Capability::PartiesManage);
        Self {
            view: has(Capability::PartiesView) || manage || administrator,
            manage,
            personal_data: has(Capability::PersonalDataView),
            bank_view: has(Capability::BankView) || bank_manage,
            bank_manage,
        }
    }
}

/// Banco pelo código de compensação de 3 dígitos.
pub fn bank_code(value: &str) -> Result<String, IdentityError> {
    let text = value.trim();
    if text.len() == 3 && text.bytes().all(|b| b.is_ascii_digit()) {
        Ok(text.to_owned())
    } else {
        Err(IdentityError::BankCode)
    }
}

/// Agência: até 5 dígitos e dígito opcional após hífen.
pub fn branch(value: &str) -> Result<String, IdentityError> {
    let text = value.trim().to_ascii_uppercase();
    let (number, digit) = match text.split_once('-') {
        Some((n, d)) => (n, Some(d)),
        None => (text.as_str(), None),
    };
    let ok = (1..=5).contains(&number.len())
        && number.bytes().all(|b| b.is_ascii_digit())
        && digit.is_none_or(|d| d.len() == 1 && d.bytes().all(|b| b.is_ascii_digit() || b == b'X'));
    if ok {
        Ok(text)
    } else {
        Err(IdentityError::Branch)
    }
}

/// Conta: até 20 dígitos e o dígito verificador (0-9 ou X), com ou sem hífen.
pub fn account_number(value: &str) -> Result<String, IdentityError> {
    let text: String = value
        .trim()
        .chars()
        .filter(|c| !matches!(c, '-' | ' ' | '.'))
        .collect::<String>()
        .to_ascii_uppercase();
    let bytes = text.as_bytes();
    let ok = (2..=21).contains(&bytes.len())
        && bytes[..bytes.len() - 1].iter().all(u8::is_ascii_digit)
        && bytes
            .last()
            .is_some_and(|b| b.is_ascii_digit() || *b == b'X');
    if ok {
        Ok(format!(
            "{}-{}",
            &text[..text.len() - 1],
            &text[text.len() - 1..]
        ))
    } else {
        Err(IdentityError::Account)
    }
}

/// Conta mascarada para exibição geral e auditoria: só os 4 últimos caracteres.
pub fn account_mask(number: &str) -> String {
    let clean: Vec<char> = number.chars().filter(|c| *c != '-').collect();
    let tail: String = clean[clean.len().saturating_sub(4)..].iter().collect();
    format!("****{tail}")
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum AccountType {
    Checking,
    Savings,
    Payment,
}

impl AccountType {
    pub const ALL: [Self; 3] = [Self::Checking, Self::Savings, Self::Payment];
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Checking => "checking",
            Self::Savings => "savings",
            Self::Payment => "payment",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.as_str() == value)
    }
    pub const fn label(self) -> &'static str {
        match self {
            Self::Checking => "Conta corrente",
            Self::Savings => "Poupança",
            Self::Payment => "Conta de pagamento",
        }
    }
}

/// Chave de busca: minúsculas, sem acentos do português, espaços simples.
pub fn search_key(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut space = false;
    for c in value.chars() {
        let base = match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' | 'Á' | 'À' | 'Â' | 'Ã' | 'Ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ê' | 'Ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' | 'Í' | 'Ì' | 'Î' | 'Ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' | 'Ó' | 'Ò' | 'Ô' | 'Õ' | 'Ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' | 'Ú' | 'Ù' | 'Û' | 'Ü' => 'u',
            'ç' | 'Ç' => 'c',
            'ñ' | 'Ñ' => 'n',
            c if c.is_whitespace() => ' ',
            c => c.to_lowercase().next().unwrap_or(c),
        };
        if base == ' ' {
            if !out.is_empty() {
                space = true;
            }
            continue;
        }
        if space {
            out.push(' ');
            space = false;
        }
        out.push(base);
    }
    out
}

/// Termo de busca que pode ser início de documento: 3 a 14 letras e números, com ao
/// menos 2 números. A busca por nome continua valendo para o mesmo termo.
pub fn document_prefix(term: &str) -> Option<String> {
    let text = compact(term).to_ascii_uppercase();
    (text.len() >= 3
        && text.len() <= 14
        && text.bytes().all(|b| b.is_ascii_alphanumeric())
        && text.bytes().filter(u8::is_ascii_digit).count() >= 2)
        .then_some(text)
}

/// Linha de importação lida e validada, antes de consultar duplicidade na empresa.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ImportRow {
    pub line: usize,
    pub kind: PartyKind,
    pub tax_id: TaxId,
    pub name: String,
    pub trade_name: Option<String>,
    pub client: bool,
    pub supplier: bool,
    pub email: Option<String>,
    pub phone: Option<String>,
    pub city: Option<String>,
    pub uf: Option<&'static str>,
    pub cep: Option<String>,
}

/// Linha recusada com motivo em português, sem repetir o documento.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ImportProblem {
    pub line: usize,
    pub reason: String,
}

pub const IMPORT_MAX_LINES: usize = 500;
pub const IMPORT_MAX_BYTES: usize = 262_144;
pub const IMPORT_HEADER: &str =
    "tipo;documento;nome;nome_fantasia;papel;email;telefone;municipio;uf;cep";

fn optional(value: Option<&str>, max: usize) -> Result<Option<String>, ()> {
    match value.map(str::trim).filter(|v| !v.is_empty()) {
        None => Ok(None),
        Some(v) if v.chars().count() <= max && !v.chars().any(char::is_control) => {
            Ok(Some(v.to_owned()))
        }
        Some(_) => Err(()),
    }
}

/// Nome de parte ou profissional: 2 a 200 caracteres, sem controle.
pub fn party_name(value: &str) -> Option<String> {
    let v = value.trim();
    ((2..=200).contains(&v.chars().count()) && !v.chars().any(char::is_control))
        .then(|| v.to_owned())
}

/// E-mail simples (uma arroba, domínio com ponto), em minúsculas.
pub fn email(value: &str) -> Option<String> {
    let v = value.trim().to_lowercase();
    let (user, domain) = v.split_once('@')?;
    (!user.is_empty()
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && !domain.contains('@')
        && v.len() <= 254
        && !v.chars().any(|c| c.is_whitespace() || c.is_control()))
    .then_some(v)
}

/// Telefone com 10 a 13 dígitos depois de retirar pontuação.
pub fn phone(value: &str) -> Option<String> {
    let digits: String = value.chars().filter(char::is_ascii_digit).collect();
    let allowed = value
        .chars()
        .all(|c| c.is_ascii_digit() || matches!(c, ' ' | '(' | ')' | '-' | '+' | '.'));
    (allowed && (10..=13).contains(&digits.len())).then_some(digits)
}

/// Lê texto colado (separado por ponto e vírgula, tabulação ou vírgula). A primeira
/// linha pode ser o cabeçalho. Duplicidade dentro do próprio arquivo é apontada.
pub fn parse_import(text: &str) -> Result<(Vec<ImportRow>, Vec<ImportProblem>), &'static str> {
    if text.len() > IMPORT_MAX_BYTES {
        return Err("O texto passa de 256 KiB. Divida a importação em partes menores.");
    }
    let lines: Vec<(usize, &str)> = text
        .lines()
        .enumerate()
        .map(|(i, l)| (i + 1, l.trim_end_matches('\r')))
        .filter(|(_, l)| !l.trim().is_empty())
        .collect();
    let lines: Vec<(usize, &str)> = match lines.first() {
        Some((_, first)) if search_key(first).starts_with("tipo") => lines[1..].to_vec(),
        _ => lines,
    };
    if lines.is_empty() {
        return Err("Cole ao menos uma linha com dados para importar.");
    }
    if lines.len() > IMPORT_MAX_LINES {
        return Err(
            "A importação aceita até 500 linhas por vez. Divida o arquivo e importe em partes.",
        );
    }
    let mut rows = Vec::new();
    let mut problems = Vec::new();
    let mut seen = std::collections::BTreeMap::new();
    for (line, content) in lines {
        let separator = if content.contains('\t') {
            '\t'
        } else if content.contains(';') {
            ';'
        } else {
            ','
        };
        let cells: Vec<&str> = content.split(separator).map(str::trim).collect();
        let cell = |i: usize| cells.get(i).copied();
        let problem = |reason: &str| ImportProblem {
            line,
            reason: reason.to_owned(),
        };
        let kind = match cell(0).map(search_key).as_deref() {
            Some("pf" | "pessoa fisica" | "fisica") => PartyKind::Person,
            Some("pj" | "empresa" | "pessoa juridica" | "juridica") => PartyKind::Company,
            _ => {
                problems.push(problem("Informe o tipo como PF ou PJ na primeira coluna."));
                continue;
            }
        };
        let tax_id = match TaxId::parse_for(kind, cell(1).unwrap_or_default()) {
            Ok(v) => v,
            Err(e) => {
                problems.push(problem(&e.to_string()));
                continue;
            }
        };
        let Some(name) = party_name(cell(2).unwrap_or_default()) else {
            problems.push(problem("Informe o nome com 2 a 200 caracteres."));
            continue;
        };
        let Ok(trade_name) = optional(cell(3), 200) else {
            problems.push(problem("Confira o nome fantasia: até 200 caracteres."));
            continue;
        };
        let (client, supplier) = match cell(4).map(search_key).as_deref() {
            Some("cliente") => (true, false),
            Some("fornecedor") => (false, true),
            Some("ambos" | "cliente e fornecedor") => (true, true),
            _ => {
                problems.push(problem(
                    "Informe o papel como cliente, fornecedor ou ambos.",
                ));
                continue;
            }
        };
        let email_value = match cell(5).map(str::trim).filter(|v| !v.is_empty()) {
            None => None,
            Some(v) => match email(v) {
                Some(v) => Some(v),
                None => {
                    problems.push(problem("Confira o e-mail."));
                    continue;
                }
            },
        };
        let phone_value = match cell(6).map(str::trim).filter(|v| !v.is_empty()) {
            None => None,
            Some(v) => match phone(v) {
                Some(v) => Some(v),
                None => {
                    problems.push(problem("Confira o telefone: de 10 a 13 números com DDD."));
                    continue;
                }
            },
        };
        let Ok(city) = optional(cell(7), 120) else {
            problems.push(problem("Confira o município: até 120 caracteres."));
            continue;
        };
        let uf_value = match cell(8).map(str::trim).filter(|v| !v.is_empty()) {
            None => None,
            Some(v) => match uf(v) {
                Ok(v) => Some(v),
                Err(e) => {
                    problems.push(problem(&e.to_string()));
                    continue;
                }
            },
        };
        let cep_value = match cep(cell(9).unwrap_or_default()) {
            Ok(v) => v,
            Err(e) => {
                problems.push(problem(&e.to_string()));
                continue;
            }
        };
        if let Some(first) = seen.insert(tax_id.as_str().to_owned(), line) {
            problems.push(problem(&format!(
                "Documento repetido no texto; já aparece na linha {first}."
            )));
            seen.insert(tax_id.as_str().to_owned(), first);
            continue;
        }
        rows.push(ImportRow {
            line,
            kind,
            tax_id,
            name,
            trade_name,
            client,
            supplier,
            email: email_value,
            phone: phone_value,
            city,
            uf: uf_value,
            cep: cep_value,
        });
    }
    Ok((rows, problems))
}

#[cfg(test)]
mod tests;
