//! Contratação privada com formulários nativos e dados já conferidos pelo servidor.
use crate::{
    parties::url,
    projects::{hidden, shell, textarea_content},
};
use canteiro_contracts::reliability::ReliabilityScope;
use leptos::prelude::*;

const HUB: &str = "/privado/contratacao";
const COMMAND: &str = "/privado/contratacao/acao";

/// A aplicação monta este modelo somente após conferir o acesso a cada registro.
#[derive(Clone, Debug, Default)]
pub struct CommercialPage {
    pub title: String,
    pub organization_name: String,
    pub scope: Option<ReliabilityScope>,
    pub csrf: String,
    pub notice: Option<String>,
    pub intro: String,
    pub links: Vec<(String, String)>,
    pub listings: Vec<RecordSummary>,
    pub details: Vec<Detail>,
    pub tables: Vec<DataTable>,
    pub forms: Vec<CommercialForm>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RecordKind {
    Quote,
    Contract,
}

impl RecordKind {
    fn value(self) -> &'static str {
        match self {
            Self::Quote => "quote",
            Self::Contract => "contract",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Quote => "Cotação",
            Self::Contract => "Contrato",
        }
    }
}

#[derive(Clone, Debug)]
pub struct RecordSummary {
    pub title: String,
    pub scope_id: String,
    pub kind: RecordKind,
    pub id: String,
    pub status: String,
    pub description: String,
}

#[derive(Clone, Debug)]
pub struct Detail {
    pub title: String,
    pub facts: Vec<(String, String)>,
    pub links: Vec<(String, String)>,
    pub message: Option<String>,
}

#[derive(Clone, Debug)]
pub struct DataTable {
    pub title: String,
    pub headings: Vec<String>,
    /// Cada linha contém um rótulo não vazio seguido dos valores nas colunas.
    pub rows: Vec<Vec<String>>,
    pub empty_message: String,
    pub paging: Option<TablePaging>,
}

#[derive(Clone, Debug)]
pub struct TablePaging {
    pub label: String,
    pub previous: Option<String>,
    pub next: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct CommercialForm {
    pub title: String,
    pub description: String,
    pub action: String,
    pub scope_id: Option<String>,
    pub entity_id: Option<String>,
    pub expected_version: Option<i64>,
    pub operation_key: String,
    pub fields: Vec<Field>,
    pub submit_label: String,
}

#[derive(Clone, Debug)]
pub struct Field {
    pub name: String,
    pub label: String,
    pub value: String,
    pub help: String,
    pub required: bool,
    pub kind: FieldKind,
}

#[derive(Clone, Debug)]
pub enum FieldKind {
    Text { max: usize },
    Date,
    Textarea { max: usize },
    Select { options: Vec<OptionItem> },
    Checkbox,
}

#[derive(Clone, Debug)]
pub struct OptionItem {
    pub value: String,
    pub label: String,
}

impl OptionItem {
    pub fn new(value: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
        }
    }
}

impl Field {
    pub fn new(name: &str, label: &str, kind: FieldKind, required: bool) -> Self {
        Self {
            name: name.into(),
            label: label.into(),
            value: String::new(),
            help: String::new(),
            required,
            kind,
        }
    }

    pub fn value(mut self, value: impl Into<String>) -> Self {
        self.value = value.into();
        self
    }

    pub fn help(mut self, help: impl Into<String>) -> Self {
        self.help = help.into();
        self
    }
}

