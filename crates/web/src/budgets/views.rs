//! Telas de orçamentos: lista e criação, cabeçalho, gestores, variações e revisões,
//! planilha em consulta por padrão, ferramentas de edição com reserva, cópia de outra
//! revisão e cronograma orçamentário com fechamento por grupo.
use super::model::Budgets;
use canteiro_contracts::budgets::*;
use leptos::{ev, prelude::*};

fn ob() -> Budgets {
    expect_context::<Budgets>()
}

type Options = fn(Budgets) -> Vec<(String, String)>;

#[derive(Clone, Copy)]
enum Kind {
    Text,
    Area,
    Date,
    Number,
    Choice(Options),
}

struct Spec(&'static str, &'static str, &'static str, Kind);

fn choose(items: impl Iterator<Item = (String, String)>, empty: &str) -> Vec<(String, String)> {
    std::iter::once((String::new(), empty.to_owned()))
        .chain(items)
        .collect()
}
fn natures(t: Budgets) -> Vec<(String, String)> {
    choose(
        t.with(|s| s.natures.clone())
            .unwrap_or_default()
            .into_iter()
            .map(|o| (o.id, o.label)),
        "Escolha",
    )
}
fn free_scopes(t: Budgets) -> Vec<(String, String)> {
    choose(
        t.with(|s| s.free_scopes.clone())
            .unwrap_or_default()
            .into_iter()
            .map(|o| (o.id, o.label)),
        "Escolha a referência criada em Permissões",
    )
}
fn scope_works(t: Budgets) -> Vec<(String, String)> {
    let scope = t.get("ob-new-scope");
    choose(
        t.with(|s| {
            s.free_scopes
                .iter()
                .find(|f| f.id == scope)
                .map(|f| f.works.clone())
                .unwrap_or_default()
        })
        .unwrap_or_default()
        .into_iter()
        .map(|o| (o.id, o.label)),
        "Escolha a obra",
    )
}
fn free_works(t: Budgets) -> Vec<(String, String)> {
    choose(
        t.detail()
            .map(|d| d.works)
            .unwrap_or_default()
            .into_iter()
            .map(|o| (o.id, o.label)),
        "Escolha a obra",
    )
}
fn professionals(t: Budgets) -> Vec<(String, String)> {
    choose(
        t.detail()
            .map(|d| d.professionals)
            .unwrap_or_default()
            .into_iter()
            .map(|o| (o.id, o.label)),
        "Sem responsável técnico definido",
    )
}
fn units(t: Budgets) -> Vec<(String, String)> {
    choose(
        t.with(|s| s.units.clone())
            .unwrap_or_default()
            .into_iter()
            .map(|u| (u.clone(), u)),
        "Escolha",
    )
}
fn service_groups(t: Budgets) -> Vec<(String, String)> {
    choose(
        t.with(|s| s.service_groups.clone())
            .unwrap_or_default()
            .into_iter()
            .map(|o| (o.id, o.label)),
        "Só para grupo: escolha o grupo de serviço",
    )
}
fn kinds(_: Budgets) -> Vec<(String, String)> {
    choose(
        [
            ("group", "Grupo"),
            ("stage", "Etapa"),
            ("substage", "Subetapa"),
        ]
        .into_iter()
        .map(|(a, b)| (a.into(), b.into())),
        "Escolha",
    )
}
fn nodes_of(t: Budgets, keep: fn(&str) -> bool) -> Vec<(String, String)> {
    t.revision()
        .map(|r| r.rows)
        .unwrap_or_default()
        .into_iter()
        .filter(|r| r.kind != "item" && keep(&r.kind))
        .map(|r| (r.id, format!("{} {}", r.number, r.title)))
        .collect()
}
/// Serviços ficam em etapa ou subetapa (revisão 018, I3).
fn any_node(t: Budgets) -> Vec<(String, String)> {
    choose(
        nodes_of(t, |k| k != "group").into_iter(),
        "Escolha a etapa ou subetapa",
    )
}
fn parents(t: Budgets) -> Vec<(String, String)> {
    std::iter::once((String::new(), "Sem nível acima (só para grupo)".to_owned()))
        .chain(nodes_of(t, |k| k != "substage"))
        .collect()
}
fn editions(t: Budgets) -> Vec<(String, String)> {
    choose(
        t.revision()
            .map(|r| r.editions)
            .unwrap_or_default()
            .into_iter()
            .map(|o| (o.id, o.label)),
        "Escolha a edição",
    )
}
fn sources(t: Budgets) -> Vec<(String, String)> {
    choose(
        t.revision()
            .map(|r| r.sources)
            .unwrap_or_default()
            .into_iter()
            .map(|o| (o.id, o.label)),
        "Escolha a revisão de origem",
    )
}
fn policies(_: Budgets) -> Vec<(String, String)> {
    vec![
        ("DIAS_FIXOS_SICOP".into(), "Períodos de 30 dias".into()),
        (
            "CALENDARIO_CIVIL".into(),
            "Meses do calendário civil (adaptação registrada)".into(),
        ),
    ]
}

const SERVICE_GROUP: &[Spec] = &[
    Spec(
        "ob-sg-code",
        "Código",
        "Até 20 letras, números, ponto, hífen ou sublinhado.",
        Kind::Text,
    ),
    Spec("ob-sg-name", "Nome", "", Kind::Text),
];
const NEW_BUDGET: &[Spec] = &[
    Spec(
        "ob-new-scope",
        "Referência do orçamento",
        "Crie a referência de orçamento, ligada ao contrato, em Permissões. Ela define quem consulta e quem edita.",
        Kind::Choice(free_scopes),
    ),
    Spec("ob-new-title", "Título", "", Kind::Text),
    Spec("ob-new-nature", "Natureza", "", Kind::Choice(natures)),
    Spec(
        "ob-new-work",
        "Obra da primeira variação",
        "A obra do contrato ou uma obra vinculada a ele na Carteira.",
        Kind::Choice(scope_works),
    ),
    Spec(
        "ob-new-variation",
        "Nome da primeira variação",
        "Exemplo: Bloco A.",
        Kind::Text,
    ),
];
const HEADER: &[Spec] = &[
    Spec("ob-hd-title", "Título", "", Kind::Text),
    Spec("ob-hd-nature", "Natureza", "", Kind::Choice(natures)),
    Spec(
        "ob-hd-professional",
        "Responsável técnico",
        "Profissional ativo do cadastro da empresa.",
        Kind::Choice(professionals),
    ),
];
const MANAGER: &[Spec] = &[Spec(
    "ob-mg-email",
    "E-mail de acesso do novo gestor",
    "A pessoa precisa de vínculo de edição neste orçamento, concedido em Permissões.",
    Kind::Text,
)];
const VARIATION: &[Spec] = &[
    Spec(
        "ob-var-work",
        "Obra",
        "Uma variação por obra. Etapas da mesma obra são grupos ou etapas da planilha.",
        Kind::Choice(free_works),
    ),
    Spec("ob-var-name", "Nome da variação", "", Kind::Text),
];
const ADD_NODE: &[Spec] = &[
    Spec(
        "ob-nd-kind",
        "Nível",
        "Grupo fica no topo; etapa dentro de grupo; subetapa dentro de etapa.",
        Kind::Choice(kinds),
    ),
    Spec("ob-nd-parent", "Dentro de", "", Kind::Choice(parents)),
    Spec("ob-nd-title", "Título", "", Kind::Text),
    Spec(
        "ob-nd-group",
        "Grupo de serviço",
        "Obrigatório para grupo.",
        Kind::Choice(service_groups),
    ),
];
const RENAME_NODE: &[Spec] = &[
    Spec("ob-rn-node", "Nível", "", Kind::Choice(any_node)),
    Spec("ob-rn-title", "Novo título", "", Kind::Text),
];
const MOVE_NODE: &[Spec] = &[
    Spec(
        "ob-mv-node",
        "Nível a mover",
        "Os serviços e níveis abaixo vão junto; quantidades e total não mudam.",
        Kind::Choice(any_node),
    ),
    Spec("ob-mv-parent", "Para dentro de", "", Kind::Choice(parents)),
];
const DELETE_NODE: &[Spec] = &[Spec(
    "ob-dn-node",
    "Nível vazio a excluir",
    "Só níveis sem serviços e sem níveis abaixo. O registro continua no histórico.",
    Kind::Choice(any_node),
)];
const ADD_ITEM: &[Spec] = &[
    Spec("ob-it-node", "Incluir em", "", Kind::Choice(any_node)),
    Spec("ob-it-code", "Código", "", Kind::Text),
    Spec("ob-it-description", "Descrição", "", Kind::Area),
    Spec("ob-it-unit", "Unidade", "", Kind::Choice(units)),
    Spec(
        "ob-it-quantity",
        "Quantidade",
        "Até 6 casas, com vírgula. Exemplo: 12,5.",
        Kind::Number,
    ),
    Spec(
        "ob-it-price",
        "Preço unitário (R$)",
        "Até 6 casas. O total da linha é truncado em 2 casas.",
        Kind::Number,
    ),
];
const CATALOG_ITEM: &[Spec] = &[
    Spec("ob-ci-node", "Incluir em", "", Kind::Choice(any_node)),
    Spec(
        "ob-ci-edition",
        "Edição do catálogo",
        "O preço vem desta edição e não muda com edições futuras.",
        Kind::Choice(editions),
    ),
    Spec("ob-ci-code", "Código do item", "", Kind::Text),
    Spec("ob-ci-quantity", "Quantidade", "", Kind::Number),
];
const PASTE_ROWS: &[Spec] = &[
    Spec("ob-pr-node", "Colar em", "", Kind::Choice(any_node)),
    Spec(
        "ob-pr-text",
        "Linhas copiadas da planilha",
        "Cinco colunas separadas por tabulação: código, descrição, unidade, quantidade e preço unitário. Até 500 linhas. Se uma linha tiver problema, nenhuma é incluída.",
        Kind::Area,
    ),
];
const EDIT_ITEM: &[Spec] = &[
    Spec("ob-ed-description", "Descrição", "", Kind::Area),
    Spec("ob-ed-quantity", "Quantidade", "", Kind::Number),
    Spec("ob-ed-price", "Preço unitário (R$)", "", Kind::Number),
];
const SCHEDULE: &[Spec] = &[
    Spec("ob-sc-start", "Início", "", Kind::Date),
    Spec(
        "ob-sc-days",
        "Prazo em dias",
        "Até 3.660 dias.",
        Kind::Number,
    ),
    Spec(
        "ob-sc-policy",
        "Calendário",
        "Períodos de 30 dias seguem o cronograma de referência; o último período fica com o resto.",
        Kind::Choice(policies),
    ),
    Spec(
        "ob-sc-reason",
        "Justificativa do calendário civil",
        "Obrigatória só para o calendário civil, de 20 a 500 caracteres.",
        Kind::Area,
    ),
];
fn bases(_: Budgets) -> Vec<(String, String)> {
    vec![
        ("factor".into(), "Fator informado".into()),
        ("index".into(), "Índice com data-base e competência".into()),
    ]
}
fn scopes(_: Budgets) -> Vec<(String, String)> {
    vec![
        ("selection".into(), "Serviços marcados na planilha".into()),
        ("all".into(), "Todos os serviços da revisão".into()),
    ]
}
fn revision_editions(t: Budgets) -> Vec<(String, String)> {
    choose(
        t.revision()
            .and_then(|r| r.new_revision)
            .map(|n| n.editions)
            .unwrap_or_default()
            .into_iter()
            .map(|o| (o.id, o.label)),
        "Escolha a edição",
    )
}
const RETURN: &[Spec] = &[Spec(
    "ob-rv-return-reason",
    "Motivo da devolução",
    "De 10 a 500 caracteres: o que ajustar. Quem edita, confere ou aprova este orçamento lê; não escreva dados pessoais.",
    Kind::Area,
)];
const UNAPPROVE: &[Spec] = &[Spec(
    "ob-rv-unapprove-reason",
    "Motivo da desaprovação",
    "De 10 a 500 caracteres. Quem edita, confere ou aprova este orçamento lê; não escreva dados pessoais.",
    Kind::Area,
)];
const NEW_REVISION: &[Spec] = &[
    Spec(
        "ob-nr-reason",
        "Motivo da nova revisão",
        "De 10 a 500 caracteres. Quem consulta o orçamento também lê; não escreva dados pessoais.",
        Kind::Area,
    ),
    Spec(
        "ob-nr-edition",
        "Edição de catálogo com os preços novos",
        "Só para criar com preços atualizados. Serviço com o mesmo código e a mesma unidade na edição recebe o preço dela; os demais mantêm o preço.",
        Kind::Choice(revision_editions),
    ),
];
const PRICES: &[Spec] = &[
    Spec(
        "ob-pu-basis",
        "Base da atualização",
        "",
        Kind::Choice(bases),
    ),
    Spec(
        "ob-pu-factor",
        "Fator",
        "Para fator informado: maior que zero e até 10, com até 10 casas. Exemplo: 1,10 aumenta 10%.",
        Kind::Number,
    ),
    Spec(
        "ob-pu-index",
        "Nome do índice",
        "Para índice: o fator é o índice da competência dividido pelo da data-base, com 10 casas.",
        Kind::Text,
    ),
    Spec("ob-pu-base", "Índice na data-base", "", Kind::Number),
    Spec(
        "ob-pu-base-month",
        "Mês da data-base",
        "MM/AAAA.",
        Kind::Text,
    ),
    Spec("ob-pu-current", "Índice na competência", "", Kind::Number),
    Spec(
        "ob-pu-month",
        "Competência dos preços novos",
        "MM/AAAA.",
        Kind::Text,
    ),
    Spec(
        "ob-pu-scope",
        "Serviços atingidos",
        "Todos os serviços exige uma confirmação a mais na prévia.",
        Kind::Choice(scopes),
    ),
    Spec(
        "ob-pu-reason",
        "Motivo",
        "De 10 a 500 caracteres. Quem consulta o orçamento também lê; não escreva dados pessoais.",
        Kind::Area,
    ),
];
const FIND: &[Spec] = &[Spec(
    "ob-find",
    "Localizar serviço",
    "Código ou parte da descrição.",
    Kind::Text,
)];
const SOURCE: &[Spec] = &[Spec(
    "ob-source",
    "Copiar de outra revisão",
    "Revisões deste ou de outro orçamento que você consulta.",
    Kind::Choice(sources),
)];

fn spec_view(spec: &'static Spec) -> AnyView {
    let t = ob();
    let Spec(id, label, hint, kind) = spec;
    let (id, label, hint) = (*id, *label, *hint);
    let hint_view = (!hint.is_empty())
        .then(|| view! { <p id=format!("{id}-hint") class="field-hint">{hint}</p> });
    let described = (!hint.is_empty()).then(|| format!("{id}-hint"));
    let value = move || t.get(id);
    let write = move |e: ev::Event| t.set(id, event_target_value(&e));
    let input = |kind: &'static str, mode: Option<&'static str>| {
        view! { <input id=id type=kind inputmode=mode maxlength="300" aria-describedby=described.clone() prop:value=value on:input=write/> }
            .into_any()
    };
    let control = match *kind {
        Kind::Choice(options) => view! {
            <select id=id aria-describedby=described.clone() prop:value=value
                on:change=move |e| t.set(id, event_target_value(&e))>
                {move || options(t).into_iter().map(|(v, l)| {
                    let selected = t.get(id) == v;
                    view! { <option value=v selected=selected>{l}</option> }
                }).collect_view()}
            </select>
        }
        .into_any(),
        Kind::Area => view! {
            <textarea id=id rows="3" maxlength="200000" aria-describedby=described.clone() prop:value=value on:input=write></textarea>
        }
        .into_any(),
        Kind::Date => input("date", None),
        Kind::Number => input("text", Some("decimal")),
        Kind::Text => input("text", None),
    };
    view! { <div class="field"><label for=id>{label}</label>{control}{hint_view}</div> }.into_any()
}

fn fields(specs: &'static [Spec]) -> AnyView {
    view! { <div class="documents-grid">{specs.iter().map(spec_view).collect_view()}</div> }
        .into_any()
}

fn card(id: &'static str, title: &'static str, body: AnyView) -> AnyView {
    view! { <section class="documents-card" aria-labelledby=id><h2 id=id tabindex="-1">{title}</h2>{body}</section> }
        .into_any()
}

fn form(
    id: &'static str,
    label: &'static str,
    specs: &'static [Spec],
    submit: impl Fn() + Copy + Send + Sync + 'static,
) -> AnyView {
    let t = ob();
    view! {
        <form novalidate=true on:submit=move |e: ev::SubmitEvent| { e.prevent_default(); submit(); }>
            {fields(specs)}
            <div class="form-actions"><button id=id type="submit" class="primary-button" disabled=move || t.busy.get()>{label}</button></div>
        </form>
    }
    .into_any()
}

fn tool(summary: &'static str, body: AnyView) -> AnyView {
    view! { <details class="ct-details"><summary>{summary}</summary>{body}</details> }.into_any()
}

pub(super) fn list_panel() -> AnyView {
    let t = ob();
    let list = move || t.with(|s| s.budgets.clone()).unwrap_or_default();
    let admin = move || t.with(|s| s.administer).unwrap_or(false);
    let groups = move || t.with(|s| s.service_groups.clone()).unwrap_or_default();
    let body = view! {
        <p hidden=move || !list().is_empty()>"Nenhum orçamento que você possa consultar nesta empresa. O acesso é dado por orçamento, em Permissões; vínculo na obra ou no contrato não basta."</p>
        <ul id="ob-list" class="documents-list">
            {move || list().into_iter().map(|b| {
                let id = b.id.clone();
                let label = format!("Abrir orçamento {}", b.title);
                view! {
                    <li data-budget=b.title.clone()>
                        <p class="documents-name"><strong>{b.title.clone()}</strong></p>
                        <p class="history-meta">{format!("{}. Contrato: {}. Variações: {}.", b.nature, b.contract, b.variations)}</p>
                        <div class="form-actions"><button type="button" class="secondary-button" aria-label=label
                            on:click=move |_| t.open(id.clone())>"Abrir"</button></div>
                    </li>
                }
            }).collect_view()}
        </ul>
        <div class="parties-part" hidden=move || !admin()>
            <details class="ct-details">
                <summary>"Criar orçamento"</summary>
                <p class="field-hint">"O orçamento nasce com a primeira variação e a revisão 1 em conferência. Depois, inclua os gestores que vão montar a planilha."</p>
                <p class="ct-warning" role="note" hidden=move || !t.with(|s| s.free_scopes.is_empty()).unwrap_or(true)>"Não há referência de orçamento livre. Crie uma em Permissões, dentro do contrato."</p>
                {form("ob-new-submit", "Criar orçamento", NEW_BUDGET, move || t.create_budget())}
            </details>
            <details class="ct-details">
                <summary>"Grupos de serviço"</summary>
                <p class="field-hint">"Todo grupo da planilha aponta para um grupo de serviço da empresa."</p>
                <ul class="cp-lines">{move || groups().into_iter().map(|g| view! { <li>{g.label}</li> }).collect_view()}</ul>
                {form("ob-sg-submit", "Cadastrar grupo de serviço", SERVICE_GROUP, move || t.create_service_group())}
            </details>
        </div>
    }
    .into_any();
    card("ob-list-title", "Orçamentos", body)
}

pub(super) fn detail_panel() -> AnyView {
    let t = ob();
    (move || {
        let Some(d) = t.detail() else {
            return ().into_any();
        };
        let can = d.can.clone();
        let professional = if d.technical_professional.is_empty() {
            "Responsável técnico não definido".to_owned()
        } else {
            format!("Responsável técnico: {}", d.technical_professional)
        };
        view! {
            <section class="documents-card" aria-labelledby="ob-detail-title">
                <div class="access-heading">
                    <div>
                        <h2 id="ob-detail-title" tabindex="-1">{d.title.clone()}</h2>
                        <p class="history-meta">{format!("{}. Contrato: {}.", d.nature_label, d.contract)}</p>
                        <p class="history-meta">{professional}</p>
                    </div>
                    <button type="button" class="secondary-button" on:click=move |_| t.close()>"Voltar à lista"</button>
                </div>
                <details class="ct-details" hidden=!can.edit>
                    <summary on:click=move |_| t.edit_header()>"Alterar cabeçalho"</summary>
                    {form("ob-hd-submit", "Salvar cabeçalho", HEADER, move || t.save_header())}
                </details>
                {managers_view(&d)}
                {variations_view(&d)}
            </section>
            {revision_panel()}
        }
        .into_any()
    })
    .into_any()
}

fn managers_view(d: &BudgetDetail) -> AnyView {
    let t = ob();
    let admin = d.can.administer;
    view! {
        <h3 id="ob-managers-title" tabindex="-1">"Gestores"</h3>
        <p class="field-hint">"Só gestores ativos com vínculo de edição neste orçamento reservam e alteram a planilha."</p>
        <p hidden=!d.managers.is_empty()>"Nenhum gestor incluído."</p>
        <ul id="ob-managers" class="cp-lines">
            {d.managers.iter().map(|m| {
                let user = m.user_id.clone();
                let label = format!("Inativar gestor {}", m.email);
                // Sem o e-mail (decisão 0018, R12), o servidor manda só o papel.
                let text = match (m.active, m.email.contains('@')) {
                    (true, true) => format!("{}, gestor desde {}", m.email, m.since),
                    (true, false) => format!("{} desde {}", m.email, m.since),
                    (false, _) => format!("{}, inativado em {}", m.email, m.ended),
                };
                view! {
                    <li>{text}
                        <button type="button" class="secondary-button" hidden=!(admin && m.active) aria-label=label
                            on:click=move |_| t.inactivate_manager(user.clone())>"Inativar"</button>
                    </li>
                }
            }).collect_view()}
        </ul>
        <div class="parties-part" hidden=!admin>
            <div class="field"><label for="ob-mi-reason">"Motivo para inativar gestor"</label>
                <input id="ob-mi-reason" type="text" maxlength="200" prop:value=move || t.get("ob-mi-reason") on:input=move |e| t.set("ob-mi-reason", event_target_value(&e))/></div>
            {form("ob-mg-submit", "Incluir gestor", MANAGER, move || t.add_manager())}
        </div>
    }
    .into_any()
}

fn variations_view(d: &BudgetDetail) -> AnyView {
    let t = ob();
    let opened = d
        .revision
        .as_ref()
        .map(|r| r.id.clone())
        .unwrap_or_default();
    view! {
        <h3 id="ob-variations-title" tabindex="-1">"Variações e revisões"</h3>
        <ul id="ob-variations" class="documents-list">
            {d.variations.iter().map(|v| view! {
                <li data-variation=v.name.clone()>
                    <p class="documents-name"><strong>{format!("{} ({})", v.name, v.work)}</strong></p>
                    {v.revisions.iter().map(|r| {
                        let id = r.id.clone();
                        let current = r.id == opened;
                        let label = format!("Abrir {} revisão {}", v.name, r.sequence);
                        view! {
                            <p class="history-meta">{format!("Revisão {}: {}. Total {}.", r.sequence, r.state, r.total)}
                                <button type="button" class="secondary-button" hidden=current aria-label=label
                                    on:click=move |_| t.select_revision(id.clone())>"Abrir planilha"</button>
                                <span hidden=!current>" (aberta)"</span></p>
                        }
                    }).collect_view()}
                </li>
            }).collect_view()}
        </ul>
        <details class="ct-details" hidden=!(d.can.edit && !d.works.is_empty())>
            <summary>"Criar variação para outra obra do contrato"</summary>
            {form("ob-var-submit", "Criar variação", VARIATION, move || t.create_variation())}
        </details>
    }
    .into_any()
}

fn revision_panel() -> AnyView {
    let t = ob();
    (move || {
        let Some(r) = t.revision() else {
            return ().into_any();
        };
        let can = t.can();
        let editing = t.editing_sheet();
        let other = r.allocation.as_ref().filter(|a| !a.mine).cloned();
        let status = match (&r.allocation, editing) {
            (Some(a), true) => format!("Você está editando. Reserva até {}, renovada enquanto esta página estiver aberta.", a.until),
            (Some(a), false) => format!(
                "Em edição por {} até {}. Você consulta; alterar fica para depois que a edição terminar.",
                if a.holder.contains('@') { a.holder.clone() } else { "outro gestor do orçamento".to_owned() },
                a.until
            ),
            (None, _) => "Em consulta. Ninguém está editando esta revisão.".into(),
        };
        let can_open = can.edit && r.editable && !editing && other.is_none();
        view! {
            <section class="documents-card" aria-labelledby="ob-sheet-title">
                <h2 id="ob-sheet-title" tabindex="-1">{format!("Planilha: {}, revisão {}", r.variation, r.sequence)}</h2>
                <div class="ob-summary" role="group" aria-label="Resumo da revisão">
                    <p class="ob-total"><span>"Total da revisão"</span><strong id="ob-total">{r.total.clone()}</strong></p>
                    <p class="history-meta">{format!("Obra: {}. {}. Versão {}.", r.work, r.state, r.version)}</p>
                    <p id="ob-allocation" class="history-meta" data-editing=editing.to_string()>{status}</p>
                    <p class="ct-warning" role="note" hidden=r.editable>{r.locked_reason.clone()}</p>
                    <div class="form-actions">
                        <button id="ob-edit" type="button" class="primary-button" hidden=!can_open disabled=move || t.busy.get()
                            on:click=move |_| t.open_edit()>"Editar planilha"</button>
                        <button id="ob-release" type="button" class="secondary-button" hidden=!editing disabled=move || t.busy.get()
                            on:click=move |_| t.release_edit()>"Concluir edição"</button>
                    </div>
                </div>
                {lineage_view(&r)}
                {pending_view(&r)}
                {confirm_view()}
                {change_preview_view()}
                {find_view(&r)}
                {sheet_table(&r, editing)}
                {edit_item_view()}
                {if editing { tools_view(&r) } else { ().into_any() }}
            </section>
            {review_view(&r)}
            {new_revision_view(&r)}
            {files_view(&r, editing)}
            {schedule_view(&r, editing)}
            {price_updates_view(&r)}
        }
        .into_any()
    })
    .into_any()
}

/// Origem da revisão (issue 20).
fn lineage_view(r: &RevisionDetail) -> AnyView {
    let Some(l) = r.lineage.clone() else {
        return ().into_any();
    };
    let edition = (!l.edition.is_empty()).then(|| format!(" Edição de referência: {}.", l.edition));
    view! {
        <p id="ob-lineage" class="history-meta">
            {format!("Criada a partir da revisão {}: {}, por {} em {}.{} Motivo: {}", l.source_sequence, l.mode_label.to_lowercase(), l.author, l.created_at, edition.unwrap_or_default(), l.reason)}
        </p>
    }
    .into_any()
}

/// Nova revisão desta variação: duplicar mantendo preços ou criar com preços atualizados.
fn new_revision_view(r: &RevisionDetail) -> AnyView {
    let t = ob();
    let Some(n) = r.new_revision.clone() else {
        return ().into_any();
    };
    let catalog = !n.editions.is_empty();
    view! {
        <section class="documents-card" aria-labelledby="ob-nr-title">
            <h2 id="ob-nr-title" tabindex="-1">{format!("Nova revisão desta variação (revisão {})", n.next_sequence)}</h2>
            <p class="field-hint">{format!("Parte da revisão {} na versão {}. A revisão {} continua como está. Para outra obra do contrato, use Criar variação.", r.sequence, n.source_version, r.sequence)}</p>
            <p id="ob-nr-blocked" class="ct-warning" role="note" hidden=n.allowed>{n.blocked_reason.clone()}</p>
            <form novalidate=true hidden=!n.allowed on:submit=move |e: ev::SubmitEvent| { e.prevent_default(); t.preview_revision("duplicate"); }>
                <div class="documents-grid">
                    {spec_view(&NEW_REVISION[0])}
                    {catalog.then(|| spec_view(&NEW_REVISION[1]))}
                </div>
                <div class="form-actions">
                    <button id="ob-nr-duplicate" type="submit" class="primary-button" disabled=move || t.busy.get()>"Ver prévia: duplicar mantendo preços"</button>
                    <button id="ob-nr-update" type="button" class="secondary-button" hidden=!catalog disabled=move || t.busy.get()
                        on:click=move |_| t.preview_revision("update")>"Ver prévia: criar com preços atualizados"</button>
                </div>
            </form>
        </section>
    }
    .into_any()
}

/// Atualizações de preço registradas nesta revisão.
fn price_updates_view(r: &RevisionDetail) -> AnyView {
    if r.price_updates.is_empty() {
        return ().into_any();
    }
    view! {
        <section class="documents-card" aria-labelledby="ob-pu-history-title">
            <h2 id="ob-pu-history-title">"Atualizações de preço desta revisão"</h2>
            <ul id="ob-pu-history" class="documents-list">
                {r.price_updates.iter().map(|u| {
                    let base = if u.index.is_empty() { format!("{}: {}", u.basis_label, u.factor) } else { format!("{}: {}; fator {}", u.basis_label, u.index, u.factor) };
                    view! {
                        <li>
                            <p class="documents-name"><strong>{format!("{} em {}", u.author, u.created_at)}</strong>{u.undone.then_some(" (desfeita)")}</p>
                            <p class="history-meta">{format!("{base}. Competência {}. {}: {} linha(s). Total dessas linhas {} para {}.{}", u.reference_month, u.scope_label, u.lines, u.total_before, u.total_after, if u.accumulated { " Sobre preço já atualizado nesta revisão." } else { "" })}</p>
                            <p class="history-meta">{format!("Motivo: {}", u.reason)}</p>
                        </li>
                    }
                }).collect_view()}
            </ul>
        </section>
    }
    .into_any()
}

/// Prévia calculada no servidor: nada foi gravado até confirmar.
fn change_preview_view() -> AnyView {
    let t = ob();
    (move || {
        let Some((p, _)) = t.preview.get() else {
            return ().into_any();
        };
        let check = |id: &'static str, label: String, shown: bool| {
            shown.then(|| view! {
                <div class="field ob-check"><input type="checkbox" id=id prop:checked=move || t.get(id) == "1"
                    on:change=move |e| t.set(id, if event_target_checked(&e) { "1".into() } else { String::new() })/>
                    <label for=id>{label}</label></div>
            })
        };
        let omitted = p.lines_omitted;
        view! {
            <section id="ob-preview" class="ob-preview" aria-labelledby="ob-preview-title">
                <h3 id="ob-preview-title" tabindex="-1">{p.title.clone()}</h3>
                <p class="field-hint">"Nada foi gravado ainda. Confira as linhas e confirme."</p>
                <ul class="cp-lines">{p.summary.iter().map(|x| view! { <li>{x.clone()}</li> }).collect_view()}</ul>
                <p id="ob-preview-totals" class="ob-total"><span>"Total antes e depois"</span>
                    <strong>{format!("{} para {} (diferença {})", p.total_before, p.total_after, p.difference)}</strong></p>
                <p class="history-meta">{format!("{} linha(s) com preço alterado e {} sem mudança.", p.affected, p.unchanged)}</p>
                {p.warnings.iter().map(|w| view! { <p class="ct-warning" role="note">{w.clone()}</p> }).collect_view()}
                <div class="tc-table-wrap" tabindex="0" role="region" aria-label="Linhas da prévia">
                    <table id="ob-preview-lines" class="tc-table">
                        <thead><tr>
                            <th scope="col">"Código"</th><th scope="col">"Descrição"</th><th scope="col">"Un."</th><th scope="col">"Quantidade"</th>
                            <th scope="col">"Preço antes"</th><th scope="col">"Preço depois"</th><th scope="col">"Total antes"</th><th scope="col">"Total depois"</th><th scope="col">"Observação"</th>
                        </tr></thead>
                        <tbody>{p.lines.iter().map(|l| view! {
                            <tr data-code=l.code.clone() data-changed=l.changed.to_string()>
                                <td>{l.code.clone()}</td><td>{l.description.clone()}</td><td>{l.unit.clone()}</td>
                                <td class="ct-price">{l.quantity.clone()}</td><td class="ct-price">{l.price_before.clone()}</td>
                                <td class="ct-price">{l.price_after.clone()}</td><td class="ct-price">{l.total_before.clone()}</td>
                                <td class="ct-price">{l.total_after.clone()}</td><td>{l.note.clone()}</td>
                            </tr>
                        }).collect_view()}</tbody>
                    </table>
                </div>
                <p class="history-meta" hidden=omitted == 0>{format!("Mais {omitted} linha(s) entram na conta e não aparecem aqui.")}</p>
                {check("ob-pv-all", format!("Confirmo aplicar a todos os {} serviços desta revisão.", p.all_count), p.needs_all_confirmation)}
                {check("ob-pv-acc", format!("Confirmo aplicar o novo fator sobre {} serviço(s) já atualizado(s) nesta revisão.", p.accumulated_count), p.needs_accumulate_confirmation)}
                <div class="form-actions">
                    <button id="ob-preview-confirm" type="button" class="primary-button" disabled=move || t.busy.get() on:click=move |_| t.confirm_preview()>
                        {if p.kind == "revision" { "Confirmar e criar a revisão" } else { "Confirmar e atualizar os preços" }}
                    </button>
                    <button id="ob-preview-cancel" type="button" class="secondary-button" on:click=move |_| t.cancel_preview()>"Cancelar"</button>
                </div>
            </section>
        }
        .into_any()
    })
    .into_any()
}

