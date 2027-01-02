//! Formulário nativo com edição paginada e cálculo provisório opcional no navegador.
use crate::projects::{
    context_changed, display_date, hidden, shell, shell_with_browser, text_field,
};
use canteiro_contracts::{forms::format_decimal_pt_br, measurement_workbench::*};
use canteiro_domain::{
    decimal::{ExactDecimal, Money},
    measurement_calculation::{
        AccumulatedInput, MeasurementBasisLine, MeasurementLine, MeasurementTerms,
    },
};
use leptos::prelude::*;
use std::collections::{BTreeMap, BTreeSet};

const PAGE: &str = "/privado/medicoes/quantidades";
const ACTION: &str = "/privado/medicoes/quantidades/acao";
pub const DRAFT_PAGE_SIZE: usize = 40;

pub struct PageInput<'a> {
    pub page: usize,
    pub fields: &'a BTreeMap<String, String>,
    pub notice: Option<String>,
    pub preview: Option<&'a WorkbenchPreview>,
    pub fresh_key: &'a str,
    pub group_key: &'a str,
}

fn decimal(value: impl std::fmt::Display) -> String {
    format_decimal_pt_br(&value.to_string())
}
fn money(value: Money) -> String {
    format!("R$ {}", decimal(value))
}

fn memory(
    result: Option<&MeasurementLine>,
    previous: Option<&MeasurementLine>,
) -> impl IntoView + use<> {
    let zero = Money::new(ExactDecimal::ZERO).expect("zero");
    let finalized = previous.map_or(zero, |v| v.current_amount);
    let before_amount = result.map_or(finalized, |v| v.previous_amount);
    let current_amount = result.map(|v| money(v.current_amount));
    let difference = result.and_then(|v| v.difference).map(decimal);
    let previous_qty = result
        .and_then(|v| v.previous)
        .or_else(|| previous.and_then(|v| v.current))
        .map_or_else(|| "0".into(), decimal);
    let current_qty = result.and_then(|v| v.current).map(decimal);
    let balance = result.and_then(|v| v.remaining).map(decimal);
    let period = result.map(|v| money(v.period_amount));
    let remaining_amount = result.map(|v| money(v.remaining_amount));
    // MED04: acumulado anterior vindo da implantação aceita.
    let informed = previous.is_some_and(|v| v.informed).then(|| {
        view! {<dt>"Origem do valor anterior"</dt><dd>"Informado no sistema anterior e aprovado na implantação"</dd>}
    });
    view! {
        <dl class="record-facts" aria-label="Memória do cálculo">
            <dt>"Acumulado anterior"</dt><dd>{previous_qty}</dd>
            {informed}
            {current_qty.map(|value|view!{<dt>"Acumulado atual"</dt><dd>{value}</dd>})}
            {difference.map(|value|view!{<dt>"Diferença"</dt><dd>{value}</dd>})}
            {balance.map(|value|view!{<dt>"Saldo físico"</dt><dd>{value}</dd>})}
            <dt>"Valor anterior reconhecido"</dt><dd>{money(before_amount)}</dd>
            {current_amount.map(|value|view!{<dt>"Valor atual"</dt><dd>{value}</dd>})}
            {period.map(|value|view!{<dt>"Valor no período"</dt><dd>{value}</dd>})}
            {remaining_amount.map(|value|view!{<dt>"Saldo em valor"</dt><dd>{value}</dd>})}
        </dl>
    }
}

