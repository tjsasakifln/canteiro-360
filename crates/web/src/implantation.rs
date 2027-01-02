//! #60. Implantação assistida em etapas: carregar, conferir, aprovar
//! diferenças, aceitar e, antes do uso, reverter. Formulários nativos.
use crate::{
    projects::{display_date, display_instant},
    record_form::*,
};
use canteiro_contracts::{implantation::*, reliability::ReliabilityScope};
use canteiro_domain::{
    EntityId,
    implantation::{BatchAction, BatchState, COLUMNS, FORMAT, RowData},
};
use leptos::prelude::*;

pub const PAGE: &str = "/privado/implantacao";
pub const ACTION: &str = "/privado/implantacao/acao";
pub const UPLOAD: &str = "/privado/implantacao/arquivo";
pub const EXPORT: &str = "/privado/implantacao/controle.csv";

pub fn link(scope: ImplantationScope, batch: Option<EntityId>) -> String {
    let mut out = format!("{PAGE}?contrato={}&obra={}", scope.contract, scope.work);
    if let Some(b) = batch {
        out.push_str(&format!("&lote={b}"));
    }
    out
}

fn scope_key(s: ImplantationScope) -> String {
    format!("{}:{}", s.contract, s.work)
}

/// Passos do assistente, com o atual marcado para leitores de tela.
fn steps(current: usize) -> AnyView {
    let names = [
        "Carregar o arquivo",
        "Conferir com o contrato",
        "Aprovar diferenças",
        "Aceitar a implantação",
    ];
    let items = names
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let state = match i.cmp(&current) {
                std::cmp::Ordering::Less => "concluída",
                std::cmp::Ordering::Equal => "atual",
                std::cmp::Ordering::Greater => "a seguir",
            };
            let aria = (i == current).then_some("step");
            view! {<li aria-current=aria>{format!("{name} ({state})")}</li>}
        })
        .collect_view();
    view! {<nav class="foundation-card" aria-label="Etapas da implantação"><ol class="implantation-steps">{items}</ol></nav>}
        .into_any()
}

fn current_step(d: &ImplantationDetail) -> usize {
    match d.batch.as_ref().map(|b| b.state) {
        None | Some(BatchState::Discarded | BatchState::Reverted) => 0,
        Some(BatchState::Loaded) => 1,
        Some(BatchState::Simulated) => {
            let pending = d.batch.as_ref().is_some_and(|b| {
                b.lines.iter().any(|l| {
                    l.difference.is_some_and(|m| !m.value().is_zero()) && l.approved_by.is_none()
                })
            });
            if pending { 2 } else { 3 }
        }
        Some(BatchState::Accepted) => 4,
    }
}

fn format_help() -> AnyView {
    let sample = format!(
        "formato;{FORMAT}\n{}\norigem;Sistema anterior;;2026-12-31;;;;;;Nome de quem preparou;\nsaldo;CODIGO-DO-SERVICO;;;12,5;;1250,00;35,10;;;\nmedicao;1;2026-11-01;2026-11-30;;;1250,00;;;;\ntitulo;NF-10;;2026-12-20;;;1250,00;;liquidado;;\ndocumento;Contrato assinado;;;;;;;;;<sha256 do arquivo>",
        COLUMNS.join(";")
    );
    view! {
        <details class="foundation-card">
            <summary>"Formato do arquivo"</summary>
            <p>"Texto com ponto e vírgula, decimais com vírgula e datas no formato AAAA-MM-DD. A primeira linha identifica o formato e a segunda traz as colunas. Cada linha seguinte tem um tipo: origem, saldo, medicao, indice, titulo ou documento."</p>
            <p>"Na linha de saldo, informe a quantidade acumulada para serviço por preço unitário ou o percentual acumulado para etapa global, e o valor acumulado informado no sistema anterior. Esse valor é preservado, mesmo quando a regra de arredondamento de lá for diferente."</p>
            <pre class="implantation-sample">{sample}</pre>
        </details>
    }
    .into_any()
}

fn services(d: &ImplantationDetail) -> AnyView {
    table(
        "Serviços do contrato para usar na coluna referência",
        &[
            "Código",
            "Serviço",
            "Medição",
            "Contratado",
            "Valor contratado",
        ],
        d.services
            .iter()
            .map(|s| {
                vec![
                    s.id.clone(),
                    s.label.clone(),
                    s.mode.clone(),
                    if s.contracted.is_empty() {
                        String::new()
                    } else {
                        format!("{} {}", number(&s.contracted), s.unit)
                    },
                    money(s.limit),
                ]
            })
            .collect(),
    )
}

