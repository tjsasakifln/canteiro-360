//! Telas de cotação: lista e criação, convites, prazo, quadro comparativo com alertas,
//! equalização, confirmação, escolha com motivos e decisão; e a tela de quem responde por
//! fornecedor, que só mostra o próprio convite.
use super::model::Q;
use canteiro_contracts::forms::format_decimal_pt_br as br;
use canteiro_contracts::parties::Choice;
use canteiro_contracts::quotations::*;
use canteiro_domain::quotation::{Criterion, LineStatus};
use leptos::{ev, prelude::*};

fn q() -> Q {
    expect_context::<Q>()
}

fn money(v: &str) -> String {
    if v.is_empty() {
        "Sem valor".into()
    } else {
        format!("R$ {}", br(v))
    }
}

/// Preço unitário sem zeros à direita além de duas casas.
fn unit(v: &str) -> String {
    let mut t = br(v);
    if let Some(comma) = t.find(',') {
        while t.len() > comma + 3 && t.ends_with('0') {
            t.pop();
        }
    }
    format!("R$ {t}")
}

/// Data AAAA-MM-DD como DD/MM/AAAA.
fn day(v: &str) -> String {
    let p: Vec<&str> = v.split('-').collect();
    if p.len() == 3 {
        format!("{}/{}/{}", p[2], p[1], p[0])
    } else {
        v.to_owned()
    }
}

/// Campo de texto (`text`, `date`, `datetime-local`, `number`) ou área (`area`).
fn input(id: String, label: &'static str, kind: &'static str, value: String) -> AnyView {
    let q = q();
    let key = id.clone();
    if !value.is_empty() && q.take(&id).is_empty() {
        q.vals.update_untracked(|m| {
            m.entry(id.clone()).or_insert(value);
        });
    }
    let read = {
        let key = key.clone();
        move || q.get(&key)
    };
    let write = move |e: ev::Event| q.set(key.clone(), event_target_value(&e));
    let control = if kind == "area" {
        view! { <textarea id=id.clone() rows="3" prop:value=read on:input=write disabled=move || q.busy.get()></textarea> }.into_any()
    } else {
        view! { <input id=id.clone() type=kind prop:value=read on:input=write disabled=move || q.busy.get()/> }.into_any()
    };
    view! { <div class="field"><label for=id>{label}</label>{control}</div> }.into_any()
}

fn select(
    id: String,
    label: &'static str,
    options: Vec<Choice>,
    on_pick: Option<fn(Q, String)>,
) -> AnyView {
    let q = q();
    let key = id.clone();
    let read = {
        let key = key.clone();
        move || q.get(&key)
    };
    view! {
        <div class="field"><label for=id.clone()>{label}</label>
            <select id=id prop:value=read disabled=move || q.busy.get()
                on:change=move |e| { let v = event_target_value(&e); q.set(key.clone(), v.clone()); if let Some(f) = on_pick { f(q, v); } }>
                <option value="">"Escolha"</option>
                {options.into_iter().map(|c| view! { <option value=c.value>{c.label}</option> }).collect_view()}
            </select></div>
    }
    .into_any()
}

fn check(id: String, label: String) -> AnyView {
    let q = q();
    let key = id.clone();
    let read = {
        let key = key.clone();
        move || q.checked(&key)
    };
    view! {
        <div class="permission-checkbox"><input id=id.clone() type="checkbox" prop:checked=read disabled=move || q.busy.get()
            on:change=move |e| q.set(key.clone(), if event_target_checked(&e) { "1".into() } else { String::new() })/>
            <label for=id>{label}</label></div>
    }
    .into_any()
}

fn button(id: String, label: &'static str, primary: bool, act: impl Fn() + 'static) -> AnyView {
    let q = q();
    view! {
        <button type="button" id=id class=if primary { "primary-button" } else { "secondary-button" }
            disabled=move || q.busy.get() on:click=move |_| act()>{label}</button>
    }
    .into_any()
}

