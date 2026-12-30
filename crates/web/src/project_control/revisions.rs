//! #55. Documento, revisão vigente, distribuição e solicitação técnica.
use super::*;

pub const AREA: Area = Area {
    page: "/privado/revisoes",
    action: "/privado/revisoes/acao",
    title: "Revisões de projeto",
    lead: "Encontre a revisão vigente, veja o que mudou e registre dúvidas técnicas.",
};
pub const FILE: &str = "/privado/revisoes/arquivo";
pub const RECIPIENTS: usize = 6;
pub const SCOPES: usize = 4;

fn label(r: &ControlRecord) -> String {
    r.read::<RevisionInput>().map_or_else(
        || format!("Revisão {}", r.sequence),
        |v| format!("Revisão {}", v.label),
    )
}
fn design_name(r: &ControlRecord) -> String {
    r.read::<DesignInput>()
        .map_or_else(String::new, |v| format!("{} · {}", v.code, v.title))
}
fn file_link(d: &ControlDetail, r: &ControlRecord) -> AnyView {
    let href = format!("{FILE}?projeto={}&revisao={}", d.project, r.id);
    let name = r
        .document
        .as_ref()
        .map(|f| f.name.clone())
        .unwrap_or_default();
    view! {<a href=href>{format!("Baixar arquivo: {name}")}</a>}.into_any()
}
fn current<'a>(d: &'a ControlDetail, design: EntityId) -> Option<&'a ControlRecord> {
    d.children(design, RecordKind::Revision)
        .find(|r| r.state == RecordState::Issued)
}

fn use_text(d: &ControlDetail, r: &ControlRecord) -> String {
    match r.state {
        RecordState::Issued => "Vigente. Use esta revisão na obra.".into(),
        RecordState::Superseded => r.parent.and_then(|p| current(d, p)).map_or_else(
            || "Substituída. Não use na obra.".into(),
            |c| {
                format!(
                    "Substituída pela {}. Não use na obra.",
                    label(c).to_lowercase()
                )
            },
        ),
        _ => format!("{}. Ainda não liberada para a obra.", r.state.label()),
    }
}

fn changes(r: &ControlRecord) -> AnyView {
    let rows = r
        .read::<RevisionInput>()
        .map_or_else(Vec::new, |v| v.changes);
    view! {<ul>{rows.into_iter().map(|c| view! {<li>{c}</li>}).collect_view()}</ul>}.into_any()
}

/// O que mudou desde uma revisão até a vigente, sem depender do nome do arquivo.
fn compare(d: &ControlDetail, r: &ControlRecord) -> Option<AnyView> {
    let parent = r.parent?;
    let mut newer = d
        .children(parent, RecordKind::Revision)
        .filter(|o| {
            o.sequence > r.sequence
                && matches!(o.state, RecordState::Issued | RecordState::Superseded)
        })
        .collect::<Vec<_>>();
    newer.sort_by_key(|o| o.sequence);
    let last = newer.last()?;
    let same = last.document.as_ref().map(|f| &f.sha256) == r.document.as_ref().map(|f| &f.sha256);
    let title = format!(
        "O que mudou da {} até a {}",
        label(r).to_lowercase(),
        label(last).to_lowercase()
    );
    let rows = newer
        .iter()
        .map(|o| view! {<h4><a href=AREA.link(d.project, Some(o.id))>{label(o)}</a></h4>{changes(o)}})
        .collect_view();
    Some(view! {<section class="foundation-card"><h3>{title}</h3>{rows}
        <p>{if same {"O conteúdo do arquivo é idêntico."} else {"O conteúdo do arquivo é diferente."}}</p></section>}.into_any())
}

fn design_form(form: &FormPage<'_>, d: &ControlDetail, r: Option<&ControlRecord>) -> AnyView {
    let f = form.draft("design");
    let v = r.and_then(|r| r.read::<DesignInput>());
    let get =
        |pick: fn(&DesignInput) -> &String| v.as_ref().map(|v| pick(v).clone()).unwrap_or_default();
    form.section(
        f,
        "design",
        if r.is_some() {
            "Editar identificação"
        } else {
            "Registrar documento"
        },
        "O código identifica o documento no projeto. As revisões entram dentro dele.",
        "Salvar documento",
        view! {
            {match r {
                Some(r) => target(d, "design", r),
                None => hidden_value("project", d.project),
            }}
            {f.text("discipline", "Disciplina", get(|v| &v.discipline), 80)}
            {f.text("code", "Código", get(|v| &v.code), 60)}
            {f.text("title", "Título", get(|v| &v.title), 200)}
            {f.text("reason", "Motivo", "", 500)}
        },
    )
}

