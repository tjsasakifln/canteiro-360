//! Fluxo nativo da proposta. Nenhum botão incorpora um aditivo ou libera saldo.
use crate::projects::{
    area, context_changed, display_date, display_instant, hidden, shell, text_field,
};
use canteiro_contracts::{
    forms::format_decimal_pt_br, pre_amendments::*, reliability::ReliabilityScope,
};
use canteiro_domain::{
    EntityId,
    contracts::ContractRegime,
    decimal::Money,
    measurement_review::{CommissionRole, VerifiedDocument},
    pre_amendments::{GroupChange, LineChange, NewService, QuantityEntry, Route},
    units::MeasureUnit,
};
use leptos::prelude::*;
use std::collections::{BTreeMap, BTreeSet};

pub const PAGE: &str = "/privado/pre-aditivos";
pub const ACTION: &str = "/privado/pre-aditivos/acao";
type Fields = BTreeMap<String, String>;

pub fn link(contract: EntityId, proposal: Option<EntityId>) -> String {
    let mut url = format!("{PAGE}?contrato={contract}");
    if let Some(id) = proposal {
        url.push_str(&format!("&proposta={id}"));
    }
    url
}
fn format_value(v: impl ToString) -> String {
    format_decimal_pt_br(&v.to_string())
}
fn money(v: Money) -> String {
    format!("R$ {}", format_value(v))
}
fn value(f: &Fields, name: &str, default: impl ToString) -> String {
    f.get(name).cloned().unwrap_or_else(|| default.to_string())
}
fn select(
    name: &str,
    label: &str,
    default: &str,
    options: Vec<(String, String)>,
    required: bool,
) -> AnyView {
    let name = name.to_owned();
    let label = label.to_owned();
    let children = options
        .into_iter()
        .map(|(k, v)| {
            let selected = k == default;
            view! {<option value=k selected=selected>{v}</option>}
        })
        .collect_view();
    view! {<label class="record-field"><span>{label}</span><select name=name required=required>
    <option value="">"Selecione"</option>{children}</select></label>}
    .into_any()
}
fn input(
    f: &Fields,
    name: &str,
    label: &str,
    default: impl ToString,
    kind: &str,
    required: bool,
    max: usize,
) -> AnyView {
    text_field(label, name, value(f, name, default), kind, required, max).into_any()
}
fn long_text(f: &Fields, name: &str, label: &str, default: &str, max: usize) -> AnyView {
    area(label, name, value(f, name, default), false, max).into_any()
}
fn post_fields(
    ctx: &ReliabilityScope,
    csrf: &str,
    key: &str,
    c: &AmendmentContract,
    d: Option<&AmendmentDetail>,
) -> AnyView {
    view! {
        {hidden(ctx,csrf,key)}
        <input type="hidden" name="contract" value=c.id.to_string()/>
        <input type="hidden" name="contract_version" value=c.version.to_string()/>
        {d.map(|d|view!{
            <input type="hidden" name="id" value=d.summary.id.to_string()/>
            <input type="hidden" name="expected" value=d.summary.version.to_string()/>
        })}
    }
    .into_any()
}
fn program_name(regime: ContractRegime) -> &'static str {
    match regime {
        ContractRegime::UnitPrice => "unit_price",
        ContractRegime::GlobalPrice => "global_price",
        ContractRegime::DirectAdministration => "direct_administration",
    }
}

fn route_policy(
    c: &AmendmentContract,
    ctx: &ReliabilityScope,
    csrf: &str,
    key: &str,
    raw: &Fields,
) -> AnyView {
    let form = (raw.get("action").map(String::as_str) == Some("configure")).then_some(raw);
    let empty = Fields::new();
    let f = form.unwrap_or(&empty);
    let p = c.policy.as_ref();
    let version = p.map(|p| p.0.to_string()).unwrap_or_default();
    view!{
        <details class="foundation-card" open=form.is_some()>
            <summary>"Configurar rotas de aprovação"</summary>
            <p>"Defina critérios próprios de valor, percentual e prazo para este contrato. Um critério alcançado exige duas decisões independentes. Deixar um limite em branco não altera a regra geral de Acessos. Não há limites públicos automáticos."</p>
            <form method="post" action=ACTION class="record-form" aria-label="Política de rotas">
                {post_fields(ctx,csrf,key,c,None)}
                <input type="hidden" name="regime" value=program_name(c.regime)/>
                <input type="hidden" name="policy_version" value=version/>
                {Route::ALL.into_iter().map(|route|{
                    let saved=p.and_then(|p|p.1.rules.iter().find(|r|r.route==route));
                    let id=route.key();
                    let name=format!("{id}_two");
                    let checked=value(f,&name,if saved.is_some_and(|s|s.always_two){"yes"}else{""})=="yes";
                    view!{
                        <fieldset class="record-form"><legend>{route.label()}</legend>
                            {input(f,&format!("{id}_amount"),"Segunda decisão a partir do valor bruto (R$)",saved.and_then(|r|r.second_from_amount).map(format_value).unwrap_or_default(),"text",false,30)}
                            {input(f,&format!("{id}_percent"),"Segunda decisão a partir do percentual bruto",saved.and_then(|r|r.second_from_percent).map(format_value).unwrap_or_default(),"text",false,22)}
                            {input(f,&format!("{id}_days"),"Segunda decisão a partir deste número de dias",saved.and_then(|r|r.second_from_days).map(|d|d.to_string()).unwrap_or_default(),"number",false,11)}
                            <label class="record-check"><input type="checkbox" name=name value="yes" checked=checked/>"Sempre exigir duas decisões nesta rota"</label>
                        </fieldset>
                    }
                }).collect_view()}
                {input(f,"policy_reason","Motivo desta política","", "text",true,500)}
                <button class="secondary-button" type="submit" name="action" value="configure">"Registrar versão da política"</button>
            </form>
        </details>
    }.into_any()
}