fn detail(result: Option<&MeasurementLine>) -> impl IntoView + use<> {
    let Some(row) = result else {
        return ().into_any();
    };
    if let Some(base) = &row.incidence {
        let titles = base
            .titles
            .iter()
            .map(|entry| {
                let text = format!(
                    "{} · anterior {} · atual {}",
                    entry.title,
                    money(entry.previous_base),
                    money(entry.current_base)
                );
                view! {<li>{text}</li>}
            })
            .collect_view();
        return view! {
            <details><summary>"Títulos incluídos na incidência"</summary>
                <p>{format!("Base acumulada anterior {} e atual {}.",money(base.previous_base),money(base.current_base))}</p>
                <ul>{titles}</ul>
            </details>
        }.into_any();
    }
    if !row.stage_allocations.is_empty() {
        let rateio = row
            .stage_allocations
            .iter()
            .map(|item| {
                let residual = if item.received_residual {
                    " · recebeu resíduo de centavo"
                } else {
                    ""
                };
                let text = format!(
                    "{} · parcela no período {}{residual}",
                    item.label,
                    money(item.period_amount)
                );
                view! {<li>{text}</li>}
            })
            .collect_view();
        return view! {
            <details><summary>"Rateio interno informativo da etapa"</summary>
                <p>"Estas parcelas já fazem parte do valor da etapa. Não são cobradas novamente."</p>
                <ul>{rateio}</ul>
            </details>
        }.into_any();
    }
    ().into_any()
}

struct EditLine<'a> {
    index: usize,
    basis: &'a MeasurementBasisLine,
    result: Option<&'a MeasurementLine>,
    previous: Option<&'a MeasurementLine>,
    saved: Option<&'a AccumulatedInput>,
    fields: &'a BTreeMap<String, String>,
    allow_edit: bool,
}

fn line(r: EditLine<'_>) -> impl IntoView + use<> {
    let heading = r.basis.label.clone();
    let group = r.basis.group.clone();
    let zero = Money::new(ExactDecimal::ZERO).expect("zero");
    let prior = r
        .previous
        .and_then(|line| line.current)
        .unwrap_or(ExactDecimal::ZERO)
        .to_string();
    let historical = r
        .previous
        .map_or(zero, |line| line.current_amount)
        .to_string();
    let id_name = format!("id_{}", r.index);
    let qty_name = format!("qty_{}", r.index);
    let pct_name = format!("pct_{}", r.index);
    let unit_name = format!("unit_{}", r.index);
    let data_id = r.basis.id.clone();
    let saved = match r.saved {
        Some(AccumulatedInput::Quantity { value, .. }) => (decimal(value), String::new()),
        Some(AccumulatedInput::Percent { value }) => (String::new(), decimal(value)),
        None => (String::new(), String::new()),
    };
    let (qty, pct) = if r.fields.get(&id_name) == Some(&data_id) {
        (
            r.fields.get(&qty_name).cloned().unwrap_or_default(),
            r.fields.get(&pct_name).cloned().unwrap_or_default(),
        )
    } else {
        saved
    };
    let numbers = memory(r.result, r.previous);
    let derived = detail(r.result);
    match &r.basis.terms {
        MeasurementTerms::Unit {
            contracted,
            unit,
            unit_price,
            ..
        } => {
            let explanation = format!(
                "Contratado {} {} · preço unitário R$ {}",
                decimal(contracted),
                unit,
                decimal(unit_price)
            );
            let unit = unit.to_string();
            let unit_field = unit.clone();
            let qty_label = format!("Quantidade acumulada ({unit})");
            let base = contracted.to_string();
            let price = unit_price.to_string();
            view!{
                <fieldset class="foundation-card workbench-row" data-measure-row="true" data-mode="unit"
                    data-base=base data-previous=prior data-price=price data-unit=unit.clone() data-recognized=historical>
                    <legend>{heading}</legend>
                    <p>{group}</p><p>{explanation}</p>
                    {numbers}{derived}
                    {r.allow_edit.then(||view!{
                        <input type="hidden" name=id_name value=data_id/>
                        <input type="hidden" name=unit_name value=unit_field/>
                        <div class="record-form">
                            <label class="record-field"><span>{qty_label}</span>
                                <input type="text" name=qty_name value=qty inputmode="decimal" maxlength="128" data-qty="true"/>
                            </label>
                            <label class="record-field"><span>"Ou percentual acumulado (%)"</span>
                                <input type="text" name=pct_name value=pct inputmode="decimal" maxlength="128" data-pct="true"/>
                            </label>
                        </div>
                        <p data-measure-output="true" aria-live="polite"></p>
                    })}
                </fieldset>
            }.into_any()
        }
        MeasurementTerms::Global {
            base, acceptance, ..
        } => {
            let value = base.to_string();
            let base_label = format!("Valor-base da etapa {}", money(*base));
            let acceptance = acceptance.clone();
            view!{
                <fieldset class="foundation-card workbench-row" data-measure-row="true" data-mode="global"
                    data-base=value data-previous=prior data-recognized=historical>
                    <legend>{heading}</legend>
                    <p>{group}</p><p>{base_label}</p><p><strong>"Critério de entrega "</strong>{acceptance}</p>
                    {numbers}{derived}
                    {r.allow_edit.then(||view!{
                        <input type="hidden" name=id_name value=data_id/>
                        <label class="record-field"><span>"Percentual acumulado da etapa (%)"</span>
                            <input type="text" name=pct_name value=pct inputmode="decimal" maxlength="128" data-pct="true"/>
                        </label>
                        <p data-measure-output="true" aria-live="polite"></p>
                    })}
                </fieldset>
            }.into_any()
        }
        MeasurementTerms::Incidence {
            rate,
            eligible_titles,
            ..
        } => {
            let info = format!(
                "Taxa de {}% sobre os títulos selecionados: {}.",
                decimal(rate),
                eligible_titles.join(", ")
            );
            view!{
                <section class="foundation-card workbench-row">
                    <h3>{heading}</h3><p>{group}</p><p>{info}</p><p>"Calculado pelo servidor, sem entrada manual."</p>
                    {numbers}{derived}
                </section>
            }.into_any()
        }
    }
}

