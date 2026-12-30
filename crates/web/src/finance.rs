//! #44 a #47. Origem, título, caixa e custo lado a lado, sem somar etapas.
use crate::{projects::display_date, record_form::*};
use canteiro_contracts::finance::*;
use canteiro_domain::{
    EntityId,
    decimal::Money,
    finance::{DeductionKind, Direction, sub},
};
use leptos::prelude::*;

pub const PAGE: &str = "/privado/financeiro";
pub const ACTION: &str = "/privado/financeiro/acao";
pub const SHARES: usize = 4;
pub const RATES: usize = 3;

pub fn link(scope: Option<EntityId>, title: Option<EntityId>) -> String {
    match (scope, title) {
        (Some(s), Some(t)) => format!("{PAGE}?registro={s}&titulo={t}"),
        (Some(s), None) => format!("{PAGE}?registro={s}"),
        _ => PAGE.to_owned(),
    }
}

fn is_zero(value: Money) -> bool {
    value.value().is_zero()
}

fn stage_rows(p: &EconomicsPair) -> Vec<Vec<String>> {
    let (c, r) = (&p.cost, &p.revenue);
    [
        ("Orçado", c.budgeted, r.budgeted),
        ("Comprometido", c.committed, r.committed),
        ("Medido", c.measured, r.measured),
        ("Faturado", c.invoiced, r.invoiced),
        ("Baixado", c.settled, r.settled),
        ("Em aberto", c.open, r.open),
        ("Vencido", c.overdue, r.overdue),
        ("Retido", c.retained, r.retained),
    ]
    .into_iter()
    .map(|(name, a, b)| vec![name.to_owned(), money(a), money(b)])
    .collect()
}

fn economics(title: &str, p: &EconomicsPair) -> AnyView {
    view! {
        {table(title, &["Etapa", "A pagar", "A receber"], stage_rows(p))}
        {facts(vec![
            ("Ainda não contratado", money(p.uncontracted)),
            ("Previsão de custo final", money(p.final_forecast)),
            ("Desvio sobre o orçado", money(p.deviation)),
        ])}
    }
    .into_any()
}

fn board(form: &FormPage<'_>, data: &FinancePage) -> AnyView {
    let works = data
        .works
        .iter()
        .map(|w| {
            let sources = w
                .sources
                .iter()
                .map(|s| {
                    vec![
                        s.stage.label().to_owned(),
                        s.direction.label().to_owned(),
                        s.label.clone(),
                        money(s.amount),
                    ]
                })
                .collect();
            let f = form.draft_of("estimate", "work", w.work);
            let estimate = w.may_estimate.then(|| form.section(
                f, "estimate", "Revisar valor ainda não contratado",
                "Use somente o que falta contratar. Contratos e compras aprovadas já entram sozinhos no comprometido.",
                "Salvar estimativa",
                view! {
                    {hidden_value("work", w.work)}{hidden_value("expected_version", w.estimate_version)}
                    {f.text("amount", "Valor ainda a contratar", plain_money(w.figures.uncontracted), 32)}
                    {f.text("reason", "Fundamento da estimativa", "", 500)}
                },
            ));
            view! {
                <article class="foundation-card"><h3>{w.name.clone()}</h3>
                    {economics(&format!("Etapas de {}", w.name), &w.figures)}
                    <details><summary>"Abrir a origem de cada número"</summary>
                        {table(&format!("Origens de {}", w.name), &["Etapa", "Natureza", "Origem", "Valor"], sources)}
                    </details>
                    {estimate}
                </article>
            }
        })
        .collect_view();
    let cash = data
        .cash
        .iter()
        .map(|m| {
            vec![
                format!("{:02}/{}", m.month, m.year),
                money(m.to_receive),
                money(m.to_pay),
                money(m.received),
                money(m.paid),
                Money::new(m.unreconciled).map_or_else(|_| number(m.unreconciled), money),
            ]
        })
        .collect::<Vec<_>>();
    let empty = cash.is_empty();
    view! {
        <section class="foundation-card"><h2>"Quadro econômico"</h2>
            <p>"As etapas mostram a mesma despesa ou receita em momentos diferentes e não devem ser somadas. O quadro considera os contratos e obras que você pode consultar."</p>
            {economics("Carteira", &data.portfolio)}
        </section>
        <section><h2>"Obras"</h2>{works}</section>
        <section class="foundation-card"><h2>"Caixa previsto e realizado"</h2>
            <p>"O previsto usa o vencimento do saldo em aberto. O realizado usa a data efetiva das baixas conciliadas."</p>
            {empty.then(|| view! {<p>"Ainda não há títulos nem baixas."</p>})}
            {table("Caixa por mês", &["Mês", "Previsto a receber", "Previsto a pagar", "Recebido", "Pago", "Baixado sem conciliação"], cash)}
        </section>
    }
    .into_any()
}

