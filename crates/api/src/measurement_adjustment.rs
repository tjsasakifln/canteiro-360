use crate::{
    auth::{AuthHttp, application_failure},
    organizations::private_json,
    projects::{authenticated, bad_input, field, form_context, form_headers, html_page},
};
use axum::{
    Extension, Form, Json, Router,
    extract::{
        DefaultBodyLimit, Query,
        rejection::{FormRejection, JsonRejection, QueryRejection},
    },
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
};
use canteiro_application::auth::AuthErrorKind;
use canteiro_contracts::measurement_adjustment::*;
use canteiro_domain::measurement_adjustment::{DatedBase, IndexQuality, ObservationInput};
use canteiro_web::measurement_adjustment::{ACTION, PATH, native_page, url};
use std::{collections::BTreeMap, str::FromStr};

type Fields = BTreeMap<String, String>;

pub(crate) fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route(PATH, get(page))
        .route(ACTION, post(form))
        .route("/api/measurement-adjustment", get(view))
        .route("/api/measurement-adjustment/command", post(command))
        .layer(DefaultBodyLimit::max(64_000))
}

async fn page(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<AdjustmentQuery>, QueryRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, false) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let Ok(Query(query)) = query else {
        return bad_input();
    };
    match auth.service().adjustment_page(&token, query).await {
        Ok(data) => html_page(
            native_page(&data, &Fields::new(), None, &keys()),
            StatusCode::OK,
        ),
        Err(e) => application_failure(e),
    }
}

async fn view(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    query: Result<Query<AdjustmentQuery>, QueryRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, false) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let Ok(Query(query)) = query else {
        return bad_input();
    };
    match auth.service().adjustment_page(&token, query).await {
        Ok(data) => private_json(data),
        Err(e) => application_failure(e),
    }
}

async fn command(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    data: Result<Json<AdjustmentCommand>, JsonRejection>,
) -> Response {
    let (auth, token) = match authenticated(auth, &headers, true) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let Ok(Json(data)) = data else {
        return bad_input();
    };
    match auth.service().adjustment_execute(&token, data).await {
        Ok(data) => private_json(data),
        Err(e) => application_failure(e),
    }
}

fn keys() -> [String; 6] {
    std::array::from_fn(|_| uuid::Uuid::new_v4().to_string())
}

fn parse<T: FromStr>(raw: &str, name: &str) -> Result<T, String> {
    raw.trim().parse().map_err(|_| format!("Confira {name}."))
}
fn optional<T: FromStr>(raw: &str, name: &str) -> Result<Option<T>, String> {
    (!raw.trim().is_empty())
        .then(|| parse(raw, name))
        .transpose()
}

fn amount<T: FromStr>(raw: &str, name: &str) -> Result<T, String> {
    let raw = raw.trim();
    if raw.len() > 48 || raw.contains('.') || raw.matches(',').count() > 1 {
        return Err(format!(
            "Informe {name} com vírgula decimal, sem separador de milhar."
        ));
    }
    parse(&raw.replace(',', "."), name)
}

fn selection(data: &Fields) -> Result<AdjustmentQuery, String> {
    Ok(AdjustmentQuery {
        obra: parse(field(data, "obra"), "a obra")?,
        contrato: parse(field(data, "contrato"), "o contrato")?,
        medicao: optional(field(data, "medicao"), "a medição")?,
        versao: optional(field(data, "versao"), "a revisão da medição")?,
    })
}

