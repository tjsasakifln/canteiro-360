use super::*;
use canteiro_contracts::reliability::ReliabilityScope;

pub fn url(context: &ReliabilityScope, scope: &str) -> String {
    format!(
        "/orcamentos/revisoes?organization_id={}&context_version={}&scope_id={scope}",
        context.organization_id, context.context_version
    )
}
fn query_value(s: &str) -> String {
    use std::fmt::Write as _;
    s.bytes().fold(String::new(), |mut result, byte| {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            result.push(char::from(byte));
        } else {
            let _ = write!(result, "%{byte:02X}");
        }
        result
    })
}
fn fieldset(
    context: &ReliabilityScope,
    scope: &str,
    version: i64,
    csrf: &str,
    action: &'static str,
) -> impl IntoView + use<> {
    view! {
        <input type="hidden" name="organization_id" value=context.organization_id.clone()/>
        <input type="hidden" name="context_version" value=context.context_version.to_string()/>
        <input type="hidden" name="scope_id" value=scope.to_owned()/>
        <input type="hidden" name="expected_version" value=version.to_string()/>
        <input type="hidden" name="csrf" value=csrf.to_owned()/>
        <input type="hidden" name="action" value=action/>
    }
}
fn heading(change: &BudgetWorkflowAction) -> &'static str {
    match change {
        BudgetWorkflowAction::Duplicate => "Duplicar mantendo preços",
        BudgetWorkflowAction::Refresh { .. } => "Criar revisão com preços atualizados",
        BudgetWorkflowAction::Index { .. } => "Aplicar índice aos serviços",
        BudgetWorkflowAction::CreateVariation { .. } => "Criar variação de escopo",
        BudgetWorkflowAction::BeginReview { .. } => "Iniciar conferência",
        BudgetWorkflowAction::Finalize => "Finalizar conferência",
        BudgetWorkflowAction::RequestApproval { .. } => "Solicitar decisão de alçada",
        BudgetWorkflowAction::Approve { .. } => "Aprovar orçamento",
        BudgetWorkflowAction::ReturnToReview => "Devolver para conferência",
        BudgetWorkflowAction::Deapprove => "Desaprovar orçamento",
    }
}