fn commission_seat(
    f: &Fields,
    work: &AmendmentWork,
    setup: &AmendmentCommissionSetup,
    role: CommissionRole,
) -> AnyView {
    let prefix = format!("seat_{}", role.key());
    let field = |key: &str| format!("{prefix}_{key}");
    let saved = setup
        .current
        .as_ref()
        .and_then(|commission| {
            commission
                .members
                .iter()
                .find(|r| r.assignment.role == role)
        })
        .map(|r| &r.assignment);
    let doc = |id: EntityId, ver| format!("{id}:{ver}");
    let art = field("art");
    let account = field("account");
    let appoint = field("appointment");
    let docs = work
        .documents
        .iter()
        .map(|d| {
            (
                doc(d.reference.id, d.reference.version),
                format!("{} · revisão {}", d.name, d.reference.version),
            )
        })
        .collect();
    view!{
        <fieldset class="record-form"><legend>{role.label()}</legend>
            {select(&art,"Responsabilidade técnica confirmada na obra",&value(f,&art,saved.map(|s|doc(s.responsibility,s.responsibility_version)).unwrap_or_default()),
                setup.responsibilities.iter().map(|r|(doc(r.id,r.version),format!("{} · {}",r.name,r.number))).collect(),false)}
            {select(&appoint,"Designação da função em PDF",&value(f,&appoint,saved.map(|s|doc(s.appointment.id,s.appointment.version)).unwrap_or_default()),docs,false)}
            {select(&account,"Conta da pessoa designada",&value(f,&account,saved.and_then(|s|s.account).map(|x|x.to_string()).unwrap_or_default()),
                setup.accounts.iter().map(|a|(a.id.to_string(),a.label.clone())).collect(),false)}
            {input(f,&field("start"),"Primeiro dia de atuação",saved.map(|s|s.starts_on.to_string()).unwrap_or_default(),"date",false,10)}
            {input(f,&field("end"),"Último dia de atuação",saved.map(|s|s.ends_on.to_string()).unwrap_or_default(),"date",false,10)}
            {input(f,&field("function"),"Função exercida nesta obra",saved.map(|s|s.function.as_str()).unwrap_or_else(||role.label()),"text",false,250)}
        </fieldset>
    }.into_any()
}

fn commission_config(
    editor: Editor<'_>,
    work: &AmendmentWork,
    setup: &AmendmentCommissionSetup,
) -> AnyView {
    let Editor {
        page,
        contract,
        ctx,
        key,
        raw,
        detail,
    } = editor;
    let work_id = work.id.to_string();
    let active = raw.get("action").is_some_and(|v| v == "commission")
        && raw.get("commission_work") == Some(&work_id);
    let empty = Fields::new();
    let f = if active { raw } else { &empty };
    let contractor = if setup.direct {
        CommissionRole::DirectExecution
    } else {
        CommissionRole::Contractor
    };
    let consultant = value(f, "include_consultant", "") == "yes" || setup.requires_consultant;
    view!{
        <details class="foundation-card" open=active>
            <summary>{format!("Comissão de {}",work.name)}</summary>
            <p>"Use as designações e responsabilidades da própria obra. A atuação precisa cobrir a data da proposta e a data em que a decisão for registrada."</p>
            {setup.version.map(|v|view!{<p>{format!("Comissão compartilhada com a conferência técnica · revisão {v}")}</p>})}
            <form method="post" action=ACTION class="record-form" aria-label=format!("Designar comissão de {}",work.name)>
                {post_fields(ctx,&page.csrf,key,contract,detail)}
                <input type="hidden" name="commission_work" value=work_id/>
                <input type="hidden" name="commission_direct" value=if setup.direct{"yes"}else{"no"}/>
                <input type="hidden" name="commission_version" value=setup.version.map(|v|v.to_string()).unwrap_or_default()/>
                {commission_seat(f,work,setup,CommissionRole::Oversight)}
                {commission_seat(f,work,setup,contractor)}
                <details open=consultant><summary>"Representação de consultoria"</summary>
                    {if setup.requires_consultant{
                        view!{<input type="hidden" name="include_consultant" value="yes"/><p>"Inclua a consultoria desta contratação."</p>}.into_any()
                    }else{
                        view!{<label class="record-check"><input type="checkbox" name="include_consultant" value="yes" checked=consultant/>"Incluir representação de consultoria"</label>}.into_any()
                    }}
                    {commission_seat(f,work,setup,CommissionRole::Consultant)}
                </details>
                {input(f,"commission_reason","Motivo da designação","","text",true,500)}
                <button class="secondary-button" name="action" value="commission" type="submit">"Registrar comissão da obra"</button>
            </form>
        </details>
    }.into_any()
}

