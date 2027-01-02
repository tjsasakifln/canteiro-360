//! #61. Conexões externas, pedidos de assinatura, operações e exportação
//! completa. O segredo aparece só na resposta de quem criou ou trocou, nunca
//! na lista, no endereço ou em página posterior.
use crate::{
    projects::{display_date, display_instant},
    record_form::{document, *},
};
use canteiro_contracts::integrations::*;
use canteiro_domain::{EntityId, integrations::*};
use leptos::prelude::*;

pub const INTEGRATIONS_PAGE: &str = "/privado/integracoes";
pub const INTEGRATIONS_ACTION: &str = "/privado/integracoes/acao";
pub const INTEGRATIONS_EXPORT: &str = "/privado/integracoes/exportacao";

pub fn integrations_link(scope: EntityId) -> String {
    format!("{INTEGRATIONS_PAGE}?registro={scope}")
}

fn kinds() -> Vec<(String, String)> {
    ConnectionKind::ALL
        .iter()
        .map(|k| (k.key().into(), k.label().into()))
        .collect()
}

/// Nome do campo de cada permissão no formulário.
pub fn scope_field(scope: ApiScope) -> String {
    format!("permissao_{}", scope.key().replace(':', "_"))
}

fn revealed(secret: &RevealedSecret) -> AnyView {
    view! {
        <section class="foundation-card integration-secret" aria-labelledby="segredo-titulo" role="status">
            <h2 id="segredo-titulo">"Segredo da conexão"</h2>
            <p>"Copie agora e guarde em cofre de senhas do sistema de destino. Ele não será mostrado de novo; se perder, troque o segredo."</p>
            <label class="record-field"><span>"Segredo"</span>
                <input type="text" readonly=true value=secret.value.clone() autocomplete="off" spellcheck="false" aria-describedby="segredo-uso"/>
            </label>
            <p id="segredo-uso">{secret.usage.clone()}</p>
            <p>{format!("Identificação visível depois: {}", secret.prefix)}</p>
        </section>
    }
    .into_any()
}

pub fn integrations_page(
    data: &IntegrationsPage,
    raw: &Fields,
    message: Option<&str>,
    secret: Option<&RevealedSecret>,
    key: &dyn Fn() -> String,
) -> String {
    let body = data.context.as_ref().map(|context| {
        if !data.manager {
            return view! {
                <p class="foundation-card">"Só quem administra a empresa, com verificação em duas etapas, vê e gere conexões externas. Peça a quem administra se precisar de uma integração."</p>
            }
            .into_any();
        }
        let form = FormPage { context, csrf: &data.csrf, action: INTEGRATIONS_ACTION, raw, key };
        let current = data.signature.as_ref().map(|s| s.scope.to_string()).unwrap_or_default();
        let options = data.scopes.iter().map(|(id, label)| (id.to_string(), label.clone())).collect();
        view! {
            {secret.map(revealed)}
            <p class="foundation-card">"Contas de sistemas públicos de contratação, como SICOP e SGPe, não são conectadas aqui. Nenhuma conexão pede usuário ou senha de outro sistema."</p>
            {new_connection(&form, data)}
            <h2>"Conexões"</h2>
            {data.connections.is_empty().then(|| view! {<p>"Nenhuma conexão criada."</p>})}
            {data.connections.iter().map(|c| connection(&form, c)).collect_view()}
            <h2>"Pedir assinatura"</h2>
            {picker(INTEGRATIONS_PAGE, "registro", "Obra ou contrato", &current, options)}
            {data.signature.as_ref().map(|s| signature(&form, data, s))}
            <h2>"Operações externas recentes"</h2>
            {operations(&data.operations)}
            <h2>"Exportação completa"</h2>
            {export(&form, data)}
        }
        .into_any()
    });
    document(
        "Integrações",
        "Acesso de sistemas à API, provedor de assinatura, avisos para sistemas externos e cópia completa dos dados da empresa.",
        &data.organization,
        data.context.as_ref(),
        raw,
        message,
        body,
    )
}

fn new_connection(form: &FormPage<'_>, data: &IntegrationsPage) -> AnyView {
    let f = form.draft("create");
    let permissions = ApiScope::ALL
        .iter()
        .map(|s| f.check(&scope_field(*s), s.label()))
        .collect_view();
    let works = data
        .scopes
        .iter()
        .map(|(id, label)| f.check(&format!("obra_{id}"), label))
        .collect_view();
    form.section(
        f,
        "create",
        "Criar conexão",
        "A conexão vale até a data escolhida. O acesso de sistema só consulta as obras marcadas que você também pode ver. O segredo aparece uma única vez, logo após criar.",
        "Criar conexão",
        view! {
            {f.select("kind", "Tipo", "", kinds(), true)}
            {f.text("label", "Nome da conexão", "", 80)}
            {f.text("account_ref", "Identificador da conta no serviço externo, sem senha", "", 120)}
            <fieldset class="record-field"><legend>"Permissões do acesso de sistema"</legend>{permissions}</fieldset>
            <fieldset class="record-field"><legend>"Obras e contratos liberados ao acesso de sistema"</legend>{works}</fieldset>
            {f.optional("destination_url", "Endereço de destino do aviso, com https", "", 300)}
            {f.date("expires_on", "Válida até", "", true)}
            {f.text("reason", "Motivo", "", 500)}
        },
    )
}

