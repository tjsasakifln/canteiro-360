//! #58. Compartilhar um item com alguém de fora e responder ao que chegou.
use crate::{
    projects::{display_date, display_instant},
    record_form::{document, *},
};
use canteiro_contracts::portal::*;
use canteiro_domain::{EntityId, portal::*};
use leptos::prelude::*;

pub const SHARE_PAGE: &str = "/privado/compartilhar";
pub const SHARE_ACTION: &str = "/privado/compartilhar/acao";
pub const PORTAL_PAGE: &str = "/privado/portal";
pub const PORTAL_ACTION: &str = "/privado/portal/acao";
pub const PORTAL_FILE: &str = "/privado/portal/arquivo";
pub const PORTAL_UPLOAD: &str = "/privado/portal/envio";

pub fn share_link(scope: EntityId) -> String {
    format!("{SHARE_PAGE}?registro={scope}")
}
pub fn portal_link(share: EntityId) -> String {
    format!("{PORTAL_PAGE}?item={share}")
}

fn purposes() -> Vec<(String, String)> {
    SharePurpose::ALL
        .into_iter()
        .map(|p| (p.key().into(), p.label().into()))
        .collect()
}

/// O que a pessoa respondeu, em texto corrido.
fn outcome(e: &PortalEventView) -> String {
    let text = |name: &str| {
        e.body
            .get(name)
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_owned()
    };
    match e.kind {
        PortalEventKind::Uploaded => format!("{}. {}", text("file_name"), text("status")),
        PortalEventKind::Proposed => serde_json::from_value::<Proposal>(e.body.clone())
            .map(|p| {
                let price = p.amount.map_or_else(|| "sem valor informado".into(), money);
                format!("{} Prazo de {} dias, {price}.", p.description, p.days)
            })
            .unwrap_or_default(),
        PortalEventKind::Accepted | PortalEventKind::Declined => {
            format!("Arquivo conferido: {}", text("sha256"))
        }
        PortalEventKind::Opened | PortalEventKind::Revoked => String::new(),
    }
}

fn trail(s: &ShareView) -> AnyView {
    table(
        &format!("Histórico de {}", s.title),
        &["Ato", "Data", "Quem", "Observação", "Conteúdo"],
        s.events
            .iter()
            .map(|e| {
                vec![
                    e.kind.label().into(),
                    display_instant(&e.recorded_at),
                    e.author.clone(),
                    e.reason.clone(),
                    outcome(e),
                ]
            })
            .collect(),
    )
}

pub fn share_page(
    data: &SharePage,
    raw: &Fields,
    message: Option<&str>,
    key: &dyn Fn() -> String,
) -> String {
    let body = data.context.as_ref().map(|context| {
        let form = FormPage { context, csrf: &data.csrf, action: SHARE_ACTION, raw, key };
        let options = data.scopes.iter().map(|(id, label)| (id.to_string(), label.clone())).collect();
        let current = data.detail.as_ref().map(|d| d.scope.to_string()).unwrap_or_default();
        let detail = data.detail.as_ref().map(|d| {
            view! {
                <h2>{d.label.clone()}</h2>
                {new_share(&form, d)}
                <h2>"Itens compartilhados"</h2>
                {d.shares.is_empty().then(|| view! {<p>"Nada foi compartilhado neste registro."</p>})}
                {d.shares.iter().map(|s| shared(&form, d.scope, s)).collect_view()}
            }
        });
        view! {
            {data.scopes.is_empty().then(|| view! {<p class="foundation-card">"Você não gerencia registros que possam ser compartilhados."</p>})}
            {picker(SHARE_PAGE, "registro", "Projeto, contrato ou obra", &current, options)}
            {detail}
        }
    });
    document(
        "Compartilhar",
        "Envie um item por vez, com prazo. A pessoa vê só o item enviado, sem custos, preços nem outros participantes.",
        &data.organization,
        data.context.as_ref(),
        raw,
        message,
        body,
    )
}

fn new_share(form: &FormPage<'_>, d: &ShareDetail) -> AnyView {
    if d.people.is_empty() {
        return view! {<p class="foundation-card">"Convide a pessoa em "<a href="/organizacoes">"Empresa"</a>" antes de compartilhar."</p>}.into_any();
    }
    let f = form.draft("share");
    let people = d
        .people
        .iter()
        .map(|(id, email)| (id.to_string(), email.clone()))
        .collect();
    form.section(
        f,
        "share",
        "Compartilhar um item",
        "Confira o arquivo antes de enviar: a pessoa recebe o documento inteiro.",
        "Compartilhar",
        view! {
            {hidden_value("scope", d.scope)}
            {f.select("recipient", "Quem recebe", "", people, true)}
            {f.select("purpose", "O que a pessoa fará", "", purposes(), true)}
            {f.text("title", "Título", "", 200)}
            {f.area("message", "Orientação para a pessoa", true, 2_000)}
            {f.select("document", "Arquivo, obrigatório para consulta e aceite", "", document_options(&d.files), false)}
            {f.date("expires_on", "Disponível até", "", true)}
            {f.text("reason", "Motivo", "", 500)}
        },
    )
}