pub fn page(model: &CommercialPage) -> String {
    let breadcrumb = (model.title != "Contratação privada").then(|| {
        view! { <a class="secondary-button" href=HUB>"Voltar à contratação privada"</a> }
    });
    let title = model.title.clone();
    let organization = model.organization_name.clone();
    let intro = model.intro.clone();
    let notice = model.notice.as_ref().map(|message| {
        view! {
            <section class="record-notice" role="alert">
                <p class="record-prewrap">{message.clone()}</p>
            </section>
        }
    });
    // Fail closed in the renderer too: an inactive context never renders records,
    // private form defaults, credentials or a POST form.
    let private = model.scope.as_ref().map(|scope| {
        let records = (!model.listings.is_empty()).then(|| listing(&model.listings));
        let details = model.details.iter().map(detail).collect_view();
        let tables = model
            .tables
            .iter()
            .enumerate()
            .map(|(i, value)| data_table(i, value))
            .collect_view();
        let forms = model
            .forms
            .iter()
            .enumerate()
            .map(|(i, command)| command_form(i, command, scope, &model.csrf))
            .collect_view();
        let empty = (model.listings.is_empty()
            && model.details.is_empty()
            && model.tables.is_empty()
            && model.forms.is_empty())
        .then(|| {
            view! {
                <section class="foundation-card">
                    <h2>"Nada disponível nesta empresa"</h2>
                    <p>"Não há cotações ou contratos acessíveis com suas permissões atuais."</p>
                </section>
            }
        });
        view! { {records}{details}{tables}{forms}{empty} }
    });
    let links = model.scope.as_ref().map(|_| {
        model.links.iter().filter(|(href, _)| local_link(href))
            .map(|(href, label)| view! { <a class="secondary-button" href=href.clone()>{label.clone()}</a> })
            .collect_view()
    });
    let choose = model.scope.is_none().then(|| {
        view! {
            <section class="foundation-card">
                <h2>"Selecione uma empresa"</h2>
                <p>"Entre na sua conta e escolha a empresa em que deseja trabalhar."</p>
                <a class="primary-button" href="/organizacoes">"Escolher empresa"</a>
            </section>
        }
    });

    shell(
        &model.title,
        view! {
            <div class="commercial-page">
        <section class="record-heading" aria-labelledby="commercial-title">
                {(!organization.is_empty()).then(|| view! {
                    <p class="eyebrow">{organization}</p>
                })}
                <h1 id="commercial-title">{title}</h1>
                <p>{intro}</p>
                <nav class="record-actions" aria-label="Contratação">
                    {breadcrumb}{links}
                    <a href="/organizacoes">"Conferir empresa ativa"</a>
                </nav>
            </section>
            {notice}{private}{choose}
        </div>
        },
    )
}

fn listing(records: &[RecordSummary]) -> impl IntoView + use<> {
    let cards = records
        .iter()
        .map(|record| {
            let href = format!(
                "{HUB}?scope_id={}&kind={}&id={}",
                url(&record.scope_id),
                record.kind.value(),
                url(&record.id)
            );
            let name = record.title.clone();
            let kind = record.kind.label();
            let status = record.status.clone();
            let description = record.description.clone();
            view! {
                <article class="record-summary">
                    <p class="eyebrow">{kind}</p>
                    <h3><a href=href>{name}</a></h3>
                    <p class="record-status">{status}</p>
                    <p class="record-prewrap">{description}</p>
                </article>
            }
        })
        .collect_view();
    view! {
        <section class="foundation-card">
            <h2>"Registros disponíveis"</h2>
            <div class="record-cards">{cards}</div>
        </section>
    }
}

fn local_link(href: &str) -> bool {
    href.starts_with('/')
        && !href.starts_with("//")
        && !href.contains('\\')
        && !href.chars().any(char::is_control)
}

fn detail(item: &Detail) -> impl IntoView + use<> {
    let title = item.title.clone();
    let message = item.message.clone().map(|message| {
        view! {
            <p class="record-prewrap">{message}</p>
        }
    });
    let facts = (!item.facts.is_empty()).then(|| {
        let content = item
            .facts
            .iter()
            .cloned()
            .map(|(label, value)| {
                view! {
                    <dt>{label}</dt><dd class="record-prewrap">{value}</dd>
                }
            })
            .collect_view();
        view! { <dl>{content}</dl> }
    });
    let links = (!item.links.is_empty()).then(|| {
        let entries = item
            .links
            .iter()
            .filter(|(href, _)| local_link(href))
            .map(|(href, label)| {
                view! {<li><a href=href.clone()>{label.clone()}</a></li>}
            })
            .collect_view();
        view! {<ul class="record-plain-list">{entries}</ul>}
    });
    view! {
        <section class="foundation-card">
            <h2>{title}</h2>
            {message}
            {facts}{links}
        </section>
    }
}