/// Exportação reconciliável e importação em lote, com prévia antes de qualquer mudança.
fn files_view(r: &RevisionDetail, editing: bool) -> AnyView {
    let t = ob();
    let Some(d) = t.detail() else {
        return ().into_any();
    };
    let link = |format: &str, convention: &str| {
        format!(
            "/api/orcamentos/planilha/exportar?orcamento={}&revisao={}&formato={format}&convencao={convention}",
            d.id, r.id
        )
    };
    let e = r.export.clone();
    let imports = r.imports.clone();
    let can_import = d.can.edit;
    view! {
        <section class="documents-card" aria-labelledby="ob-files-title">
            <h2 id="ob-files-title" tabindex="-1">"Exportar e importar planilha"</h2>
            <div id="ob-export" class="ob-files-part">
                <h3>"Exportar"</h3>
                <p class="history-meta">{format!(
                    "O arquivo leva a revisão {}, versão {}, com {} serviços e {} níveis, total {}. Filtro: {}. Formato {}, com a data de emissão e o resumo dos dados na aba Metadados (XLSX) ou nas primeiras linhas (CSV). Reimportado sem mudanças, não altera nada.",
                    r.sequence, r.version, e.services, e.levels, e.total, e.filter, e.format
                )}</p>
                <div class="form-actions">
                    <a id="ob-export-xlsx" class="secondary-button" href=link("xlsx", "pt_br") download="">"Baixar XLSX"</a>
                    <a id="ob-export-csv" class="secondary-button" href=link("csv", "pt_br") download="">"Baixar CSV (1.234,56)"</a>
                    <a id="ob-export-csv-point" class="text-link" href=link("csv", "canonical") download="">"CSV com ponto decimal"</a>
                </div>
            </div>
            {can_import.then(|| import_view(r, editing, imports))}
        </section>
    }
    .into_any()
}