fn connection(form: &FormPage<'_>, c: &ConnectionView) -> AnyView {
    let mut rows = vec![
        ("Situação", c.situation.label().to_owned()),
        ("Tipo", c.kind.label().to_owned()),
        ("Conta", c.account_ref.clone()),
        ("Responsável", c.responsible.clone()),
        ("Identificação da credencial", c.prefix.clone()),
        ("Válida até", display_date(c.expires_on)),
        (
            "Último uso",
            c.last_use
                .as_deref()
                .map_or_else(|| "Nunca usada".into(), display_instant),
        ),
        (
            "Consultas hoje, horário de Brasília",
            c.calls_today.to_string(),
        ),
    ];
    if c.kind == ConnectionKind::ApiClient {
        rows.push((
            "Permissões",
            c.scopes
                .iter()
                .map(|s| s.label())
                .collect::<Vec<_>>()
                .join("; "),
        ));
        rows.push(("Obras e contratos", c.scope_names.join("; ")));
    }
    if c.kind == ConnectionKind::SignatureProvider {
        rows.push((
            "Endereço de avisos",
            format!("/api/v1/webhooks/{}", c.public_id),
        ));
    }
    if let Some(host) = &c.destination_host {
        rows.push(("Destino", host.clone()));
    }
    let change =
        |act: &'static str, title: &'static str, help: &'static str, button: &'static str| {
            let f = form.draft_of(act, "connection", c.id);
            form.section(
                f,
                act,
                &format!("{title}: {}", c.label),
                help,
                button,
                view! {
                    {hidden_value("connection", c.id)}
                    {hidden_value("expected_version", c.version)}
                    {f.text("reason", "Motivo", "", 500)}
                },
            )
        };
    let open = c.situation != Situation::Revoked;
    view! {
        <article class="foundation-card" aria-label=c.label.clone()>
            <h3>{c.label.clone()}</h3>
            {facts(rows)}
            {table(
                &format!("Histórico de {}", c.label),
                &["Ato", "Data", "Quem", "Motivo"],
                c.events.iter().map(|e| vec![e.label.clone(), display_instant(&e.recorded_at), e.author.clone(), e.reason.clone()]).collect(),
            )}
            {open.then(|| change("rotate", "Trocar segredo", "O segredo atual deixa de valer na hora. Atualize o sistema de destino com o novo, mostrado uma única vez.", "Trocar segredo"))}
            {(c.situation == Situation::Active).then(|| change("suspend", "Suspender", "Nada entra nem sai por esta conexão até ser reativada.", "Suspender"))}
            {(c.situation == Situation::Suspended).then(|| change("reactivate", "Reativar", "A conexão volta a funcionar com o segredo atual.", "Reativar"))}
            {open.then(|| change("revoke", "Revogar", "A revogação é definitiva. Avisos pendentes para este destino não serão enviados.", "Revogar"))}
        </article>
    }
    .into_any()
}