fn items_table(items: &[ItemView]) -> AnyView {
    let rows = items
        .iter()
        .map(|i| {
            view! { <tr><td>{i.position}</td><td>{i.code.clone()}</td><td>{i.description.clone()}</td><td>{i.unit.clone()}</td>
                <td>{br(&i.quantity)}</td><td>{i.internal_unit_price.as_deref().map(unit).unwrap_or_else(|| "Não exibido".into())}</td></tr> }
        })
        .collect_view();
    view! {
        <div class="tc-table-wrap"><table class="tc-table"><caption class="visually-hidden">"Serviços da cotação"</caption>
            <thead><tr><th scope="col">"Item"</th><th scope="col">"Código"</th><th scope="col">"Descrição"</th><th scope="col">"Unidade"</th><th scope="col">"Quantidade"</th><th scope="col">"Preço de referência"</th></tr></thead>
            <tbody>{rows}</tbody></table></div>
    }
    .into_any()
}

/// Formulário de proposta: uma linha por serviço com situação, preço unitário e observação.
fn proposal_form(prefix: String, items: &[ItemView]) -> AnyView {
    let lines = items
        .iter()
        .map(|i| {
            let st = format!("{prefix}-st-{}", i.id);
            let opts = vec![
                Choice { value: "quoted".into(), label: LineStatus::Quoted.label().into() },
                Choice { value: "omitted".into(), label: LineStatus::Omitted.label().into() },
                Choice { value: "excluded".into(), label: LineStatus::Excluded.label().into() },
            ];
            view! {
                <fieldset class="qt-line"><legend>{format!("{} {} ({} {})", i.code, i.description, br(&i.quantity), i.unit)}</legend>
                    {select(st, "Situação", opts, None)}
                    {input(format!("{prefix}-pu-{}", i.id), "Preço unitário (R$)", "text", String::new())}
                    {input(format!("{prefix}-nt-{}", i.id), "Observação", "text", String::new())}
                </fieldset>
            }
        })
        .collect_view();
    view! {
        <p class="tc-label">"Linhas sem situação escolhida contam como cotadas. Total da linha: quantidade vezes preço, truncado em duas casas, calculado pelo servidor."</p>
        {lines}
        {input(format!("{prefix}-valid"), "Validade da proposta", "date", String::new())}
        {input(format!("{prefix}-days"), "Prazo de execução (dias corridos)", "number", String::new())}
        {input(format!("{prefix}-payment"), "Condições de pagamento", "area", String::new())}
        {input(format!("{prefix}-exclusions"), "Exclusões e ressalvas", "area", String::new())}
        {input(format!("{prefix}-declared"), "Total declarado na proposta (opcional, R$)", "text", String::new())}
    }
    .into_any()
}

fn proposal_history(list: &[ProposalView]) -> AnyView {
    list.iter()
        .map(|p| {
            let lines = p
                .lines
                .iter()
                .map(|l| view! { <li>{format!("{}: {}{}", l.status_label, l.unit_price.as_deref().map(|v| format!("{} por unidade, ", unit(v))).unwrap_or_default(), l.line_total.as_deref().map(money).unwrap_or_else(|| "sem total".into()))}</li> })
                .collect_view();
            let docs = p.documents.iter().map(|d| view! { <li>{d.label.clone()}</li> }).collect_view();
            view! {
                <li class="qt-proposal"><strong>{format!("Versão {}: {}", p.number, p.state_label)}</strong>
                    {format!(" · {} · recebida em {}", p.source_label, p.submitted_at)}
                    <span hidden=p.computed_total.is_empty()>{format!(" · total calculado {} · validade {} · {} dias", money(&p.computed_total), day(&p.valid_until), p.execution_days)}</span>
                    <ul class="tc-notes">{lines}{docs}</ul></li>
            }
        })
        .collect_view()
        .into_any()
}

pub(super) fn buyer_body() -> AnyView {
    let q = q();
    let st = move || q.buyer.get();
    let budgets = move || st().map(|s| s.budgets).unwrap_or_default();
    view! {
        <div class="parties-part" hidden=move || !budgets().is_empty()>
            <div class="permission-empty"><h2>"Nenhum orçamento com cotação para você"</h2>
                <p>"Cotações ficam no orçamento. Peça ao administrador o ato Conduzir cotação (orçamentista) ou Aprovar escolha de fornecedor (aprovador) no orçamento."</p></div>
        </div>
        <div class="qt-picker" hidden=move || budgets().is_empty()>
            {move || select("qt-budget".into(), "Orçamento", budgets(), None)}
            {button("qt-open-budget".into(), "Abrir orçamento", true, move || q.open_budget())}
        </div>
        {move || st().filter(|s| s.selected_budget.is_some()).map(budget_part)}
    }
    .into_any()
}

