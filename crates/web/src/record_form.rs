//! Partes comuns das páginas privadas com formulário nativo, sem script.
use crate::projects::{area, context_changed, hidden, preserved_context_page, shell, text_field};
use canteiro_contracts::{forms::format_decimal_pt_br, reliability::ReliabilityScope};
use canteiro_domain::{decimal::Money, measurement_review::VerifiedDocument};
use leptos::prelude::*;
use std::{collections::BTreeMap, fmt::Display};

pub type Fields = BTreeMap<String, String>;

/// Dados de sessão de uma página e o preenchimento recusado, se houver.
#[derive(Clone, Copy)]
pub struct FormPage<'a> {
    pub context: &'a ReliabilityScope,
    pub csrf: &'a str,
    pub action: &'a str,
    pub raw: &'a Fields,
    /// Gera uma identificação de tentativa por formulário.
    pub key: &'a dyn Fn() -> String,
}

/// Campos de um formulário. Só recupera o preenchimento do próprio ato.
#[derive(Clone, Copy)]
pub struct Draft<'a>(Option<&'a Fields>);

impl<'a> Draft<'a> {
    pub fn get(&self, name: &str, fallback: impl Display) -> String {
        self.0
            .and_then(|f| f.get(name).cloned())
            .unwrap_or_else(|| fallback.to_string())
    }
    pub fn active(&self) -> bool {
        self.0.is_some()
    }
    pub fn text(&self, name: &str, label: &str, fallback: impl Display, max: usize) -> AnyView {
        text_field(label, name, self.get(name, fallback), "text", true, max).into_any()
    }
    pub fn optional(&self, name: &str, label: &str, fallback: impl Display, max: usize) -> AnyView {
        text_field(label, name, self.get(name, fallback), "text", false, max).into_any()
    }
    pub fn date(&self, name: &str, label: &str, fallback: impl Display, required: bool) -> AnyView {
        text_field(label, name, self.get(name, fallback), "date", required, 10).into_any()
    }
    pub fn area(&self, name: &str, label: &str, required: bool, max: usize) -> AnyView {
        area(label, name, self.get(name, ""), required, max).into_any()
    }
    pub fn select(
        &self,
        name: &str,
        label: &str,
        fallback: impl Display,
        options: Vec<(String, String)>,
        required: bool,
    ) -> AnyView {
        select(name, label, &self.get(name, fallback), options, required)
    }
    pub fn check(&self, name: &str, label: &str) -> AnyView {
        let (name, label, checked) = (
            name.to_owned(),
            label.to_owned(),
            self.get(name, "") == "yes",
        );
        view! {<label class="record-check"><input type="checkbox" name=name value="yes" checked=checked/>{label}</label>}
            .into_any()
    }
}

pub fn select(
    name: &str,
    label: &str,
    current: &str,
    options: Vec<(String, String)>,
    required: bool,
) -> AnyView {
    let options = options
        .into_iter()
        .map(|(key, text)| {
            let selected = key == current;
            view! {<option value=key selected=selected>{text}</option>}
        })
        .collect_view();
    view! {
        <label class="record-field"><span>{label.to_owned()}</span>
            <select name=name.to_owned() required=required><option value="">"Selecione"</option>{options}</select>
        </label>
    }
    .into_any()
}

pub fn hidden_value(name: &str, value: impl Display) -> AnyView {
    view! {<input type="hidden" name=name.to_owned() value=value.to_string()/>}.into_any()
}

impl<'a> FormPage<'a> {
    pub fn draft(&self, act: &str) -> Draft<'a> {
        Draft((self.raw.get("action").map(String::as_str) == Some(act)).then_some(self.raw))
    }

    /// Rascunho de um ato que se repete em vários registros da mesma página.
    pub fn draft_of(&self, act: &str, field: &str, id: impl Display) -> Draft<'a> {
        let draft = self.draft(act);
        Draft(draft.0.filter(|f| f.get(field) == Some(&id.to_string())))
    }

    pub fn form(&self, act: &str, title: &str, button: &str, body: impl IntoView) -> AnyView {
        view! {
            <form method="post" action=self.action.to_owned() class="record-form" aria-label=title.to_owned()>
                {hidden(self.context, self.csrf, &(self.key)())}
                {hidden_value("action", act)}
                {body.into_any()}
                <button class="primary-button" type="submit">{button.to_owned()}</button>
            </form>
        }
        .into_any()
    }

    /// Formulário recolhido, reaberto quando o servidor recusou o envio.
    pub fn section(
        &self,
        draft: Draft<'_>,
        act: &str,
        title: &str,
        help: &str,
        button: &str,
        body: impl IntoView,
    ) -> AnyView {
        view! {
            <details class="foundation-card" open=draft.active()>
                <summary>{title.to_owned()}</summary>
                <p>{help.to_owned()}</p>
                {self.form(act, title, button, body)}
            </details>
        }
        .into_any()
    }
}