fn revision_form(
    form: &FormPage<'_>,
    d: &ControlDetail,
    design: EntityId,
    r: Option<&ControlRecord>,
) -> AnyView {
    let f = form.draft("revision");
    let v = r.and_then(|r| r.read::<RevisionInput>());
    let file = r
        .and_then(|r| r.document.as_ref())
        .map(|x| format!("{}:{}", x.reference.id, x.reference.version))
        .unwrap_or_default();
    let text = v.as_ref().map(|v| v.changes.join("\n")).unwrap_or_default();
    form.section(
        f, "revision", if r.is_some() {"Corrigir revisão"} else {"Nova revisão"},
        "Guarde o arquivo em Documentos deste projeto e selecione aqui. Trocar o arquivo desfaz a análise anterior.", "Salvar revisão",
        view! {
            {hidden_value("project", d.project)}{hidden_value("design", design)}{hidden_value("record", r.map_or(design, |r| r.id))}
            {hidden_value("revision", r.map(|r| r.id.to_string()).unwrap_or_default())}{hidden_value("expected_version", r.map_or(0, |r| r.version))}
            {f.text("label", "Identificação da revisão", v.as_ref().map(|v| v.label.clone()).unwrap_or_default(), 20)}
            {f.select("file", "Arquivo", file, files(d), true)}
            {crate::projects::area("O que mudou, uma alteração por linha", "changes", f.get("changes", text), true, 20_000).into_any()}
            {f.text("reason", "Motivo", "", 500)}
        },
    )
}

fn rfi_form(form: &FormPage<'_>, d: &ControlDetail, revision: Option<&ControlRecord>) -> AnyView {
    let f = form.draft("rfi");
    let options = if d.external {
        revision
            .map(|r| vec![(r.author.to_string(), r.author_email.clone())])
            .unwrap_or_default()
    } else {
        people(d)
    };
    form.section(
        f, "rfi", "Fazer solicitação técnica",
        "Descreva a dúvida e onde ela aparece. A resposta não altera o contrato.", "Enviar solicitação",
        view! {
            {hidden_value("project", d.project)}{hidden_value("record", revision.map(|r| r.id.to_string()).unwrap_or_default())}
            {hidden_value("about", revision.map(|r| r.id.to_string()).unwrap_or_default())}
            {revision.map(|r| view! {<p>{format!("Sobre a {}.", label(r).to_lowercase())}</p>})}
            {f.text("subject", "Assunto", "", 200)}{f.area("question", "Pergunta e contexto", true, 4000)}
            {f.select("responsible", "Quem responde", "", options, true)}{f.date("due_on", "Prazo", "", true)}
            {f.text("reason", "Por que a resposta é necessária", "", 500)}
        },
    )
}

fn grants(form: &FormPage<'_>, d: &ControlDetail) -> Option<AnyView> {
    if !d.may_edit {
        return None;
    }
    let f = form.draft("grant");
    let designs = d
        .of(RecordKind::Design)
        .map(|r| (r.id.to_string(), design_name(r)))
        .collect::<Vec<_>>();
    let fields = (0..SCOPES)
        .map(|i| view! {
            {f.optional(&format!("discipline_{i}"), &format!("Disciplina {}", i + 1), "", 80)}
            {f.select(&format!("design_{i}"), &format!("Documento {}", i + 1), "", designs.clone(), false)}
        })
        .collect_view();
    let rows = d
        .of(RecordKind::Grant)
        .map(|r| {
            let v = r.read::<GrantInput>().unwrap_or_default();
            let mut covers = v.disciplines.iter().cloned().collect::<Vec<_>>();
            covers.extend(
                v.designs
                    .iter()
                    .filter_map(|id| d.find(*id))
                    .map(design_name),
            );
            vec![
                r.holder_email.clone().unwrap_or_default(),
                covers.join("; "),
                when(r.due_on),
                r.state.label().into(),
            ]
        })
        .collect();
    let revoke = d
        .of(RecordKind::Grant)
        .filter(|r| r.state == RecordState::Active)
        .map(|r| {
            let f = form.draft_of("revoke", "grant", r.id);
            form.section(f, "revoke", &format!("Revogar consulta de {}", r.holder_email.clone().unwrap_or_default()),
                "O acesso termina agora, inclusive para endereços já abertos.", "Revogar",
                view! {{hidden_value("project", d.project)}{hidden_value("grant", r.id)}{hidden_value("expected_version", r.version)}{f.text("reason", "Motivo", "", 500)}})
        })
        .collect_view();
    Some(view! {
        <section><h2>"Consulta por fornecedores e convidados"</h2>
            {table("Concessões", &["Pessoa", "O que consulta", "Até", "Situação"], rows)}
            {form.section(f, "grant", "Conceder consulta", "A pessoa vê só o que você indicar, nas revisões emitidas. Não vê riscos, custos nem outras disciplinas.", "Conceder consulta",
                view! {{hidden_value("project", d.project)}{f.select("user", "Pessoa", "", people(d), true)}{f.date("until", "Até", "", true)}{fields}{f.text("reason", "Finalidade", "", 500)}})}
            {revoke}
        </section>
    }.into_any())
}