pub fn page(
    workspace: &WorkbenchWorkspace,
    entry: PageInput<'_>,
    options: LeptosOptions,
) -> String {
    let clean_fields = BTreeMap::new();
    let fields = if context_changed(entry.fields, Some(&workspace.context)) {
        &clean_fields
    } else {
        entry.fields
    };
    let prior = workspace.previous.as_ref();
    let saved = workspace.saved.as_ref();
    let results = entry
        .preview
        .map(|p| &p.result)
        .or_else(|| saved.map(|d| &d.result));
    let result_by_id = results
        .into_iter()
        .flat_map(|v| &v.lines)
        .map(|v| (v.id.as_str(), v))
        .collect::<BTreeMap<_, _>>();
    let prior_by_id = prior
        .into_iter()
        .flat_map(|v| &v.lines)
        .map(|v| (v.id.as_str(), v))
        .collect::<BTreeMap<_, _>>();
    let saved_by_id = saved
        .into_iter()
        .flat_map(|v| &v.input.lines)
        .map(|v| (v.id.as_str(), &v.accumulated))
        .collect::<BTreeMap<_, _>>();
    let all = &workspace.basis.lines;
    let pages = all.len().div_ceil(DRAFT_PAGE_SIZE).max(1);
    let current = entry.page.clamp(1, pages);
    let group_mode = fields.get("mode").is_some_and(|mode| mode == "group");
    let current_fields = if group_mode { &clean_fields } else { fields };
    let editable = workspace.editable;
    let children = all
        .iter()
        .skip((current - 1) * DRAFT_PAGE_SIZE)
        .take(DRAFT_PAGE_SIZE)
        .enumerate()
        .map(|(index, basis)| {
            line(EditLine {
                index,
                basis,
                result: result_by_id.get(basis.id.as_str()).copied(),
                previous: prior_by_id.get(basis.id.as_str()).copied(),
                saved: saved_by_id.get(basis.id.as_str()).copied(),
                fields: current_fields,
                allow_edit: editable,
            })
        })
        .collect_view();
    let scope = workspace.scope;
    let id = workspace.measurement;
    let route = |p: usize| {
        format!(
            "{PAGE}?contrato={}&obra={}&medicao={id}&pagina={p}",
            scope.contract_id, scope.work_id
        )
    };
    let back = format!(
        "/privado/medicoes?contrato={}&obra={}&medicao={id}",
        scope.contract_id, scope.work_id
    );
    let review = format!(
        "/privado/conferencia-medicoes?contrato={}&obra={}&medicao={id}",
        scope.contract_id, scope.work_id
    );
    let previous_link = (current > 1).then(|| route(current - 1));
    let next_link = (current < pages).then(|| route(current + 1));
    let heading = format!("Quantitativos da medição {}", workspace.sequence);
    let company = workspace.company.clone();
    let period = format!(
        "Período de {} a {} · revisão {}",
        display_date(workspace.starts),
        display_date(workspace.ends),
        workspace.version
    );
    let expected = workspace.version.to_string();
    let csrf = &workspace.csrf;
    let key = |is_group| {
        if is_group == group_mode
            && let Some(value) = fields.get("operation_key")
        {
            value.clone()
        } else if is_group {
            entry.group_key.to_owned()
        } else {
            entry.fresh_key.to_owned()
        }
    };
    let basis_fields = || {
        view! {
            <input type="hidden" name="contrato" value=scope.contract_id.to_string()/>
            <input type="hidden" name="obra" value=scope.work_id.to_string()/>
            <input type="hidden" name="medicao" value=id.to_string()/>
            <input type="hidden" name="expected_version" value=expected.clone()/>
            <input type="hidden" name="pagina" value=current.to_string()/>
        }
    };
    let approved_result = results.map(|v| {
        format!(
            "Valor base no período {} · acumulado {} · saldo {}",
            money(v.total),
            money(v.accumulated),
            money(v.remaining)
        )
    });
    let definitive = workspace.definitive;
    let final_url = format!(
        "/privado/medicoes/definitiva?obra={}&contrato={}&medicao={}&versao={}",
        workspace.scope.work_id,
        workspace.scope.contract_id,
        workspace.measurement,
        workspace.version
    );
    let confirmation = entry.preview.map(|p| p.confirmation.clone());
    let save_button = |is_group| {
        confirmation.clone().filter(|_|group_mode==is_group).map(|proof|view!{
        <input type="hidden" name="confirmation" value=proof/>
        <button type="submit" name="action" value="save" class="primary-button">"Salvar cálculo no rascunho"</button>
    })
    };
    let reason = fields.get("reason").cloned().unwrap_or_default();
    let groups = all
        .iter()
        .filter(|b| !matches!(b.terms, MeasurementTerms::Incidence { .. }))
        .map(|b| b.group.clone())
        .collect::<BTreeSet<_>>();
    let selected_group = fields.get("group").cloned().unwrap_or_default();
    let group_choices = groups
        .into_iter()
        .map(|group| {
            let selected = group == selected_group;
            let group_value = group.clone();
            view! {<option value=group_value selected=selected>{group}</option>}
        })
        .collect_view();
    let group_form=editable.then(||{
        let h=hidden(&workspace.context,csrf,&key(true));
        let pct=fields.get("group_pct").cloned().unwrap_or_default();
        let group_reason=if group_mode{reason.clone()}else{String::new()};
        view!{
            <details class="foundation-card" open=group_mode>
                <summary>"Aplicar um percentual a um grupo inteiro"</summary>
                <form method="post" action=ACTION class="record-form">
                    {h}{basis_fields()}<input type="hidden" name="mode" value="group"/>
                    <p>"A prévia substitui as entradas do grupo, incluindo itens que não estão nesta página. Confira os valores antes de salvar."</p>
                    <label class="record-field"><span>"Grupo"</span><select name="group" required>
                        <option value="">"Selecione"</option>{group_choices}
                    </select></label>
                    <label class="record-field"><span>"Percentual acumulado do grupo (%)"</span>
                        <input type="text" name="group_pct" inputmode="decimal" value=pct maxlength="128" required/>
                    </label>
                    {text_field("Justificativa do cálculo","reason",group_reason,"text",true,500)}
                    <button type="submit" name="action" value="preview" class="secondary-button">"Conferir aplicação no grupo"</button>
                    {save_button(true)}
                </form>
            </details>
        }
    });
    let rows = if editable {
        let h = hidden(&workspace.context, csrf, &key(false));
        let row_reason = if group_mode { String::new() } else { reason };
        view!{
            <form method="post" action=ACTION class="record-form" aria-label="Editar acumulados">
                {h}{basis_fields()}<input type="hidden" name="mode" value="lines"/>
                <p>"Use vírgula nas casas decimais. Informe quantidade ou percentual em cada item; limpar os dois campos mantém o acumulado anterior. Salve esta página antes de avançar."</p>
                {children}
                {text_field("Justificativa do cálculo","reason",row_reason,"text",true,500)}
                <button type="submit" name="action" value="preview" class="secondary-button">"Conferir cálculo no servidor"</button>
                {save_button(false)}
            </form>
        }.into_any()
    } else {
        view! {<div>{children}</div>}.into_any()
    };
    // O navegador não recalcula linhas com correção aprovada. Nesse caso a
    // página usa somente a conferência do servidor.
    let corrected = (!workspace.corrections.is_empty()).then(|| {
        let items = workspace
            .corrections
            .iter()
            .map(|(label, before, after)| view! {<li>{format!("{label}: acumulado de {} para {}", decimal(before), decimal(after))}</li>})
            .collect_view();
        view! {
            <section class="foundation-card" aria-label="Correção aprovada neste período">
                <h2>"Correção de serviço já medido"</h2>
                <p>"A decisão aprovada integra o cálculo deste período. Ela não reduz o escopo contratado. Salve uma vez para atualizar os totais do rascunho. O período precisa ter também execução nova, conferida na obra, e total positivo."</p>
                <ul>{items}</ul><p><a href="/privado/correcoes">"Abrir correções"</a></p>
            </section>
        }
    });
    // MED04: a primeira medição nova parte do valor informado no sistema anterior.
    let opening = prior
        .is_some_and(|p| p.lines.iter().any(|l| l.informed))
        .then(|| view! {
            <section class="foundation-card" aria-label="Acumulado do sistema anterior">
                <h2>"Acumulado anterior vindo do sistema anterior"</h2>
                <p>"Esta é a primeira medição depois da implantação. O valor anterior reconhecido de cada serviço é o valor informado no sistema anterior e aprovado na implantação, sem recálculo. O valor atual segue a regra de cálculo vigente. Se, para a mesma posição, o cálculo vigente der um valor diferente do informado, essa diferença entra no valor deste período."</p>
            </section>
        });
    let plain = corrected.is_some();
    let body = view! {
            <div id="measurement-workbench">
                <section class="record-heading"><p class="eyebrow">{company}</p><h1>{heading.clone()}</h1>
                    <p>{period}</p><p>{if definitive {"Esta é a posição consolidada dos serviços, após a conferência técnica. O reajuste, a aprovação e a parcela ficam no cálculo definitivo."} else {"A prévia não consolida a medição, não reconhece valores e não autoriza cobrança. O servidor confere a referência e o cálculo."}}</p>
                    <p><a href=back>"Voltar à capa e ao histórico"</a></p>
                    {(saved.is_some() && !definitive).then(||view!{<p><a href=review>"Abrir conferência técnica deste rascunho"</a></p>})}
                    {definitive.then(||view!{<p><a href=final_url>"Abrir cálculo definitivo"</a></p>})}
                </section>
                {entry.notice.map(|v|view!{<article class="record-notice" role="alert"><p>{v}</p></article>})}
                {approved_result.map(|v|view!{
                    <section class="foundation-card" id="resultado" aria-label="Resultado do servidor">
                        <h2>{if definitive {"Posição definitiva dos serviços"} else if entry.preview.is_some(){"Prévia calculada no servidor"}else{"Cálculo salvo no rascunho"}}</h2>
                        <p>{v}</p>
                    </section>
                })}
                {opening}
                {corrected}
                {group_form}
                {rows}
                <nav aria-label="Páginas de quantitativos" class="record-navigation">
                    <p>{format!("Página {current} de {pages}")}</p>
                    {previous_link.map(|v|view!{<a href=v>"Página anterior"</a>})}
                    {next_link.map(|v|view!{<a href=v>"Próxima página"</a>})}
                </nav>
            </div>
    };
    if plain {
        shell(&heading, body)
    } else {
        shell_with_browser(&heading, body, options)
    }
}