fn budget_part(s: QuotationState) -> AnyView {
    let q = q();
    let requests = s
        .requests
        .iter()
        .map(|r| {
            let id = r.id.clone();
            let label = format!("{} · rodada {} · {}{}", r.title, r.round, r.state_label, if r.stale { " · escopo mudou" } else { "" });
            view! { <li><button type="button" class="text-link" on:click=move |_| q.open_request(id.clone())>{label}</button>{format!(" ({})", r.deadline_label)}</li> }
        })
        .collect_view();
    let create = s.abilities.manage.then(|| {
        let items = s
            .revision_items
            .iter()
            .map(|i| check(format!("qt-new-item-{}", i.value), i.label.clone()))
            .collect_view();
        view! {
            <details class="qt-box" id="qt-create-box"><summary>"Nova cotação"</summary>
                {select("qt-new-revision".into(), "Revisão finalizada ou aprovada", s.revisions.clone(), Some(|q: Q, v: String| q.pick_revision(v)))}
                <p class="tc-label" hidden=s.revision_items.is_empty()>"Serviços (nenhum marcado: todos)"</p>{items}
                {input("qt-new-title".into(), "Título", "text", String::new())}
                {input("qt-new-criteria".into(), "Condições e critérios informados aos fornecedores", "area", String::new())}
                {input("qt-new-days".into(), "Prazo de execução pedido (dias corridos, opcional)", "number", String::new())}
                {check("qt-new-show".into(), "Mostrar aos fornecedores o preço de referência do orçamento".into())}
                <p>"A cotação é privada: não há número mínimo de propostas nem publicação. A fotografia dos serviços parte da revisão escolhida."</p>
                {button("qt-create".into(), "Criar cotação", true, move || q.create())}
            </details>
        }
    });
    view! {
        <h2>"Cotações do orçamento"</h2>
        <p hidden=!s.requests.is_empty()>"Nenhuma cotação neste orçamento."</p>
        <ul class="qt-requests">{requests}</ul>
        {create}
        {s.detail.clone().map(|d| detail(s, d))}
    }
    .into_any()
}