fn accounts(data: &FinancePage) -> Vec<(String, String)> {
    data.accounts
        .iter()
        .map(|(id, name)| (id.to_string(), name.clone()))
        .collect()
}
fn account_name(data: &FinancePage, id: EntityId) -> String {
    data.accounts
        .iter()
        .find(|a| a.0 == id)
        .map_or_else(|| "Conta de controle".into(), |a| a.1.clone())
}

fn bank(form: &FormPage<'_>, data: &FinancePage) -> AnyView {
    if !data.may_record {
        return ().into_any();
    }
    let (a, s) = (form.draft("account"), form.draft("statement"));
    let entries = data
        .entries
        .iter()
        .map(|e| {
            vec![
                format!("{} · {}", account_name(data, e.account), e.external_id),
                display_date(e.on),
                e.description.clone(),
                money(e.amount),
            ]
        })
        .collect();
    view! {
        <section><h2>"Contas e extrato"</h2>
            {form.section(a, "account", "Criar conta de controle", "Use um nome interno. Não informe agência, número de conta ou senha.", "Criar conta", view! {
                {a.text("name", "Nome da conta", "", 120)}{a.text("reason", "Motivo", "", 500)}
            })}
            {(!data.accounts.is_empty()).then(|| form.section(s, "statement", "Importar extrato",
                "Cole linhas no formato data;identificador;descrição;valor, com o cabeçalho. Saídas são negativas. Lançamentos já importados são ignorados e nenhuma baixa é feita sozinha.",
                "Importar lançamentos", view! {
                    {s.select("account", "Conta", "", accounts(data), true)}
                    {s.area("text", "Linhas do extrato", true, 60_000)}{s.text("reason", "Motivo", "", 500)}
                }))}
            {table("Lançamentos do extrato por conciliar", &["Lançamento", "Data", "Descrição", "Valor"], entries)}
        </section>
    }
    .into_any()
}

fn scope(d: &FinanceDetail) -> AnyView {
    hidden_value("registro", d.scope.id)
}

fn origins(d: &FinanceDetail) -> AnyView {
    let rows = d
        .origins
        .iter()
        .map(|o| {
            let mut label = format!("{} · {}", o.kind.label(), o.label);
            if let Some(centre) = &o.cost_centre {
                label = format!("{label} · {centre}");
            }
            if o.covered_by_contract {
                label.push_str(" · já incluída no contrato");
            }
            vec![
                label,
                o.direction.label().to_owned(),
                o.party.clone().unwrap_or_else(|| "Sem cadastro".into()),
                display_date(o.occurred_on),
                money(o.amount),
                money(o.open),
            ]
        })
        .collect::<Vec<_>>();
    let none = rows.is_empty();
    let credits = d
        .credits
        .iter()
        .map(|c| {
            vec![
                format!("{} · {}", c.kind.label(), c.label),
                money(c.amount),
                money(c.open),
            ]
        })
        .collect();
    view! {
        <section class="foundation-card"><h2>"A faturar"</h2>
            {none.then(|| view! {<p>"Nenhuma parcela liberada, compra ou autorização chegou ao financeiro."</p>})}
            {table("Origens autorizadas", &["Origem", "Natureza", "Parte", "Data", "Valor", "A faturar"], rows)}
            {table("Créditos e adiantamentos", &["Crédito", "Autorizado", "Disponível para abater"], credits)}
            {d.scope.contract.then(|| facts(vec![("Retenção contratual ainda retida", money(d.retention_open))]))}
        </section>
    }
    .into_any()
}