fn conventions(_: Budgets) -> Vec<(String, String)> {
    vec![
        ("pt_br".into(), "Brasileira: 1.234,56 ou 1234,56".into()),
        ("canonical".into(), "Ponto decimal: 1234.56".into()),
    ]
}

const UPLOAD: &[Spec] = &[Spec(
    "ob-imp-convention",
    "Números escritos como texto",
    "Células numéricas do XLSX são lidas pelo valor exato, sem conversão. A convenção vale para o CSV e para números digitados como texto.",
    Kind::Choice(conventions),
)];

fn import_view(r: &RevisionDetail, editing: bool, imports: Vec<ImportSummary>) -> AnyView {
    let t = ob();
    let preview = r.import.clone();
    // A convenção brasileira vem escolhida; a pessoa troca se o arquivo usar ponto.
    if t.take("ob-imp-convention").is_empty() {
        t.set("ob-imp-convention", "pt_br".into());
    }
    view! {
        <div id="ob-import" class="ob-files-part">
            <h3>"Importar"</h3>
            <p class="history-meta">"Envie um arquivo XLSX ou CSV no formato da exportação (colunas Item, Nível, Código, Descrição, Unidade, Quantidade e Preço unitário). Nada muda na planilha até você conferir a prévia e clicar em Importar lote. Fórmulas, macros e vínculos do arquivo não são executados."</p>
            {if editing {
                view! {
                    <form novalidate=true on:submit=move |e: ev::SubmitEvent| { e.prevent_default(); t.upload_sheet(); }>
                        <div class="documents-grid">
                            <div class="field"><label for="ob-imp-file">"Arquivo da planilha"</label>
                                <input id="ob-imp-file" type="file" accept=".xlsx,.csv,text/csv,application/vnd.openxmlformats-officedocument.spreadsheetml.sheet" aria-describedby="ob-imp-file-hint"/>
                                <p id="ob-imp-file-hint" class="field-hint">"Até 10 MiB e 13.000 linhas. XLS, XLSM e arquivos com senha não são aceitos."</p></div>
                            {UPLOAD.iter().map(spec_view).collect_view()}
                        </div>
                        <div class="form-actions"><button id="ob-imp-send" type="submit" class="primary-button" disabled=move || t.busy.get()>"Enviar para prévia"</button></div>
                    </form>
                }.into_any()
            } else {
                view! { <p class="history-meta">"Para importar, clique em Editar planilha."</p> }.into_any()
            }}
            {(!imports.is_empty()).then(|| view! {
                <details class="ct-details"><summary>"Seus lotes recentes nesta revisão"</summary>
                    <ul id="ob-imp-list" class="cp-lines">{imports.into_iter().map(|i| {
                        let id = i.id.clone();
                        view! { <li><button type="button" class="text-link" on:click=move |_| t.open_import(id.clone())>
                            {format!("{}: {} ({})", i.file_name, i.status_label, i.created_at)}</button></li> }
                    }).collect_view()}</ul>
                </details>
            })}
            {preview.map(|p| preview_view(p, editing))}
        </div>
    }
    .into_any()
}

