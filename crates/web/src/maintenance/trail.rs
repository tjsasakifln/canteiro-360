//! #52 a #54. Pedido, ordem, execução e medição na mesma trilha.
use super::PHOTOS;
use crate::{
    projects::{display_date, display_instant},
    record_form::*,
};
use canteiro_contracts::maintenance::*;
use canteiro_domain::{EntityId, maintenance::*, measurement_review::EvidenceDocument};
use leptos::prelude::*;

pub const PAGE: &str = "/privado/manutencao";
pub const ACTION: &str = "/privado/manutencao/acao";

pub fn link(work: EntityId, request: Option<EntityId>) -> String {
    request.map_or_else(
        || format!("{PAGE}?ativo={work}"),
        |id| format!("{PAGE}?ativo={work}&pedido={id}"),
    )
}

fn has(d: &MaintenanceDetail, role: MaintenanceRole) -> bool {
    d.roles.contains(&role)
}
fn scope(d: &MaintenanceDetail) -> AnyView {
    let request = d
        .trail
        .as_ref()
        .map(|t| hidden_value("request", t.request.id));
    view! {{hidden_value("work", d.work)}{request}}.into_any()
}
fn photo_fields(f: Draft<'_>, d: &MaintenanceDetail, chosen: &[EvidenceDocument]) -> AnyView {
    let options = document_options(&d.evidence);
    let fields = (0..PHOTOS)
        .map(|i| {
            let current = chosen
                .get(i)
                .map(|p| format!("{}:{}", p.id, p.version))
                .unwrap_or_default();
            f.select(
                &format!("photo_{i}"),
                &format!("Foto {}", i + 1),
                current,
                options.clone(),
                false,
            )
        })
        .collect_view();
    view! {
        <fieldset class="record-form"><legend>"Fotos"</legend>
            <p>"Envie a imagem em "<a href="/documentos">"Documentos"</a>", na categoria Evidência deste ativo, e selecione aqui."</p>
            {fields}
        </fieldset>
    }
    .into_any()
}

fn request_form(
    form: &FormPage<'_>,
    d: &MaintenanceDetail,
    current: Option<&RequestView>,
) -> AnyView {
    let id = current.map(|r| r.id.to_string()).unwrap_or_default();
    let f = form.draft_of("save_request", "request", &id);
    let kinds = RequestKind::ALL
        .iter()
        .map(|k| (k.key().to_owned(), k.label().to_owned()))
        .collect();
    let priorities = Priority::ALL
        .iter()
        .map(|k| (k.key().to_owned(), k.label().to_owned()))
        .collect();
    let text = current.map(|r| r.description.clone()).unwrap_or_default();
    form.section(
        f,
        "save_request",
        if current.is_some() { "Editar rascunho" } else { "Novo pedido" },
        "O rascunho é só seu até o encaminhamento. Correção e emergência exigem foto para encaminhar.",
        "Salvar rascunho",
        view! {
            {hidden_value("work", d.work)}{hidden_value("request", id)}
            {hidden_value("expected_version", current.map_or(0, |r| r.version))}
            {f.select("kind", "Tipo", current.map(|r| r.kind.key()).unwrap_or_default(), kinds, true)}
            {f.select("priority", "Prioridade", current.map_or("normal", |r| r.priority.key()), priorities, true)}
            {f.date("observed_on", "Quando foi observado", current.map(|r| r.observed_on.to_string()).unwrap_or_default(), true)}
            {crate::projects::area("O que precisa ser resolvido", "description", f.get("description", text), true, 2000).into_any()}
            {photo_fields(f, d, current.map_or(&[], |r| &r.photos))}
            {hidden_value("reason", "Rascunho preparado pelo solicitante")}
        },
    )
}

