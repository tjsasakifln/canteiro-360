//! #57. Riscos, problemas e mudanças, com ação e responsável em destaque.
use super::*;

pub const AREA: Area = Area {
    page: "/privado/riscos",
    action: "/privado/riscos/acao",
    title: "Riscos, problemas e mudanças",
    lead: "Veja o que precisa de ação, quem responde e até quando.",
};

fn title(r: &ControlRecord) -> String {
    let text = r
        .body
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    format!("{} {} · {text}", r.kind.label(), r.sequence)
}
fn action(r: &ControlRecord) -> String {
    r.body
        .get("action")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_owned()
}

fn risk_form(form: &FormPage<'_>, d: &ControlDetail, r: Option<&ControlRecord>) -> AnyView {
    let f = form.draft("risk");
    let v = r.and_then(|r| r.read::<RiskInput>());
    let t = |pick: fn(&RiskInput) -> String| v.as_ref().map(pick).unwrap_or_default();
    let scale = (1..=5)
        .map(|n| {
            (
                n.to_string(),
                format!(
                    "{n}{}",
                    match n {
                        1 => " · muito baixa",
                        3 => " · média",
                        5 => " · muito alta",
                        _ => "",
                    }
                ),
            )
        })
        .collect::<Vec<_>>();
    let responses = RiskResponse::ALL
        .iter()
        .map(|v| (v.key().to_owned(), v.label().to_owned()))
        .collect();
    form.section(f, "risk", if r.is_some() {"Atualizar risco"} else {"Registrar risco"},
        "O risco descreve algo que pode acontecer. Ele não gera custo nem muda prazo.", "Salvar risco",
        view! {
            {match r { Some(r) => target(d, "risk", r), None => hidden_value("project", d.project) }}
            {f.text("title", "Risco", t(|v| v.title.clone()), 200)}{f.text("cause", "Causa", t(|v| v.cause.clone()), 1000)}{f.text("effect", "Efeito se ocorrer", t(|v| v.effect.clone()), 1000)}
            {f.select("probability", "Probabilidade", t(|v| v.probability.to_string()), scale.clone(), true)}{f.select("impact", "Impacto", t(|v| v.impact.to_string()), scale, true)}
            {f.select("response", "Resposta", t(|v| v.response.key().into()), responses, true)}{f.text("act", "O que será feito", t(|v| v.action.clone()), 1000)}
            {f.select("responsible", "Responsável", r.and_then(|r| r.holder).map(|h| h.to_string()).unwrap_or_default(), people(d), true)}
            {f.date("due_on", "Prazo da ação", r.and_then(|r| r.due_on).map(|x| x.to_string()).unwrap_or_default(), true)}
            {f.optional("exposure", "Exposição estimada, uso interno (R$)", t(|v| v.exposure.map(plain_money).unwrap_or_default()), 30)}
            {f.text("reason", "Motivo do registro", "", 500)}
        })
}

fn issue_form(
    form: &FormPage<'_>,
    d: &ControlDetail,
    r: Option<&ControlRecord>,
    risk: Option<EntityId>,
) -> AnyView {
    let f = form.draft("issue");
    let v = r.and_then(|r| r.read::<IssueInput>());
    let t = |pick: fn(&IssueInput) -> String| v.as_ref().map(pick).unwrap_or_default();
    let risks = d
        .of(RecordKind::Risk)
        .map(|r| (r.id.to_string(), title(r)))
        .collect();
    let chosen = v
        .as_ref()
        .and_then(|v| v.risk)
        .or(risk)
        .map(|x| x.to_string())
        .unwrap_or_default();
    form.section(f, "issue", if r.is_some() {"Atualizar problema"} else {"Registrar problema"},
        "O problema já aconteceu. Registre a decisão e a ação corretiva.", "Salvar problema",
        view! {
            {match r { Some(r) => target(d, "issue", r), None => hidden_value("project", d.project) }}
            {f.text("title", "Problema", t(|v| v.title.clone()), 200)}
            {crate::projects::area("O que aconteceu", "description", f.get("description", t(|v| v.description.clone())), true, 4000).into_any()}
            {f.date("occurred_on", "Quando", t(|v| v.occurred_on.to_string()), true)}{f.optional("decision", "Decisão tomada", t(|v| v.decision.clone()), 1000)}
            {f.text("act", "Ação corretiva", t(|v| v.action.clone()), 1000)}{f.select("origin", "Risco que se confirmou", chosen, risks, false)}
            {f.select("responsible", "Responsável", r.and_then(|r| r.holder).map(|h| h.to_string()).unwrap_or_default(), people(d), true)}
            {f.date("due_on", "Prazo da ação", r.and_then(|r| r.due_on).map(|x| x.to_string()).unwrap_or_default(), true)}{f.text("reason", "Motivo do registro", "", 500)}
        })
}