fn issue(form: &FormPage<'_>, d: &FinanceDetail) -> AnyView {
    let open = d
        .origins
        .iter()
        .filter(|o| !is_zero(o.open))
        .collect::<Vec<_>>();
    if open.is_empty() {
        return ().into_any();
    }
    let f = form.draft("title");
    let allocations = open
        .iter()
        .enumerate()
        .map(|(i, o)| {
            view! {
                {hidden_value(&format!("origin_{i}"), o.id)}
                {f.optional(&format!("amount_{i}"), &format!("{} · disponível {}", o.label, money(o.open)), "", 32)}
            }
        })
        .collect_view();
    let rates = (0..RATES)
        .map(|i| {
            view! {
                <fieldset class="record-form"><legend>{format!("Retenção {}", i + 1)}</legend>
                    {f.select(&format!("rate_kind_{i}"), "Natureza", "", vec![
                        (DeductionKind::Retention.key().into(), DeductionKind::Retention.label().into()),
                        (DeductionKind::Tax.key().into(), DeductionKind::Tax.label().into()),
                    ], false)}
                    {f.optional(&format!("rate_nature_{i}"), "Identificação do desconto", "", 120)}
                    {f.optional(&format!("rate_base_{i}"), "Base de cálculo", "", 32)}
                    {f.optional(&format!("rate_rate_{i}"), "Taxa em percentual", "", 16)}
                </fieldset>
            }
        })
        .collect_view();
    let usable = d
        .credits
        .iter()
        .filter(|c| !is_zero(c.open))
        .collect::<Vec<_>>();
    let count = usable.len();
    let credits = usable
        .iter()
        .enumerate()
        .map(|(i, c)| {
            view! {
                {hidden_value(&format!("credit_{i}"), format!("{}:{}", c.kind.key(), c.id))}
                {f.optional(&format!("credit_amount_{i}"), &format!("{} · {} · disponível {}", c.kind.label(), c.label, money(c.open)), "", 32)}
            }
        })
        .collect_view();
    form.section(
        f,
        "title",
        "Emitir título",
        "Informe quanto usar de cada origem. O título não movimenta caixa nem altera a execução. Nenhum tributo é presumido.",
        "Emitir título",
        view! {
            {scope(d)}{hidden_value("origins", open.len())}{hidden_value("credits", count)}
            {f.text("description", "Descrição do título", "", 300)}
            {f.date("due_on", "Vencimento", "", true)}
            {allocations}
            <details><summary>"Descontos, retenções e créditos"</summary>
                <p>"A ordem é retenção tributária, retenção contratual, crédito e adiantamento. O abatimento para no líquido disponível e o excesso continua como crédito."</p>
                {rates}{credits}
            </details>
            {f.text("reason", "Motivo", "", 500)}
        },
    )
}