fn load(form: &FormPage<'_>, d: &ImplantationDetail) -> AnyView {
    if let Some(reason) = &d.load_blocked {
        return view! {<p class="foundation-card">{reason.clone()}</p>}.into_any();
    }
    let f = form.draft("load");
    let scope = d.scope;
    let upload_key = (form.key)();
    view! {
        <section class="foundation-card"><h2>"1. Carregar o arquivo"</h2>
            <p>"A carga não altera a obra. Os saldos só passam a valer depois da conferência, da aprovação das diferenças e do aceite. Enquanto o lote estiver aberto, a obra não recebe medição, pedido ou aditivo."</p>
            {format_help()}
            <form method="post" action=UPLOAD enctype="multipart/form-data" class="record-form" aria-label="Enviar arquivo de implantação">
                {hidden_value("organization_id", &form.context.organization_id)}
                {hidden_value("context_version", form.context.context_version)}
                {hidden_value("csrf", form.csrf)}
                {hidden_value("operation_key", upload_key)}
                {hidden_value("contract", scope.contract)}
                {hidden_value("work", scope.work)}
                <label class="record-field"><span>"Motivo da implantação"</span>
                    <input type="text" name="reason" required maxlength="500" value=f.get("reason", "")/></label>
                <label class="record-field"><span>"Arquivo de texto no formato acima"</span>
                    <input type="file" name="arquivo" required accept=".csv,.txt,text/csv,text/plain"/></label>
                <button class="primary-button" type="submit">"Enviar arquivo"</button>
            </form>
            {form.form("load", "Colar conteúdo de implantação", "Carregar conteúdo colado", view! {
                {hidden_value("contract", scope.contract)}{hidden_value("work", scope.work)}
                {hidden_value("expected_version", 0)}
                {f.text("reason", "Motivo da implantação", "", 500)}
                {f.area("content", "Conteúdo do arquivo", true, 1_048_576)}
            })}
        </section>
    }
    .into_any()
}

fn data_text(data: &Option<RowData>) -> String {
    match data {
        Some(RowData::Origin {
            system,
            responsible,
            cutoff,
        }) => {
            format!(
                "{system} · responsável {responsible} · corte em {}",
                display_date(*cutoff)
            )
        }
        Some(RowData::Balance {
            quantity,
            percent,
            informed,
            adjustment,
            ..
        }) => {
            let position = quantity
                .map(|q| format!("quantidade {}", number(q)))
                .or(percent.map(|p| format!("percentual {}%", number(p))))
                .unwrap_or_default();
            let extra = adjustment
                .map(|a| format!(" · reajuste {}", money(a)))
                .unwrap_or_default();
            format!(
                "{position} · {} informado no sistema anterior{extra}",
                money(*informed)
            )
        }
        Some(RowData::Measurement {
            starts_on,
            ends_on,
            informed,
            ..
        }) => format!(
            "{} a {} · {} informado no sistema anterior",
            display_date(*starts_on),
            display_date(*ends_on),
            money(*informed)
        ),
        Some(RowData::Index {
            name,
            competence,
            value,
        }) => format!("{name} {competence} · {}", number(value)),
        Some(RowData::Title {
            due_on,
            amount,
            situation,
            ..
        }) => format!(
            "{} · vence em {} · {} (histórico)",
            money(*amount),
            display_date(*due_on),
            situation.label()
        ),
        Some(RowData::Document { name, .. }) => name.clone(),
        None => String::new(),
    }
}

fn lines(b: &ImplantationBatchView) -> AnyView {
    let rows = b
        .lines
        .iter()
        .map(|l| {
            let status = match (&l.error, &l.error_field) {
                (Some(e), Some(field)) => format!("Recusada na coluna {field}: {e}"),
                (Some(e), None) => format!("Recusada: {e}"),
                _ if l.difference.is_some_and(|m| !m.value().is_zero()) => match &l.approved_by {
                    Some(who) => format!("Diferença aprovada por {who}"),
                    None => "Diferença aguardando aprovação".into(),
                },
                _ => "Correta".into(),
            };
            vec![
                l.line.to_string(),
                l.kind.map(|k| k.label().to_owned()).unwrap_or_default(),
                l.reference.clone(),
                data_text(&l.data),
                l.calculated.map(money).unwrap_or_default(),
                l.difference.map(money).unwrap_or_default(),
                status,
                l.note.clone().unwrap_or_default(),
            ]
        })
        .collect();
    table(
        "Linhas do arquivo",
        &[
            "Linha",
            "Tipo",
            "Referência",
            "Informado no sistema anterior",
            "Cálculo atual",
            "Diferença",
            "Situação",
            "Observação",
        ],
        rows,
    )
}