fn step(
    form: &FormPage<'_>,
    d: &MaintenanceDetail,
    act: &str,
    field: &str,
    target: (EntityId, i64),
    to: &str,
    texts: (&str, &str, &str, &str),
) -> AnyView {
    let (title, help, button, label) = texts;
    let draft = form.draft_of(act, "to", to);
    let f = if draft.get(field, "") == target.0.to_string() {
        draft
    } else {
        form.draft("")
    };
    let id = (field != "request").then(|| hidden_value(field, target.0));
    form.section(
        f,
        act,
        title,
        help,
        button,
        view! {
            {scope(d)}{id}{hidden_value("expected_version", target.1)}{hidden_value("to", to)}
            {f.text("reason", label, "", 500)}
        },
    )
}

fn request_acts(form: &FormPage<'_>, d: &MaintenanceDetail, r: &RequestView) -> AnyView {
    let target = (r.id, r.version);
    let mut acts = Vec::new();
    if r.state == RequestState::Draft && has(d, MaintenanceRole::Requester) {
        acts.push(request_form(form, d, Some(r)));
        acts.push(step(
            form,
            d,
            "move_request",
            "request",
            target,
            "forwarded",
            (
                "Encaminhar pedido",
                "Depois do envio o conteúdo não muda e o pedido não pode ser apagado.",
                "Encaminhar",
                "Observação para a coordenação",
            ),
        ));
        acts.push(step(
            form,
            d,
            "move_request",
            "request",
            target,
            "discarded",
            (
                "Descartar rascunho",
                "O rascunho sai da lista. Só vale antes do encaminhamento.",
                "Descartar",
                "Motivo",
            ),
        ));
    }
    if has(d, MaintenanceRole::Coordinator) {
        if r.state == RequestState::Forwarded {
            acts.push(step(form, d, "move_request", "request", target, "approved", (
                "Aprovar a demanda", "Autoriza a fiscalização a elaborar a ordem. Não autoriza execução e não reserva saldo.", "Aprovar demanda", "Parecer")));
        }
        if matches!(r.state, RequestState::Forwarded | RequestState::Approved)
            && r.order_state.is_none_or(|s| s == OrderState::Cancelled)
        {
            acts.push(step(
                form,
                d,
                "move_request",
                "request",
                target,
                "cancelled",
                (
                    "Cancelar o pedido",
                    "O pedido, as fotos e o motivo permanecem no histórico.",
                    "Cancelar pedido",
                    "Motivo do cancelamento",
                ),
            ));
        }
    }
    acts.into_iter().collect_view().into_any()
}