fn change_form(form: &FormPage<'_>, d: &ControlDetail, r: Option<&ControlRecord>) -> AnyView {
    let f = form.draft("change");
    let v = r.and_then(|r| r.read::<ChangeInput>());
    let t = |pick: fn(&ChangeInput) -> String| v.as_ref().map(pick).unwrap_or_default();
    let origins = d
        .records
        .iter()
        .filter(|r| {
            matches!(
                r.kind,
                RecordKind::Rfi | RecordKind::Risk | RecordKind::Issue
            )
        })
        .map(|r| {
            (
                r.id.to_string(),
                if r.kind == RecordKind::Rfi {
                    format!("Solicitação técnica {}", r.sequence)
                } else {
                    title(r)
                },
            )
        })
        .collect();
    form.section(f, "change", if r.is_some() {"Editar mudança"} else {"Propor mudança"},
        "Descreva o efeito em escopo, prazo, custo e documentos. A aprovação decide a mudança no projeto. Contrato e valor só mudam por aditivo.", "Salvar mudança",
        view! {
            {match r { Some(r) => target(d, "change", r), None => hidden_value("project", d.project) }}
            {f.text("title", "Mudança", t(|v| v.title.clone()), 200)}
            {crate::projects::area("Por que é necessária", "motive", f.get("motive", t(|v| v.motive.clone())), true, 2000).into_any()}
            {crate::projects::area("Efeito no escopo", "scope_effect", f.get("scope_effect", t(|v| v.scope_effect.clone())), true, 2000).into_any()}
            {f.text("days", "Efeito no prazo, em dias corridos", v.as_ref().map_or(0, |v| v.days), 6)}
            {f.optional("cost", "Efeito estimado no custo (R$)", t(|v| v.cost.map(plain_money).unwrap_or_default()), 30)}
            {f.optional("documents_effect", "Documentos que precisam mudar", t(|v| v.documents_effect.clone()), 1000)}
            {f.select("origin", "Origem", t(|v| v.origin.map(|x| x.to_string()).unwrap_or_default()), origins, false)}{f.text("reason", "Motivo do registro", "", 500)}
        })
}