fn commit(form: &FormPage<'_>, data: &FinancePage, d: &FinanceDetail) -> AnyView {
    if d.scope.direction == Some(Direction::Receivable) {
        return ().into_any();
    }
    let f = form.draft("commit");
    let works = if d.scope.contract {
        d.scope.works.clone()
    } else {
        data.scopes
            .iter()
            .filter(|s| !s.contract)
            .flat_map(|s| s.works.clone())
            .collect()
    };
    let works = works
        .into_iter()
        .map(|(id, name)| (id.to_string(), name))
        .collect::<Vec<_>>();
    let shares = (0..SHARES)
        .map(|i| {
            let (work, percent) = if i == 0 {
                (
                    d.scope
                        .works
                        .first()
                        .map(|w| w.0.to_string())
                        .unwrap_or_default(),
                    "100",
                )
            } else {
                (String::new(), "")
            };
            view! {
                {f.select(&format!("share_work_{i}"), &format!("Obra {}", i + 1), work, works.clone(), i == 0)}
                {f.optional(&format!("share_percent_{i}"), "Rateio em percentual", percent, 16)}
            }
        })
        .collect_view();
    let parties = d
        .parties
        .iter()
        .map(|(id, name)| (id.to_string(), name.clone()))
        .collect();
    form.section(
        f,
        "commit",
        "Propor compra ou despesa direta",
        "Para gasto fora de medição. O título só pode ser emitido depois da aprovação em Decisões.",
        "Enviar compra para decisão",
        view! {
            {scope(d)}
            {f.text("description", "Compra ou despesa", "", 300)}
            {f.select("party", "Fornecedor", "", parties, true)}
            {f.text("cost_centre", "Centro de custo", "", 120)}
            {f.date("on", "Data do compromisso", "", true)}
            {f.text("amount", "Valor", "", 32)}
            <fieldset class="record-form"><legend>"Rateio entre obras, somando 100%"</legend>{shares}</fieldset>
            {d.scope.contract.then(|| f.check("covered", "O valor deste contrato já inclui esta despesa"))}
            {f.select("document", "Documento de suporte, se houver", "", document_options(&d.files), false)}
            {f.text("reason", "Motivo", "", 500)}
        },
    )
}

fn authorize(form: &FormPage<'_>, d: &FinanceDetail) -> AnyView {
    if !d.scope.contract {
        return ().into_any();
    }
    let f = form.draft("authorize");
    form.section(
        f,
        "authorize",
        "Propor adiantamento, liberação de retenção ou crédito",
        "O adiantamento cria uma obrigação própria e só pode ser abatido depois da baixa. A retenção liberada gera nova obrigação uma única vez, sem aumentar a execução. O crédito reduz um título futuro.",
        "Enviar para decisão",
        view! {
            {scope(d)}
            {f.select("kind", "Autorização", "", vec![
                ("advance".into(), "Adiantamento".into()),
                ("retention_release".into(), format!("Liberação de retenção, até {}", money(d.retention_open))),
                ("credit".into(), "Crédito de compensação".into()),
            ], true)}
            {f.text("description", "Descrição", "", 300)}
            {f.date("on", "Data", "", true)}
            {f.text("amount", "Valor", "", 32)}
            {f.select("document", "Documento de suporte, se houver", "", document_options(&d.files), false)}
            {f.text("reason", "Condição atendida ou motivo", "", 500)}
        },
    )
}

fn settle(form: &FormPage<'_>, data: &FinancePage, d: &FinanceDetail, t: &TitleView) -> AnyView {
    let f = form.draft_of("settle", "titulo", t.id);
    // Primeiro envio confere o efeito. O segundo registra.
    let amount = f
        .get("checked_amount", "")
        .parse::<Money>()
        .ok()
        .and_then(|v| Some((v, sub(t.open, v).ok()?)));
    let effect = amount.map(|(v, left)| {
        view! {
            <div class="record-notice" role="status">
                <p>{format!("Confira o efeito: baixa de {}. O saldo em aberto passa de {} para {}. A retenção separada não muda.", money(v), money(t.open), money(left))}</p>
            </div>
            {hidden_value("confirmed", v)}
        }
    });
    let button = if effect.is_some() {
        "Confirmar baixa"
    } else {
        "Conferir efeito da baixa"
    };
    form.section(
        f,
        "settle",
        "Registrar baixa",
        "Registre dinheiro que já entrou ou saiu. Boleto emitido ou documento fiscal não é baixa.",
        button,
        view! {
            {scope(d)}{hidden_value("titulo", t.id)}{hidden_value("expected_open", t.open)}
            {effect}
            {f.select("account", "Conta", "", accounts(data), true)}
            {f.date("on", "Data efetiva", "", true)}
            {f.text("amount", "Valor", plain_money(t.open), 32)}
            {f.select("document", "Comprovante, se houver", "", document_options(&d.files), false)}
            {f.text("reason", "Observação da baixa", "", 500)}
        },
    )
}