fn shared(form: &FormPage<'_>, scope: EntityId, s: &ShareView) -> AnyView {
    let f = form.draft_of("revoke", "share", s.id);
    let revoked = s.events.iter().any(|e| e.kind == PortalEventKind::Revoked);
    let state = if s.active {
        "Ativo"
    } else if revoked {
        "Revogado"
    } else {
        "Vencido"
    };
    view! {
        <article class="foundation-card" aria-label=s.title.clone()>
            <h3>{s.title.clone()}</h3>
            {facts(vec![
                ("Situação", state.into()),
                ("Quem recebe", s.recipient.clone().unwrap_or_default()),
                ("Finalidade", s.purpose.label().into()),
                ("Disponível até", display_date(s.expires_on)),
                ("Arquivo", s.document.as_ref().map_or_else(|| "Nenhum".into(), |d| format!("{} · revisão {}", d.name, d.reference.version))),
            ])}
            {trail(s)}
            {s.active.then(|| form.section(
                f, "revoke", "Revogar acesso",
                "A pessoa deixa de ver o item e de abrir o arquivo. Cópias já baixadas continuam com ela.",
                "Revogar",
                view! {{hidden_value("scope", scope)}{hidden_value("share", s.id)}{f.text("reason", "Motivo", "", 500)}},
            ))}
        </article>
    }
    .into_any()
}

pub fn portal_page(
    data: &PortalPage,
    raw: &Fields,
    message: Option<&str>,
    key: &dyn Fn() -> String,
) -> String {
    let body = data.context.as_ref().map(|context| {
        let form = FormPage { context, csrf: &data.csrf, action: PORTAL_ACTION, raw, key };
        let chosen = data
            .selected
            .and_then(|id| data.items.iter().find(|i| i.id == id));
        let list = data.items.iter().map(|i| view! {
            <li><a href=portal_link(i.id)>{i.title.clone()}</a>
                <span>{format!("{} · até {}", i.purpose.label(), display_date(i.expires_on))}</span></li>
        }).collect_view();
        view! {
            {chosen.map(|i| item(&form, i))}
            <h2>"Itens disponíveis"</h2>
            {if data.items.is_empty() {
                view! {<p>"Não há itens para você agora."</p>}.into_any()
            } else {
                view! {<ul class="foundation-card portal-list">{list}</ul>}.into_any()
            }}
        }
    });
    document(
        "Recebidos",
        "Documentos e pedidos que a empresa enviou para você.",
        &data.organization,
        data.context.as_ref(),
        raw,
        message,
        body,
    )
}

fn item(form: &FormPage<'_>, i: &ShareView) -> AnyView {
    let file = i.document.as_ref().map(|d| {
        view! {<p><a class="secondary-button" href=format!("{PORTAL_FILE}?item={}", i.id)>{format!("Abrir {}", d.name)}</a></p>}
    });
    let act = match i.purpose {
        SharePurpose::View => ().into_any(),
        SharePurpose::Accept if i.answered() => {
            view! {<p role="status">"Você já respondeu a este item."</p>}.into_any()
        }
        SharePurpose::Accept => {
            let (yes, no) = (form.draft("accept"), form.draft("decline"));
            view! {
                {form.section(yes, "accept", "Aceitar entrega", "O aceite vale para o arquivo acima e não pode ser refeito.", "Aceitar",
                    view! {{hidden_value("share", i.id)}{yes.text("reason", "Observação", "", 500)}})}
                {form.section(no, "decline", "Recusar entrega", "Explique o que precisa ser corrigido.", "Recusar",
                    view! {{hidden_value("share", i.id)}{no.text("reason", "O que corrigir", "", 500)}})}
            }.into_any()
        }
        SharePurpose::Propose => {
            let f = form.draft("propose");
            form.section(
                f,
                "propose",
                "Propor execução",
                "A proposta será analisada. Ela não autoriza o início do serviço.",
                "Enviar proposta",
                view! {
                    {hidden_value("share", i.id)}
                    {f.area("description", "O que será feito", true, 4_000)}
                    {f.text("days", "Prazo em dias", "", 4)}
                    {f.optional("amount", "Valor em reais, se houver", "", 24)}
                    {f.text("reason", "Observação", "", 500)}
                },
            )
        }
        SharePurpose::Upload => upload(form, i),
    };
    view! {
        <article class="foundation-card" aria-label=i.title.clone()>
            <h2>{i.title.clone()}</h2>
            <p>{i.message.clone()}</p>
            {facts(vec![("Enviado por", i.sender.clone()), ("Disponível até", display_date(i.expires_on))])}
            {file}
        </article>
        {act}
        {trail(i)}
    }
    .into_any()
}

/// O arquivo vai por último, depois da identificação e da observação.
fn upload(form: &FormPage<'_>, i: &ShareView) -> AnyView {
    let f = form.draft("upload");
    view! {
        <form method="post" action=PORTAL_UPLOAD enctype="multipart/form-data" class="record-form foundation-card" aria-label="Enviar documento">
            <h2>"Enviar documento"</h2>
            {crate::projects::hidden(form.context, form.csrf, &(form.key)())}
            {hidden_value("action", "upload")}
            {hidden_value("share", i.id)}
            {f.text("reason", "Descrição do documento", "", 500)}
            <label class="record-field"><span>"Arquivo PDF ou imagem, até 5 MB"</span>
                <input type="file" name="file" required accept=".pdf,.png,.jpg,.jpeg"/></label>
            <button class="primary-button" type="submit">"Enviar"</button>
        </form>
    }
    .into_any()
}