fn record(form: &FormPage<'_>, d: &ControlDetail, r: &ControlRecord) -> AnyView {
    let mut acts = Vec::new();
    let mine = d.may_edit || (r.holder == Some(d.me) && !d.external);
    let evidence = |f: Draft<'_>| {
        f.select(
            "evidence",
            "Evidência guardada neste projeto",
            "",
            files(d),
            true,
        )
    };
    let body = match r.kind {
        RecordKind::Risk => {
            if r.state == RecordState::Open {
                if d.may_edit {
                    acts.push(risk_form(form, d, Some(r)));
                }
                if mine {
                    let base = |to, title, help, button| Step {
                        act: "move_risk",
                        field: "risk",
                        to,
                        title,
                        help,
                        button,
                    };
                    acts.push(step(form, d, r, &base(RecordState::Occurred, "O risco ocorreu", "Depois disso, registre o problema com a ação corretiva. Nenhum custo é lançado.", "Registrar ocorrência"), nothing));
                    acts.push(step(
                        form,
                        d,
                        r,
                        &base(
                            RecordState::Closed,
                            "Encerrar risco",
                            "Use quando o risco deixou de existir.",
                            "Encerrar risco",
                        ),
                        nothing,
                    ));
                }
            }
            if r.state == RecordState::Occurred && d.may_edit {
                acts.push(issue_form(form, d, None, Some(r.id)));
            }
            r.read::<RiskInput>().map(|v| {
                facts(vec![
                    ("Causa", v.cause.clone()),
                    ("Efeito", v.effect.clone()),
                    (
                        "Probabilidade e impacto",
                        format!("{} × {} = {}", v.probability, v.impact, v.score()),
                    ),
                    ("Resposta", v.response.label().into()),
                    (
                        "Exposição estimada",
                        if d.sees_values {
                            v.exposure.map_or_else(|| "Não informada".into(), money)
                        } else {
                            "Restrita à gestão do projeto".into()
                        },
                    ),
                ])
            })
        }
        RecordKind::Issue => {
            if r.state == RecordState::Open {
                if d.may_edit {
                    acts.push(issue_form(form, d, Some(r), None));
                }
                if mine {
                    acts.push(step(
                        form,
                        d,
                        r,
                        &Step {
                            act: "move_issue",
                            field: "issue",
                            to: RecordState::Resolved,
                            title: "Concluir com evidência",
                            help: "Guarde a prova em Documentos do projeto e selecione aqui.",
                            button: "Concluir problema",
                        },
                        evidence,
                    ));
                }
            } else if mine {
                acts.push(step(
                    form,
                    d,
                    r,
                    &Step {
                        act: "move_issue",
                        field: "issue",
                        to: RecordState::Open,
                        title: "Reabrir problema",
                        help: "A conclusão anterior permanece no histórico.",
                        button: "Reabrir",
                    },
                    nothing,
                ));
            }
            r.read::<IssueInput>().map(|v| {
                let risk = v.risk.and_then(|id| d.find(id));
                view! {<p>{v.description}</p>{facts(vec![("Ocorreu em", display_date(v.occurred_on)), ("Decisão", if v.decision.is_empty() {"Ainda sem decisão".into()} else {v.decision})])}
                    {risk.map(|x| view! {<p>"Origem: "<a href=AREA.link(d.project, Some(x.id))>{title(x)}</a></p>})}}.into_any()
            })
        }
        _ => {
            let base = |to, title, help, button| Step {
                act: "move_change",
                field: "change",
                to,
                title,
                help,
                button,
            };
            if d.may_edit
                && matches!(r.state, RecordState::Draft | RecordState::Returned)
                && r.author == d.me
            {
                acts.push(change_form(form, d, Some(r)));
            }
            if d.may_edit && r.state == RecordState::Draft {
                acts.push(step(
                    form,
                    d,
                    r,
                    &base(
                        RecordState::Submitted,
                        "Enviar para decisão",
                        "Os efeitos ficam fixos durante a decisão.",
                        "Enviar",
                    ),
                    nothing,
                ));
            }
            if d.may_approve && r.state == RecordState::Submitted && r.author != d.me {
                acts.push(step(form, d, r, &base(RecordState::Approved, "Aprovar mudança", "Aprova a mudança no projeto. Não aplica aditivo e não altera contrato, prazo ou valor.", "Aprovar"), nothing));
                acts.push(step(
                    form,
                    d,
                    r,
                    &base(
                        RecordState::Returned,
                        "Devolver",
                        "Quem propôs corrige e envia de novo.",
                        "Devolver",
                    ),
                    nothing,
                ));
                acts.push(step(
                    form,
                    d,
                    r,
                    &base(
                        RecordState::Rejected,
                        "Recusar mudança",
                        "A mudança não será feita.",
                        "Recusar",
                    ),
                    nothing,
                ));
            }
            let v = r.read::<ChangeInput>();
            if d.may_edit && r.state == RecordState::Approved {
                let needs = v.as_ref().is_some_and(ChangeInput::needs_instrument);
                let proposals = d
                    .usable
                    .iter()
                    .filter(|u| u.kind == RevisionUse::Amendment)
                    .map(|u| (u.target.to_string(), u.label.clone()))
                    .collect::<Vec<_>>();
                acts.push(step(form, d, r, &base(RecordState::Implemented, "Registrar implantação",
                    if needs {"Há efeito em prazo ou custo. Indique a proposta já formalizada por aditivo."} else {"Anexe a evidência de que a mudança foi feita."}, "Registrar implantação"),
                    move |f| view! {{evidence(f)}{f.select("proposal", "Proposta formalizada por aditivo", "", proposals, needs)}}.into_any()));
            }
            v.map(|v| {
                let origin = v.origin.and_then(|id| d.find(id));
                view! {<p>{v.motive}</p>{facts(vec![
                    ("Efeito no escopo", v.scope_effect), ("Efeito no prazo", format!("{} dia(s)", v.days)),
                    ("Efeito estimado no custo", if d.sees_values {v.cost.map_or_else(|| "Não estimado".into(), money)} else {"Restrito à gestão do projeto".into()}),
                    ("Documentos", if v.documents_effect.is_empty() {"Nenhum indicado".into()} else {v.documents_effect}),
                ])}
                {origin.map(|x| view! {<p>"Origem: "<a href=area_of(x.kind).link(d.project, Some(x.id))>{if x.kind == RecordKind::Rfi {format!("Solicitação técnica {}", x.sequence)} else {title(x)}}</a></p>})}
                <p>"A aprovação não altera o contrato. "<a href="/privado/pre-aditivos">"Abrir pré-aditivos"</a></p>}.into_any()
            })
        }
    };
    view! {
        <h2>{title(r)}</h2>
        <section class="foundation-card"><h3>{r.state.label()}</h3>
            {(r.kind != RecordKind::Change).then(|| view! {<p><strong>{action(r)}</strong></p>{facts(vec![("Responsável", r.holder_email.clone().unwrap_or_default()), ("Prazo", when(r.due_on))])}})}
            {body}
            {r.document.as_ref().map(|x| view! {<p>{format!("Evidência: {} · versão {}", x.name, x.reference.version)}</p>})}
        </section>
        {acts}{history(d)}
    }
    .into_any()
}