fn preview_view(p: ImportPreview, editing: bool) -> AnyView {
    let t = ob();
    let ready = p.status == "ready";
    let (p1, p2, p3, p4) = (p.clone(), p.clone(), p.clone(), p.clone());
    let discard_id = p.id.clone();
    let effect_class = if p.rejected > 0 {
        "ct-warning"
    } else {
        "history-meta"
    };
    let discardable = matches!(p.status.as_str(), "queued" | "ready" | "failed");
    let mapping = (ready && editing).then(|| {
        let columns = p.columns.clone();
        view! {
            <details class="ct-details" open=!p.missing.is_empty()>
                <summary>"Campos reconhecidos e colunas do arquivo"</summary>
                <form novalidate=true on:submit=move |e: ev::SubmitEvent| { e.prevent_default(); t.save_mapping(&p1); }>
                    <div class="documents-grid">
                        {p.fields.iter().map(|f| {
                            let id = super::model::mapping_id(&f.field);
                            let saved = f.column.map(|c| c.to_string()).unwrap_or_default();
                            let columns = columns.clone();
                            let label = format!("{}{}", f.label, if f.required { " (obrigatório)" } else { "" });
                            view! {
                                <div class="field"><label for=id>{label}</label>
                                    <select id=id on:change=move |e| t.set(id, event_target_value(&e))>
                                        <option value="" selected=saved.is_empty()>"Sem coluna"</option>
                                        {columns.iter().map(|c| {
                                            let selected = c.id == saved;
                                            view! { <option value=c.id.clone() selected=selected>{c.label.clone()}</option> }
                                        }).collect_view()}
                                    </select></div>
                            }
                        }).collect_view()}
                        <div class="field"><label for="ob-map-convention">"Convenção numérica"</label>
                            <select id="ob-map-convention" on:change=move |e| t.set("ob-map-convention", event_target_value(&e))>
                                {conventions(t).into_iter().map(|(v, l)| {
                                    let selected = v == p.numeric_convention;
                                    view! { <option value=v selected=selected>{l}</option> }
                                }).collect_view()}
                            </select></div>
                    </div>
                    <div class="form-actions"><button id="ob-map-save" type="submit" class="secondary-button" disabled=move || t.busy.get()>"Refazer prévia com estas colunas"</button></div>
                </form>
            </details>
        }
    });
    let counts = ready.then(|| {
        view! {
            <dl id="ob-imp-counts" class="ob-counts">
                <div><dt>"Linhas lidas"</dt><dd>{p.rows}</dd></div>
                <div><dt>"Válidas"</dt><dd>{p.valid}</dd></div>
                <div><dt>"Inclusões"</dt><dd id="ob-imp-inserts">{p.inserts}</dd></div>
                <div><dt>"Alterações"</dt><dd id="ob-imp-updates">{p.updates}</dd></div>
                <div><dt>"Sem mudança"</dt><dd>{p.unchanged}</dd></div>
                <div><dt>"Rejeitadas"</dt><dd id="ob-imp-rejected">{p.rejected}</dd></div>
                <div><dt>"Excluídas por você"</dt><dd>{p.excluded}</dd></div>
                <div><dt>"Fora do arquivo (ficam como estão)"</dt><dd>{p.absent}</dd></div>
            </dl>
        }
    });
    let lines = (ready && !p.lines.is_empty()).then(|| {
        let id = p.id.clone();
        view! {
            <div class="tc-table-wrap" tabindex="0" role="region" aria-label="Prévia da importação por linha">
                <table id="ob-imp-lines" class="tc-table ob-import-lines">
                    <caption class="visually-hidden">"Prévia: o que acontece com cada linha do arquivo"</caption>
                    <thead><tr><th scope="col">"Linha"</th><th scope="col">"Item"</th><th scope="col">"Nível"</th><th scope="col">"Resultado"</th><th scope="col">"Conteúdo"</th><th scope="col">"Detalhes"</th><th scope="col"><span class="visually-hidden">"Ação"</span></th></tr></thead>
                    <tbody>{p.lines.iter().map(|l| {
                        let (import, line) = (id.clone(), l.line);
                        let excluded = l.action == "excluded";
                        let details: Vec<String> = l.issues.iter().chain(l.changes.iter()).chain(l.warnings.iter()).cloned().collect();
                        view! {
                            <tr data-action=l.action.clone()>
                                <td>{l.line}</td><td>{l.item.clone()}</td><td>{l.level.clone()}</td>
                                <td><strong>{l.action_label.clone()}</strong></td><td>{l.text.clone()}</td>
                                <td><ul class="cp-lines">{details.into_iter().map(|d| view! { <li>{d}</li> }).collect_view()}</ul></td>
                                <td>{editing.then(|| view! {
                                    <button type="button" class="text-link" disabled=move || t.busy.get()
                                        on:click=move |_| t.exclude_lines(import.clone(), vec![line], !excluded)>
                                        {if excluded { "Devolver" } else { "Excluir da importação" }}</button>
                                })}</td>
                            </tr>
                        }
                    }).collect_view()}</tbody>
                </table>
            </div>
            {(p.lines_omitted > 0).then(|| view! { <p class="history-meta">{format!("Mais {} linhas sem rejeição não aparecem aqui; elas entram como descrito no resumo. O relatório completo da prévia mostra todas.", p.lines_omitted)}</p> })}
            {(p.excluded_omitted > 0).then(|| view! { <p class="history-meta">{format!("Mais {} linhas excluídas por você não aparecem aqui; o relatório completo da prévia lista todas.", p.excluded_omitted)}</p> })}
        }
    });
    view! {
        <div id="ob-imp-preview" class="ob-preview" data-status=p.status.clone()>
            <h4 id="ob-imp-title" tabindex="-1">{format!("Lote {}: {}", p.file_name, p.status_label)}</h4>
            <p class="history-meta">{format!("Arquivo {} com resumo SHA-256 {}. Versão da revisão na prévia: {}.", p.file_kind, p.file_sha256.get(..16).unwrap_or_default(), p.version)}</p>
            {(!p.message.is_empty()).then(|| view! { <p id="ob-imp-message" role="status">{p.message.clone()}</p> })}
            {mapping}
            {counts}
            {(!p.effect.is_empty()).then(|| view! { <p id="ob-imp-effect" class=effect_class>{p.effect.clone()}</p> })}
            {(ready && !p.file_notes.is_empty()).then(|| view! {
                <div id="ob-imp-notes" class="ct-warning" role="note">
                    <p>"Confira no programa de planilhas antes de importar: o arquivo mostra algo diferente do que guarda."</p>
                    <ul class="cp-lines">{p.file_notes.iter().map(|n| view! { <li>{n.clone()}</li> }).collect_view()}</ul>
                </div>
            })}
            {ready.then(|| view! {
                <p><a id="ob-imp-report" class="text-link" href=format!("/api/orcamentos/planilha/previa?lote={}", p.id) download="">"Baixar o relatório completo da prévia (CSV)"</a></p>
            })}
            {(ready && p.rejected > 0).then(|| view! {
                <ul id="ob-imp-problems" class="cp-lines" aria-label="Linhas rejeitadas e motivo">
                    {p.lines.iter().filter(|l| l.action == "rejected").map(|l| view! {
                        <li>{format!("Linha {} (item {}): {}", l.line, l.item, l.issues.join(" "))}</li>
                    }).collect_view()}
                </ul>
            })}
            {lines}
            <div class="form-actions">
                {(ready && editing).then(|| view! {
                    <button id="ob-imp-confirm" type="button" class="primary-button" disabled=move || t.busy.get() || !p2.can_confirm
                        aria-describedby="ob-imp-blocked" on:click=move |_| t.confirm_import(&p3)>"Importar lote"</button>
                    <button id="ob-imp-exclude-rejected" type="button" class="secondary-button" hidden=p4.rejected == 0 disabled=move || t.busy.get()
                        on:click=move |_| t.exclude_rejected(&p4)>"Excluir as linhas rejeitadas"</button>
                })}
                {discardable.then(|| view! {
                    <button id="ob-imp-discard" type="button" class="secondary-button" disabled=move || t.busy.get()
                        on:click=move |_| t.discard_import(discard_id.clone())>"Descartar lote"</button>
                })}
            </div>
            <p id="ob-imp-blocked" class="history-meta" hidden=p.blocked_reason.is_empty() || p.blocked_reason == p.effect>{p.blocked_reason.clone()}</p>
        </div>
    }
    .into_any()
}