pub fn number(value: impl Display) -> String {
    format_decimal_pt_br(&value.to_string())
}
pub fn money(value: Money) -> String {
    let text = value
        .value()
        .fixed_text(2)
        .unwrap_or_else(|_| value.to_string());
    format!("R$\u{a0}{}", format_decimal_pt_br(&text))
}
pub fn plain_money(value: Money) -> String {
    money(value).replace("R$\u{a0}", "")
}

pub fn facts(rows: Vec<(&'static str, String)>) -> AnyView {
    let rows = rows
        .into_iter()
        .map(|(name, value)| view! {<dt>{name}</dt><dd>{value}</dd>})
        .collect_view();
    view! {<dl class="record-facts">{rows}</dl>}.into_any()
}

pub fn table(caption: &str, headers: &[&'static str], rows: Vec<Vec<String>>) -> AnyView {
    if rows.is_empty() {
        return ().into_any();
    }
    let head = headers
        .iter()
        .map(|h| view! {<th scope="col">{*h}</th>})
        .collect_view();
    let body = rows
        .into_iter()
        .map(|cells| {
            let mut cells = cells.into_iter();
            let first = cells.next().unwrap_or_default();
            let rest = cells.map(|c| view! {<td>{c}</td>}).collect_view();
            view! {<tr><th scope="row">{first}</th>{rest}</tr>}
        })
        .collect_view();
    let (label, name) = (caption.to_owned(), caption.to_owned());
    view! {
        <div class="commercial-page"><div class="commercial-scroll" tabindex="0" role="region" aria-label=name>
            <table class="commercial-table"><caption>{label}</caption>
                <thead><tr>{head}</tr></thead><tbody>{body}</tbody></table>
        </div></div>
    }
    .into_any()
}

pub fn document_options(documents: &[VerifiedDocument]) -> Vec<(String, String)> {
    documents
        .iter()
        .map(|d| {
            (
                format!("{}:{}", d.reference.id, d.reference.version),
                format!("{} · revisão {}", d.name, d.reference.version),
            )
        })
        .collect()
}

/// Seleção de registro por consulta, preservando o endereço da página.
pub fn picker(
    page: &str,
    name: &str,
    label: &str,
    current: &str,
    options: Vec<(String, String)>,
) -> AnyView {
    view! {
        <form class="foundation-card record-form" method="get" action=page.to_owned() aria-label=label.to_owned()>
            {select(name, label, current, options, true)}
            <button class="secondary-button" type="submit">"Consultar"</button>
        </form>
    }
    .into_any()
}

/// Documento completo. Se a empresa mudou, conserva o texto para consulta e
/// não o liga ao novo contexto.
pub fn document(
    title: &str,
    intro: &str,
    organization: &str,
    context: Option<&ReliabilityScope>,
    raw: &Fields,
    message: Option<&str>,
    body: impl IntoView,
) -> String {
    if context_changed(raw, context) {
        return preserved_context_page(title, organization, raw.clone());
    }
    shell(
        title,
        view! {
            <header class="record-heading"><h1>{title.to_owned()}</h1><p>{organization.to_owned()}</p><p>{intro.to_owned()}</p></header>
            {message.map(|m| view! {<p class="record-notice" role="alert">{m.to_owned()}</p>})}
            {context.is_none().then(|| view! {<p>"Selecione uma empresa para continuar."</p><a href="/organizacoes">"Escolher empresa"</a>})}
            {body.into_any()}
        },
    )
}