pub fn page(
    ctx: EstimatingContext,
    choices: BudgetWorkflowChoices,
    message: Option<String>,
    draft: Option<&std::collections::BTreeMap<String, String>>,
) -> String {
    let retained = |name: &str| {
        draft
            .and_then(|data| data.get(name))
            .cloned()
            .unwrap_or_default()
    };
    let retained_action = retained("action");

    let scope = choices.budget.scope_id.clone();
    let version = choices.budget.version;
    let Some(context) = ctx.context else {
        return shell(
            "Revisões e aprovação",
            view! {<p>"Selecione a empresa ativa para consultar o orçamento."</p>},
        );
    };
    let current = choices.budget.snapshot.status;
    let (name, edit, review, approve) = ctx.scopes.iter().find(|s| s.id == scope).map_or_else(
        || (String::from("Orçamento"), false, false, false),
        |s| (s.name.clone(), s.can_edit, s.can_review, s.can_approve),
    );
    let state = match current {
        BudgetState::Draft => "Rascunho",
        BudgetState::Review => "Em conferência",
        BudgetState::Finalized => "Finalizado",
        BudgetState::Approved => "Aprovado",
    };
    let form_path = "/orcamentos/revisoes/conferir";
    let all_catalogs=ctx.catalogs.iter().filter(|c|c.scope_id==scope).map(|c|{
        let value=serde_json::to_string(&BudgetEditionChoice {catalog_id:c.catalog_id.clone(),edition:c.edition}).unwrap_or_default();
        view!{<option selected={retained("edition")==value} value=value>{format!("{} · edição {} · {}",c.catalog_id,c.edition,c.source.competence)}</option>}
    }).collect_view();
    let works = choices
        .works
        .into_iter()
        .map(|(id, label)| view! {<option selected={retained("work_id")==id} value=id>{label}</option>})
        .collect_view();
    let professionals = choices
        .professionals
        .into_iter()
        .map(|(id, label)| view! {<option selected={retained("professional")==id} value=id>{label}</option>})
        .collect_view();
    let required_selection = || {
        choices
            .obligations
            .iter()
            .map(|(id, label)| {
                view! {
                    <option selected={retained("obligation")==id.to_string()} value=id.to_string()>{label.clone()}</option>
                }
            })
            .collect_view()
    };
    let prepared_options = required_selection();
    let approval_options = required_selection();
    let scope_rows = choices
        .budget
        .snapshot
        .variations
        .iter()
        .map(|v| {
            view! {
                <li>{format!("{} · {}",v.id,v.scope)}</li>
            }
        })
        .collect_view();
    let price = choices
        .budget
        .snapshot
        .summarize()
        .ok()
        .map(|s| s.total.to_string())
        .unwrap_or_else(|| "Não conferido".into());
    let schedule = choices.budget.snapshot.schedule.as_ref().map_or_else(
        || "Cronograma não definido".into(),
        |s| {
            format!(
                "Início {} · {} dias de prazo · {} períodos",
                s.starts_on,
                s.deadline_days,
                s.periods.len()
            )
        },
    );
    let history_href = format!(
        "/api/estimating/budget/{scope}/history?organization_id={}&context_version={}",
        context.organization_id, context.context_version
    );
    let origin = choices.budget.origin.map(|origin| {
        let documents = origin
            .documents
            .into_iter()
            .map(|d| {
                view! {
                    <li>{format!("{} · versão {}",d.name,d.version)}</li>
                }
            })
            .collect_view();
        let catalogs = origin
            .catalogs
            .into_iter()
            .map(|(id, edition, competence)| {
                view! {
                    <li>{format!("{id} · edição {edition} · competência {competence}")}</li>
                }
            })
            .collect_view();
        view! {
            <details>
                <summary>{format!("Origem: revisão {}",origin.revision)}</summary>
                <p>"Anexos preservados na revisão de origem"</p>
                <ul>{documents}</ul>
                <p>"Fontes de preço selecionadas nesta revisão"</p>
                <ul>{catalogs}</ul>
            </details>
        }
    });
    let approval_href = format!(
        "/api/estimating/budget/workflow/approval?organization_id={}&context_version={}&scope_id={scope}&version={version}",
        context.organization_id, context.context_version
    );
    let record = choices.approval.map(|artifact| {
        let name = artifact.content["review"]["responsible"]["name"]
            .as_str()
            .unwrap_or("Não identificado")
            .to_owned();
        let obligation = artifact.content["review"]["obligation"]["number"]
            .as_str()
            .unwrap_or("Não informada")
            .to_owned();
        let docs = artifact.content["review"]["documents"]
            .as_array()
            .map_or_else(Vec::new, |rows| {
                rows.iter()
                    .map(|d| {
                        format!(
                            "{} · versão {}",
                            d["name"].as_str().unwrap_or("Documento"),
                            d["version"].as_i64().unwrap_or_default()
                        )
                    })
                    .collect::<Vec<_>>()
            })
            .into_iter()
            .map(|d| view! {<li>{d}</li>})
            .collect_view();
        view! {
            <section class="record-summary">
                <h3>"Resumo aprovado"</h3>
                <p>{format!("Aprovação {}",artifact.approval_id)}</p>
                <p>{format!("Responsável técnico: {name} · ART/RRT {obligation}")}</p>
                <p>"Identificador de integridade do orçamento e anexos"</p>
                <code style="overflow-wrap:anywhere">{artifact.approved_hash}</code>
                <ul>{docs}</ul>
                <a href=approval_href>"Consultar resumo original e dados de integridade"</a>
            </section>
        }
    });
    shell(
        "Revisões e aprovação de orçamento",
        view! {
            <div class="record-page">
                <p><a href="/orcamentos">"Voltar aos orçamentos"</a></p>
                <h2>{name}</h2>
                <p>{format!("Revisão {version} · {state} · R$ {price}")}</p>
                <p>{schedule}</p>
                {origin}
                <p><a href=history_href>"Consultar histórico das revisões"</a></p>
                <details><summary>"Variações e escopo"</summary><ul>{scope_rows}</ul></details>
                {message.map(|m|view!{<p class="record-status" role="status">{m}</p>})}
                {record}
                {edit.then(||view! {
                    <section class="record-summary">
                        <h3>"Revisão de preços"</h3>
                        <p>"As revisões anteriores, seus anexos e aprovações permanecem no histórico."</p>
                        <form action=form_path method="post" class="record-form">
                            {fieldset(&context,&scope,version,&ctx.csrf,"duplicate")}
                            <button type="submit" class="secondary-button">"Duplicar mantendo preços"</button>
                        </form>
                        <form action=form_path method="post" class="record-form">
                            {fieldset(&context,&scope,version,&ctx.csrf,"refresh")}
                            <label class="record-field"><span>"Edição publicada para atualizar os preços"</span>
                                <select name="edition" required=true><option value="">"Selecione a edição"</option>{all_catalogs}</select>
                            </label>
                            <button type="submit" class="secondary-button">"Conferir revisão com preços atualizados"</button>
                        </form>
                        {current.is_editable().then(||view! {
                            <details open={retained_action=="index"}><summary>"Aplicar índice"</summary>
                                <form action=form_path method="post" class="record-form">
                                    {fieldset(&context,&scope,version,&ctx.csrf,"index")}
                                    <label class="record-field"><span>"Índice ou fator adotado"</span><input name="source" value=retained("source") maxlength="120" required=true/></label>
                                    <label class="record-field"><span>"Competência (AAAA-MM)"</span><input name="competence" value=retained("competence") type="month" required=true/></label>
                                    <label class="record-field"><span>"Fator multiplicador (exemplo 1,10)"</span><input name="factor" value=retained("factor") inputmode="decimal" maxlength="26" required=true/></label>
                                    <fieldset>
                                        <legend>"Serviços atingidos"</legend>
                                        <label><input type="radio" name="reach" value="selected" checked={retained("reach")=="selected"} required=true/>"Somente os serviços informados abaixo"</label>
                                        <label><input type="radio" name="reach" value="all" checked={retained("reach")=="all"} required=true/>"Todos os serviços desta revisão"</label>
                                    </fieldset>
                                    <label class="record-field"><span>"Identificadores dos serviços, separados por vírgula"</span><input name="line_ids" value=retained("line_ids") maxlength="10000"/></label>
                                    <button class="secondary-button" type="submit">"Conferir alcance e valores"</button>
                                </form>
                            </details>
                            <details open={retained_action=="variation"}><summary>"Criar variação de escopo"</summary>
                                <form action=form_path method="post" class="record-form">
                                    {fieldset(&context,&scope,version,&ctx.csrf,"variation")}
                                    <label class="record-field"><span>"Identificador da nova variação"</span><input name="variation_id" value=retained("variation_id") maxlength="120" required=true/></label>
                                    <label class="record-field"><span>"Obra da nova variação"</span><select name="work_id" required=true><option value="">"Selecione a obra"</option>{works}</select></label>
                                    <label class="record-field"><span>"Escopo da nova variação"</span><input name="variation_scope" value=retained("variation_scope") maxlength="500" required=true/></label>
                                    <button type="submit" class="secondary-button">"Conferir nova variação"</button>
                                </form>
                            </details>
                        })}
                    </section>
                })}
                {(review && current==BudgetState::Draft).then(||view!{
                    <form action=form_path method="post" class="record-form">
                        {fieldset(&context,&scope,version,&ctx.csrf,"begin_review")}
                        <label class="record-field"><span>"Elaborador responsável pelo orçamento"</span>
                            <select name="professional" required=true><option value="">"Selecione o responsável técnico"</option>{professionals}</select>
                        </label>
                        <p>"A ART ou RRT de orçamento pode ser conferida depois da finalização, mas é obrigatória para aprovar neste fluxo."</p>
                        <button type="submit" class="primary-button">"Conferir início da revisão"</button>
                    </form>
                })}
                {(review && current==BudgetState::Review).then(||view!{
                    <form action=form_path method="post" class="record-form">
                        {fieldset(&context,&scope,version,&ctx.csrf,"finalize")}
                        <button type="submit" class="primary-button">"Conferir pendências e finalizar"</button>
                    </form>
                })}
                {(review && current==BudgetState::Finalized).then(||view!{
                    <form action=form_path method="post" class="record-form">
                        {fieldset(&context,&scope,version,&ctx.csrf,"request_approval")}
                        <label class="record-field"><span>"ART ou RRT confirmada para orçamento"</span>
                            <select name="obligation" required=true><option value="">"Selecione o registro"</option>{prepared_options}</select>
                        </label>
                        <p><a href="/obrigacoes">"Consultar ou registrar ART/RRT"</a></p>
                        <button type="submit" class="primary-button">"Conferir pedido de alçada"</button>
                    </form>
                    <form action=form_path method="post" class="record-form">
                        {fieldset(&context,&scope,version,&ctx.csrf,"return_to_review")}
                        <button type="submit" class="secondary-button">"Devolver para conferência"</button>
                    </form>
                })}
                {(approve && current==BudgetState::Finalized).then(||view!{
                    <form action=form_path method="post" class="record-form">
                        {fieldset(&context,&scope,version,&ctx.csrf,"approve")}
                        <label class="record-field"><span>"ART ou RRT vinculada ao pedido decidido"</span>
                            <select name="obligation" required=true><option value="">"Selecione o registro usado no pedido"</option>{approval_options}</select>
                        </label>
                        <a href="/permissoes">"Abrir Acessos e decisões"</a>
                        <button type="submit" class="primary-button">"Conferir aprovação do orçamento"</button>
                    </form>
                })}
                {(approve && current==BudgetState::Approved).then(||view!{
                    <form action=form_path method="post" class="record-form">
                        {fieldset(&context,&scope,version,&ctx.csrf,"deapprove")}
                        <button type="submit" class="secondary-button">"Conferir desaprovação"</button>
                    </form>
                })}
            </div>
        },
    )
}