fn pending_view(r: &RevisionDetail) -> AnyView {
    let empty = r.pending.is_empty();
    view! {
        <div id="ob-pending" class="ob-pending">
            <h3>{if empty { "Sem pendências" } else { "Pendências da revisão" }}</h3>
            <ul class="cp-lines">{r.pending.iter().map(|p| view! { <li>{p.clone()}</li> }).collect_view()}</ul>
        </div>
    }
    .into_any()
}

fn confirm_view() -> AnyView {
    let t = ob();
    view! {
        <div id="ob-confirm" class="ct-warning" role="alertdialog" aria-labelledby="ob-confirm-text" hidden=move || t.confirm.get().is_none()>
            <p id="ob-confirm-text">{move || t.confirm.get().map(|(_, m)| m).unwrap_or_default()}</p>
            <div class="form-actions">
                <button id="ob-confirm-yes" type="button" class="primary-button" disabled=move || t.busy.get() on:click=move |_| t.confirm_pending()>
                    {move || match t.confirm.get().map(|(c, _)| c).as_deref() {
                        Some("item_in_use") => "Excluir mantendo as cópias",
                        Some("delete_confirm_required") => "Excluir",
                        _ => "Confirmar e zerar percentuais",
                    }}
                </button>
                <button type="button" class="secondary-button" on:click=move |_| t.cancel_pending()>"Cancelar"</button>
            </div>
        </div>
    }
    .into_any()
}