fn data_table(index: usize, data: &DataTable) -> impl IntoView + use<> {
    let title = data.title.clone();
    let title_id = format!("commercial-table-{index}");
    let heading_id = title_id.clone();
    let empty = data.rows.is_empty().then(|| {
        let text = data.empty_message.clone();
        view! { <p>{text}</p> }
    });
    let table = (!data.rows.is_empty()).then(|| {
        let columns = data
            .headings
            .iter()
            .cloned()
            .map(|label| {
                view! {
                    <th scope="col">{label}</th>
                }
            })
            .collect_view();
        let rows = data
            .rows
            .iter()
            .map(|row| {
                let name = row.first().cloned().unwrap_or_default();
                let values = data
                    .headings
                    .iter()
                    .enumerate()
                    .skip(1)
                    .map(|(i, _)| {
                        let value = row
                            .get(i)
                            .cloned()
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| "Não informado".to_owned());
                        view! { <td class="record-prewrap">{value}</td> }
                    })
                    .collect_view();
                view! { <tr><th scope="row" class="record-prewrap">{name}</th>{values}</tr> }
            })
            .collect_view();
        view! {
            <p class="commercial-table-hint record-small">
                "Desloque a tabela horizontalmente para consultar todas as colunas."
            </p>
            <div class="commercial-scroll" tabindex="0" role="region" aria-labelledby=title_id.clone()>
                <table class="commercial-table" aria-labelledby=title_id.clone()>
                    <thead><tr>{columns}</tr></thead>
                    <tbody>{rows}</tbody>
                </table>
            </div>
        }
    });
    let paging = data.paging.as_ref().map(|paging| {
        let label = paging.label.clone();
        let previous = paging.previous.as_ref().filter(|href| local_link(href)).cloned();
        let next = paging.next.as_ref().filter(|href| local_link(href)).cloned();
        view! {
            <nav class="record-actions commercial-paging" aria-label=format!("Páginas de {}", data.title)>
                <p>{label}</p>
                {previous.map(|url| view! { <a class="secondary-button" href=url rel="prev">"Página anterior"</a> })}
                {next.map(|url| view! { <a class="secondary-button" href=url rel="next">"Próxima página"</a> })}
            </nav>
        }
    });
    view! {
        <section class="foundation-card">
            <h2 id=heading_id>{title}</h2>
            {empty}{table}{paging}
        </section>
    }
}

fn command_form(
    index: usize,
    command: &CommercialForm,
    scope: &ReliabilityScope,
    csrf: &str,
) -> impl IntoView + use<> {
    let title = command.title.clone();
    let description = command.description.clone();
    let action = command.action.clone();
    let guard = hidden(scope, csrf, &command.operation_key);
    let entity = command.entity_id.clone().unwrap_or_default();
    let expected = command
        .expected_version
        .map(|v| v.to_string())
        .unwrap_or_default();
    let fixed_scope = command.scope_id.clone().map(|id| {
        view! {
            <input type="hidden" name="scope_id" value=id/>
        }
    });
    let button = command.submit_label.clone();
    let field_views = command
        .fields
        .iter()
        .enumerate()
        .filter(|(_, field)| {
            !matches!(
                field.name.as_str(),
                "action"
                    | "entity_id"
                    | "expected_version"
                    | "operation_key"
                    | "csrf"
                    | "organization_id"
                    | "context_version"
            ) && (field.name != "scope_id" || command.scope_id.is_none())
        })
        .map(|(i, field)| field_view(index, i, field))
        .collect_view();
    view! {
        <section class="foundation-card">
            <h2>{title}</h2>
            <p class="record-prewrap">{description}</p>
            <form method="post" action=COMMAND class="record-form">
                {guard}{fixed_scope}
                <input type="hidden" name="entity_id" value=entity/>
                <input type="hidden" name="expected_version" value=expected/>
                <input type="hidden" name="action" value=action/>
                {field_views}
                <div class="record-actions"><button class="primary-button" type="submit">{button}</button></div>
            </form>
        </section>
    }
}

