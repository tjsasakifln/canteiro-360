//! Telas de cadastros. Os formulários são descritos por listas de campos e desenhados
//! por um único código, para manter o pacote inicial dentro do orçamento.
use super::model::Parties;
use canteiro_contracts::parties::*;
use canteiro_domain::parties::{
    AccountType, Capability, Council, DesignationFunction, PartyKind, UFS,
};
use leptos::{ev, prelude::*};

fn parties() -> Parties {
    expect_context::<Parties>()
}

type Options = fn(&PartiesState) -> Vec<(String, String)>;

#[derive(Clone, Copy)]
enum Kind {
    Text,
    Date,
    Area,
    Check,
    Choice(Options),
}

/// Campo: identificador, rótulo, dica e tipo.
struct Spec(&'static str, &'static str, &'static str, Kind);

fn fixed(items: &[(&str, &str)]) -> Vec<(String, String)> {
    items
        .iter()
        .map(|(v, l)| ((*v).to_owned(), (*l).to_owned()))
        .collect()
}
fn ufs(_: &PartiesState) -> Vec<(String, String)> {
    std::iter::once((String::new(), "Não informada".to_owned()))
        .chain(UFS.iter().map(|u| ((*u).to_owned(), (*u).to_owned())))
        .collect()
}
fn kinds(_: &PartiesState) -> Vec<(String, String)> {
    fixed(&[
        ("company", "Empresa (CNPJ)"),
        ("person", "Pessoa física (CPF)"),
    ])
}
fn roles(_: &PartiesState) -> Vec<(String, String)> {
    fixed(&[
        ("", "Todos"),
        ("client", "Clientes"),
        ("supplier", "Fornecedores"),
    ])
}
fn account_types(_: &PartiesState) -> Vec<(String, String)> {
    AccountType::ALL
        .iter()
        .map(|t| (t.as_str().to_owned(), t.label().to_owned()))
        .collect()
}
fn councils(_: &PartiesState) -> Vec<(String, String)> {
    std::iter::once((String::new(), "Sem registro".to_owned()))
        .chain(
            Council::ALL
                .iter()
                .map(|c| (c.as_str().to_owned(), c.label().to_owned())),
        )
        .collect()
}
fn functions(_: &PartiesState) -> Vec<(String, String)> {
    DesignationFunction::ALL
        .iter()
        .map(|f| (f.as_str().to_owned(), f.label().to_owned()))
        .collect()
}
fn capabilities(_: &PartiesState) -> Vec<(String, String)> {
    Capability::ALL
        .iter()
        .map(|c| (c.as_str().to_owned(), c.label().to_owned()))
        .collect()
}
fn choose(items: impl Iterator<Item = (String, String)>) -> Vec<(String, String)> {
    std::iter::once((String::new(), "Escolha".to_owned()))
        .chain(items)
        .collect()
}
fn professionals(s: &PartiesState) -> Vec<(String, String)> {
    choose(
        s.professionals
            .iter()
            .filter(|p| p.active)
            .map(|p| (p.id.clone(), p.name.clone())),
    )
}
fn scopes(s: &PartiesState) -> Vec<(String, String)> {
    choose(s.scopes.iter().map(|c| (c.value.clone(), c.label.clone())))
}
fn members(s: &PartiesState) -> Vec<(String, String)> {
    choose(
        s.members
            .iter()
            .map(|m| (m.user_id.clone(), m.email.clone())),
    )
}

const LOOKUP: &[Spec] = &[Spec("parties-kind", "Tipo", "", Kind::Choice(kinds))];
const PARTY: &[Spec] = &[Spec(
    "parties-name",
    "Nome completo (pessoa) ou razão social (empresa)",
    "",
    Kind::Text,
)];
const TRADE: &[Spec] = &[Spec(
    "parties-trade",
    "Nome fantasia (opcional)",
    "",
    Kind::Text,
)];
const ROLES: &[Spec] = &[
    Spec("parties-client", "Cliente", "", Kind::Check),
    Spec("parties-supplier", "Fornecedor", "", Kind::Check),
];
const ADDRESS: &[Spec] = &[
    Spec("parties-email", "E-mail", "", Kind::Text),
    Spec("parties-phone", "Telefone com DDD", "", Kind::Text),
    Spec("parties-street", "Logradouro", "", Kind::Text),
    Spec("parties-number", "Número", "", Kind::Text),
    Spec("parties-complement", "Complemento", "", Kind::Text),
    Spec("parties-district", "Bairro", "", Kind::Text),
    Spec("parties-city", "Município", "", Kind::Text),
    Spec("parties-uf", "UF", "", Kind::Choice(ufs)),
    Spec(
        "parties-cep",
        "CEP",
        "Deixe em branco se não houver CEP.",
        Kind::Text,
    ),
];
const FILTERS: &[Spec] = &[
    Spec("parties-search", "Nome ou documento", "", Kind::Text),
    Spec("parties-role", "Papel", "", Kind::Choice(roles)),
    Spec("parties-inactive", "Incluir inativos", "", Kind::Check),
];
const STATUS: &[Spec] = &[Spec(
    "parties-reason",
    "Motivo da inativação ou da reativação",
    "Fica registrado no histórico.",
    Kind::Text,
)];
const CONTACT: &[Spec] = &[
    Spec("parties-contact-name", "Nome do contato", "", Kind::Text),
    Spec("parties-contact-role", "Cargo (opcional)", "", Kind::Text),
    Spec(
        "parties-contact-email",
        "E-mail",
        "Informe e-mail ou telefone.",
        Kind::Text,
    ),
    Spec("parties-contact-phone", "Telefone com DDD", "", Kind::Text),
];
const BANK: &[Spec] = &[
    Spec(
        "parties-bank-code",
        "Banco (código de 3 números)",
        "",
        Kind::Text,
    ),
    Spec("parties-bank-branch", "Agência", "", Kind::Text),
    Spec(
        "parties-bank-type",
        "Tipo de conta",
        "",
        Kind::Choice(account_types),
    ),
    Spec(
        "parties-bank-number",
        "Número da conta com dígito",
        "",
        Kind::Text,
    ),
    Spec(
        "parties-bank-reason",
        "Motivo da alteração",
        "Por exemplo: dados enviados pelo fornecedor em ofício.",
        Kind::Text,
    ),
];
const PROFESSIONAL: &[Spec] = &[
    Spec("parties-pro-name", "Nome completo", "", Kind::Text),
    Spec(
        "parties-pro-cpf",
        "CPF (opcional se houver registro)",
        "",
        Kind::Text,
    ),
    Spec(
        "parties-pro-council",
        "Conselho",
        "",
        Kind::Choice(councils),
    ),
    Spec(
        "parties-pro-registration",
        "Número do registro",
        "",
        Kind::Text,
    ),
    Spec("parties-pro-uf", "UF do registro", "", Kind::Choice(ufs)),
    Spec(
        "parties-pro-profession",
        "Profissão (opcional)",
        "",
        Kind::Text,
    ),
    Spec("parties-pro-email", "E-mail (opcional)", "", Kind::Text),
];
const DESIGNATION: &[Spec] = &[
    Spec(
        "parties-designation-professional",
        "Profissional",
        "",
        Kind::Choice(professionals),
    ),
    Spec(
        "parties-designation-scope",
        "Obra ou contrato",
        "",
        Kind::Choice(scopes),
    ),
    Spec(
        "parties-designation-function",
        "Função",
        "Responsável técnico exige conselho, registro e UF no cadastro do profissional.",
        Kind::Choice(functions),
    ),
    Spec("parties-designation-start", "Início", "", Kind::Date),
];
const END: &[Spec] = &[Spec(
    "parties-end-date",
    "Data de encerramento para designações",
    "",
    Kind::Date,
)];
const IMPORT: &[Spec] = &[Spec(
    "parties-import-text",
    "Linhas a importar",
    "",
    Kind::Area,
)];
const GRANT: &[Spec] = &[
    Spec("parties-grant-user", "Pessoa", "", Kind::Choice(members)),
    Spec(
        "parties-grant-capability",
        "Permissão",
        "",
        Kind::Choice(capabilities),
    ),
    Spec("parties-grant-reason", "Motivo", "", Kind::Text),
];

fn spec_view(spec: &'static Spec) -> AnyView {
    let p = parties();
    let Spec(id, label, hint, kind) = spec;
    let (id, label, hint) = (*id, *label, *hint);
    let hint_view = (!hint.is_empty())
        .then(|| view! { <p id=format!("{id}-hint") class="field-hint">{hint}</p> });
    let described = (!hint.is_empty()).then(|| format!("{id}-hint"));
    let value = move || p.get(id);
    let write = move |e: ev::Event| p.set(id, event_target_value(&e));
    match *kind {
        Kind::Check => view! {
            <label class="parties-check"><input type="checkbox" id=id prop:checked=move || value() == "true"
                on:change=move |e| p.set(id, event_target_checked(&e).to_string())/>{label}</label>
        }
        .into_any(),
        Kind::Area => view! {
            <div class="field"><label for=id>{label}</label>
                <textarea id=id rows="6" aria-describedby=described prop:value=value on:input=write></textarea>{hint_view}</div>
        }
        .into_any(),
        Kind::Choice(options) => view! {
            <div class="field"><label for=id>{label}</label>
                <select id=id aria-describedby=described prop:value=value on:change=write>
                    {move || p.state.with(|s| s.as_ref().map(options).unwrap_or_default()).into_iter()
                        .map(|(v, l)| view! { <option value=v>{l}</option> }).collect_view()}
                </select>{hint_view}</div>
        }
        .into_any(),
        Kind::Text | Kind::Date => view! {
            <div class="field"><label for=id>{label}</label>
                <input id=id type=if matches!(kind, Kind::Date) { "date" } else { "text" } maxlength="500"
                    aria-describedby=described prop:value=value on:input=write/>{hint_view}</div>
        }
        .into_any(),
    }
}

fn fields(specs: &'static [Spec]) -> AnyView {
    view! { <div class="documents-grid">{specs.iter().map(spec_view).collect_view()}</div> }
        .into_any()
}

/// Formulário com campos descritos, botão de envio e ação.
fn form(
    specs: &'static [Spec],
    button: (&'static str, &'static str),
    action: fn(Parties),
) -> AnyView {
    let p = parties();
    view! {
        <form novalidate=true on:submit=move |e: ev::SubmitEvent| { e.prevent_default(); action(p); }>
            {fields(specs)}
            <div class="form-actions"><button id=button.0 type="submit" class="primary-button">{button.1}</button></div>
        </form>
    }
    .into_any()
}

fn card(id: &'static str, title: AnyView, body: AnyView) -> AnyView {
    view! { <section class="documents-card" aria-labelledby=id><h2 id=id tabindex="-1">{title}</h2>{body}</section> }
        .into_any()
}

fn hide(cond: impl Fn() -> bool + Send + Sync + 'static, body: AnyView) -> AnyView {
    view! { <div class="parties-part" hidden=move || !cond()>{body}</div> }.into_any()
}

fn button(label: &'static str, class: &'static str, action: impl Fn() + 'static) -> AnyView {
    view! { <button type="button" class=class on:click=move |_| action()>{label}</button> }
        .into_any()
}

pub(super) fn parties_tab() -> AnyView {
    let p = parties();
    let manage = move || p.permissions().manage;
    let existing = move || p.lookup.get().and_then(|l| l.existing);
    let lookup = view! {
        <form novalidate=true on:submit=move |e: ev::SubmitEvent| { e.prevent_default(); p.check_document(); }>
            {fields(LOOKUP)}
            <div class="field">
                <label for="parties-document">"CPF ou CNPJ"</label>
                <input id="parties-document" type="text" maxlength="18" autocomplete="off" spellcheck="false"
                    autocapitalize="characters" aria-describedby="parties-document-hint"
                    prop:value=move || p.get("parties-document")
                    on:input=move |e| { p.set("parties-document", event_target_value(&e)); p.lookup.set(None); }/>
                <p id="parties-document-hint" class="field-hint">"CNPJ: 14 posições, com ou sem pontuação; as 12 primeiras podem ter letras e as 2 últimas são números. CPF: 11 números."</p>
            </div>
            <div class="form-actions"><button id="parties-check" type="submit" class="primary-button">"Consultar"</button></div>
        </form>
        <div id="parties-existing" class="documents-explanation" hidden=move || existing().is_none()>
            <p><strong>"Já cadastrado nesta empresa: "</strong>{move || existing().map(|e| format!("{} · {}{}", e.name, e.roles_label, if e.active { "" } else { " · Inativo" })).unwrap_or_default()}</p>
            <p>"Reutilize este cadastro. Para acrescentar o papel de cliente ou fornecedor, abra e altere os dados."</p>
            {button("Abrir cadastro", "secondary-button parties-open-existing", move || if let Some(e) = existing() { p.open_party(e.id) })}
        </div>
    }
    .into_any();
    let party_form = view! {
        <p class="field-hint">"Preencha o necessário agora; contato e endereço podem ser completados depois."</p>
        <form novalidate=true on:submit=move |e: ev::SubmitEvent| { e.prevent_default(); p.save_party(); }>
            {fields(PARTY)}
            {hide(move || p.kind() == PartyKind::Company, fields(TRADE))}
            <p class="field-hint">"Papel na empresa: marque um ou os dois."</p>
            {fields(ROLES)}
            <h3>"Contato e endereço (opcional)"</h3>
            {fields(ADDRESS)}
            <div class="form-actions"><button id="parties-save" type="submit" class="primary-button">"Salvar cadastro"</button>
                {button("Cancelar", "secondary-button", move || { p.editing.set(None); p.lookup.set(None); })}</div>
        </form>
    }
    .into_any();
    let title = move || match p.editing.get() {
        Some(_) => "Alterar dados do cadastro".to_owned(),
        None => format!("Novo cadastro: {}", p.get("parties-document")),
    };
    view! {
        {hide(manage, card("parties-lookup-title", "Consultar antes de cadastrar".into_any(), lookup))}
        {hide(move || p.editing.get().is_some() || p.lookup.get().is_some_and(|l| l.existing.is_none()),
            card("parties-form-title", view! { {title} }.into_any(), party_form))}
        {list_panel()}
        {hide(move || p.detail().is_some(), detail_panel())}
    }
    .into_any()
}

fn list_panel() -> AnyView {
    let p = parties();
    let list = move || p.state.get().map(|s| s.parties).unwrap_or_default();
    let export = move || {
        p.state
            .get()
            .and_then(|s| {
                Some(format!(
                    "/api/cadastros/exportar.tsv?organization_id={}&context_version={}",
                    s.organization?.id, s.context_version
                ))
            })
            .unwrap_or_default()
    };
    let body = view! {
        <form class="parties-filters" role="search" novalidate=true
            on:submit=move |e: ev::SubmitEvent| { e.prevent_default(); p.open.set(None); p.load(true); }>
            {fields(FILTERS)}
            <div class="form-actions"><button id="parties-search-button" type="submit" class="secondary-button">"Buscar"</button>
                <a class="text-link" href=export download="cadastros.tsv">"Exportar planilha (TSV)"</a></div>
        </form>
        <p class="field-hint">{move || p.state.get().map(|s| format!("{} cadastro(s) encontrados.", s.total)).unwrap_or_default()}</p>
        <p hidden=move || !list().is_empty()>"Nenhum cliente ou fornecedor encontrado. Comece consultando o CPF ou CNPJ."</p>
        <ul id="parties-list" class="documents-list">
            {move || list().into_iter().map(|s| {
                let id = s.id.clone();
                view! {
                    <li data-active=s.active.to_string()>
                        <p class="documents-name"><strong>{s.name.clone()}</strong><span class="documents-badge">{s.roles_label.clone()}</span>
                            <span class="documents-badge" data-status="withdrawn" hidden=s.active>"Inativo"</span></p>
                        <p class="history-meta">{format!("{} {}{}", s.kind.document_label(), s.document, if s.city_label.is_empty() { String::new() } else { format!(" · {}", s.city_label) })}</p>
                        <button type="button" class="secondary-button parties-open" aria-label=format!("Abrir cadastro de {}", s.name)
                            on:click=move |_| p.open_party(id.clone())>"Abrir"</button>
                    </li>
                }
            }).collect_view()}
        </ul>
    }
    .into_any();
    card(
        "parties-list-title",
        "Clientes e fornecedores".into_any(),
        body,
    )
}

fn detail_panel() -> AnyView {
    let p = parties();
    let detail = move || p.detail();
    let active = move || detail().is_some_and(|d| d.summary.active);
    let text = move |f: fn(PartyDetail) -> String| move || detail().map(f).unwrap_or_default();
    let manage = move || p.permissions().manage;
    let bank_manage = move || p.permissions().bank_manage;
    let body = view! {
        <p class="history-meta">{text(|d| format!("{} {} · {} · {}", d.summary.kind.document_label(), d.summary.document, d.summary.roles_label, if d.summary.active { "Ativo" } else { "Inativo" }))}</p>
        <p class="documents-warning" hidden=active>{text(|d| format!("Inativo: {}", d.status_reason.unwrap_or_default()))}</p>
        <p class="field-hint">{text(|d| format!("Atualizado em {}. Contratos, obras e pagamentos com esta parte aparecerão aqui nas próximas etapas.", d.updated_at))}</p>
        {hide(manage, view! {
            <div class="form-actions">{button("Alterar dados", "secondary-button parties-edit", move || if let Some(d) = detail() { p.edit_party(&d) })}</div>
            {form(STATUS, ("parties-status", "Inativar ou reativar com este motivo"), Parties::set_status)}
        }.into_any())}
        <h3>"Contatos"</h3>
        <ul class="documents-list">{move || detail().map(|d| d.contacts).unwrap_or_default().into_iter().map(|c| view! {
            <li data-active=c.active.to_string()><p><strong>{c.name}</strong>{format!(" {}", c.role_title)}</p>
                <p class="history-meta">{format!("{} {}", c.email, c.phone)}</p></li>
        }).collect_view()}</ul>
        {hide(move || manage() && active(), form(CONTACT, ("parties-contact-save", "Acrescentar contato"), Parties::add_contact))}
        {hide(move || detail().is_some_and(|d| d.bank_accounts.is_some()), view! {
            <h3 id="parties-bank-title">"Conta bancária"</h3>
            <p class="field-hint">"Dado restrito. Cada alteração cria nova revisão com motivo; as anteriores continuam guardadas."</p>
            {move || detail().and_then(|d| d.bank_accounts).unwrap_or_default().into_iter().map(|a| {
                let target = (a.id.clone(), a.current_revision);
                view! {
                    <div class="parties-account">
                        <p><strong>{a.summary.clone()}</strong>{format!(" · revisão {}", a.current_revision)}</p>
                        {hide(bank_manage, button("Alterar conta", "secondary-button parties-bank-change", move || { p.bank_target.set(Some(target.clone())); super::focus("parties-bank-code"); }))}
                        <ul class="history-list">{a.revisions.into_iter().map(|r| view! {
                            <li data-applies=r.current.to_string()><p><strong>{format!("Revisão {}{}", r.revision, if r.current { " · vigente" } else { "" })}</strong></p>
                                <p>{format!("Banco {} · agência {} · {} {} · titular {}", r.bank_code, r.branch, r.account_type_label, r.account_number, r.holder)}</p>
                                <p class="history-meta">{format!("{} em {} · motivo: {}", r.author, r.created_at, r.reason)}</p></li>
                        }).collect_view()}</ul>
                    </div>
                }
            }).collect_view()}
            {hide(bank_manage, view! {
                <h3>{move || if p.bank_target.get().is_some() { "Alterar conta selecionada" } else { "Registrar nova conta" }}</h3>
                <p class="documents-warning">"Pagamentos já registrados continuam com a conta anterior. Os próximos usarão a nova conta. Os administradores serão avisados."</p>
                {form(BANK, ("parties-bank-save", "Registrar conta"), Parties::save_bank)}
            }.into_any())}
        }.into_any())}
    }
    .into_any();
    card(
        "parties-detail-title",
        view! { {text(|d| d.summary.name)} }.into_any(),
        body,
    )
}

pub(super) fn professionals_tab() -> AnyView {
    let p = parties();
    let list = move || p.state.get().map(|s| s.professionals).unwrap_or_default();
    let manage = move || p.permissions().manage;
    let pro_form = view! {
        <p class="field-hint">"O profissional não precisa ter conta no sistema. O cadastro e a designação não dão acesso; para acesso, convide a pessoa e conceda permissões."</p>
        <form novalidate=true on:submit=move |e: ev::SubmitEvent| { e.prevent_default(); p.submit_professional(); }>
            {fields(PROFESSIONAL)}
            <div class="form-actions"><button id="parties-pro-save" type="submit" class="primary-button">
                {move || if p.pro_editing.get().is_some() { "Salvar alterações" } else if p.pro_checked.get() { "Cadastrar profissional" } else { "Consultar CPF ou registro" }}</button>
                {button("Limpar", "secondary-button", move || p.reset_professional())}</div>
        </form>
    }
    .into_any();
    let items = view! {
        {fields(END)}
        <ul id="parties-professionals" class="documents-list">
            {move || list().into_iter().map(|x| {
                let edit = x.clone();
                view! {
                    <li id=format!("parties-pro-{}", x.id) tabindex="-1" data-active=x.active.to_string()>
                        <p class="documents-name"><strong>{x.name.clone()}</strong><span class="documents-badge">{x.registration_label.clone()}</span>
                            <span class="documents-badge" data-status="withdrawn" hidden=x.active>"Inativo"</span></p>
                        <p class="history-meta">{format!("{} {}", x.cpf, x.profession)}</p>
                        <ul class="history-list">{x.designations.into_iter().map(|d| {
                            let (id, version) = (d.id.clone(), d.version);
                            view! { <li data-applies=d.active.to_string()><p>{format!("{} em {} · {}", d.function_label, d.scope_label, d.period)}</p>
                                {hide(move || d.active, button("Encerrar designação", "secondary-button parties-end-designation", move || p.end_designation(id.clone(), version)))}</li> }
                        }).collect_view()}</ul>
                        {hide(manage, button("Alterar", "secondary-button", move || p.edit_professional(&edit)))}
                    </li>
                }
            }).collect_view()}
        </ul>
    }
    .into_any();
    view! {
        {hide(manage, card("parties-pro-title", view! { {move || if p.pro_editing.get().is_some() { "Alterar profissional" } else { "Cadastrar profissional" }} }.into_any(), pro_form))}
        {hide(manage, card("parties-designate-title", "Designar em obra ou contrato".into_any(), form(DESIGNATION, ("parties-designate", "Designar"), Parties::designate)))}
        {card("parties-pros-title", "Profissionais".into_any(), items)}
    }
    .into_any()
}

/// Resumo da prévia. As pessoas físicas a conferir ficam à parte: a confirmação ainda
/// pode recusar as que já estiverem cadastradas.
fn import_summary(v: &ImportPreview) -> String {
    let pending = if v.pending_count > 0 {
        format!(" · {} a conferir na confirmação", v.pending_count)
    } else {
        String::new()
    };
    format!(
        "{} novos{pending} · {} já cadastrados · {} com problema",
        v.new_count, v.existing_count, v.invalid_count
    )
}

pub(super) fn import_tab() -> AnyView {
    let p = parties();
    let preview = move || p.preview.get();
    let body = view! {
        <p class="field-hint">"Cole as linhas de uma planilha (até 500), separadas por ponto e vírgula ou tabulação, nesta ordem: tipo (PF ou PJ); documento; nome; nome fantasia; papel (cliente, fornecedor ou ambos); e-mail; telefone; município; UF; CEP. A importação só cria cadastros novos; nunca altera os existentes."</p>
        {form(IMPORT, ("parties-import-preview", "Conferir prévia"), Parties::preview_import)}
        <div class="parties-preview" hidden=move || preview().is_none()>
            <p id="parties-import-summary"><strong>{move || preview().map(|v| import_summary(&v)).unwrap_or_default()}</strong></p>
            <ul class="history-list">{move || preview().map(|v| v.lines).unwrap_or_default().into_iter().map(|l| view! {
                <li data-status=l.status><p>{format!("Linha {}: {} {}", l.line, l.name, l.explanation)}</p></li>
            }).collect_view()}</ul>
            {button("Importar os cadastros novos", "primary-button parties-import-confirm", move || p.confirm_import())}
        </div>
    }
    .into_any();
    card(
        "parties-import-title",
        "Importar cadastros".into_any(),
        body,
    )
}

pub(super) fn permissions_tab() -> AnyView {
    let p = parties();
    let body = view! {
        <p class="field-hint">"Administradores consultam e, com verificação em duas etapas, cadastram. CPF completo e contas bancárias exigem permissão própria, inclusive para administradores."</p>
        <ul class="documents-list">{move || p.state.get().map(|s| s.members).unwrap_or_default().into_iter().map(|m| view! {
            <li><p><strong>{m.email}</strong>{if m.administrator { " · administrador" } else { "" }}</p>
                <p class="history-meta">{if m.granted.is_empty() { "Sem permissões de cadastro concedidas".to_owned() } else { m.granted.iter().map(|c| c.label()).collect::<Vec<_>>().join(" · ") }}</p></li>
        }).collect_view()}</ul>
        {form(GRANT, ("parties-grant", "Conceder"), |p| p.set_capability(true))}
        {button("Retirar a permissão escolhida", "secondary-button parties-revoke", move || p.set_capability(false))}
    }
    .into_any();
    card(
        "parties-grant-title",
        "Quem pode usar os cadastros".into_any(),
        body,
    )
}