fn totals(b: &ImplantationBatchView) -> AnyView {
    let Some(t) = &b.totals else {
        return view! {<p>"Os totais de controle aparecem depois da conferência."</p>}.into_any();
    };
    facts(vec![
        ("Linhas", t.lines.to_string()),
        (
            "Saldos informados",
            format!(
                "{} em {} serviço(s)",
                money(t.balances_informed),
                t.balances
            ),
        ),
        ("Saldos pelo cálculo atual", money(t.balances_calculated)),
        ("Diferença total", money(t.balances_difference)),
        ("Reajuste informado", money(t.adjustment_informed)),
        (
            "Medições históricas",
            format!(
                "{} somando {}",
                t.measurements,
                money(t.measurements_informed)
            ),
        ),
        ("Índices", t.indices.to_string()),
        ("Títulos liquidados (histórico)", money(t.titles_settled)),
        (
            "Títulos em aberto (histórico, sem cobrança)",
            money(t.titles_open),
        ),
        (
            "Documentos",
            format!("{} de {} localizados", t.documents_located, t.documents),
        ),
        ("Linhas recusadas", t.rejections.to_string()),
        ("Diferenças", t.divergences.to_string()),
    ])
}

fn act_form(
    form: &FormPage<'_>,
    d: &ImplantationDetail,
    b: &ImplantationBatchView,
    action: BatchAction,
) -> AnyView {
    let key = action.key();
    let f = form.draft(key);
    let (title, help, button) = match action {
        BatchAction::Simulate => (
            "2. Conferir com o contrato",
            "Compara cada linha com a base vigente do contrato e registra as recusas e as diferenças. Nada passa a valer nesta etapa.",
            "Conferir o lote",
        ),
        BatchAction::Accept => (
            "4. Aceitar a implantação",
            "Os saldos informados passam a ser o acumulado anterior da primeira medição nova, que precisa começar depois da data de corte. Nessa medição, o valor atual segue a regra de cálculo vigente: se ela der valor diferente do informado para a mesma posição, a diferença entra no valor do período. Enquanto a implantação estiver aceita, as etapas do contrato não mudam. Nenhuma mensagem, cobrança, título ou movimento de caixa é criado.",
            "Aceitar a implantação",
        ),
        BatchAction::Revert => (
            "Reverter a implantação",
            "Desativa os saldos sem apagar o lote nem o histórico, e a obra volta a aceitar uma nova carga, inclusive do mesmo arquivo. Só é possível antes de a obra receber qualquer medição, mesmo em rascunho, e antes de o contrato receber título financeiro, pedido ou aditivo depois do aceite.",
            "Reverter a implantação",
        ),
        _ => (
            "Descartar o lote",
            "Encerra este lote sem efeito. O arquivo e as recusas continuam disponíveis para consulta, e a obra volta a aceitar uma nova carga, inclusive do mesmo arquivo corrigido ou não.",
            "Descartar o lote",
        ),
    };
    form.section(
        f,
        key,
        title,
        help,
        button,
        view! {
            {hidden_value("contract", d.scope.contract)}{hidden_value("work", d.scope.work)}
            {hidden_value("batch", b.id)}{hidden_value("expected_version", b.version)}
            {f.text("reason", "Motivo", "", 500)}
        },
    )
}

fn approvals(form: &FormPage<'_>, d: &ImplantationDetail, b: &ImplantationBatchView) -> AnyView {
    let options = b
        .lines
        .iter()
        .filter(|l| {
            l.error.is_none()
                && l.approved_by.is_none()
                && l.difference.is_some_and(|m| !m.value().is_zero())
        })
        .map(|l| {
            (
                l.line.to_string(),
                format!(
                    "Linha {} · {} · diferença de {}",
                    l.line,
                    l.reference,
                    l.difference.map(money).unwrap_or_default()
                ),
            )
        })
        .collect::<Vec<_>>();
    let f = form.draft("approve_difference");
    form.section(
        f,
        "approve_difference",
        "3. Aprovar diferença",
        "O valor informado no sistema anterior é mantido e será o acumulado anterior da primeira medição nova. A aprovação registra quem aceitou a diferença para o cálculo atual e por quê. Nessa primeira medição, a diferença entra no valor do período, porque o valor atual segue a regra vigente. Quem carregou o lote não aprova.",
        "Aprovar diferença",
        view! {
            {hidden_value("contract", d.scope.contract)}{hidden_value("work", d.scope.work)}
            {hidden_value("batch", b.id)}{hidden_value("expected_version", b.version)}
            {f.select("line", "Linha com diferença", "", options, true)}
            {f.text("reason", "Justificativa, por exemplo a regra de truncagem do sistema anterior", "", 500)}
        },
    )
}