fn entry_options(
    data: &FinancePage,
    wanted: impl Fn(&StatementEntryView) -> bool,
) -> Vec<(String, String)> {
    data.entries
        .iter()
        .filter(|e| wanted(e))
        .map(|e| {
            (
                e.id.to_string(),
                format!(
                    "{} · {} · {} · {}",
                    display_date(e.on),
                    account_name(data, e.account),
                    e.description,
                    money(e.amount)
                ),
            )
        })
        .collect()
}

fn movements(form: &FormPage<'_>, data: &FinancePage, d: &FinanceDetail, t: &TitleView) -> AnyView {
    let rows = t
        .settlements
        .iter()
        .map(|s| {
            let title = format!(
                "{} de {} em {} · {}",
                if s.reversal { "Estorno" } else { "Baixa" },
                money(s.amount),
                display_date(s.on),
                if s.reconciled { "conciliada" } else { "por conciliar" }
            );
            let incoming = (t.direction == Direction::Receivable) != s.reversal;
            let entries = entry_options(data, |e| {
                e.account == s.account
                    && e.amount.value().is_negative() != incoming
                    && money(e.amount).replace('-', "") == money(s.amount)
            });
            let r = form.draft_of("reconcile", "settlement", s.id);
            let reconcile = (d.may_record && !s.reconciled).then(|| form.section(
                r, "reconcile", "Conciliar", "Escolha a linha do extrato ou confirme a conferência manual com justificativa.", "Conciliar",
                view! {
                    {scope(d)}{hidden_value("titulo", t.id)}{hidden_value("settlement", s.id)}
                    {r.select("entry", "Linha do extrato, se importada", "", entries, false)}
                    {r.text("reason", "Como foi conferido", "", 500)}
                },
            ));
            let v = form.draft_of("reverse", "settlement", s.id);
            let reverse = (d.may_record && t.active && !s.reversal && !s.reversed).then(|| form.section(
                v, "reverse", "Estornar", "O registro original é preservado e o saldo correspondente reabre.", "Registrar estorno",
                view! {
                    {scope(d)}{hidden_value("titulo", t.id)}{hidden_value("settlement", s.id)}
                    {v.date("on", "Data efetiva do estorno", "", true)}{v.text("reason", "Motivo do estorno", "", 500)}
                },
            ));
            view! {<article class="record-summary"><h4>{title}</h4><p>{format!("{} · {}", account_name(data, s.account), s.reason)}</p>{s.reversed.then(|| view! {<p>"Estornada depois."</p>})}{reconcile}{reverse}</article>}
        })
        .collect_view();
    view! {<section><h3>"Baixas e estornos"</h3>{rows}</section>}.into_any()
}