fn find_view(r: &RevisionDetail) -> AnyView {
    let t = ob();
    let found = r.found.clone();
    view! {
        <form class="ob-find" novalidate=true on:submit=move |e: ev::SubmitEvent| { e.prevent_default(); t.find(); }>
            {fields(FIND)}
            <div class="form-actions"><button id="ob-find-submit" type="submit" class="secondary-button">"Localizar"</button></div>
        </form>
        {found.map(|rows| view! {
            <div id="ob-found" role="status">
                <p class="history-meta">{if rows.is_empty() { "Nenhum serviço encontrado.".to_owned() } else { format!("{} serviço(s) encontrado(s):", rows.len()) }}</p>
                <ul class="cp-lines">{rows.into_iter().map(|f| view! { <li>{format!("{} {} {} ({})", f.number, f.code, f.description, f.path)}</li> }).collect_view()}</ul>
            </div>
        })}
    }
    .into_any()
}

fn sheet_table(r: &RevisionDetail, editing: bool) -> AnyView {
    let t = ob();
    if r.rows.is_empty() {
        return view! { <p id="ob-empty">"A planilha ainda não tem grupos. Clique em Editar planilha e inclua o primeiro grupo."</p> }.into_any();
    }
    view! {
        <div class="tc-table-wrap" tabindex="0" role="region" aria-label="Planilha orçamentária">
            <table id="ob-sheet" class="tc-table ob-sheet">
                <caption class="visually-hidden">{format!("Planilha com total {}", r.total)}</caption>
                <thead><tr>
                    {editing.then(|| view! { <th scope="col"><span class="visually-hidden">"Marcar"</span></th> })}
                    <th scope="col">"Item"</th><th scope="col">"Código"</th><th scope="col">"Descrição"</th>
                    <th scope="col">"Un."</th><th scope="col">"Quantidade"</th><th scope="col">"Preço unitário"</th>
                    <th scope="col">"Total"</th><th scope="col">"Origem"</th>
                    {editing.then(|| view! { <th scope="col">"Ações"</th> })}
                </tr></thead>
                <tbody>{r.rows.iter().map(|row| {
                    let item = row.kind == "item";
                    let id = row.id.clone();
                    let check_label = format!("Marcar {} {}", row.code, row.title);
                    let edit_label = format!("Alterar {} {}", row.code, row.title);
                    let edit_row = row.clone();
                    let marked = {
                        let id = id.clone();
                        move || t.selected.with(|s| s.contains(&id))
                    };
                    let title = if item || row.service_group.is_empty() { row.title.clone() } else { format!("{} ({})", row.title, row.service_group) };
                    view! {
                        <tr id=format!("ob-row-{}", row.id) tabindex="-1" data-kind=row.kind.clone() data-code=row.code.clone() class=if item { "ob-item" } else { "ob-node" } style=format!("--ob-depth:{}", row.depth)>
                            {editing.then(|| view! { <td>{item.then(|| view! {
                                <input type="checkbox" aria-label=check_label.clone() prop:checked=marked.clone() on:change={ let id = id.clone(); move |_| t.toggle(id.clone()) }/>
                            })}</td> })}
                            <td>{row.number.clone()}</td>
                            <td>{row.code.clone()}</td>
                            <td class="ob-title">{title}</td>
                            <td>{row.unit.clone()}</td>
                            <td class="ct-price">{row.quantity_text.clone()}</td>
                            <td class="ct-price">{row.unit_price_text.clone()}</td>
                            <td class="ct-price">{row.total_text.clone()}</td>
                            <td>{row.origin.clone()}</td>
                            {editing.then(|| view! { <td>{item.then(|| view! {
                                <button type="button" class="secondary-button" aria-label=edit_label.clone() on:click={ let row = edit_row.clone(); move |_| t.start_edit_item(&row) }>"Alterar"</button>
                            })}</td> })}
                        </tr>
                    }
                }).collect_view()}</tbody>
            </table>
        </div>
        <ul class="cp-lines" aria-label="Total por grupo">
            {r.groups.iter().map(|g| view! { <li>{format!("Grupo {} {}: {}", g.number, g.title, g.total)}</li> }).collect_view()}
        </ul>
    }
    .into_any()
}