fn signature(form: &FormPage<'_>, data: &IntegrationsPage, s: &SignatureScope) -> AnyView {
    let providers: Vec<(String, String)> = data
        .connections
        .iter()
        .filter(|c| c.kind == ConnectionKind::SignatureProvider && c.situation == Situation::Active)
        .map(|c| (c.id.to_string(), c.label.clone()))
        .collect();
    let files: Vec<(String, String)> = s
        .files
        .iter()
        .map(|d| {
            (
                format!("{}:{}:{}", d.reference.id, d.reference.version, d.sha256),
                format!("{} · revisão {}", d.name, d.reference.version),
            )
        })
        .collect();
    let f = form.draft("request_signature");
    let delivery = if data.signature_delivery {
        "O pedido é enviado ao provedor pelo processamento em segundo plano. A assinatura fica presa à revisão e ao resumo do arquivo enviados; uma nova revisão precisa de novo pedido, e um pedido de revisão substituída antes do envio não é enviado."
    } else {
        "Envio automático não configurado neste servidor: o pedido fica registrado e não sai do sistema até que a administração do servidor configure o provedor de assinatura. A assinatura fica presa à revisão e ao resumo do arquivo."
    };
    let request = if providers.is_empty() {
        view! {<p class="foundation-card">"Crie e mantenha ativa uma conexão com provedor de assinatura para pedir assinaturas."</p>}.into_any()
    } else {
        form.section(
            f,
            "request_signature",
            if data.signature_delivery {
                "Enviar para assinatura"
            } else {
                "Registrar pedido de assinatura"
            },
            delivery,
            if data.signature_delivery {
                "Enviar para assinatura"
            } else {
                "Registrar pedido"
            },
            view! {
                {hidden_value("scope", s.scope)}
                {f.select("connection", "Provedor", "", providers, true)}
                {f.select("document", "Arquivo e revisão", "", files, true)}
                {f.text("signer_name", "Nome de quem assina", "", 160)}
                {f.text("signer_email", "E-mail de quem assina", "", 254)}
                {f.text("reason", "Motivo", "", 500)}
            },
        )
    };
    let rows = s
        .requests
        .iter()
        .map(|r| {
            vec![
                format!("{} · revisão {}", r.document_name, r.document_version),
                r.signer_name.clone(),
                r.state.map_or_else(
                    || {
                        data.operations
                            .iter()
                            .find(|o| o.id == r.operation)
                            .map_or_else(
                                || "Sem resposta do provedor registrada.".to_owned(),
                                |o| o.status(&display_instant),
                            )
                    },
                    |st| st.label().to_owned(),
                ),
                if r.state == Some(SignatureState::Signed) {
                    r.validity.text()
                } else {
                    "Sem assinatura registrada.".into()
                },
                r.document_sha256.clone(),
            ]
        })
        .collect();
    view! {
        <h3>{s.label.clone()}</h3>
        {request}
        {table("Pedidos de assinatura", &["Arquivo", "Quem assina", "Situação", "Validade", "Resumo SHA-256"], rows)}
    }
    .into_any()
}

fn operations(list: &[OperationView]) -> AnyView {
    if list.is_empty() {
        return view! {<p>"Nenhuma operação externa registrada."</p>}.into_any();
    }
    table(
        "Operações externas",
        &[
            "Operação",
            "Conexão",
            "Situação",
            "Tentativas",
            "Aviso ao responsável",
            "Registrada em",
        ],
        list.iter()
            .map(|o| {
                vec![
                    o.kind.label().to_owned(),
                    o.connection.clone(),
                    o.status(&display_instant),
                    o.attempts
                        .iter()
                        .map(|a| {
                            format!("{}. {}: {}", a.attempt, a.action.label(), a.outcome.label())
                        })
                        .collect::<Vec<_>>()
                        .join("; "),
                    o.mail.clone().unwrap_or_else(|| "Nenhum".into()),
                    display_instant(&o.recorded_at),
                ]
            })
            .collect(),
    )
}

fn export(form: &FormPage<'_>, data: &IntegrationsPage) -> AnyView {
    let destinations: Vec<(String, String)> = data
        .connections
        .iter()
        .filter(|c| c.kind == ConnectionKind::OutboundWebhook && c.situation == Situation::Active)
        .map(|c| (c.id.to_string(), c.label.clone()))
        .collect();
    let f = form.draft("export");
    let list = data.exports.iter().map(|x| {
        let link = format!("{INTEGRATIONS_EXPORT}?exportacao={}", x.id);
        let downloads = x.downloads.iter().map(|d| format!("{} em {}", d.author, display_instant(&d.recorded_at))).collect::<Vec<_>>().join("; ");
        view! {
            <article class="foundation-card" aria-label=format!("Exportação de {}", display_instant(&x.recorded_at))>
                {facts(vec![
                    ("Finalidade", x.purpose.clone()),
                    ("Pedida por", x.author.clone()),
                    ("Gerada em", display_instant(&x.recorded_at)),
                    ("Tabelas e linhas", format!("{} tabelas, {} linhas", x.table_count, x.row_count)),
                    ("Tamanho", format!("{} bytes", x.size)),
                    ("Resumo SHA-256", x.archive_sha256.clone()),
                    ("Aviso para sistema externo", x.destination.clone().map_or_else(|| "Nenhum destino".into(), |d| format!("{d}. A situação do envio aparece em Operações externas recentes."))),
                    ("Downloads", if downloads.is_empty() { "Nenhum".into() } else { downloads }),
                ])}
                <a class="secondary-button" href=link>"Baixar arquivo ZIP"</a>
            </article>
        }
    }).collect_view();
    view! {
        {form.section(
            f,
            "export",
            "Gerar exportação",
            "Gera um ZIP com todos os dados da empresa em JSON, dicionário de dados e manifesto assinado. Segredos de integração e autorizações temporárias ficam fora, com o motivo no dicionário. Cada download fica registrado.",
            "Gerar exportação",
            view! {
                {f.text("purpose", "Finalidade", "", 200)}
                {f.select("destination", "Avisar sistema externo, opcional", "", destinations, false)}
                {f.text("reason", "Motivo", "", 500)}
            },
        )}
        {data.exports.is_empty().then(|| view! {<p>"Nenhuma exportação gerada."</p>})}
        {list}
    }
    .into_any()
}