fn title_actions(
    form: &FormPage<'_>,
    data: &FinancePage,
    d: &FinanceDetail,
    t: &TitleView,
) -> AnyView {
    let open = t.active && !is_zero(t.open);
    let entries = entry_options(data, |e| {
        e.amount.value().is_negative() == (t.direction == Direction::Payable)
    });
    let e = form.draft_of("settle_entry", "titulo", t.id);
    let from_entry = (open && !entries.is_empty()).then(|| form.section(
        e, "settle_entry", "Baixar e conciliar por uma linha do extrato",
        "A baixa usa a data e o valor do extrato. A mesma linha não pode ser usada duas vezes.", "Baixar e conciliar",
        view! {
            {scope(d)}{hidden_value("titulo", t.id)}{hidden_value("expected_open", t.open)}
            {e.select("entry", "Linha do extrato", "", entries, true)}{e.text("reason", "Observação", "", 500)}
        },
    ));
    let u = form.draft_of("due", "titulo", t.id);
    let due = open.then(|| form.section(
        u, "due", "Alterar vencimento", "Muda somente a previsão. Baixas já registradas conservam a data.", "Alterar vencimento",
        view! {
            {scope(d)}{hidden_value("titulo", t.id)}{hidden_value("expected_version", t.version)}
            {u.date("due_on", "Novo vencimento", "", true)}{u.text("reason", "Motivo", "", 500)}
        },
    ));
    let x = form.draft_of("document", "titulo", t.id);
    let parties = d
        .parties
        .iter()
        .map(|(id, name)| (id.to_string(), name.clone()))
        .collect();
    let others = d
        .titles
        .iter()
        .filter(|o| o.active && o.id != t.id)
        .enumerate()
        .map(|(i, o)| {
            view! {
                {hidden_value(&format!("title_{i}"), o.id)}
                {x.optional(&format!("title_amount_{i}"), &format!("Também em {}", o.description), "", 32)}
            }
        })
        .collect::<Vec<_>>();
    let fiscal = t.active.then(|| form.section(
        x, "document", "Vincular documento fiscal", "Registre um documento emitido fora do sistema. Isto não emite nota nem comprova pagamento.", "Registrar documento",
        view! {
            {scope(d)}{hidden_value("titulo", t.id)}{hidden_value("titles", others.len())}
            {x.select("nature", "Natureza", "", FiscalNature::ALL.map(|n| (n.key().to_owned(), n.label().to_owned())).to_vec(), true)}
            {x.select("issuer", "Emitente", "", parties, true)}
            {x.optional("series", "Série", "", 20)}{x.text("number", "Número", "", 60)}
            {x.date("issued_on", "Data de emissão", "", true)}
            {x.text("amount", "Valor neste título", plain_money(t.gross), 32)}
            {(!others.is_empty()).then(|| view! {<details><summary>"O documento cobre outros títulos"</summary>{others}</details>})}
            {x.optional("external_reference", "Chave ou referência externa", "", 300)}
            {x.select("document", "PDF do documento", "", document_options(&d.files), false)}
            {x.text("reason", "Motivo", "", 500)}
        },
    ));
    let c = form.draft_of("cancel", "titulo", t.id);
    let cancel = (t.active && is_zero(t.settled)).then(|| form.section(
        c, "cancel", "Cancelar título", "As origens, os créditos e as retenções voltam aos seus saldos. O título continua no histórico.", "Cancelar título",
        view! {
            {scope(d)}{hidden_value("titulo", t.id)}{hidden_value("expected_version", t.version)}{c.text("reason", "Motivo do cancelamento", "", 500)}
        },
    ));
    let no_account = open && data.accounts.is_empty();
    view! {
        {no_account.then(|| view! {<p>"Crie uma conta de controle em "<a href=PAGE>"Contas e extrato"</a>" para registrar a baixa."</p>})}
        {(open && !no_account).then(|| settle(form, data, d, t))}
        {from_entry}{fiscal}{due}{cancel}
    }
    .into_any()
}

fn titles(
    form: &FormPage<'_>,
    data: &FinancePage,
    d: &FinanceDetail,
    selected: Option<EntityId>,
) -> AnyView {
    let none = d.titles.is_empty();
    let rows = d
        .titles
        .iter()
        .map(|t| {
            let chosen = selected == Some(t.id);
            let state = if !t.active {
                "Cancelado"
            } else if t.overdue {
                "Vencido"
            } else if is_zero(t.open) {
                "Sem saldo aberto"
            } else {
                "Em aberto"
            };
            let head = format!("{} · {state}", t.description);
            let figures = facts(vec![
                ("Natureza", t.direction.label().into()),
                ("Parte", t.party.clone().unwrap_or_else(|| "Sem cadastro".into())),
                ("Vencimento", display_date(t.due_on)),
                ("Bruto", money(t.gross)),
                ("Líquido", money(t.net)),
                ("Baixado", money(t.settled)),
                ("Saldo aberto", money(t.open)),
            ]);
            let deductions = t
                .deductions
                .iter()
                .map(|x| {
                    vec![
                        format!("{} · {}", x.kind.label(), x.nature),
                        x.base.map_or_else(|| "Saldo do crédito".into(), money),
                        x.rate.map_or_else(|| "Valor informado".into(), |r| format!("{}%", number(r))),
                        money(x.amount),
                    ]
                })
                .collect();
            let origins = t.origins.iter().map(|o| vec![o.0.clone(), money(o.1)]).collect();
            let body = chosen.then(|| view! {
                {table("Origens do título", &["Origem", "Valor usado"], origins)}
                {table("Descontos do título", &["Desconto", "Base", "Taxa", "Valor"], deductions)}
                {movements(form, data, d, t)}
                {d.may_record.then(|| title_actions(form, data, d, t))}
            });
            view! {
                <article class="foundation-card" id=format!("titulo-{}", t.id)><h3>{head}</h3>{figures}
                    {(!chosen).then(|| view! {<a href=format!("{}#titulo-{}", link(Some(d.scope.id), Some(t.id)), t.id)>{format!("Abrir {}", t.description)}</a>})}
                    {body}
                </article>
            }
        })
        .collect_view();
    view! {
        <section><h2>"Títulos"</h2>{none.then(|| view! {<p class="foundation-card">"Nenhum título emitido."</p>})}{rows}</section>
    }
    .into_any()
}