fn edit_item_view() -> AnyView {
    let t = ob();
    view! {
        <div class="parties-part" hidden=move || t.editing.get().is_none()>
            <h3 id="ob-ed-title">"Alterar serviço"</h3>
            {form("ob-ed-submit", "Salvar serviço", EDIT_ITEM, move || t.save_item())}
            <button type="button" class="secondary-button" on:click=move |_| t.editing.set(None)>"Cancelar alteração"</button>
        </div>
    }
    .into_any()
}

fn tools_view(r: &RevisionDetail) -> AnyView {
    let t = ob();
    let undo = r.undo.clone();
    let clip = move || t.clip.get();
    let source = r.source.clone();
    let has_source = source.is_some();
    let catalog = t.can().catalog;
    view! {
        <h3 id="ob-tools-title" tabindex="-1">"Ferramentas de edição"</h3>
        <div class="form-actions" role="group" aria-label="Serviços marcados">
            <button type="button" class="secondary-button" on:click=move |_| t.take_clip(PasteMode::Move, false)>"Recortar marcados"</button>
            <button type="button" class="secondary-button" on:click=move |_| t.take_clip(PasteMode::Copy, false)>"Copiar marcados"</button>
            <button id="ob-delete" type="button" class="secondary-button" disabled=move || t.busy.get() on:click=move |_| t.delete_items()>"Excluir marcados"</button>
            {undo.map(|u| {
                let id = u.id.clone();
                let label = format!("Desfazer: {}", u.label);
                view! { <button id="ob-undo" type="button" class="secondary-button" disabled=move || t.busy.get() on:click=move |_| t.undo(id.clone())>{label}</button> }
            })}
        </div>
        <div class="parties-part" hidden=move || clip().is_none()>
            <div class="field"><label for="ob-paste-node">"Colar aqui"</label>
                <select id="ob-paste-node" prop:value=move || t.get("ob-paste-node") on:change=move |e| t.set("ob-paste-node", event_target_value(&e))>
                    {move || any_node(t).into_iter().map(|(v, l)| { let s = t.get("ob-paste-node") == v; view! { <option value=v selected=s>{l}</option> } }).collect_view()}
                </select></div>
            <div class="form-actions">
                <button id="ob-paste" type="button" class="primary-button" disabled=move || t.busy.get() on:click=move |_| t.paste()>"Colar aqui"</button>
                <button type="button" class="secondary-button" on:click=move |_| t.clip.set(None)>"Esquecer o que foi recortado ou copiado"</button>
            </div>
        </div>
        {tool("Incluir grupo, etapa ou subetapa", form("ob-nd-submit", "Incluir nível", ADD_NODE, move || t.add_node()))}
        {tool("Incluir serviço digitado", form("ob-it-submit", "Incluir serviço", ADD_ITEM, move || t.add_item()))}
        {catalog.then(|| tool("Incluir pelo código do catálogo", form("ob-ci-submit", "Incluir do catálogo", CATALOG_ITEM, move || t.add_catalog_item())))}
        {tool("Colar linhas de uma planilha", form("ob-pr-submit", "Colar linhas", PASTE_ROWS, move || t.paste_rows()))}
        {tool("Atualizar preços por fator ou índice", form("ob-pu-submit", "Ver prévia da atualização", PRICES, move || t.preview_prices()))}
        {tool("Renomear nível", form("ob-rn-submit", "Renomear", RENAME_NODE, move || t.rename_node()))}
        {tool("Mover nível", form("ob-mv-submit", "Mover", MOVE_NODE, move || t.move_node()))}
        {tool("Excluir nível vazio", form("ob-dn-submit", "Excluir nível", DELETE_NODE, move || t.delete_node()))}
        <details class="ct-details" open=has_source>
            <summary>"Copiar serviços de outra revisão"</summary>
            <form novalidate=true on:submit=move |e: ev::SubmitEvent| { e.prevent_default(); t.show_source(); }>
                {fields(SOURCE)}
                <div class="form-actions"><button id="ob-source-submit" type="submit" class="secondary-button">"Mostrar serviços"</button></div>
            </form>
            {source.map(|s| view! {
                <p class="history-meta">{s.label.clone()}</p>
                <ul id="ob-source-rows" class="cp-lines">
                    {s.rows.into_iter().filter(|r| r.kind == "item").map(|row| {
                        let id = row.id.clone();
                        let marked = { let id = id.clone(); move || t.source_selected.with(|x| x.contains(&id)) };
                        let input_id = format!("ob-src-{}", row.id);
                        view! { <li><input type="checkbox" id=input_id.clone() prop:checked=marked on:change=move |_| t.toggle_source(id.clone())/>
                            <label for=input_id>{format!("{} {} {} ({} × {} = {})", row.number, row.code, row.title, row.quantity_text, row.unit_price_text, row.total_text)}</label></li> }
                    }).collect_view()}
                </ul>
                <button type="button" class="secondary-button" on:click=move |_| t.take_clip(PasteMode::Copy, true)>"Copiar marcados da origem"</button>
            })}
        </details>
    }
    .into_any()
}

fn schedule_view(r: &RevisionDetail, editing: bool) -> AnyView {
    let t = ob();
    let schedule = r.schedule.clone();
    let body = view! {
        <p class="field-hint">"Distribua 100% de cada grupo pelos períodos. Os valores de cada período aparecem quando o grupo fecha 100%."</p>
        {editing.then(|| view! {
            <details class="ct-details">
                <summary on:click=move |_| t.fill_schedule()>"Definir início, prazo e calendário"</summary>
                {form("ob-sc-submit", "Salvar cronograma", SCHEDULE, move || t.set_schedule())}
            </details>
        })}
        {match schedule {
            None => view! { <p id="ob-no-schedule">"Cronograma ainda não definido."</p> }.into_any(),
            Some(s) => schedule_table(s, editing),
        }}
    }
    .into_any();
    card("ob-schedule-title", "Cronograma orçamentário", body)
}