fn field_view(form: usize, index: usize, field: &Field) -> impl IntoView + use<> {
    let id = format!("commercial-form-{form}-field-{index}");
    let help = field.help.clone();
    let help_id = format!("{id}-help");
    let described_by = (!help.is_empty()).then(|| help_id.clone());
    let help_text = (!help.is_empty()).then(|| {
        view! {
            <p class="record-small record-prewrap" id=help_id>{help}</p>
        }
    });
    let label = field.label.clone();
    let required = field.required;
    let name = field.name.clone();
    let value = field.value.clone();
    let label_id = id.clone();
    let control = match &field.kind {
        FieldKind::Text{max} => {
            let max = *max;
            view! {<input id=id type="text" name=name value=value required=required maxlength=max aria-describedby=described_by/>}.into_any()
        }
        FieldKind::Date => view! {
            <input id=id type="date" name=name value=value required=required aria-describedby=described_by/>
        }.into_any(),
        FieldKind::Textarea { max } => {
            let max = *max;
            let content = textarea_content(&value);
            view! {
                <textarea id=id name=name rows="4" required=required maxlength=max aria-describedby=described_by>{content}</textarea>
            }.into_any()
        }
        FieldKind::Select { options } => {
            let choices = options.iter().cloned().map(|item| {
                let selected = item.value == value;
                view! { <option value=item.value selected=selected>{item.label}</option> }
            }).collect_view();
            view! {
                <select id=id name=name required=required aria-describedby=described_by>
                    <option value="" selected=value.is_empty()>{if required {"Selecione"} else {"Nenhuma opção"}}</option>
                    {choices}
                </select>
            }.into_any()
        }
        FieldKind::Checkbox => {
            let checked = value == "true";
            view! {
                <input id=id type="checkbox" name=name value="true" required=required checked=checked aria-describedby=described_by/>
            }.into_any()
        }
    };
    let is_check = matches!(field.kind, FieldKind::Checkbox);
    if is_check {
        view! {
            <div>
                <label for=label_id class="record-check">
                    {control}<span>{label}{required.then_some(" (obrigatório)")}</span>
                </label>
                {help_text}
            </div>
        }
        .into_any()
    } else {
        view! {
            <div class="record-field">
                <label for=label_id>{label}{required.then_some(" (obrigatório)")}</label>
                {control}{help_text}
            </div>
        }
        .into_any()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model() -> CommercialPage {
        CommercialPage {
            title: "Revisar cotação".into(),
            organization_name: "Empresa Fictícia".into(),
            scope: Some(ReliabilityScope {
                organization_id: "empresa-1".into(),
                context_version: 5,
            }),
            csrf: "server-csrf".into(),
            forms: vec![CommercialForm {
                title: "Escolher fornecedor".into(),
                action: "quote_select".into(),
                scope_id: Some("obra-1".into()),
                entity_id: Some("cotacao-1".into()),
                expected_version: Some(17),
                operation_key: "server-key".into(),
                fields: vec![
                    Field::new(
                        "reason",
                        "Justificativa",
                        FieldKind::Textarea { max: 500 },
                        true,
                    )
                    .value("</textarea><strong>texto preservado</strong>")
                    .help("Explique a escolha."),
                    Field::new("csrf", "Campo indevido", FieldKind::Text { max: 10 }, true),
                    Field::new("confirm", "Confirmo", FieldKind::Checkbox, true),
                ],
                submit_label: "Registrar escolha".into(),
                ..CommercialForm::default()
            }],
            ..CommercialPage::default()
        }
    }

    #[test]
    fn native_form_binds_expected_version_and_escapes_draft() {
        let html = page(&model());
        assert!(html.contains("action=\"/privado/contratacao/acao\""));
        assert!(html.contains("name=\"expected_version\" value=\"17\""));
        assert!(html.contains("name=\"context_version\" value=\"5\""));
        assert!(html.contains("name=\"scope_id\" value=\"obra-1\""));
        assert_eq!(html.matches("name=\"csrf\"").count(), 1);
        assert!(html.contains("Explique a escolha."));
        assert!(html.contains("aria-describedby=\"commercial-form-0-field-0-help\""));
        assert!(!html.contains("</textarea><strong>texto preservado</strong>"));
        assert!(html.contains("&lt;strong&gt;texto preservado&lt;/strong&gt;"));
    }

    #[test]
    fn absent_context_never_renders_private_data_or_commands() {
        let mut model = model();
        model.scope = None;
        model.details.push(Detail {
            title: "Detalhe de outra empresa".into(),
            facts: vec![],
            links: vec![],
            message: None,
        });
        let html = page(&model);
        assert!(html.contains("Selecione uma empresa"));
        assert!(!html.contains("Escolher fornecedor"));
        assert!(!html.contains("Detalhe de outra empresa"));
        assert!(!html.contains("server-csrf"));
    }

    #[test]
    fn comparisons_have_column_and_row_headers_and_keyboard_scroll_region() {
        let mut model = model();
        model.tables.push(DataTable {
            title: "Propostas por serviço".into(),
            headings: vec!["Serviço".into(), "Fornecedor".into()],
            rows: vec![vec!["Instalação".into()]],
            empty_message: "Nenhuma proposta".into(),
            paging: None,
        });
        let html = page(&model);
        assert!(html.contains("role=\"region\""));
        assert!(html.contains("tabindex=\"0\""));
        assert!(html.contains("scope=\"col\">Fornecedor"));
        assert!(html.contains("scope=\"row\" class=\"record-prewrap\">Instalação"));
        assert!(html.contains("Não informado"));
    }
}
