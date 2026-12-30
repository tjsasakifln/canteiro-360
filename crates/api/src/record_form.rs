//! Leitura e resposta dos formulários privados de registro.
use crate::{
    auth::{AuthHttp, application_failure},
    projects::{authenticated, bad_input, field, form_context, form_headers},
};
use axum::{
    Extension, Form,
    extract::rejection::FormRejection,
    http::{HeaderMap, StatusCode},
    response::Response,
};
use canteiro_application::auth::{AuthError, AuthErrorKind};
use canteiro_contracts::{
    forms::{DecimalKind, parse_decimal_pt_br},
    reliability::ReliabilityScope,
};
use canteiro_domain::measurement_review::EvidenceDocument;
use std::{collections::BTreeMap, str::FromStr};

pub(crate) type Fields = BTreeMap<String, String>;

pub(crate) struct Submission {
    pub auth: AuthHttp,
    pub token: String,
    pub context: ReliabilityScope,
    pub fields: Fields,
}

pub(crate) fn submission(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    data: Result<Form<Fields>, FormRejection>,
) -> Result<Submission, Box<Response>> {
    let Ok(Form(fields)) = data else {
        return Err(Box::new(bad_input()));
    };
    let headers = form_headers(headers, &fields)?;
    let (auth, token) = authenticated(auth, &headers, true)?;
    let context = form_context(&fields).map_err(|_| Box::new(bad_input()))?;
    Ok(Submission {
        auth,
        token,
        context,
        fields,
    })
}

/// Recusa que devolve a pessoa ao formulário, com seu preenchimento.
pub(crate) struct Refusal(pub String, pub StatusCode);

impl From<String> for Refusal {
    fn from(message: String) -> Self {
        Self(message, StatusCode::UNPROCESSABLE_ENTITY)
    }
}

pub(crate) fn refusal(error: AuthError) -> Result<Refusal, Box<Response>> {
    let status = match error.kind() {
        AuthErrorKind::InvalidInput => StatusCode::UNPROCESSABLE_ENTITY,
        AuthErrorKind::Conflict => StatusCode::CONFLICT,
        _ => return Err(Box::new(application_failure(error))),
    };
    Ok(Refusal(error.message().to_owned(), status))
}

pub(crate) fn new_key() -> String {
    uuid::Uuid::new_v4().to_string()
}

impl Submission {
    pub fn text(&self, name: &str) -> &str {
        field(&self.fields, name)
    }
    pub fn owned(&self, name: &str) -> String {
        self.text(name).to_owned()
    }
    pub fn yes(&self, name: &str) -> bool {
        self.text(name) == "yes"
    }
    pub fn parse<T: FromStr>(&self, name: &str, label: &str) -> Result<T, String> {
        parsed(self.text(name), label)
    }
    pub fn optional<T: FromStr>(&self, name: &str, label: &str) -> Result<Option<T>, String> {
        let value = self.text(name);
        if value.is_empty() {
            Ok(None)
        } else {
            parsed(value, label).map(Some)
        }
    }
    pub fn decimal<T: FromStr>(
        &self,
        name: &str,
        kind: DecimalKind,
        label: &str,
    ) -> Result<T, String> {
        decimal(self.text(name), kind, label)
    }
    /// Identificador e versão escolhidos juntos, no formato `id:versão`.
    pub fn pair<A: FromStr, B: FromStr>(&self, name: &str, label: &str) -> Result<(A, B), String> {
        pair(self.text(name), label)
    }
    pub fn document(&self, name: &str, label: &str) -> Result<EvidenceDocument, String> {
        let (id, version) = self.pair(name, label)?;
        Ok(EvidenceDocument { id, version })
    }
    pub fn optional_document(
        &self,
        name: &str,
        label: &str,
    ) -> Result<Option<EvidenceDocument>, String> {
        if self.text(name).is_empty() {
            Ok(None)
        } else {
            self.document(name, label).map(Some)
        }
    }
    pub fn count(&self, name: &str, max: usize) -> Result<usize, String> {
        let value: usize = self.parse(name, "as linhas do formulário")?;
        if value > max {
            return Err("Divida o registro em partes menores.".into());
        }
        Ok(value)
    }
}

pub(crate) fn parsed<T: FromStr>(value: &str, label: &str) -> Result<T, String> {
    value.parse().map_err(|_| format!("Confira {label}."))
}
pub(crate) fn pair<A: FromStr, B: FromStr>(value: &str, label: &str) -> Result<(A, B), String> {
    let (a, b) = value
        .split_once(':')
        .ok_or_else(|| format!("Selecione {label}."))?;
    Ok((parsed(a, label)?, parsed(b, label)?))
}
pub(crate) fn decimal<T: FromStr>(
    value: &str,
    kind: DecimalKind,
    label: &str,
) -> Result<T, String> {
    let value =
        parse_decimal_pt_br(value, kind).map_err(|e| format!("Confira {label}. {}", e.message))?;
    parsed(&value.canonical, label)
}