fn detail(s: QuotationState, d: RequestDetail) -> AnyView {
    let q = q();
    let manage = s.abilities.manage;
    let state = d.state.clone();
    let sheet = format!("/api/cotacoes/planilha?cotacao={}", d.id);
    let invitations = d
        .invitations
        .iter()
        .map(|i| {
            let (id, v) = (i.id.clone(), i.version);
            let withdraw = (manage && i.state == "invited" && (state == "draft" || state == "open")).then(|| {
                view! { <div class="qt-inline">{input(format!("qt-wd-{}", i.id), "Motivo da retirada", "text", String::new())}
                    {button(format!("qt-wd-btn-{}", i.id), "Retirar convite", false, move || q.withdraw_invitation(id.clone(), v))}</div> }
            });
            view! {
                <li class="qt-invitation"><strong>{i.supplier.clone()}</strong>{format!(" · responde: {} · {} · {}", i.responder_email, i.state_label, i.outcome_label)}
                    <span hidden=i.state_reason.is_none()>{format!(" · motivo: {}", i.state_reason.clone().unwrap_or_default())}</span>
                    <ul>{proposal_history(&i.proposals)}</ul>{withdraw}</li>
            }
        })
        .collect_view();
    let draft = (manage && state == "draft").then(|| {
        let days = d.requested_days.map(|v| v.to_string()).unwrap_or_default();
        view! {
            <details class="qt-box"><summary>"Dados da cotação"</summary>
                {input("qt-ed-title".into(), "Título", "text", d.title.clone())}
                {input("qt-ed-criteria".into(), "Condições e critérios", "area", d.criteria.clone())}
                {input("qt-ed-days".into(), "Prazo pedido (dias)", "number", days)}
                {check("qt-ed-show".into(), "Mostrar preço de referência aos fornecedores".into())}
                {button("qt-edit".into(), "Salvar dados", false, move || q.edit())}
            </details>
            <div class="qt-box"><h3>"Convidar fornecedor"</h3>
                <p hidden=!s.suppliers.is_empty()>"Para convidar, sua conta precisa consultar os cadastros da empresa e o fornecedor precisa estar ativo no cadastro."</p>
                {select("qt-inv-supplier".into(), "Fornecedor", s.suppliers.clone(), None)}
                {input("qt-inv-email".into(), "E-mail de quem responde pelo fornecedor (pessoa da empresa sem vínculo neste orçamento)", "text", String::new())}
                {button("qt-invite".into(), "Convidar", false, move || q.invite())}
            </div>
            <div class="qt-box"><h3>"Abrir para propostas"</h3>
                {input("qt-deadline".into(), "Prazo de envio (horário de Brasília)", "datetime-local", String::new())}
                {button("qt-open".into(), "Abrir cotação", true, move || q.open_request_for_bids(false))}
            </div>
        }
    });
    let open = (manage && state == "open").then(|| {
        let invited: Vec<Choice> = d.invitations.iter().filter(|i| i.state == "invited").map(|i| Choice { value: i.id.clone(), label: i.supplier.clone() }).collect();
        let docs = d.documents.iter().map(|c| check(format!("qt-rec-doc-{}", c.value), c.label.clone())).collect_view();
        view! {
            <div class="qt-box"><h3>"Prazo"</h3>
                {input("qt-deadline".into(), "Novo prazo (vale para todos)", "datetime-local", d.deadline_input.clone())}
                {button("qt-extend".into(), "Prorrogar prazo", false, move || q.open_request_for_bids(true))}
                {button("qt-close".into(), "Encerrar recebimento", true, move || q.close())}
                <p>"Antes do prazo, só encerra quando todos os convidados enviaram ou declinaram."</p>
            </div>
            <details class="qt-box"><summary>"Registrar proposta recebida fora do sistema"</summary>
                <p>"Anexe o documento recebido, enviado antes em Documentos deste orçamento na categoria Proposta de fornecedor."</p>
                {select("qt-rec-inv".into(), "Convidado", invited, None)}
                {proposal_form("qt-rec".into(), &d.items)}
                <p class="tc-label">"Documentos da proposta"</p>
                <p hidden=!d.documents.is_empty()>"Nenhum documento da categoria Proposta de fornecedor neste orçamento."</p>{docs}
                {button("qt-record".into(), "Registrar proposta", false, move || q.record())}
            </details>
        }
    });
    let comparison = d.comparison.clone().map(|c| board(&s, &d, c));
    let decisions = d
        .decisions
        .iter()
        .map(|x| {
            let pending = x.state == "pending" && s.abilities.approve;
            let (a, b) = (x.clone(), x.clone());
            view! {
                <li class="qt-decision"><strong>{format!("{}: {} · {}", x.state_label, x.supplier, money(&x.amount))}</strong>
                    <p>{format!("Critérios: {}. Motivos: {}", x.criteria.join(", "), x.reasons)}</p>
                    <p hidden=x.not_lowest_reason.is_empty()>{format!("Por que não o menor: {}", x.not_lowest_reason)}</p>
                    <p hidden=x.single_reason.is_empty()>{format!("Proposta única: {}", x.single_reason)}</p>
                    <p>{format!("Proposta por {} em {}{}", x.proposed_by, x.proposed_at, x.decided_by.as_ref().map(|w| format!("; decidida por {w} em {}", x.decided_at.clone().unwrap_or_default())).unwrap_or_default())}</p>
                    <p hidden=x.decision_reason.is_none()>{format!("Motivo: {}", x.decision_reason.clone().unwrap_or_default())}</p>
                    <p class="qt-ready" hidden=!x.ready_for_contract>"Pronta para formalizar o contrato. O contrato exige ato próprio e não foi criado."</p>
                    {pending.then(|| view! {
                        <div class="qt-inline">{button("qt-approve".into(), "Aprovar escolha", true, move || q.decide(a.clone(), true))}
                            {input("qt-reject".into(), "Motivo da recusa", "text", String::new())}
                            {button("qt-refuse".into(), "Recusar escolha", false, move || q.decide(b.clone(), false))}</div>
                    })}
                </li>
            }
        })
        .collect_view();
    let round = (manage && (state == "open" || state == "closed")).then(|| view! {
        <details class="qt-box"><summary>"Nova rodada"</summary>
            <p>"A rodada atual fica guardada e substituída; a escolha dela, se houver, é anulada. Convites ativos são copiados."</p>
            {select("qt-round-rev".into(), "Revisão da nova rodada", s.revisions.clone(), None)}
            {input("qt-round-reason".into(), "Motivo", "text", String::new())}
            {button("qt-round".into(), "Criar nova rodada", false, move || q.new_round())}
        </details>
    });
    let cancel = (manage && ["draft", "open", "closed"].contains(&state.as_str())).then(|| {
        view! {
            <details class="qt-box"><summary>"Cancelar cotação"</summary>
                {input("qt-cancel".into(), "Motivo do cancelamento", "text", String::new())}
                {button("qt-cancel-btn".into(), "Cancelar cotação", false, move || q.cancel())}
            </details>
        }
    });
    view! {
        <article class="qt-detail" aria-labelledby="qt-detail-heading" data-quotation-state=d.state.clone()>
            <h2 id="qt-detail-heading" tabindex="-1">{format!("{} · rodada {}", d.title, d.round)}</h2>
            <p class="tc-summary">{format!("{} · {} · {}", d.state_label, d.deadline_label, d.revision_label)}</p>
            <div class="tc-alerts" role="alert" hidden=!d.stale><h3>"O escopo mudou"</h3>
                <p>"A revisão desta cotação foi devolvida, substituída ou alterada. A comparação não vale para escolher e a escolha aprovada deixa de estar pronta para contrato. Abra uma nova rodada a partir da revisão atual."</p></div>
            <div class="tc-alerts" role="alert" hidden=!d.origin_changed><h3>"A revisão cotada voltou para ajuste"</h3>
                <p>"A revisão do orçamento desta cotação foi devolvida para conferência ou desaprovada depois da cotação. A escolha desta cotação não vira contrato e não é proposta nem aprovada. Recuse a escolha pendente, se houver, e faça nova cotação a partir da revisão atual."</p></div>
            <p hidden=d.cancel_reason.is_none()>{format!("Cancelada: {}", d.cancel_reason.clone().unwrap_or_default())}</p>
            <p hidden=d.round_reason.is_none()>{format!("Motivo da rodada: {}", d.round_reason.clone().unwrap_or_default())}</p>
            <p hidden=d.criteria.is_empty()>{format!("Condições: {}", d.criteria)}</p>
            <p>{if d.hide_internal_prices { "Preço de referência oculto para os fornecedores." } else { "Preço de referência visível para os fornecedores." }}
                " "<a class="text-link" href=sheet hidden=!manage>"Baixar planilha para proposta"</a></p>
            {items_table(&d.items)}
            <h3>"Convidados"</h3>
            <p hidden=!(state == "draft" || state == "open")>"O conteúdo das propostas fica lacrado até o encerramento do recebimento."</p>
            <ul class="qt-invitations">{invitations}</ul>
            {draft}{open}{comparison}
            <h3 hidden=d.decisions.is_empty()>"Escolhas"</h3><ul class="qt-decisions">{decisions}</ul>
            {round}{cancel}
        </article>
    }
    .into_any()
}