fn service_row(
    f: &Fields,
    pre: &str,
    service: &AmendmentService,
    change: Option<&LineChange>,
) -> AnyView {
    let title = format!("{} · {}", service.code, service.label);
    let summary = format!(
        "{} {} × R$ {} = {}",
        format_value(service.quantity),
        service.unit,
        format_value(service.price),
        money(service.amount)
    );
    let (kind, amount, from, to) = match change {
        Some(LineChange::Quantity {
            entry: QuantityEntry::Delta(v),
            ..
        }) => ("delta", format_value(v), String::new(), String::new()),
        Some(LineChange::Quantity {
            entry: QuantityEntry::Result(v),
            ..
        }) => ("result", format_value(v), String::new(), String::new()),
        Some(LineChange::Continuous {
            basis_from,
            basis_to,
            ..
        }) => (
            "continuous",
            String::new(),
            basis_from.to_string(),
            basis_to.to_string(),
        ),
        _ => ("", String::new(), String::new(), String::new()),
    };
    let hidden_id = format!("{pre}_service");
    let switch = format!("{pre}_kind");
    let chosen = value(f, &switch, kind);
    view!{
        <fieldset class="record-form">
            <legend>{title}</legend><p>{summary}</p>
            <input type="hidden" name=hidden_id value=service.id.clone()/>
            {select(&switch,"Alteração neste serviço",&chosen,vec![
                ("delta".into(),"Informar diferença da quantidade".into()),
                ("result".into(),"Informar quantidade resultante".into()),
                ("continuous".into(),"Prorrogar serviço contínuo por dias".into()),
            ],false)}
            {input(f,&format!("{pre}_amount"),"Diferença ou nova quantidade",amount,"text",false,31)}
            {input(f,&format!("{pre}_from"),"Início da base do serviço contínuo",from,"date",false,10)}
            {input(f,&format!("{pre}_to"),"Fim da base do serviço contínuo",to,"date",false,10)}
        </fieldset>
    }.into_any()
}

fn service_add(f: &Fields, pre: &str, s: Option<&NewService>, index: usize) -> AnyView {
    let select_unit = format!("{pre}_unit");
    let unit = value(
        f,
        &select_unit,
        s.map(|v| v.unit.symbol()).unwrap_or_default(),
    );
    let title = format!("Novo serviço {index}");
    let count = s.map_or(3, |s| s.components.len().max(3));
    let components = format!("{pre}_components");
    view!{
        <details open=s.is_some()||!value(f,&format!("{pre}_code"),"").is_empty()>
            <summary>{title}</summary>
            <fieldset class="record-form"><legend>"Preço próprio do novo serviço"</legend>
                {input(f,&format!("{pre}_code"),"Código próprio",s.map(|v|v.code.as_str()).unwrap_or_default(),"text",false,120)}
                {input(f,&format!("{pre}_description"),"Descrição do novo serviço",s.map(|v|v.description.as_str()).unwrap_or_default(),"text",false,400)}
                {select(&select_unit,"Unidade do novo serviço",&unit,[MeasureUnit::Unit,MeasureUnit::Metre,MeasureUnit::SquareMetre,MeasureUnit::CubicMetre,
                    MeasureUnit::Kilogram,MeasureUnit::Tonne,MeasureUnit::Litre,MeasureUnit::Hour].into_iter()
                    .map(|u|(u.to_string(),u.to_string())).collect(),false)}
                {input(f,&format!("{pre}_quantity"),"Quantidade do novo serviço",s.map(|v|format_value(v.quantity)).unwrap_or_default(),"text",false,31)}
                {input(f,&format!("{pre}_price"),"Preço unitário do novo serviço",s.map(|v|format_value(v.unit_price)).unwrap_or_default(),"text",false,31)}
                {input(f,&format!("{pre}_on"),"Data do preço do novo serviço",s.map(|v|v.priced_on.to_string()).unwrap_or_default(),"date",false,10)}
                {input(f,&format!("{pre}_index"),"Fonte do índice, se aplicável",s.and_then(|v|v.index_source.as_deref()).unwrap_or_default(),"text",false,180)}
                <input type="hidden" name=components value=count.to_string()/>
                <p>"A soma dos componentes deve coincidir com o preço unitário do serviço."</p>
                {(0..count).map(|n|{
                    let price=s.and_then(|s|s.components.get(n));
                    view!{
                        <fieldset class="record-form"><legend>{format!("Componente {}",n+1)}</legend>
                            {input(f,&format!("{pre}_component_label_{n}"),"Componente do preço",price.map(|p|p.label.as_str()).unwrap_or_default(),"text",false,120)}
                            {input(f,&format!("{pre}_component_amount_{n}"),"Valor unitário do componente",price.map(|p|format_value(p.unit_amount)).unwrap_or_default(),"text",false,31)}
                        </fieldset>
                    }
                }).collect_view()}
            </fieldset>
        </details>
    }.into_any()
}