fn schedule_table(s: ScheduleView, editing: bool) -> AnyView {
    let t = ob();
    let periods = s.periods.clone();
    let summary = format!(
        "{}. Início em {}, prazo de {} dias, último dia {}.{}",
        s.policy_label,
        s.start_text,
        s.duration_days,
        s.end_text,
        if s.civil_reason.is_empty() {
            String::new()
        } else {
            format!(" Justificativa: {}", s.civil_reason)
        }
    );
    view! {
        <p id="ob-schedule-summary" class="history-meta">{summary}</p>
        <p class="history-meta" data-closed=s.closed.to_string()>{if s.closed { "Todos os grupos fecham 100%." } else { "Há grupos que não fecham 100%." }}</p>
        <div class="tc-table-wrap" tabindex="0" role="region" aria-label="Cronograma por grupo e período">
            <table id="ob-schedule" class="tc-table ob-schedule">
                <thead><tr>
                    <th scope="col">"Grupo"</th>
                    {periods.iter().map(|p| view! { <th scope="col">{format!("{}: {} ({} dias{})", p.position, p.label, p.days, if p.residual { ", resto" } else { "" })}</th> }).collect_view()}
                    <th scope="col">"Fechamento"</th>
                </tr></thead>
                <tbody>{s.groups.iter().map(|g| {
                    let gid = g.group_id.clone();
                    view! {
                        <tr id=format!("ob-sg-{}", g.group_id) tabindex="-1" data-group=g.title.clone()>
                            <th scope="row">{format!("{} {} ({})", g.number, g.title, g.total)}</th>
                            {periods.iter().enumerate().map(|(k, p)| {
                                let saved = g.percents.get(k).cloned().unwrap_or_default();
                                let shown = g.percents_text.get(k).cloned().unwrap_or_default();
                                let value = g.values_text.get(k).cloned().unwrap_or_default();
                                let (gid, pid) = (gid.clone(), p.id.clone());
                                let label = format!("Percentual de {} no período {}", g.title, p.position);
                                if editing {
                                    let (g2, p2) = (gid.clone(), pid.clone());
                                    view! { <td><input type="text" inputmode="decimal" class="ob-cell" aria-label=label
                                        prop:value=move || t.cell(&gid, &pid, &saved)
                                        on:input=move |e| t.set_cell(g2.clone(), p2.clone(), event_target_value(&e))/>
                                        <span class="history-meta">{value}</span></td> }.into_any()
                                } else {
                                    view! { <td class="ct-price">{shown}<br/><span class="history-meta">{value}</span></td> }.into_any()
                                }
                            }).collect_view()}
                            <td data-closed=g.closed.to_string()>{g.closure.clone()}</td>
                        </tr>
                    }
                }).collect_view()}</tbody>
            </table>
        </div>
        {editing.then(|| view! {
            <div class="form-actions">
                <button id="ob-percents" type="button" class="primary-button" disabled=move || t.busy.get() on:click=move |_| t.save_percents()>"Salvar percentuais"</button>
                <button id="ob-linearize" type="button" class="secondary-button" disabled=move || t.busy.get() on:click=move |_| t.linearize(vec![])>"Linearizar todos os grupos"</button>
                <button type="button" class="secondary-button" disabled=move || t.busy.get() on:click=move |_| t.zero(vec![])>"Zerar todos os grupos"</button>
            </div>
        })}
    }
    .into_any()
}

/// Conferência e aprovação da revisão (issue 21): o que se aprova (escopo, preço, prazo,
/// revisão, responsável e regra), a comparação, as pendências com o atalho para corrigir
/// e os atos com motivo.
fn review_view(r: &RevisionDetail) -> AnyView {
    let t = ob();
    let Some(v) = r.review.clone().map(|v| *v) else {
        return ().into_any();
    };
    let level = |code: &'static str| {
        v.findings
            .iter()
            .filter(|f| f.level == code)
            .cloned()
            .collect::<Vec<_>>()
    };
    let groups = [
        ("finalize", "Impede finalizar", level("finalize")),
        ("approve", "Impede aprovar", level("approve")),
        ("notice", "Avisos", level("notice")),
    ];
    let headline = if v.finalize_blockers > 0 {
        format!(
            "{} pendência(s) impedem finalizar e {} impedem aprovar. {} aviso(s).",
            v.finalize_blockers, v.approve_blockers, v.notices
        )
    } else if v.approve_blockers > 0 {
        format!(
            "Pode ser finalizada. {} pendência(s) impedem aprovar. {} aviso(s).",
            v.approve_blockers, v.notices
        )
    } else {
        format!("Conferência sem impedimentos. {} aviso(s).", v.notices)
    };
    let approved = v.approved.clone();
    let comparison = v.comparison.clone();
    view! {
        <section class="documents-card" aria-labelledby="ob-review-title">
            <h2 id="ob-review-title" tabindex="-1">{format!("Conferência e aprovação: revisão {}", r.sequence)}</h2>
            <p id="ob-review-state" class="history-meta">{format!("Situação: {}.", r.state)}</p>
            <dl id="ob-review-summary" class="ob-review-summary">
                {v.summary.iter().map(|l| view! { <div><dt>{l.label.clone()}</dt><dd>{l.value.clone()}</dd></div> }).collect_view()}
            </dl>
            {comparison.map(|c| view! {
                <details id="ob-review-comparison" class="ct-details">
                    <summary>{format!("Comparação com a {}: {} para {} (diferença {})", c.against, c.total_before, c.total_after, c.difference)}</summary>
                    <p class="history-meta">{format!("{} serviço(s) incluído(s), {} retirado(s) e {} alterado(s).{}", c.added, c.removed, c.changed,
                        if c.omitted > 0 { format!(" Mais {} diferença(s) não listadas.", c.omitted) } else { String::new() })}</p>
                    <ul class="cp-lines">{c.lines.iter().map(|l| view! { <li>{format!("{} ({}): {}", l.code, l.unit, l.change)}</li> }).collect_view()}</ul>
                </details>
            })}
            <p id="ob-review-headline" class="ob-review-headline">{headline}</p>
            {groups.into_iter().filter(|(_, _, list)| !list.is_empty()).map(|(code, title, list)| view! {
                <h3 id=format!("ob-review-{code}")>{title}</h3>
                <ul class="ob-findings" data-level=code>
                    {list.into_iter().map(|f| {
                        let (kind, id) = (f.target_kind.clone(), f.target_id.clone());
                        let label = format!("{}: {}", f.action_label, f.message);
                        let action = if kind == "technical" {
                            view! { <a class="secondary-button" href="/obrigacoes-tecnicas" aria-label=label>{f.action_label.clone()}</a> }.into_any()
                        } else {
                            view! { <button type="button" class="secondary-button" aria-label=label
                                on:click=move |_| t.go_to(&kind, &id)>{f.action_label.clone()}</button> }.into_any()
                        };
                        view! {
                            <li data-code=f.code.clone() data-target=f.target_id.clone()>
                                <span>{f.message.clone()}</span>
                                " "
                                {action}
                            </li>
                        }
                    }).collect_view()}
                </ul>
            }).collect_view()}
            <ul id="ob-review-notes" class="cp-lines" hidden=v.notes.is_empty()>
                {v.notes.iter().map(|n| view! { <li>{n.clone()}</li> }).collect_view()}
            </ul>
            <p id="ob-review-signatures" class="history-meta" hidden=v.signatures.is_empty()>{v.signatures.clone()}</p>
            <div class="form-actions">
                <button id="ob-finalize" type="button" class="primary-button" hidden=!v.can_finalize disabled=move || t.busy.get()
                    on:click=move |_| t.finalize()>{format!("Finalizar conferência da revisão {}", r.sequence)}</button>
                <button id="ob-approve" type="button" class="primary-button" hidden=!v.can_approve disabled=move || t.busy.get()
                    on:click=move |_| t.approve()>{format!("Aprovar revisão {} de {}", r.sequence, r.total)}</button>
            </div>
            <p class="field-hint" hidden=!v.can_approve>"Ao aprovar, você confirma o escopo, o preço, o prazo, a revisão e o responsável mostrados acima. Se algo mudar antes do clique, nada é gravado e a conferência é refeita."</p>
            <details class="ct-details" hidden=!v.can_return>
                <summary>"Devolver para ajuste"</summary>
                {form("ob-rv-return-submit", "Devolver com este motivo", RETURN, move || t.return_revision())}
            </details>
            <details class="ct-details" hidden=!v.can_unapprove>
                <summary>"Desaprovar"</summary>
                <p class="field-hint">"Se a aprovação exigiu duas pessoas, a desaprovação também exige: seu pedido fica registrado e outra pessoa com alçada confirma. Depois, a revisão volta para conferência e a aprovação continua no histórico. Revisão vinculada a contrato não é desaprovada."</p>
                {form("ob-rv-unapprove-submit", "Desaprovar ou confirmar a desaprovação com este motivo", UNAPPROVE, move || t.unapprove())}
            </details>
            {approved.map(|a| view! {
                <div id="ob-approved" class="ob-pending">
                    <h3>"Resumo aprovado"</h3>
                    <p class="history-meta">{format!("Aprovada por {} em {}. Total {}.", a.author, a.at, a.total)}</p>
                    <p class="history-meta">"Código SHA-256 do resumo: "<code id="ob-approved-sha" class="ob-hash">{a.sha256.clone()}</code></p>
                    <a id="ob-approved-download" class="secondary-button" href=a.download.clone() download="">"Baixar resumo aprovado"</a>
                </div>
            })}
            <details id="ob-review-acts" class="ct-details" hidden=v.acts.is_empty()>
                <summary>{format!("Atos da conferência ({})", v.acts.len())}</summary>
                <ul class="cp-lines">
                    {v.acts.iter().map(|a| view! {
                        <li>{format!("{}, versão {}, por {} em {}.{}", a.label, a.version, a.author, a.at,
                            if a.reason.is_empty() { String::new() } else { format!(" Motivo: {}", a.reason) })}</li>
                    }).collect_view()}
                </ul>
            </details>
        </section>
    }
    .into_any()
}