fn batch(form: &FormPage<'_>, d: &ImplantationDetail, b: &ImplantationBatchView) -> AnyView {
    let acts = b
        .actions
        .iter()
        .map(|a| match a {
            BatchAction::ApproveDifference => approvals(form, d, b),
            other => act_form(form, d, b, *other),
        })
        .collect_view();
    let events = b
        .events
        .iter()
        .map(|e| view! {<li>{format!("{} por {} em {}. {}", e.label, e.author, display_instant(&e.recorded_at), e.reason)}</li>})
        .collect_view();
    let export = format!(
        "{EXPORT}?contrato={}&obra={}&lote={}",
        d.scope.contract, d.scope.work, b.id
    );
    view! {
        <section class="foundation-card" aria-labelledby="lote-atual"><h2 id="lote-atual">{format!("Lote: {}", b.state.label())}</h2>
            {facts(vec![
                ("Sistema anterior", b.source_system.clone().unwrap_or_else(|| "Não informado".into())),
                ("Responsável pela carga", b.responsible.clone().unwrap_or_else(|| "Não informado".into())),
                ("Data de corte", b.cutoff.map(display_date).unwrap_or_else(|| "Não informada".into())),
                ("Formato", b.format.clone()),
                ("Código de conferência do arquivo", format!("{}… (completo na exportação)", &b.sha256[..16])),
                ("Carregado por", format!("{} em {}", b.author, display_instant(&b.recorded_at))),
            ])}
            {b.blocked.as_ref().map(|m| view! {<p class="record-notice" role="status">{m.clone()}</p>})}
            <h3>"Totais de controle"</h3>
            {totals(b)}
            <p><a href=export>"Baixar exportação de controle (CSV)"</a></p>
        </section>
        {lines(b)}
        {acts}
        <section class="foundation-card"><h2>"Histórico do lote"</h2><ul class="implantation-history">{events}</ul></section>
    }
    .into_any()
}

fn batches(d: &ImplantationDetail) -> AnyView {
    if d.batches.len() < 2 {
        return ().into_any();
    }
    let items = d
        .batches
        .iter()
        .map(|b| {
            let href = link(d.scope, Some(b.id));
            view! {<li><a href=href>{format!("{} · {} · arquivo {}…", display_instant(&b.recorded_at), b.state.label(), &b.sha256[..12])}</a></li>}
        })
        .collect_view();
    let older = d.older_batches.then(|| view! {
        <p role="status">"Aparecem os 50 lotes mais recentes. Os mais antigos continuam guardados e abrem pelo endereço do lote ou pela exportação de controle já baixada."</p>
    });
    view! {<section class="foundation-card"><h2>"Lotes desta obra"</h2><ul class="implantation-history">{items}</ul>{older}</section>}.into_any()
}

pub fn page(
    data: &ImplantationPage,
    raw: &Fields,
    message: Option<&str>,
    key: &dyn Fn() -> String,
) -> String {
    let body = data.context.as_ref().map(|context: &ReliabilityScope| {
        let form = FormPage { context, csrf: &data.csrf, action: ACTION, raw, key };
        let options = data.works.iter().map(|(s, label)| (scope_key(*s), label.clone())).collect();
        let current = data.detail.as_ref().map(|d| scope_key(d.scope)).unwrap_or_default();
        let detail = data.detail.as_ref().map(|d| {
            let mode = d.in_implantation.then(|| view! {
                <p class="record-notice implantation-mode" role="status">"Obra em implantação. Medições, pedidos e aditivos ficam bloqueados até o aceite ou o descarte do lote."</p>
            });
            let loading = d.batch.as_ref().is_none_or(|b| matches!(b.state, BatchState::Discarded | BatchState::Reverted));
            view! {
                <h2>{d.label.clone()}</h2>
                {mode}
                {steps(current_step(d))}
                <p>{format!("Início da execução em {}. A data de corte fica entre o início e hoje.", display_date(d.started_on))}</p>
                {services(d)}
                {loading.then(|| load(&form, d))}
                {d.batch.as_ref().map(|b| batch(&form, d, b))}
                {batches(d)}
            }
        });
        let empty = data.works.is_empty().then(|| view! {
            <p class="foundation-card">"Nenhuma obra com ordem de início disponível para implantação no seu acesso. A carga cabe a quem administra a empresa e gere o contrato; a aprovação de diferenças, a quem aprova medições da obra."</p>
        });
        view! {
            {empty}
            <form class="foundation-card record-form" method="get" action=PAGE aria-label="Obra">
                {select("obra_contrato", "Obra e contrato", &current, options, true)}
                <button class="secondary-button" type="submit">"Consultar"</button>
            </form>
            {detail}
        }
    });
    crate::record_form::document(
        "Implantação de obra existente",
        "Traga saldos e histórico de um sistema anterior sem recalcular o que já foi aprovado lá. Cada etapa mostra o que muda e o que ainda falta.",
        &data.organization,
        data.context.as_ref(),
        raw,
        message,
        body,
    )
}