pub fn preview_page(preview: BudgetWorkflowPreview, json: String, csrf: &str, key: &str) -> String {
    preview_error_page(preview, json, csrf, key, "", "")
}
pub fn preview_error_page(
    preview: BudgetWorkflowPreview,
    json: String,
    csrf: &str,
    key: &str,
    reason: &str,
    error: &str,
) -> String {
    let label = heading(&preview.input.change);
    let back = url(&preview.input.context, &preview.input.scope_id);
    let has_error = !error.is_empty();
    let csrf = csrf.to_owned();
    let key = key.to_owned();
    let reason = reason.to_owned();
    let error = error.to_owned();
    let rows=preview.price_differences.into_iter().map(|row|view!{
        <li>{format!("{} · {} · R$ {} → R$ {}",row.line_id,row.description,row.before,row.after)}</li>
    }).collect_view();
    let query = format!(
        "organization_id={}&context_version={}&scope_id={}",
        preview.input.context.organization_id,
        preview.input.context.context_version,
        preview.input.scope_id
    );
    let scope_rows = preview
        .variation_scopes
        .into_iter()
        .map(|scope| view! {<li>{scope}</li>})
        .collect_view();
    let findings = preview
        .findings
        .into_iter()
        .map(|finding| {
            let correction = finding
                .line_id
                .as_ref()
                .map(|line| {
                    (
                        format!(
                            "/orcamentos/servicos/editar?{query}&item_id={}",
                            query_value(line)
                        ),
                        "Conferir o serviço",
                    )
                })
                .or_else(|| match finding.correction.as_deref() {
                    Some("schedule") => Some(("/orcamentos".into(), "Conferir o cronograma")),
                    Some("obligation") => Some(("/obrigacoes".into(), "Conferir ART/RRT")),
                    Some("professional") => {
                        Some(("/cadastros".into(), "Conferir cadastro profissional"))
                    }
                    Some("structure") => {
                        Some(("/orcamentos".into(), "Conferir serviços e variações"))
                    }
                    _ => None,
                });
            view! {
                <li><strong>{finding.severity}</strong>{format!(" · {}",finding.message)}
                    {correction.map(|(url,label)|view!{<span>" "<a href=url>{label}</a></span>})}
                </li>
            }
        })
        .collect_view();
    shell(
        label,
        view! {
            <div class="record-page">
                <p><a href=back>"Voltar à revisão do orçamento"</a></p>
                <h2>{label}</h2>
                <p>{format!("Revisão de origem {}",preview.input.expected_version)}</p>
                <p>{format!("Valor anterior R$ {} · Valor após a ação R$ {}",preview.before_total,preview.after_total)}</p>
                <p>{preview.schedule_days.map_or_else(
                    ||"Cronograma ainda não definido.".to_owned(),
                    |days|format!("Prazo orçamentário: {days} dias.")
                )}</p>
                <details><summary>"Escopo previsto"</summary><ul>{scope_rows}</ul></details>
                {preview.authority_request_id.map(|id|view!{
                    <p>{format!("Pedido de alçada {id}")}" · "<a href="/permissoes">"Acessos e decisões"</a></p>
                })}
                {preview.responsible_name.map(|name|view!{<p>{format!("Responsável técnico: {name}")}</p>})}
                {has_error.then(|| view!{<p role="alert" class="record-status">{error}</p>})}
                <ul>{findings}</ul>
                {(preview.changed_lines>0).then(||view!{
                    <details open=true><summary>{format!("{} serviços com preço alterado",preview.changed_lines)}</summary><ul>{rows}</ul></details>
                })}
                {preview.can_apply.then(||view!{
                    <form action="/orcamentos/revisoes/confirmar" method="post" class="record-form">
                        <input type="hidden" name="preview" value=json/>
                        <input type="hidden" name="preview_digest" value=preview.preview_digest/>
                        <input type="hidden" name="operation_key" value=key/>
                        <input type="hidden" name="csrf" value=csrf/>
                        <label class="record-field"><span>"Motivo para registrar no histórico"</span><input name="reason" value=reason minlength="2" maxlength="500" required=true/></label>
                        <label class="record-field"><input type="checkbox" name="confirmed" value="yes" required=true/>
                            <span>"Conferi a revisão, o alcance e o valor apresentados."</span>
                        </label>
                        <button type="submit" class="primary-button">{label}</button>
                    </form>
                })}
            </div>
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preview(can_apply: bool) -> BudgetWorkflowPreview {
        let total = "20.00".parse().unwrap();
        BudgetWorkflowPreview {
            input: BudgetWorkflowPreviewInput {
                context: ReliabilityScope {
                    organization_id: "a".into(),
                    context_version: 4,
                },
                scope_id: "b".into(),
                expected_version: 3,
                change: BudgetWorkflowAction::Finalize,
            },
            preview_digest: "commitment".into(),
            before_total: total,
            after_total: total,
            changed_lines: 0,
            price_differences: vec![],
            findings: vec![BudgetWorkflowFinding {
                severity: "Impede finalizar".into(),
                message: "Conferir a composição".into(),
                line_id: Some("x&<teste>".into()),
                correction: None,
            }],
            responsible_name: Some("Pessoa responsável".into()),
            linked_contract: false,
            can_apply,
            schedule_days: Some(30),
            variation_scopes: vec!["Ampliação do laboratório".into()],
            authority_request_id: None,
        }
    }

    #[test]
    fn budget_review_previews_exact_scope_and_only_offers_valid_confirmation() {
        let html = preview_page(preview(false), "{}".into(), "safe", "attempt");
        assert!(html.contains("Revisão de origem 3"));
        assert!(html.contains("Prazo orçamentário: 30 dias"));
        assert!(html.contains("Ampliação do laboratório"));
        assert!(html.contains("item_id=x%26%3Cteste%3E"));
        assert!(!html.contains("/orcamentos/revisoes/confirmar"));
        let html = preview_error_page(
            preview(true),
            r#"{"quoted":"He said \"hi\""}"#.into(),
            "safe",
            "attempt",
            "Motivo com <sinal>",
            "Confira o motivo de novo",
        );
        assert!(html.contains("/orcamentos/revisoes/confirmar"));
        assert!(html.contains("Conferi a revisão, o alcance e o valor apresentados."));
        assert!(!html.contains("<sinal>"));
        assert!(html.contains("Confira o motivo de novo"));
    }
}