fn documents(form: &FormPage<'_>, d: &FinanceDetail) -> AnyView {
    let none = d.documents.is_empty();
    let rows = d.documents.iter().map(|x| {
        let f = form.draft_of("annul_document", "document", x.id);
        let annul = (d.may_record && !x.annulled).then(|| form.section(
            f, "annul_document", "Anular registro", "Corrige somente este registro. O documento emitido fora do sistema segue suas próprias regras.", "Anular registro",
            view! {{scope(d)}{hidden_value("document", x.id)}{f.text("reason", "Motivo", "", 500)}},
        ));
        let title = format!("{} {} · {}", x.nature.label(), x.number, if x.annulled { "registro anulado" } else { "registrado" });
        view! {
            <article class="foundation-card"><h3>{title}</h3>
                {facts(vec![
                    ("Emitente", x.issuer.clone()),
                    ("Série", if x.series.is_empty() { "Sem série".into() } else { x.series.clone() }),
                    ("Emissão", display_date(x.issued_on)),
                    ("Valor", money(x.amount)),
                    ("Títulos", x.titles.join(", ")),
                    ("Referência externa", x.external_reference.clone().unwrap_or_else(|| "Não informada".into())),
                ])}
                {annul}
            </article>
        }
    }).collect_view();
    view! {<section><h2>"Documentos fiscais registrados"</h2>{none.then(|| view! {<p class="foundation-card">"Nenhum documento vinculado."</p>})}{rows}</section>}
        .into_any()
}

pub fn page(
    data: &FinancePage,
    title: Option<EntityId>,
    raw: &Fields,
    message: Option<&str>,
    key: &dyn Fn() -> String,
) -> String {
    let body = data.context.as_ref().map(|context| {
        let form = FormPage {
            context,
            csrf: &data.csrf,
            action: ACTION,
            raw,
            key,
        };
        let options = data
            .scopes
            .iter()
            .map(|s| {
                (
                    s.id.to_string(),
                    format!("{} · {}", if s.contract { "Contrato" } else { "Obra" }, s.name),
                )
            })
            .collect();
        let current = data
            .detail
            .as_ref()
            .map(|d| d.scope.id.to_string())
            .unwrap_or_default();
        let content = match &data.detail {
            Some(d) => view! {
                <p><a href=PAGE>"Voltar ao quadro da carteira"</a></p>
                <h2>{d.scope.name.clone()}</h2>
                {origins(d)}
                {d.may_record.then(|| view! {{issue(&form, d)}{commit(&form, data, d)}{authorize(&form, d)}})}
                {(!d.may_record).then(|| view! {<p class="foundation-card">"Você pode consultar. Para registrar, use uma conta com segundo fator e permissão de registrar pagamentos."</p>})}
                {titles(&form, data, d, title)}
                {documents(&form, d)}
            }
            .into_any(),
            None => view! {{board(&form, data)}{bank(&form, data)}}.into_any(),
        };
        view! {{picker(PAGE, "registro", "Contrato ou obra", &current, options)}{content}}
    });
    crate::record_form::document(
        "Financeiro",
        "Acompanhe o que há a faturar, os títulos, o dinheiro que circulou e o custo de cada obra.",
        &data.organization,
        data.context.as_ref(),
        raw,
        message,
        body,
    )
}