fn list(form: &FormPage<'_>, d: &ControlDetail) -> AnyView {
    let mut open = d
        .records
        .iter()
        .filter(|r| {
            matches!(r.kind, RecordKind::Risk | RecordKind::Issue) && r.state == RecordState::Open
        })
        .collect::<Vec<_>>();
    open.sort_by_key(|r| r.due_on);
    let row = |r: &ControlRecord| {
        view! {<li><a href=AREA.link(d.project, Some(r.id))>{title(r)}</a>
        {format!(" · {} · {} · {}{}", action(r), r.holder_email.clone().unwrap_or_default(), when(r.due_on), if late(d, r) {" · atrasada"} else {""})}</li>}
    };
    let actions = open.into_iter().map(row).collect::<Vec<_>>();
    let waiting =
        |r: &&ControlRecord| !matches!(r.state, RecordState::Rejected | RecordState::Implemented);
    let line = |r: &ControlRecord| view! {<li><a href=AREA.link(d.project, Some(r.id))>{title(r)}</a>{format!(" · {}", r.state.label())}</li>};
    let changes = d
        .of(RecordKind::Change)
        .filter(waiting)
        .map(line)
        .collect::<Vec<_>>();
    let done = d
        .records
        .iter()
        .filter(|r| match r.kind {
            RecordKind::Risk | RecordKind::Issue => r.state != RecordState::Open,
            RecordKind::Change => !waiting(r),
            _ => false,
        })
        .map(line)
        .collect::<Vec<_>>();
    view! {
        <section><h2>"Ações em aberto"</h2>{actions.is_empty().then(|| view! {<p>"Nenhuma ação em aberto."</p>})}<ul>{actions}</ul></section>
        <section><h2>"Mudanças em andamento"</h2>{changes.is_empty().then(|| view! {<p>"Nenhuma mudança em andamento."</p>})}<ul>{changes}</ul></section>
        {d.may_edit.then(|| view! {{risk_form(form, d, None)}{issue_form(form, d, None, None)}{change_form(form, d, None)}})}
        {(!done.is_empty()).then(|| view! {<details class="foundation-card"><summary>"Encerrados"</summary><ul>{done}</ul></details>})}
    }
    .into_any()
}

pub fn page(
    data: &ControlPage,
    raw: &Fields,
    message: Option<&str>,
    key: &dyn Fn() -> String,
) -> String {
    document(AREA, data, raw, message, key, |form, d| {
        if d.external {
            return view! {<p>"Riscos, problemas e mudanças são restritos a quem participa do projeto."</p>}.into_any();
        }
        match d.selected.and_then(|id| d.find(id)).filter(|r| matches!(r.kind, RecordKind::Risk | RecordKind::Issue | RecordKind::Change)) {
            Some(r) => view! {<p><a href=AREA.link(d.project, None)>"Voltar à lista"</a></p>{record(form, d, r)}}.into_any(),
            None => list(form, d),
        }
    })
}