fn board(s: &QuotationState, d: &RequestDetail, c: ComparisonView) -> AnyView {
    let q = q();
    let manage = s.abilities.manage && d.state == "closed";
    let editable = manage && !c.confirmed;
    let head = c
        .columns
        .iter()
        .map(|k| view! { <th scope="col">{format!("{} (versão {})", k.supplier, k.number)}</th> })
        .collect_view();
    let methods = s.methods.clone();
    let rows = c
        .rows
        .iter()
        .map(|r| {
            let cells = r
                .cells
                .iter()
                .map(|x| {
                    let status = match x.status {
                        LineStatus::Quoted => format!("{} ({} por unidade)", x.line_total.as_deref().map(money).unwrap_or_default(), x.unit_price.as_deref().map(unit).unwrap_or_default()),
                        other => other.label().to_owned(),
                    };
                    let eq = x.equalization.as_ref().map(|e| format!("Equalizado: {} ({}){}", money(&e.amount), e.method_label, if e.reason.is_empty() { String::new() } else { format!(", {}", e.reason) }));
                    let hints = x.suggestions.iter().map(|h| format!("{}: {}", if h.value == "highest_quoted" { "maior cotado" } else { "preço de referência" }, money(&h.label))).collect::<Vec<_>>().join("; ");
                    let form = (editable && x.status != LineStatus::Quoted).then(|| {
                        let base = format!("qt-eq-{}-{}", x.proposal_id, r.item_id);
                        let (p, i) = (x.proposal_id.clone(), r.item_id.clone());
                        view! { <div class="qt-eq">
                            {select(format!("{base}-m"), "Equalizar por", methods.clone(), None)}
                            {input(format!("{base}-v"), "Valor manual (R$)", "text", String::new())}
                            {input(format!("{base}-r"), "Motivo (obrigatório no manual)", "text", String::new())}
                            {button(format!("{base}-b"), "Equalizar", false, move || q.equalize(p.clone(), i.clone()))}</div> }
                    });
                    view! { <td class=if x.status == LineStatus::Quoted { "" } else { "qt-missing" }>{status}<br/>{eq}<small hidden=hints.is_empty()>{format!("Sugestões: {hints}")}</small>{form}</td> }
                })
                .collect_view();
            view! { <tr><th scope="row">{format!("{} {} ({} {})", r.code, r.description, br(&r.quantity), r.unit)}</th>{cells}</tr> }
        })
        .collect_view();
    let foot = |label: &'static str, f: fn(&ColumnView) -> String| {
        let cells = c
            .columns
            .iter()
            .map(|k| view! { <td>{f(k)}</td> })
            .collect_view();
        view! { <tr><th scope="row">{label}</th>{cells}</tr> }
    };
    let options: Vec<Choice> = c
        .columns
        .iter()
        .map(|k| Choice {
            value: k.proposal_id.clone(),
            label: k.supplier.clone(),
        })
        .collect();
    let crits = Criterion::ALL
        .into_iter()
        .map(|k| check(format!("qt-crit-{}", k.as_str()), k.label().into()))
        .collect_view();
    let pick = (manage && c.confirmed && !d.stale && !d.origin_changed && !d.decisions.iter().any(|x| x.state == "pending" || x.state == "approved")).then(|| view! {
        <div class="qt-box"><h3>"Propor escolha"</h3>
            <p>"Nenhum peso automático é aplicado: marque os critérios e explique. Escolher quem não é o menor comparável e escolher com uma só proposta exigem motivo próprio."</p>
            {select("qt-pick".into(), "Proposta", options, None)}{crits}
            {input("qt-pick-reasons".into(), "Motivos da escolha", "area", String::new())}
            {input("qt-pick-notlow".into(), "Por que não o menor comparável (se for o caso)", "area", String::new())}
            {input("qt-pick-single".into(), "Por que escolher com uma só proposta (se for o caso)", "area", String::new())}
            {button("qt-propose".into(), "Propor para aprovação", true, move || q.propose())}
        </div>
    });
    view! {
        <section class="qt-board" aria-labelledby="qt-board-heading">
            <h3 id="qt-board-heading">"Quadro comparativo"</h3>
            <p>{format!("{} proposta(s) comparável(is). Menor total comparável: {}. {}", c.comparable, c.lowest.as_deref().map(money).unwrap_or_else(|| "nenhum".into()),
                if c.confirmed { format!("Comparação confirmada em {}.", c.confirmed_at.clone().unwrap_or_default()) } else { "Comparação ainda não confirmada.".into() })}</p>
            <p>"Proposta com item não cotado ou excluído fica fora da classificação até a equalização, mesmo com total cotado menor."</p>
            <div class="tc-table-wrap"><table class="tc-table qt-table"><caption class="visually-hidden">"Escopo, preço e prazo por fornecedor"</caption>
                <thead><tr><th scope="col">"Serviço"</th>{head}</tr></thead>
                <tbody>{rows}
                    {foot("Total cotado", |k| money(&k.quoted_total))}
                    {foot("Itens faltantes", |k| format!("{} ({} sem equalização)", k.missing, k.pending_equalization))}
                    {foot("Total equalizado", |k| k.equalized_total.as_deref().map(money).unwrap_or_else(|| "Fora da classificação".into()))}
                    {foot("Prazo de execução", |k| format!("{} dias", k.execution_days))}
                    {foot("Validade", |k| format!("{}{}", day(&k.valid_until), if k.expired { " (vencida)" } else { "" }))}
                    {foot("Classificação", |k| k.rank.map(|r| format!("{r}º{}{}", if k.tie { " (empate)" } else { "" }, if k.lowest { ", menor" } else { "" })).unwrap_or_else(|| "Não classificada".into()))}
                    {foot("Alertas", |k| if k.divergences.is_empty() { "Nenhum".into() } else { k.divergences.join("; ") })}
                </tbody></table></div>
            {editable.then(|| button("qt-confirm".into(), "Confirmar comparação", true, move || q.confirm()))}
            {pick}
        </section>
    }
    .into_any()
}