struct GroupEditor<'a> {
    work: &'a AmendmentWork,
    label: &'a str,
    old: Option<&'a GroupChange>,
    services: Vec<&'a AmendmentService>,
}
fn group_row(f: &Fields, n: usize, editor: GroupEditor<'_>) -> AnyView {
    let pre = format!("g_{n}");
    let GroupEditor {
        work,
        label,
        old,
        services,
    } = editor;
    let title = if label.is_empty() {
        format!("{} · novo grupo", work.name)
    } else {
        format!("{} · {label}", work.name)
    };
    let work_name = format!("{pre}_work");
    let group_name = format!("{pre}_name");
    let count_name = format!("{pre}_count");
    let new_count_name = format!("{pre}_new_count");
    let new_services = old
        .into_iter()
        .flat_map(|g| &g.lines)
        .filter_map(|l| {
            if let LineChange::NewService(v) = l {
                Some(v)
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    let new_count = (new_services.len() + 1).min(30);
    let old_line = |id: &str| {
        old.and_then(|g| {
            g.lines.iter().find(|l| {
                matches!(l,
        LineChange::Quantity{service,..}|LineChange::Continuous{service,..} if service==id)
            })
        })
    };
    let has_draft = f.keys().any(|key| {
        key.starts_with(&format!("{pre}_"))
            && key.ends_with("_kind")
            && !value(f, key, "").is_empty()
    }) || !value(f, &format!("{pre}_new_0_code"), "").is_empty();
    view!{
        <details open=old.is_some()||has_draft>
            <summary>{title}</summary>
            <fieldset class="record-form"><legend>"Justificativa e alterações no grupo"</legend>
                <input type="hidden" name=work_name value=work.id.to_string()/>
                {if label.is_empty(){input(f,&group_name,"Nome do novo grupo","","text",false,180)}
                    else{view!{<input type="hidden" name=group_name value=label.to_owned()/>}.into_any()}}
                {input(f,&format!("{pre}_location"),"Local da alteração",old.map(|x|x.location.as_str()).unwrap_or_default(),"text",false,300)}
                {long_text(f,&format!("{pre}_reason"),"Motivo no grupo",old.map(|x|x.reason.as_str()).unwrap_or_default(),800)}
                {long_text(f,&format!("{pre}_solution"),"Solução proposta",old.map(|x|x.solution.as_str()).unwrap_or_default(),800)}
                {long_text(f,&format!("{pre}_consequences"),"Consequências da alteração",old.map(|x|x.consequences.as_str()).unwrap_or_default(),800)}
                <input type="hidden" name=count_name value=services.len().to_string()/>
                {services.into_iter().enumerate().map(|(i,s)|service_row(f,&format!("{pre}_{i}"),s,old_line(&s.id))).collect_view()}
                <input type="hidden" name=new_count_name value=new_count.to_string()/>
                {(0..new_count).map(|i|service_add(f,&format!("{pre}_new_{i}"),new_services.get(i).copied(),i+1)).collect_view()}
            </fieldset>
        </details>
    }.into_any()
}
fn document_options(c: &AmendmentContract) -> Vec<(String, String)> {
    c.works
        .iter()
        .flat_map(|w| w.documents.iter())
        .fold(BTreeMap::new(), |mut out, d: &VerifiedDocument| {
            out.insert(
                format!("{}:{}", d.reference.id, d.reference.version),
                format!("{} · revisão {}", d.name, d.reference.version),
            );
            out
        })
        .into_iter()
        .collect()
}

struct Editor<'a> {
    page: &'a AmendmentPage,
    contract: &'a AmendmentContract,
    ctx: &'a ReliabilityScope,
    key: &'a str,
    raw: &'a Fields,
    detail: Option<&'a AmendmentDetail>,
}

fn editor(p: Editor<'_>) -> AnyView {
    let Editor {
        page,
        contract: c,
        ctx,
        key,
        raw,
        detail,
    } = p;
    let opening = detail.is_none();
    let operation = if opening { "open" } else { "edit" };
    let empty = Fields::new();
    let f = if raw.get("action").is_some_and(|v| v == operation) {
        raw
    } else {
        &empty
    };
    let old = detail.map(|d| &d.snapshot.input);
    let works = c.works.iter().filter(|w| w.may_propose).collect::<Vec<_>>();
    let group_rows = works
        .iter()
        .flat_map(|w| {
            let w = *w;
            let names = w
                .services
                .iter()
                .map(|s| s.group.as_str())
                .chain(
                    old.into_iter()
                        .flat_map(|o| o.groups.iter())
                        .filter(|g| g.work == w.id)
                        .map(|g| g.group.as_str()),
                )
                .chain([""])
                .collect::<BTreeSet<_>>();
            names.into_iter().map(move |name| GroupEditor {
                work: w,
                label: name,
                old: old.and_then(|o| o.groups.iter().find(|g| g.work == w.id && g.group == name)),
                services: w.services.iter().filter(|s| s.group == name).collect(),
            })
        })
        .collect::<Vec<_>>();
    let count = group_rows.len();
    let title = if opening {
        "Preparar uma proposta"
    } else {
        "Editar efeitos e justificativas"
    };
    let available_docs = document_options(c);
    let deadline = old.and_then(|old| old.time.as_ref());
    let doc_default = |reference: canteiro_domain::measurement_review::EvidenceDocument| {
        format!("{}:{}", reference.id, reference.version)
    };
    let docs = old.map(|o| o.documents.as_slice()).unwrap_or_default();
    let documents_count = docs.len().saturating_add(2).min(30);
    view!{
        <details class="foundation-card" open=f.get("action").is_some()>
            <summary>{title}</summary>
            <form method="post" action=ACTION class="record-form" aria-label=title>
                {post_fields(ctx,&page.csrf,key,c,detail)}
                {input(f,"title","Assunto do pré-aditivo",old.map(|o|o.title.as_str()).unwrap_or_default(),"text",true,180)}
                {input(f,"on","Data da proposta",old.map(|o|o.on).unwrap_or(page.today),"date",true,10)}
                {long_text(f,"reason","Motivo geral",old.map(|o|o.reason.as_str()).unwrap_or_default(),1000)}
                {input(f,"declared","Saldo líquido informado (R$)",old.map(|o|format_value(o.declared_delta)).unwrap_or_else(||"0,00".into()),"text",true,30)}
                <p>"Indique apenas os serviços que mudam. Para reduzir uma quantidade pelo delta, informe o sinal negativo. Prazo de serviço contínuo é calculado separadamente."</p>
                <input type="hidden" name="group_count" value=count.to_string()/>
                {group_rows.into_iter().enumerate().map(|(i,g)|group_row(f,i,g)).collect_view()}
                <details open=deadline.is_some()||f.keys().any(|k| k.starts_with("term_to_")&&!value(f,k,"").is_empty())>
                    <summary>"Prorrogação de execução ou vigência"</summary>
                    <p>"Preencha um novo término somente quando houver mudança. Para mudar a execução, anexe a memória e o cronograma atualizado. A vigência não se modifica pela simples alteração da execução."</p>
                    <input type="hidden" name="work_count" value=works.len().to_string()/>
                    {works.iter().enumerate().map(|(i,w)|{
                        let scope=format!("term_work_{i}");
                        let current=deadline.and_then(|p|p.execution.iter().find(|e|e.work==w.id)).map(|e|e.new_execution_end.to_string()).unwrap_or_default();
                        view!{<input type="hidden" name=scope value=w.id.to_string()/>{input(f,&format!("term_to_{i}"),&format!("Novo término da execução de {}",w.name),current,"date",false,10)}}
                    }).collect_view()}
                    {input(f,"validity","Novo fim da vigência contratual",deadline.and_then(|t|t.new_valid_until).map(|d|d.to_string()).unwrap_or_default(),"date",false,10)}
                    {long_text(f,"term_reason","Justificativa da prorrogação",deadline.map(|t|t.reason.as_str()).unwrap_or_default(),1000)}
                    {select("term_memory","PDF da memória de prazo",&value(f,"term_memory",deadline.map(|t|doc_default(t.memory)).unwrap_or_default()),available_docs.clone(),false)}
                    {select("schedule","PDF do cronograma atualizado",&value(f,"schedule",deadline.and_then(|t|t.updated_schedule).map(doc_default).unwrap_or_default()),available_docs.clone(),false)}
                </details>
                <details open=!docs.is_empty()>
                    <summary>"Documentos da proposta"</summary>
                    <input type="hidden" name="document_count" value=documents_count.to_string()/>
                    {(0..documents_count).map(|i|{
                        let name=format!("document_{i}");
                        select(&name,&format!("PDF de apoio {}",i+1),&value(f,&name,docs.get(i).copied().map(doc_default).unwrap_or_default()),
                               available_docs.clone(),false)
                    }).collect_view()}
                </details>
                <button type="submit" name="action" value=operation class="primary-button">"Salvar proposta em conferência"</button>
            </form>
        </details>
    }.into_any()
}

fn dossier(c: &AmendmentContract, d: &AmendmentDetail) -> AnyView {
    let snap = &d.snapshot;
    let calc = &snap.calculation;
    let locked = c.version != d.contract_version;
    view!{
        <article class="foundation-card">
            <h2>{d.summary.title.clone()}</h2>
            <p class="record-status">{format!("Variação {} · revisão {} · {}",d.summary.variation,d.summary.version,d.summary.state.label())}</p>
            <p>{format!("Data do ato {}. Regra de decisão: {}.",display_date(snap.input.on),calc.route.label())}</p>
            <p>{snap.input.reason.clone()}</p>
            {d.prior.map(|prior|view!{<a href=link(c.id,Some(prior))>"Consultar a variação anterior preservada"</a>})}
            {locked.then(||view!{<p class="record-notice">"O contrato mudou desde esta comparação. Salve novamente ou crie uma variação antes de enviar à decisão."</p>})}
            <h3>"Comparação de valores"</h3>
            <dl aria-label="Efeitos da proposta">
                <dt>"Valor atual"</dt><dd>{money(calc.current_total)}</dd>
                <dt>"Acréscimos"</dt><dd>{money(calc.impact.increase())}{calc.increase_percent.map(|p|format!(" · {}%",format_value(p)))}</dd>
                <dt>"Supressões"</dt><dd>{money(calc.impact.decrease())}{calc.reduction_percent.map(|p|format!(" · {}%",format_value(p)))}</dd>
                <dt>"Saldo líquido calculado"</dt><dd>{money(calc.net_change)}</dd>
                <dt>"Saldo informado"</dt><dd>{money(calc.declared_delta)}</dd>
                <dt>"Diferença do saldo informado"</dt><dd>{money(calc.declared_difference)}</dd>
                <dt>"Valor projetado se formalizada"</dt><dd>{money(calc.proposed_total)}</dd>
            </dl>
            <h3>"Prazos"</h3>
            <p>{format!("Vigência de {} para {} · {} dias acrescentados",display_date(calc.previous_valid_until),display_date(calc.proposed_valid_until),calc.validity_added_days)}</p>
            {calc.deadlines.iter().map(|scope|{
                let name=c.works.iter().find(|w|w.id==scope.work).map(|w|w.name.as_str()).unwrap_or("Obra da proposta");
                view!{
                    <p>{format!("{name} · execução de {} para {} · prazo original {} dias, anterior {} dias, acréscimo {} dias, projetado {} dias",
                        display_date(scope.previous_end),display_date(scope.proposed_end),scope.original_days,scope.previous_days,scope.added_days,scope.proposed_days)}</p>
                }
            }).collect_view()}
            <h3>"Serviços alterados"</h3>
            <div class="record-cards">
            {calc.lines.iter().map(|row|{
                let quantity=format!("{} → {} {} · variação {}",format_value(row.before_quantity),format_value(row.after_quantity),row.unit,format_value(row.delta_quantity));
                let change=format!("{} → {} · delta {}",money(row.before),money(row.after),money(row.delta));
                view!{
                    <section class="record-summary"><h4>{format!("{} · {}",row.group,row.label)}</h4>
                        <p>{row.mode.clone()}</p><p>{quantity}</p><p>{change}</p>
                        <p>{format!("Preço R$ {} em {} · execução reconhecida {}",format_value(row.unit_price),display_date(row.price_on),format_value(row.recognized_floor))}</p>
                        {row.proportional_days.zip(row.proportional_quantity).map(|((base,days),q)|view!{
                            <p>{format!("Prorrogação de {days} dias sobre a base de {base} dias, equivalente a {} {}. Separado do acréscimo de escopo.",format_value(q),row.unit)}</p>
                        })}
                    </section>
                }
            }).collect_view()}
            </div>
            <h3>"Justificativas por grupo"</h3>
            {snap.input.groups.iter().map(|g|{
                let name=c.works.iter().find(|w|w.id==g.work).map(|w|w.name.as_str()).unwrap_or("Obra da proposta");
                view!{
                    <details><summary>{format!("{name} · {}",g.group)}</summary>
                        <dl><dt>"Local"</dt><dd>{g.location.clone()}</dd><dt>"Motivo"</dt><dd>{g.reason.clone()}</dd>
                            <dt>"Solução"</dt><dd>{g.solution.clone()}</dd><dt>"Consequências"</dt><dd>{g.consequences.clone()}</dd></dl>
                    </details>
                }
            }).collect_view()}
            {snap.input.time.as_ref().map(|t|view!{<p>{format!("Motivo da prorrogação: {}",t.reason)}</p>})}
            {(!snap.documents.is_empty()).then(||view!{
                <h3>"Documentos da revisão"</h3><ul>{snap.documents.iter().map(|d|view!{
                    <li>{format!("{} · revisão {}",d.name,d.reference.version)}</li>
                }).collect_view()}</ul>
            })}
            {snap.policy.as_ref().map(|p|view!{
                <p>{format!("Política de rotas revisão {} · {} decisão(ões) requerida(s) · {} registrada(s)",p.version,p.required,snap.decisions.len())}</p>
            })}
            {(!snap.commissions.is_empty()).then(||view!{
                <details><summary>"Comissões da proposta"</summary><ul>{snap.commissions.iter().map(|p|{
                    let name=c.works.iter().find(|w|w.id==p.work).map(|w|w.name.as_str()).unwrap_or("Obra da proposta");
                    view!{<li>{format!("{name} · revisão {}",p.version)}
                        <ul>{p.commission.members.iter().map(|m|view!{<li>{format!("{} · {} · {}",m.name,m.assignment.role.label(),m.responsibility_number)}</li>}).collect_view()}</ul>
                    </li>}
                }).collect_view()}</ul></details>
            })}
            <details><summary>"Histórico de atos e decisões"</summary><ol>{d.history.iter().map(|h|view!{
                <li>{format!("Revisão {} · {} · {} · {}",h.revision,h.state.label(),display_instant(&h.time),h.reason)}</li>
            }).collect_view()}</ol></details>
            {d.summary.state.eligible_for_instrument().then(||view!{
                <p class="scope-note">"Proposta liberada para o futuro instrumento, ainda sem mudar prazo, valor ou saldo contratado."</p>
            })}
        </article>
    }.into_any()
}

pub fn page(data: &AmendmentPage, raw: &Fields, message: Option<&str>, keys: &[String]) -> String {
    let empty = Fields::new();
    let current_context = !context_changed(raw, data.context.as_ref());
    let stale_record = raw.get("contract_version").is_some_and(|v| {
        data.detail.as_ref().is_none_or(|c| {
            v != &c.version.to_string()
                || raw.get("expected").is_some_and(|expected| {
                    c.selected
                        .as_ref()
                        .is_none_or(|s| expected != &s.summary.version.to_string())
                })
        })
    });
    let fields = if !current_context || stale_record {
        &empty
    } else {
        raw
    };
    let choice = data
        .detail
        .as_ref()
        .map(|d| d.id.to_string())
        .unwrap_or_default();
    let options = data
        .contracts
        .iter()
        .map(|c| (c.id.to_string(), c.label.clone()))
        .collect();
    let chosen=data.detail.as_ref().zip(data.context.as_ref()).map(|(c,ctx)|{
        let selected=c.selected.as_ref();
        view!{
            <section class="foundation-card"><h2>{c.name.clone()}</h2>
            <p>{format!("Instrumento formalizado · revisão {}",c.version)}</p>
            {(!c.general_policy).then(||view!{<p>"A regra geral para aprovar alterações ainda não foi configurada em Acessos."</p>})}
            {(!c.may_propose).then(||view!{<p>"Para propor, solicite permissão no contrato e em cada obra afetada."</p>})}
            </section>
            {c.may_configure.then(||route_policy(c,ctx,&data.csrf,&keys[0],fields))}
            {c.works.iter().take(120).enumerate().filter_map(|(i,w)|w.commission.as_ref().map(|r|
                commission_config(Editor{page:data,contract:c,ctx,key:&keys[6+i],raw:fields,detail:selected},w,r)
            )).collect_view()}
            {selected.map(|d|dossier(c,d))}
            {selected.filter(|d|!d.decision_grants.is_empty()).map(|d|{
                let options=d.decision_grants.iter().enumerate().map(|(i,g)|(format!("{}:{}",g.id,g.version),format!("Vínculo de aprovação {}",i+1))).collect::<Vec<_>>();
                let single=if options.len()==1{options.first().map(|v|v.0.as_str()).unwrap_or_default()}else{""};
                view!{
                    <form method="post" action=ACTION class="foundation-card record-form" aria-label="Decisão da proposta">
                        {post_fields(ctx,&data.csrf,&keys[1],c,Some(d))}
                        <h2>"Decidir sobre esta revisão"</h2>
                        <p>"A decisão não formaliza um aditivo nem modifica o contrato. Para rejeitar, indique o que precisa ser corrigido."</p>
                        {select("grant","Vínculo autorizado",&value(fields,"grant",single),options,true)}
                        {input(fields,"decision_reason","Motivo da decisão","","text",true,500)}
                        <div class="record-actions">
                            <button class="primary-button" type="submit" name="action" value="approve">"Registrar aprovação"</button>
                            <button class="secondary-button" type="submit" name="action" value="reject">"Rejeitar esta revisão"</button>
                        </div>
                    </form>
                }
            })}
            {selected.filter(|d|d.may_edit).map(|d|view!{
                {editor(Editor{page:data,contract:c,ctx,key:&keys[2],raw:fields,detail:Some(d)})}
                <form action=ACTION method="post" class="foundation-card record-form" aria-label="Enviar proposta à alçada">
                    {post_fields(ctx,&data.csrf,&keys[3],c,Some(d))}
                    <p>"Após o envio, nenhuma edição direta desta proposta é permitida. Revise as quantidades e os valores antes de enviar."</p>
                    <button class="primary-button" type="submit" name="action" value="submit">"Enviar para aprovação"</button>
                </form>
            })}
            {selected.filter(|d|d.may_vary).map(|d|view!{
                <form action=ACTION method="post" class="foundation-card record-form" aria-label="Criar variação">
                    {post_fields(ctx,&data.csrf,&keys[4],c,Some(d))}
                    <p>"A nova variação copia a proposta e seus documentos. Decisões anteriores não valem para ela."</p>
                    <button class="secondary-button" type="submit" name="action" value="vary">"Criar variação em conferência"</button>
                </form>
            })}
            {(c.may_propose && selected.is_none()).then(||editor(Editor{page:data,contract:c,ctx,key:&keys[5],raw:fields,detail:None}))}
            <section class="foundation-card"><h2>"Propostas deste contrato"</h2>
                {c.proposals.is_empty().then(||view!{<p>"Nenhuma proposta visível para este contrato."</p>})}
                <ul>{c.proposals.iter().map(|p|view!{<li><a href=link(c.id,Some(p.id))>{format!("{} · variação {} · {}",p.title,p.variation,p.state.label())}</a></li>}).collect_view()}</ul>
                {selected.map(|_|view!{<a class="secondary-button" href=link(c.id,None)>"Voltar às propostas"</a>})}
            </section>
        }
    });
    shell(
        "Pré-aditivos",
        view! {
            <header class="record-heading"><h1>"Pré-aditivos"</h1><p>{data.organization.clone()}</p>
                <p>"Compare escopo, valor e prazo antes de formalizar qualquer alteração."</p>
            </header>
            {message.map(|m|view!{<p class="record-notice" role="alert">{m.to_owned()}</p>})}
        {(stale_record&&current_context).then(||view!{
            <details class="foundation-card" open><summary>"Seu texto anterior para conferir e copiar"</summary>
                <p>"A referência mudou. Estes textos não foram reaplicados automaticamente."</p>
                <ul>{raw.iter().filter(|(k,v)|!v.trim().is_empty()&&(matches!(k.as_str(),"title"|"reason"|"declared"|"decision_reason")
                    ||["_location","_reason","_solution","_consequences","_amount","_description"].iter().any(|s|k.ends_with(s))))
                    .map(|(_,v)|view!{<li class="record-prewrap">{v.clone()}</li>}).collect_view()}</ul>
            </details>
        })}
            {data.context.as_ref().map(|_|view!{
                <form class="foundation-card record-form" method="get" action=PAGE aria-label="Escolher contrato formalizado">
                    {select("contrato","Contrato formalizado",&choice,options,true)}
                    <button class="secondary-button" type="submit">"Consultar propostas"</button>
                </form>
            })}
            {data.context.is_none().then(||view!{<p>"Selecione uma empresa para consultar as propostas."</p><a href="/organizacoes">"Escolher empresa"</a>})}
            {chosen}
        },
    )
}