fn list(form: &FormPage<'_>, d: &ControlDetail) -> AnyView {
    let mut designs = d.of(RecordKind::Design).collect::<Vec<_>>();
    designs.sort_by_key(|r| {
        r.read::<DesignInput>()
            .map(|v| (v.discipline.to_lowercase(), v.code))
    });
    let rows = designs
        .into_iter()
        .map(|r| {
            let v = current(d, r.id);
            view! {<li><a href=AREA.link(d.project, Some(r.id))>{design_name(r)}</a>
                {format!(" · {} · {}", r.read::<DesignInput>().map(|v| v.discipline).unwrap_or_default(),
                    v.map_or_else(|| "nenhuma revisão emitida".into(), |v| format!("{} vigente", label(v).to_lowercase())))}</li>}
        })
        .collect::<Vec<_>>();
    let mine = d
        .of(RecordKind::Distribution)
        .filter(|r| r.holder == Some(d.me) && r.state == RecordState::Sent)
        .map(|r| {
            let revision = r.parent.and_then(|p| d.find(p));
            let f = form.draft_of("acknowledge", "distribution", r.id);
            view! {<article class="foundation-card"><h3>{format!("{} recebida", revision.map(label).unwrap_or_default())}</h3>
                <p>{revision.and_then(|v| v.parent).and_then(|p| d.find(p)).map(design_name)}</p>
                {revision.map(|v| view! {<p>{use_text(d, v)}</p><p>{file_link(d, v)}</p>})}
                {form.section(f, "acknowledge", "Confirmar recebimento", "Confirma que você recebeu este arquivo. Não é aprovação técnica.", "Confirmar recebimento",
                    view! {{target(d, "distribution", r)}{f.text("reason", "Observação", "", 500)}})}
            </article>}
        })
        .collect::<Vec<_>>();
    let rfis = d
        .of(RecordKind::Rfi)
        .map(|r| {
            let v = r.read::<RfiInput>();
            view! {<li><a href=AREA.link(d.project, Some(r.id))>{format!("Solicitação {}", r.sequence)}</a>
                {format!(" · {} · {} · prazo {}{}", v.map(|v| v.subject).unwrap_or_default(), r.state.label(), when(r.due_on), if late(d, r) {" · atrasada"} else {""})}</li>}
        })
        .collect::<Vec<_>>();
    view! {
        {(!mine.is_empty()).then(|| view! {<section><h2>"Aguardando sua confirmação"</h2>{mine}</section>})}
        <section><h2>"Documentos por disciplina"</h2>
            {rows.is_empty().then(|| view! {<p>"Nenhum documento disponível."</p>})}<ul>{rows}</ul>
            {d.may_edit.then(|| design_form(form, d, None))}
        </section>
        <section><h2>"Solicitações técnicas"</h2>
            {rfis.is_empty().then(|| view! {<p>"Nenhuma solicitação."</p>})}<ul>{rfis}</ul>
            {(!d.external).then(|| rfi_form(form, d, None))}
        </section>
        {grants(form, d)}
    }
    .into_any()
}