pub(super) fn supplier_body() -> AnyView {
    let q = q();
    let body = move || {
        let list = q.supplier.get().map(|s| s.invitations).unwrap_or_default();
        if list.is_empty() {
            return view! { <div class="permission-empty"><h2>"Nenhum convite para você"</h2>
                <p>"Quando uma empresa abrir uma cotação e indicar você para responder por um fornecedor, o convite aparece aqui."</p></div> }.into_any();
        }
        list.into_iter()
            .map(|inv| {
                let (a, b, c) = (inv.clone(), inv.clone(), inv.clone());
                let has_current = inv.proposals.iter().any(|p| p.state == "submitted");
                let sheet = format!("/api/fornecedor/cotacoes/planilha?cotacao={}", inv.invitation_id);
                view! {
                    <article class="qt-detail qt-invite" data-invitation=inv.invitation_id.clone()>
                        <h2>{format!("{} · rodada {}", inv.title, inv.round)}</h2>
                        <p class="tc-summary">{format!("{} · respondendo por {} · {}", inv.state_label, inv.supplier, inv.deadline_label)}</p>
                        <p hidden=inv.criteria.is_empty()>{format!("Condições: {}", inv.criteria)}</p>
                        <p hidden=inv.requested_days.is_none()>{format!("Prazo de execução pedido: {} dias", inv.requested_days.unwrap_or_default())}</p>
                        <p><a class="text-link" href=sheet>"Baixar planilha para proposta"</a></p>
                        {items_table(&inv.items)}
                        <h3 hidden=inv.proposals.is_empty()>"Suas propostas"</h3><ul>{proposal_history(&inv.proposals)}</ul>
                        {inv.open.then(|| view! {
                            <details class="qt-box" open=true><summary>{if inv.current_number == 0 { "Enviar proposta" } else { "Enviar nova versão" }}</summary>
                                <p>"Outros fornecedores não veem sua proposta. Até o prazo, uma nova versão substitui a anterior, que fica guardada."</p>
                                {proposal_form(format!("sp-{}", inv.invitation_id), &inv.items)}
                                {button(format!("sp-send-{}", inv.invitation_id), "Enviar proposta", true, move || q.submit(a.clone()))}
                            </details>
                            <div class="qt-inline" hidden=!has_current>{button(format!("sp-withdraw-{}", inv.invitation_id), "Retirar proposta", false, move || q.withdraw_proposal(b.clone()))}</div>
                            <details class="qt-box"><summary>"Declinar do convite"</summary>
                                {input(format!("sp-decline-{}", inv.invitation_id), "Motivo", "text", String::new())}
                                {button(format!("sp-decline-btn-{}", inv.invitation_id), "Declinar", false, move || q.decline(c.clone()))}
                            </details>
                        })}
                    </article>
                }
            })
            .collect_view()
            .into_any()
    };
    view! { <div class="qt-invites">{body}</div> }.into_any()
}
