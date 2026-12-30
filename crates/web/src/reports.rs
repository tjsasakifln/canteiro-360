//! #59. Busca por palavra familiar, favoritos, painel e relatórios.
use crate::{
    projects::{display_date, display_instant, text_field},
    record_form::{document, *},
};
use canteiro_contracts::reports::*;
use canteiro_domain::{EntityId, reports::*};
use leptos::prelude::*;

pub const FINDER_PAGE: &str = "/privado/busca";
pub const FINDER_ACTION: &str = "/privado/busca/acao";
pub const REPORT_PAGE: &str = "/privado/relatorios";
pub const REPORT_ACTION: &str = "/privado/relatorios/acao";
pub const REPORT_FILE: &str = "/privado/relatorios/arquivo";

fn encoded(value: &str) -> String {
    use std::fmt::Write;
    value.bytes().fold(String::new(), |mut out, b| {
        if b.is_ascii_alphanumeric() || b"-_.".contains(&b) {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
        out
    })
}

pub fn finder_link(query: &str) -> String {
    format!("{FINDER_PAGE}?q={}", encoded(query))
}

pub fn report_link(f: &ReportFilter, request: Option<EntityId>, page: usize) -> String {
    if let Some(id) = request {
        return format!("{REPORT_PAGE}?pedido={id}&pagina={page}");
    }
    let mut out = format!("{REPORT_PAGE}?tipo={}", f.kind.key());
    for (name, value) in [
        ("obra", f.work.map(|v| v.to_string())),
        ("municipio", f.municipality.clone()),
        ("de", f.from.map(|v| v.to_string())),
        ("ate", f.to.map(|v| v.to_string())),
    ] {
        if let Some(value) = value {
            out.push_str(&format!("&{name}={}", encoded(&value)));
        }
    }
    if page > 1 {
        out.push_str(&format!("&pagina={page}"));
    }
    out
}

fn search(query: &str) -> AnyView {
    view! {
        <form class="foundation-card record-form" method="get" action=FINDER_PAGE role="search" aria-label="Buscar">
            {text_field("O que você procura?", "q", query.to_owned(), "search", true, 200)}
            <button class="primary-button" type="submit">"Buscar"</button>
        </form>
    }
    .into_any()
}

fn saved_list(
    form: &FormPage<'_>,
    saved: &[SavedView],
    title: &str,
    extra: &dyn Fn() -> AnyView,
) -> AnyView {
    if saved.is_empty() {
        return ().into_any();
    }
    let items = saved
        .iter()
        .map(|s| {
            let (name, link) = match &s.entry {
                Some((name, link)) => (name.clone(), Some(link.clone())),
                None => ("Item sem acesso".to_owned(), None),
            };
            let label = format!("Remover {name}");
            view! {
                <li>
                    {match link {
                        Some(link) => view! {<a href=link>{name.clone()}</a>}.into_any(),
                        None => view! {<span>{name.clone()}</span>}.into_any(),
                    }}
                    {form.form("remove", &label, "Remover", view! {{hidden_value("item", s.id)}{extra()}})}
                </li>
            }
        })
        .collect_view();
    view! {<section class="foundation-card"><h2>{title.to_owned()}</h2><ul class="saved-list">{items}</ul></section>}.into_any()
}

pub fn finder_page(
    data: &FinderPage,
    raw: &Fields,
    message: Option<&str>,
    key: &dyn Fn() -> String,
) -> String {
    let body = data.context.as_ref().map(|context| {
        let form = FormPage { context, csrf: &data.csrf, action: FINDER_ACTION, raw, key };
        let back = || hidden_value("q", &data.query);
        let tasks = data.tasks.iter().map(|(id, label, path)| view! {
            <li><a href=path.clone()>{label.clone()}</a>
                {form.form("save_task", &format!("Favoritar {label}"), "Favoritar", view! {{hidden_value("task", id)}{back()}})}</li>
        }).collect_view();
        let records = data.records.iter().map(|f| view! {
            <li><span>{f.kind.clone()}</span><a href=f.link.clone()>{f.label.clone()}</a>
                {(!f.detail.is_empty()).then(|| view! {<small>{f.detail.clone()}</small>})}
                {f.scope.map(|scope| form.form("save_record", &format!("Favoritar {}", f.label), "Favoritar", view! {{hidden_value("scope", scope)}{back()}}))}</li>
        }).collect_view();
        let searched = !data.query.is_empty();
        let empty = searched && data.tasks.is_empty() && data.records.is_empty();
        view! {
            {search(&data.query)}
            {empty.then(|| view! {<p role="status">"Nada encontrado nos registros que você consulta. Tente outra palavra."</p>})}
            {(!data.tasks.is_empty()).then(|| view! {<section class="foundation-card"><h2>"Tarefas"</h2><ul class="saved-list">{tasks}</ul></section>})}
            {(!data.records.is_empty()).then(|| view! {<section class="foundation-card"><h2>"Registros"</h2><ul class="saved-list">{records}</ul>
                {data.truncated.then(|| view! {<p>"Há mais resultados. Use outra palavra para reduzir a lista."</p>})}</section>})}
            {saved_list(&form, &data.saved, "Favoritos", &|| back())}
        }
    });
    document(
        "Buscar",
        "Encontre uma tarefa, obra, contrato, projeto, arquivo ou título.",
        &data.organization,
        data.context.as_ref(),
        raw,
        message,
        body,
    )
}

fn filter_fields(f: &ReportFilter) -> AnyView {
    view! {
        {hidden_value("tipo", f.kind.key())}
        {hidden_value("obra", f.work.map(|v| v.to_string()).unwrap_or_default())}
        {hidden_value("municipio", f.municipality.clone().unwrap_or_default())}
        {hidden_value("de", f.from.map(|v| v.to_string()).unwrap_or_default())}
        {hidden_value("ate", f.to.map(|v| v.to_string()).unwrap_or_default())}
    }
    .into_any()
}

fn shown(cell: &ReportCell) -> String {
    match cell {
        ReportCell::Text(v) => v.clone(),
        ReportCell::Number(v) => number(v),
        ReportCell::Money(v) => money(*v),
        ReportCell::Date(v) => display_date(*v),
    }
}

/// Barras da mesma coluna, com o valor escrito. A tabela traz tudo.
fn chart(d: &ReportDocument) -> AnyView {
    let column = match d.filter.kind {
        ReportKind::Portfolio => 3,
        ReportKind::Municipality => 2,
        _ => return ().into_any(),
    };
    // Só a proporção do desenho usa número aproximado.
    let size = |c: Option<&ReportCell>| match c {
        Some(ReportCell::Money(v)) => v.to_string().parse::<f64>().unwrap_or(0.0).max(0.0),
        _ => 0.0,
    };
    let max = d
        .rows
        .iter()
        .map(|r| size(r.cells.get(column)))
        .fold(0.0, f64::max);
    if max <= 0.0 {
        return ().into_any();
    }
    let bars = d
        .rows
        .iter()
        .take(12)
        .map(|r| {
            let width = format!("{:.1}", size(r.cells.get(column)) / max * 100.0);
            view! {
                <li><a href=r.link.clone()>{r.cells.first().map(shown)}</a>
                    <svg viewBox="0 0 100 6" preserveAspectRatio="none" aria-hidden="true"><rect width=width height="6"></rect></svg>
                    <span>{r.cells.get(column).map(shown)}</span></li>
            }
        })
        .collect_view();
    view! {
        <figure class="foundation-card report-chart"><figcaption>{d.filter.kind.columns()[column]}" por linha"</figcaption><ul>{bars}</ul></figure>
    }
    .into_any()
}

fn lines(d: &ReportDocument) -> AnyView {
    let head = d
        .filter
        .kind
        .columns()
        .iter()
        .map(|c| view! {<th scope="col">{*c}</th>})
        .collect_view();
    let body = d
        .rows
        .iter()
        .map(|r| {
            let mut cells = r.cells.iter();
            let first = cells.next().map(shown).unwrap_or_default();
            let link = r.link.clone();
            let rest = cells.map(|c| view! {<td>{shown(c)}</td>}).collect_view();
            view! {<tr><th scope="row"><a href=link>{first}</a></th>{rest}</tr>}
        })
        .collect_view();
    let name = d.filter.kind.label();
    view! {
        <div class="commercial-page"><div class="commercial-scroll" tabindex="0" role="region" aria-label=name>
            <table class="commercial-table"><caption>{name}</caption>
                <thead><tr>{head}</tr></thead><tbody>{body}</tbody></table>
        </div></div>
    }
    .into_any()
}

fn requests(data: &ReportPage) -> AnyView {
    if data.requests.is_empty() {
        return ().into_any();
    }
    let waiting = data.requests.iter().any(|r| r.stage == ReportStage::Queued);
    let items = data
        .requests
        .iter()
        .map(|r| {
            let name = format!(
                "{} · {}",
                r.filter.kind.label(),
                display_instant(&r.requested_at)
            );
            let state = match r.stage {
                ReportStage::Queued => view! {<span role="status">"Em geração"</span>}.into_any(),
                ReportStage::Failed => {
                    view! {<span role="status">{r.message.clone()}</span>}.into_any()
                }
                ReportStage::Ready => {
                    let file =
                        |format: &str| format!("{REPORT_FILE}?pedido={}&formato={format}", r.id);
                    let label = |format: &str| format!("Baixar {format} de {name}");
                    view! {
                        <a href=report_link(&r.filter, Some(r.id), 1)>"Abrir"</a>
                        <a href=file("pdf") aria-label=label("PDF")>"PDF"</a>
                        <a href=file("xlsx") aria-label=label("planilha")>"Planilha"</a>
                        <a href=file("csv") aria-label=label("CSV")>"CSV"</a>
                    }
                    .into_any()
                }
            };
            view! {<li><strong>{name.clone()}</strong>{state}</li>}
        })
        .collect_view();
    view! {
        <section class="foundation-card"><h2>"Arquivos gerados"</h2>
            {waiting.then(|| view! {<p>"A geração continua se você sair desta página. "<a href=report_link(&data.filter, data.request, data.page)>"Atualizar situação"</a></p>})}
            <ul class="saved-list">{items}</ul>
        </section>
    }.into_any()
}

pub fn report_page(
    data: &ReportPage,
    raw: &Fields,
    message: Option<&str>,
    key: &dyn Fn() -> String,
) -> String {
    let body = data.context.as_ref().map(|context| {
        let form = FormPage { context, csrf: &data.csrf, action: REPORT_ACTION, raw, key };
        let f = &data.filter;
        let kinds = ReportKind::ALL.iter().map(|k| (k.key().to_owned(), k.label().to_owned())).collect();
        let works = data.works.iter().map(|(id, name)| (id.to_string(), name.clone())).collect();
        let day = |v: Option<canteiro_domain::CivilDate>| v.map(|v| v.to_string()).unwrap_or_default();
        let current = f.work.map(|v| v.to_string()).unwrap_or_default();
        let result = data.document.as_ref().map(|d| {
            let cards = d.totals.iter().map(|(name, value)| view! {<dt>{name.clone()}</dt><dd>{shown(value)}</dd>}).collect_view();
            let filter = form.draft("save_filter");
            let period = match (f.from, f.to) {
                _ if f.kind.positional() => None,
                (Some(a), Some(b)) => Some(format!("De {} a {}.", display_date(a), display_date(b))),
                (Some(a), None) => Some(format!("Desde {}.", display_date(a))),
                (None, Some(b)) => Some(format!("Até {}.", display_date(b))),
                _ => None,
            };
            view! {
                <section class="foundation-card" aria-labelledby="report-title">
                    <h2 id="report-title">{f.kind.label()}</h2>
                    <p>{format!("Posição de {}.", display_instant(&d.cut_at))}
                        {data.request.is_some().then_some(" Este é o arquivo gerado, sem mudanças posteriores.")}</p>
                    {d.work.clone().map(|w| view! {<p>{format!("Obra: {w}.")}</p>})}
                    {f.municipality.clone().map(|m| view! {<p>{format!("Município: {m}.")}</p>})}
                    {period.map(|p| view! {<p>{p}</p>})}
                    <p>{f.kind.policy()}</p>
                    <dl class="record-facts">{cards}</dl>
                    <p><small>{format!("Versão do relatório {}. Política de cálculo {}.", d.version, d.calculation_policy)}</small></p>
                </section>
                {chart(d)}
                {if d.rows.is_empty() { view! {<p role="status">"Nenhum registro com este filtro."</p>}.into_any() } else { lines(d) }}
                {(data.pages > 1).then(|| view! {
                    <nav class="report-pages" aria-label="Páginas do relatório">
                        {(data.page > 1).then(|| view! {<a href=report_link(f, data.request, data.page - 1)>"Página anterior"</a>})}
                        <span>{format!("Página {} de {}", data.page, data.pages)}</span>
                        {(data.page < data.pages).then(|| view! {<a href=report_link(f, data.request, data.page + 1)>"Próxima página"</a>})}
                    </nav>
                })}
                {data.request.is_none().then(|| form.form("generate", "Gerar PDF e planilhas", "Gerar PDF e planilhas", filter_fields(f)))}
                {form.section(filter, "save_filter", "Guardar este filtro", "O filtro volta a consultar os registros quando for aberto.", "Guardar filtro",
                    view! {{filter_fields(f)}{filter.text("name", "Nome do filtro", "", 120)}})}
            }
        });
        view! {
            <form class="foundation-card record-form" method="get" action=REPORT_PAGE aria-label="Escolher relatório">
                {select("tipo", "Relatório", f.kind.key(), kinds, true)}
                {select("obra", "Obra", &current, works, false)}
                {text_field("Município e UF, na carteira", "municipio", f.municipality.clone().unwrap_or_default(), "text", false, 120)}
                {text_field("De", "de", day(f.from), "date", false, 10)}
                {text_field("Até", "ate", day(f.to), "date", false, 10)}
                <button class="primary-button" type="submit">"Consultar"</button>
            </form>
            {requests(data)}
            {saved_list(&form, &data.saved, "Filtros guardados", &|| filter_fields(f))}
            {result}
        }
    });
    document(
        "Relatórios",
        "Comece pelas pendências. Cada linha abre o registro de origem.",
        &data.organization,
        data.context.as_ref(),
        raw,
        message,
        body,
    )
}