fn parse_command(data: &Fields, query: AdjustmentQuery) -> Result<AdjustmentCommand, String> {
    let document = || {
        let (id, v) = field(data, "documento")
            .split_once(':')
            .ok_or_else(|| "Selecione a versão do comprovante em PDF.".to_owned())?;
        Ok::<_, String>(DocumentReference {
            id: parse(id, "o documento")?,
            version: parse(v, "a revisão do documento")?,
        })
    };
    let change=match field(data,"action"){
        "series"=>AdjustmentChange::ServiceSeries{
            service:field(data,"servico").to_owned(),
            source:field(data,"serie").trim().to_owned(),
            document:document()?,
        },
        "index"=>{
            let revised=field(data,"qualidade")=="revised";
            let input=ObservationInput {
                source:field(data,"serie").trim().to_owned(),
                competence:parse(&format!("{}-01",field(data,"competencia")),"a competência")?,
                value:amount(field(data,"indice"),"o valor do índice")?,
                quality:match field(data,"qualidade"){
                    "published"|"revised"=>IndexQuality::Published,
                    "provisional"=>IndexQuality::Provisional,
                    _=>return Err("Indique se o índice é publicado ou provisório.".to_owned()),
                },
                published_on:parse(field(data,"publicado_em"),"a data da publicação")?,
            };
            let document=document()?;
            if revised { AdjustmentChange::Revise{input,document} } else { AdjustmentChange::Observation{input,document} }
        },
        "alloc"=>AdjustmentChange::Allocate{
            line:field(data,"linha").to_owned(),
            parts:field(data,"partes").lines().filter(|s|!s.trim().is_empty()).take(129).map(|line|{
                let (day,value)=line.split_once('=').ok_or_else(||"Em cada linha use data AAAA-MM-DD, sinal de igual e valor. Exemplo 2026-01-02=1500,00.".to_owned())?;
                Ok::<_,String>(DatedBase { performed_on:parse(day,"a data da execução")?,base:amount(value,"o valor da parte")? })
            }).collect::<Result<_,_>>()?,
            document:document()?,
        },
        "propose"=>AdjustmentChange::Propose{
            manual_amount:(!field(data,"manual").trim().is_empty()).then(||amount(field(data,"manual"),"o valor informado")).transpose()?,
            document:document()?,
        },
        "approve"=>AdjustmentChange::Approve {
            proposed_revision:parse(field(data,"proposta"),"a proposta")?,
        },
        "complement"=>AdjustmentChange::Complement{document:document()?},
        _=>return Err("Selecione uma operação de reajuste.".to_owned()),
    };
    Ok(AdjustmentCommand {
        context: form_context(data)?,
        query,
        expected_revision: parse(field(data, "revisao"), "a revisão do reajuste")?,
        operation_key: field(data, "operation_key").to_owned(),
        reason: field(data, "motivo").to_owned(),
        change,
    })
}

async fn form(
    auth: Option<Extension<AuthHttp>>,
    headers: HeaderMap,
    form: Result<Form<Fields>, FormRejection>,
) -> Response {
    let Ok(Form(fields)) = form else {
        return bad_input();
    };
    let headers = match form_headers(headers, &fields) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let (auth, token) = match authenticated(auth, &headers, true) {
        Ok(v) => v,
        Err(e) => return *e,
    };
    let (Ok(query), Ok(context)) = (selection(&fields), form_context(&fields)) else {
        return bad_input();
    };
    let (notice, status) = match parse_command(&fields, query) {
        Ok(cmd) => match auth.service().adjustment_execute(&token, cmd).await {
            Ok(_) => return Redirect::to(&url(query)).into_response(),
            Err(e) if e.kind() == AuthErrorKind::InvalidInput => {
                (e.message().to_owned(), StatusCode::UNPROCESSABLE_ENTITY)
            }
            Err(e) if e.kind() == AuthErrorKind::Conflict => {
                (e.message().to_owned(), StatusCode::CONFLICT)
            }
            Err(e) => return application_failure(e),
        },
        Err(notice) => (notice, StatusCode::UNPROCESSABLE_ENTITY),
    };
    match auth.service().adjustment_page(&token, query).await {
        Ok(data)
            if data.context.organization_id == context.organization_id
                && data.context.context_version == context.context_version =>
        {
            html_page(native_page(&data, &fields, Some(&notice), &keys()), status)
        }
        Ok(_) => bad_input(),
        Err(e) => application_failure(e),
    }
}