fn design_view(form: &FormPage<'_>, d: &ControlDetail, r: &ControlRecord) -> AnyView {
    let revisions = d
        .children(r.id, RecordKind::Revision)
        .map(|v| view! {<li><a href=AREA.link(d.project, Some(v.id))>{label(v)}</a>{format!(" · {}", use_text(d, v))}</li>})
        .collect::<Vec<_>>();
    let vigente = current(d, r.id).map(|v| view! {
        <section class="foundation-card"><h3>{format!("{} vigente", label(v))}</h3><p>{file_link(d, v)}</p><h4>"O que mudou nela"</h4>{changes(v)}</section>
    });
    view! {
        <h2>{design_name(r)}</h2><p>{r.read::<DesignInput>().map(|v| v.discipline)}</p>
        {vigente}
        <section><h3>"Todas as revisões"</h3>{revisions.is_empty().then(|| view! {<p>"Nenhuma revisão."</p>})}<ul>{revisions}</ul></section>
        {d.may_edit.then(|| view! {{revision_form(form, d, r.id, None)}{design_form(form, d, Some(r))}})}
    }
    .into_any()
}

fn revision_view(form: &FormPage<'_>, d: &ControlDetail, r: &ControlRecord) -> AnyView {
    let mut acts = Vec::new();
    let base = |to, title, help, button| Step {
        act: "move_revision",
        field: "revision",
        to,
        title,
        help,
        button,
    };
    if d.may_edit
        && matches!(r.state, RecordState::Drafting | RecordState::Returned)
        && r.author == d.me
    {
        acts.extend(r.parent.map(|p| revision_form(form, d, p, Some(r))));
    }
    if d.may_edit && r.state == RecordState::Drafting {
        acts.push(step(
            form,
            d,
            r,
            &base(
                RecordState::Reviewing,
                "Enviar para análise",
                "O arquivo fica fixo durante a análise.",
                "Enviar",
            ),
            nothing,
        ));
    }
    if d.may_approve && r.state == RecordState::Reviewing && r.author != d.me {
        acts.push(step(
            form,
            d,
            r,
            &base(
                RecordState::Approved,
                "Aprovar revisão",
                "A aprovação vale só para este arquivo. A obra passa a usar depois da emissão.",
                "Aprovar",
            ),
            nothing,
        ));
        acts.push(step(
            form,
            d,
            r,
            &base(
                RecordState::Returned,
                "Devolver revisão",
                "Quem elaborou corrige e envia de novo.",
                "Devolver",
            ),
            nothing,
        ));
    }
    if d.may_edit && r.state == RecordState::Approved {
        acts.push(step(
            form,
            d,
            r,
            &base(
                RecordState::Issued,
                "Emitir para uso",
                "A revisão anterior passa a substituída e quem a recebeu será avisado.",
                "Emitir revisão",
            ),
            nothing,
        ));
    }
    if d.may_edit && r.state == RecordState::Issued {
        let f = form.draft("distribute");
        let fields = (0..RECIPIENTS)
            .map(|i| {
                f.select(
                    &format!("recipient_{i}"),
                    &format!("Pessoa {}", i + 1),
                    "",
                    people(d),
                    i == 0,
                )
            })
            .collect_view();
        acts.push(form.section(
            f,
            "distribute",
            "Distribuir revisão",
            "Cada pessoa recebe um aviso e confirma o recebimento.",
            "Distribuir",
            view! {{target(d, "revision", r)}{fields}{f.text("reason", "Finalidade", "", 500)}},
        ));
    }
    if d.may_edit
        && matches!(r.state, RecordState::Issued | RecordState::Superseded)
        && !d.usable.is_empty()
    {
        let f = form.draft("link_revision");
        let options = d
            .usable
            .iter()
            .map(|u| {
                (
                    format!("{}:{}", u.kind.key(), u.target),
                    format!("{}: {}", u.kind.label(), u.label),
                )
            })
            .collect();
        acts.push(form.section(f, "link_revision", "Vincular uso da revisão", "Registra qual revisão valia em um diário, ocorrência de qualidade ou proposta de alteração.", "Vincular",
            view! {{target(d, "revision", r)}{f.select("use", "Registro", "", options, true)}{f.text("reason", "Observação", "", 500)}}));
    }
    if matches!(r.state, RecordState::Issued | RecordState::Superseded) {
        acts.push(rfi_form(form, d, Some(r)));
    }
    let receipts = d
        .children(r.id, RecordKind::Distribution)
        .map(|x| {
            vec![
                x.holder_email.clone().unwrap_or_default(),
                x.state.label().into(),
                display_instant(&x.recorded_at),
            ]
        })
        .collect();
    let links = d
        .links
        .iter()
        .map(|l| vec![l.kind.label().into(), l.label.clone()])
        .collect();
    view! {
        <h2>{label(r)}</h2>
        {r.parent.and_then(|p| d.find(p)).map(|p| view! {<p><a href=AREA.link(d.project, Some(p.id))>{design_name(p)}</a></p>})}
        <p class=if r.state == RecordState::Issued {"notice success"} else {"notice warning"}>{use_text(d, r)}</p>
        <p>{file_link(d, r)}</p>
        <section class="foundation-card"><h3>"O que mudou nesta revisão"</h3>{changes(r)}</section>
        {compare(d, r)}
        {table("Distribuição", &["Pessoa", "Situação", "Registro"], receipts)}
        {table("Onde esta revisão foi usada", &["Tipo", "Registro"], links)}
        {acts}{history(d)}
    }
    .into_any()
}