fn order_form(
    form: &FormPage<'_>,
    d: &MaintenanceDetail,
    r: &RequestView,
    order: Option<&OrderView>,
) -> AnyView {
    let f = form.draft("save_order");
    let lines = order
        .map(|o| {
            o.items
                .iter()
                .map(|i| format!("{};{}", i.code, number(i.quantity)))
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default();
    let lots = d
        .lots
        .iter()
        .filter(|l| order.is_none_or(|o| o.lot == l.lot))
        .map(|l| {
            (
                l.lot.to_string(),
                format!("{} · disponível {}", l.label, money(l.available)),
            )
        })
        .collect();
    form.section(
        f,
        "save_order",
        if order.is_some() { "Revisar ordem" } else { "Elaborar ordem" },
        "Liste cada serviço da base do lote. Salvar não reserva saldo. O valor é reservado quando você envia a ordem para análise.",
        "Salvar ordem",
        view! {
            {hidden_value("work", d.work)}{hidden_value("request", r.id)}
            {hidden_value("order", order.map(|o| o.id.to_string()).unwrap_or_default())}
            {hidden_value("expected_version", order.map_or(0, |o| o.version))}
            {f.select("lot", "Acordo e lote", order.map(|o| o.lot.to_string()).unwrap_or_default(), lots, true)}
            <p><a href=super::agreements::PAGE>"Consultar códigos e preços dos lotes"</a></p>
            {crate::projects::area("Serviços, um por linha: código;quantidade", "items", f.get("items", lines), true, 60_000).into_any()}
            {f.date("due_on", "Prazo de conclusão", order.map(|o| o.due_on.to_string()).unwrap_or_default(), true)}
            {f.text("reason", "Fundamento técnico", "", 500)}
        },
    )
}

fn items(caption: &str, rows: &[OrderItemView]) -> AnyView {
    table(
        caption,
        &[
            "Código",
            "Serviço",
            "Unidade",
            "Preço",
            "Quantidade",
            "Valor",
            "Informado",
            "Confirmado",
        ],
        rows.iter()
            .map(|i| {
                vec![
                    i.code.clone(),
                    i.description.clone(),
                    i.unit.clone(),
                    number(i.unit_price),
                    number(i.quantity),
                    money(i.amount),
                    number(i.informed),
                    number(i.executed),
                ]
            })
            .collect(),
    )
}

fn order_acts(
    form: &FormPage<'_>,
    d: &MaintenanceDetail,
    r: &RequestView,
    o: &OrderView,
) -> AnyView {
    let target = (o.id, o.version);
    let mut acts = Vec::new();
    let inspector = has(d, MaintenanceRole::Inspector);
    if inspector
        && matches!(
            o.state,
            OrderState::Preparing | OrderState::Returned | OrderState::Issued
        )
    {
        acts.push(order_form(form, d, r, Some(o)));
    }
    if inspector && o.state == OrderState::Preparing {
        acts.push(step(
            form,
            d,
            "move_order",
            "order",
            target,
            "submitted",
            (
                "Enviar ordem para análise",
                "O envio reserva o valor no lote até a decisão.",
                "Enviar para análise",
                "Observação para a coordenação",
            ),
        ));
    }
    if inspector && o.state == OrderState::Issued && !o.consumed.value().is_zero() {
        acts.push(step(
            form,
            d,
            "move_order",
            "order",
            target,
            "concluded",
            (
                "Concluir ordem",
                "O saldo não executado volta ao lote. Concluir não registra pagamento.",
                "Concluir ordem",
                "Parecer da fiscalização",
            ),
        ));
    }
    if has(d, MaintenanceRole::Coordinator) {
        if o.state == OrderState::Submitted {
            let lot = d.lots.iter().find(|l| l.lot == o.lot);
            let help = format!(
                "Total de {}. Saldo do lote depois da autorização: {}. A autorização será comunicada à executora {}.",
                money(o.total),
                lot.map_or_else(|| "consulte o acordo".into(), |l| money(l.available)),
                o.supplier_name
            );
            if o.author == d.me {
                acts.push(view! {<p class="foundation-card">"Você elaborou esta ordem. A autorização cabe a outra pessoa da coordenação."</p>}.into_any());
            } else {
                acts.push(step(
                    form,
                    d,
                    "move_order",
                    "order",
                    target,
                    "issued",
                    ("Autorizar execução", &help, "Autorizar ordem", "Parecer"),
                ));
            }
            acts.push(step(
                form,
                d,
                "move_order",
                "order",
                target,
                "returned",
                (
                    "Devolver para adequação",
                    "A fiscalização revisa a ordem e envia de novo.",
                    "Devolver ordem",
                    "O que precisa mudar",
                ),
            ));
        }
        if !matches!(o.state, OrderState::Cancelled | OrderState::Concluded) {
            acts.push(step(
                form,
                d,
                "move_order",
                "order",
                target,
                "cancelled",
                (
                    "Cancelar ordem",
                    "Só o valor não executado volta ao lote. O que foi confirmado permanece.",
                    "Cancelar ordem",
                    "Motivo do cancelamento",
                ),
            ));
        }
    }
    let executes = inspector || has(d, MaintenanceRole::Executor);
    if executes
        && !o.authorized.is_empty()
        && !matches!(o.state, OrderState::Cancelled | OrderState::Concluded)
    {
        let f = form.draft("report");
        acts.push(form.section(
            f, "report", "Informar execução",
            "Informe só o que foi feito. A quantidade fica em conferência até a confirmação da fiscalização.",
            "Informar execução",
            view! {
                {scope(d)}{hidden_value("order", o.id)}
                {f.date("performed_on", "Data da execução", "", true)}
                {f.area("items", "Serviços executados, um por linha: código;quantidade", true, 60_000)}
                {photo_fields(f, d, &[])}
                {f.text("reason", "Descrição do serviço executado", "", 500)}
            },
        ));
    }
    acts.into_iter().collect_view().into_any()
}

fn reports(form: &FormPage<'_>, d: &MaintenanceDetail, rows: &[ReportView]) -> AnyView {
    let inspector = has(d, MaintenanceRole::Inspector);
    rows.iter()
        .map(|r| {
            let lines = r
                .items
                .iter()
                .map(|i| format!("{}: {}", i.code, number(i.quantity)))
                .collect::<Vec<_>>()
                .join("; ");
            let decide = (inspector && matches!(r.outcome, ReportOutcome::Pending | ReportOutcome::Divergent)).then(|| {
                let f = form.draft_of("decide", "report", r.id);
                let options = [ReportOutcome::Confirmed, ReportOutcome::Divergent, ReportOutcome::Refused]
                    .into_iter()
                    .map(|o| (o.key().to_owned(), match o {
                        ReportOutcome::Confirmed => "Confirmar a execução".to_owned(),
                        ReportOutcome::Divergent => "Apontar divergência e manter a reserva".to_owned(),
                        _ => "Recusar esta execução".to_owned(),
                    }))
                    .collect();
                form.section(f, "decide", "Conferir execução",
                    "Confirmar passa o valor da reserva para o executado, uma única vez. A divergência mantém o saldo protegido.",
                    "Registrar conferência",
                    view! {
                        {scope(d)}{hidden_value("report", r.id)}{hidden_value("expected_version", r.version)}
                        {f.select("outcome", "Resultado", "", options, true)}
                        {f.text("reason", "Fundamento", "", 500)}
                    })
            });
            view! {
                <article class="foundation-card">
                    <h4>{format!("Execução de {} · {}", display_date(r.performed_on), r.outcome.label())}</h4>
                    <p>{lines}</p><p>{format!("{} · informado por {}", r.reason, r.author)}</p>
                    {(!r.amount.value().is_zero()).then(|| view! {<p>{format!("Valor confirmado: {}", money(r.amount))}</p>})}
                    {r.decision.clone().map(|text| view! {<p>{format!("Conferência: {text}")}</p>})}
                    <p>{format!("{} evidência(s) anexada(s).", r.evidence.len())}</p>
                    <p>{r.measurement.map_or_else(|| "Ainda fora de medição.".to_owned(), |n| format!("Incluída na medição de manutenção {n}."))}</p>
                    {decide}
                </article>
            }
        })
        .collect_view()
        .into_any()
}

fn steps(caption: &str, rows: &[StepView], label: fn(&str) -> String) -> AnyView {
    table(
        caption,
        &["Situação", "Registro", "Quem", "Motivo ou parecer"],
        rows.iter()
            .map(|s| {
                vec![
                    label(&s.state),
                    display_instant(&s.recorded_at),
                    s.author.clone(),
                    s.reason.clone(),
                ]
            })
            .collect(),
    )
}

fn trail_view(form: &FormPage<'_>, d: &MaintenanceDetail, t: &RequestTrail) -> AnyView {
    let r = &t.request;
    let elaborates = has(d, MaintenanceRole::Inspector)
        && r.state == RequestState::Approved
        && r.order_state.is_none_or(|s| s == OrderState::Cancelled);
    let mut orders = Vec::new();
    for (i, o) in t.orders.iter().enumerate() {
        let current = i == 0;
        let revision = (o.items.len() != o.authorized.len()
            || o.items
                .iter()
                .zip(&o.authorized)
                .any(|(a, b)| (&a.code, a.quantity) != (&b.code, b.quantity)))
            && !o.authorized.is_empty();
        orders.push(view! {
            <section class="foundation-card"><h3>{format!("Ordem: {}", o.state.label())}</h3>
                <p>{format!("{} · {}", o.lot_name, o.supplier_name)}</p>
                {facts(vec![
                    ("Total da ordem", money(o.total)),
                    ("Reservado", money(o.reserved)),
                    ("Executado e confirmado", money(o.consumed)),
                    ("Prazo", display_date(o.due_on)),
                ])}
                {items("Serviços da ordem", &o.items)}
                {revision.then(|| view! {<p>"A execução segue a versão autorizada até a decisão sobre a revisão."</p>{items("Versão autorizada", &o.authorized)}})}
            </section>
            {current.then(|| order_acts(form, d, r, o))}
        });
    }
    view! {
        <section class="foundation-card"><h2>{format!("Pedido {} · {}", r.sequence, r.state.label())}</h2>
            <p>{r.description.clone()}</p>
            {facts(vec![
                ("Tipo", r.kind.label().into()),
                ("Prioridade", r.priority.label().into()),
                ("Observado em", display_date(r.observed_on)),
                ("Fotos", r.photos.len().to_string()),
            ])}
        </section>
        {request_acts(form, d, r)}
        {elaborates.then(|| order_form(form, d, r, None))}
        {orders}
        {(!t.reports.is_empty()).then(|| view! {<section><h3>"Execução e conferência"</h3>{reports(form, d, &t.reports)}</section>})}
        <details class="foundation-card"><summary>"Histórico do pedido e da ordem"</summary>
            {steps("Pedido", &t.steps, |s| RequestState::parse(s).map_or_else(String::new, |v| v.label().into()))}
            {steps("Ordem", &t.order_steps, |s| OrderState::parse(s).map_or_else(String::new, |v| v.label().into()))}
        </details>
    }
    .into_any()
}

fn measurements(form: &FormPage<'_>, d: &MaintenanceDetail) -> Option<AnyView> {
    if d.measurements.is_empty() && d.measurable.is_empty() {
        return None;
    }
    let new = (!d.measurable.is_empty()).then(|| {
        let f = form.draft("measure");
        let rows = d
            .measurable
            .iter()
            .map(|r| f.check(&format!("report_{}", r.id), &format!("{} · {} · {}", display_date(r.performed_on), r.reason, money(r.amount))))
            .collect_view();
        form.section(
            f, "measure", "Medir execuções confirmadas",
            "Escolha execuções do mesmo lote. Cada uma entra em uma só medição e o limite do lote não muda.",
            "Criar medição",
            view! {{hidden_value("work", d.work)}{rows}{f.text("reason", "Período ou observação", "", 500)}},
        )
    });
    let rows = d
        .measurements
        .iter()
        .map(|m| {
            let target = (m.id, m.version);
            let mut acts = Vec::new();
            if d.represents.contains(&m.supplier) && m.state == MeasurementState::Conference {
                acts.push(step(form, d, "move_measurement", "measurement", target, "validated", (
                    "Validar medição", "Confirma que quantidades e valor correspondem ao serviço feito.", "Validar medição", "Observação")));
                acts.push(step(form, d, "move_measurement", "measurement", target, "divergent", (
                    "Apontar divergência", "A medição continua em conferência, com o motivo registrado.", "Registrar divergência", "Motivo da divergência")));
            }
            if has(d, MaintenanceRole::Inspector) {
                if m.state == MeasurementState::Divergent {
                    acts.push(step(form, d, "move_measurement", "measurement", target, "conference", (
                        "Responder divergência", "Devolve a mesma medição para validação da executora. Para mudar execuções, cancele e meça outra vez.", "Responder", "Resposta")));
                }
                if matches!(m.state, MeasurementState::Conference | MeasurementState::Divergent | MeasurementState::Validated) {
                    acts.push(step(form, d, "move_measurement", "measurement", target, "cancelled", (
                        "Cancelar medição", "As execuções voltam a ficar disponíveis para medir. O consumo não muda.", "Cancelar medição", "Motivo")));
                }
            }
            if d.may_bill && m.state == MeasurementState::Validated {
                let f = form.draft_of("bill", "measurement", m.id);
                acts.push(form.section(
                    f, "bill", "Enviar ao financeiro",
                    "Cria um pedido de autorização de pagamento. Título, documento fiscal e baixa seguem o fluxo financeiro.",
                    "Enviar para autorização",
                    view! {
                        {scope(d)}{hidden_value("measurement", m.id)}{hidden_value("expected_version", m.version)}
                        {f.text("cost_centre", "Centro de custo", "", 120)}{f.text("reason", "Conferência realizada", "", 500)}
                    },
                ));
            }
            if d.may_bill && m.returnable {
                acts.push(step(form, d, "return_billing", "measurement", target, "validated", (
                    "Recuperar cobrança recusada", "A medição volta a ficar validada para novo envio ou cancelamento.", "Recuperar medição", "Motivo")));
            }
            view! {
                <article class="foundation-card"><h3>{format!("Medição {} · {}", m.sequence, m.state.label())}</h3>
                    <p>{format!("{} · {} · {} execução(ões)", m.lot_name, money(m.amount), m.reports)}</p><p>{m.reason.clone()}</p>
                    {acts}
                </article>
            }
        })
        .collect_view();
    Some(view! {<section><h2>"Medições de manutenção"</h2>{new}{rows}</section>}.into_any())
}

fn links(form: &FormPage<'_>, d: &MaintenanceDetail) -> Option<AnyView> {
    if d.links.is_empty() && !d.may_manage {
        return None;
    }
    let rows = d
        .links
        .iter()
        .map(|l| {
            vec![
                l.email.clone(),
                l.supplier_name.as_ref().map_or_else(
                    || l.role.label().to_owned(),
                    |s| format!("{} · {s}", l.role.label()),
                ),
                display_date(l.starts_on),
                l.ends_on.map_or_else(|| "Sem término".into(), display_date),
                l.approval_limit
                    .map_or_else(|| "Não se aplica".into(), money),
                if l.active {
                    "Vigente".into()
                } else {
                    "Fora do período".into()
                },
            ]
        })
        .collect();
    let acts = d.may_manage.then(|| {
        let f = form.draft("link");
        let people = d.members.iter().map(|(id, e)| (id.to_string(), e.clone())).collect();
        let suppliers = d.suppliers.iter().map(|(id, name)| (id.to_string(), name.clone())).collect();
        let roles = MaintenanceRole::ALL.iter().map(|r| (r.key().to_owned(), r.label().to_owned())).collect();
        let ends = d
            .links
            .iter()
            .filter(|l| l.active)
            .map(|l| {
                let f = form.draft_of("end_link", "link", l.id);
                form.section(f, "end_link", &format!("Encerrar vínculo de {} · {}", l.email, l.role.label()),
                    "A pessoa perde este papel no ativo. O histórico permanece.", "Encerrar vínculo",
                    view! {{hidden_value("work", d.work)}{hidden_value("link", l.id)}{f.date("on", "Data", "", true)}{f.text("reason", "Motivo", "", 500)}})
            })
            .collect_view();
        view! {
            {form.section(f, "link", "Vincular pessoa ao ativo",
                "A pessoa já precisa ter consulta a esta obra. O papel vale só neste ativo e no período informado.", "Vincular pessoa",
                view! {
                    {hidden_value("work", d.work)}{f.select("user", "Pessoa", "", people, true)}{f.select("role", "Papel", "", roles, true)}
                    {f.date("starts_on", "Início", d.today, true)}{f.date("ends_on", "Fim, se houver", "", false)}
                    {f.select("supplier", "Fornecedora, obrigatória para a executora", "", suppliers, false)}
                    {f.optional("approval_limit", "Alçada da coordenação por ordem (R$)", "", 30)}{f.text("reason", "Fundamento", "", 500)}
                })}
            {ends}
        }
    });
    Some(
        view! {
            <section><h2>"Pessoas deste ativo"</h2>
                {table("Vínculos", &["Pessoa", "Papel", "Início", "Fim", "Alçada", "Situação"], rows)}
                {d.links.is_empty().then(|| view! {<p>"Ninguém vinculado ainda."</p>})}
                {acts}
            </section>
        }
        .into_any(),
    )
}

fn list(d: &MaintenanceDetail) -> AnyView {
    if d.requests.is_empty() {
        return view! {<p>"Nenhum pedido neste ativo."</p>}.into_any();
    }
    let rows = d
        .requests
        .iter()
        .map(|r| {
            let state = r
                .order_state
                .map_or_else(|| r.state.label(), OrderState::label);
            view! {
                <li><a href=link(d.work, Some(r.id))>{format!("Pedido {}", r.sequence)}</a>
                    {format!(" · {} · prioridade {} · {} · {}", r.kind.label(), r.priority.label().to_lowercase(), display_date(r.observed_on), state)}
                </li>
            }
        })
        .collect_view();
    view! {<ul>{rows}</ul>}.into_any()
}

pub fn page(
    data: &MaintenancePage,
    raw: &Fields,
    message: Option<&str>,
    key: &dyn Fn() -> String,
) -> String {
    let body = data.context.as_ref().map(|context| {
        let form = FormPage { context, csrf: &data.csrf, action: ACTION, raw, key };
        let options = data.works.iter().map(|(id, label)| (id.to_string(), label.clone())).collect();
        let current = data.detail.as_ref().map(|d| d.work.to_string()).unwrap_or_default();
        let detail = data.detail.as_ref().map(|d| {
            let roles = if d.roles.is_empty() {
                "Você administra os vínculos deste ativo, sem papel na trilha dos pedidos.".to_owned()
            } else {
                format!("Seu papel aqui: {}.", d.roles.iter().map(|r| r.label()).collect::<Vec<_>>().join(", "))
            };
            view! {
                <h2>{d.label.clone()}</h2><p>{roles}</p>
                {d.totals.map(|t| view! {
                    <section class="foundation-card"><h2>"Totais do ativo"</h2>
                        {facts(vec![("Autorizado em ordens", money(t.authorized)), ("Executado e confirmado", money(t.executed)), ("Medido", money(t.measured)), ("Enviado ao financeiro", money(t.billed))])}
                        <p>"São etapas do mesmo serviço. Não some uma coluna com a outra."</p>
                    </section>
                })}
                {match &d.trail {
                    Some(t) => view! {<p><a href=link(d.work, None)>"Voltar aos pedidos deste ativo"</a></p>{trail_view(&form, d, t)}}.into_any(),
                    None => view! {
                        <section><h2>"Pedidos"</h2>{list(d)}</section>
                        {has(d, MaintenanceRole::Requester).then(|| request_form(&form, d, None))}
                        {measurements(&form, d)}
                        {links(&form, d)}
                    }.into_any(),
                }}
            }
        });
        view! {<p><a href=super::agreements::PAGE>"Abrir acordos e lotes"</a></p>{picker(PAGE, "ativo", "Ativo", &current, options)}{detail}}
    });
    crate::record_form::document(
        "Manutenção",
        "Acompanhe cada pedido da necessidade até a medição.",
        &data.organization,
        data.context.as_ref(),
        raw,
        message,
        body,
    )
}