fn rfi_view(form: &FormPage<'_>, d: &ControlDetail, r: &ControlRecord) -> AnyView {
    let v = r.read::<RfiInput>();
    let mut acts = Vec::new();
    if r.state == RecordState::Open && (r.holder == Some(d.me) || d.may_edit) {
        let f = form.draft("answer");
        acts.push(form.section(f, "answer", "Responder", "Se a resposta muda o escopo, marque a opção. Uma mudança será aberta para decisão e o contrato continua como está.", "Enviar resposta",
            view! {{target(d, "rfi", r)}{f.area("answer", "Resposta", true, 4000)}{(!d.external).then(|| f.check("affects_scope", "A resposta muda escopo, prazo ou custo"))}{f.text("reason", "Fundamento", "", 500)}}));
    }
    if r.state == RecordState::Answered && (r.author == d.me || d.may_edit) {
        let base = |to, title, help, button| Step {
            act: "move_rfi",
            field: "rfi",
            to,
            title,
            help,
            button,
        };
        acts.push(step(
            form,
            d,
            r,
            &base(
                RecordState::Closed,
                "Aceitar resposta",
                "Encerra a solicitação.",
                "Encerrar solicitação",
            ),
            nothing,
        ));
        acts.push(step(
            form,
            d,
            r,
            &base(
                RecordState::Open,
                "Pedir complemento",
                "Devolve a pergunta a quem respondeu.",
                "Pedir complemento",
            ),
            nothing,
        ));
    }
    let about = v
        .as_ref()
        .and_then(|v| v.revision)
        .and_then(|id| d.find(id));
    let change = v.as_ref().and_then(|v| v.change);
    view! {
        <h2>{format!("Solicitação técnica {} · {}", r.sequence, r.state.label())}</h2>
        {v.map(|v| view! {<section class="foundation-card"><h3>{v.subject}</h3><p>{v.question}</p>
            {facts(vec![("Aberta por", r.author_email.clone()), ("Responde", r.holder_email.clone().unwrap_or_default()), ("Prazo", when(r.due_on))])}
            {v.answer.map(|a| view! {<h4>"Resposta"</h4><p>{a}</p>})}</section>})}
        {about.map(|x| view! {<p>"Sobre a "<a href=AREA.link(d.project, Some(x.id))>{label(x)}</a>{format!(". {}", use_text(d, x))}</p>})}
        {change.filter(|_| !d.external).map(|id| view! {<p>"A resposta muda o escopo. "<a href=control::AREA.link(d.project, Some(id))>"Abrir a mudança para decisão"</a></p>})}
        {acts}{history(d)}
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
        let back = d
            .selected
            .map(|_| view! {<p><a href=AREA.link(d.project, None)>"Voltar aos documentos"</a></p>});
        let content = match d.selected.and_then(|id| d.find(id)) {
            Some(r) => match r.kind {
                RecordKind::Design => design_view(form, d, r),
                RecordKind::Rfi => rfi_view(form, d, r),
                RecordKind::Distribution => r.parent.and_then(|p| d.find(p)).map_or_else(
                    || list(form, d),
                    |v| view! {{list(form, d)}{revision_view(form, d, v)}}.into_any(),
                ),
                RecordKind::Revision => revision_view(form, d, r),
                _ => list(form, d),
            },
            None => list(form, d),
        };
        view! {{back}{content}}.into_any()
    })
}
