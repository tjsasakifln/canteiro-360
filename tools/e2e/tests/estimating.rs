#[allow(dead_code)]
mod support;

use canteiro_contracts::access::{AccessAction, AccessCommand, AccessRole, ScopeKind};
use canteiro_contracts::estimating::{
    BudgetChange, BudgetCommand, BudgetLeaseCommand, CatalogCsvImportCommand, CostSource,
    NumberLocale,
};
use serde_json::{Value, json};
use std::time::Duration;
use support::{Browser, ENTER, Harness, TAB, TestResult, access_fixture::*, write_json};

async fn create_scope(
    h: &Harness,
    owner: &AccountFixture,
    kind: ScopeKind,
    name: &str,
    parent_id: Option<String>,
) -> TestResult<String> {
    let state = h.auth.access_context(&owner.session).await?.state;
    h.auth
        .access_execute(
            &owner.session,
            AccessCommand::CreateScope {
                context: scope(&state),
                kind,
                name: name.to_owned(),
                parent_id,
            },
        )
        .await?;
    let state = h.auth.access_context(&owner.session).await?.state;
    Ok(state
        .scopes
        .iter()
        .find(|item| item.name == name && item.kind == kind)
        .ok_or("New scope not visible to its administrator")?
        .id
        .clone())
}

#[tokio::test]
#[ignore = "requires built SSR/WASM server, PostgreSQL and WebDriver"]
async fn estimating_imports_reflow_and_work_by_keyboard_at_360_and_1280() -> TestResult {
    let h = Harness::start("estimating-interface").await?;
    let owner = account(&h, "est-own", true).await?;
    let editor = account(&h, "est-ed", false).await?;
    let company_id = company(&h, &owner, "Obra de teste de orcamentos").await?;
    join(&h, &owner, &editor, &company_id).await?;

    let work = create_scope(&h, &owner, ScopeKind::Work, "Obra orcamentaria", None).await?;
    let contract = create_scope(
        &h,
        &owner,
        ScopeKind::Contract,
        "Contrato para orcamento",
        Some(work.clone()),
    )
    .await?;
    let budget = create_scope(
        &h,
        &owner,
        ScopeKind::Budget,
        "Orcamento de ensaio",
        Some(contract.clone()),
    )
    .await?;
    fixture_grant(
        &h,
        &owner,
        &editor,
        &budget,
        AccessRole::Budgeter,
        vec![AccessAction::View, AccessAction::EditBudget],
    )
    .await?;
    // A permission-tree scope alone is not a persisted work in the portfolio.
    fixture_grant(
        &h,
        &owner,
        &owner,
        &work,
        AccessRole::Manager,
        vec![AccessAction::View, AccessAction::ManagePortfolio],
    )
    .await?;
    let state = h.auth.access_context(&owner.session).await?.state;
    h.auth
        .portfolio_execute(
            &owner.session,
            canteiro_contracts::portfolio::PortfolioCommand {
                context: scope(&state),
                key: uuid::Uuid::new_v4().to_string(),
                work_id: work.clone(),
                expected_version: None,
                input: serde_json::from_value(json!({
                    "title": "Obra orcamentaria",
                    "development": "",
                    "asset_name": "",
                    "ownership": "owned",
                    "cost_center": "",
                    "external_reference": "",
                    "status": "planned",
                    "address": "",
                    "latitude": null,
                    "longitude": null,
                    "section": "",
                    "dimension": "100",
                    "unit": "m2",
                    "localities": [{
                        "municipality": "Florianopolis",
                        "uf": "SC",
                        "percentage": "100",
                        "dimension": "100"
                    }],
                    "contract_ids": []
                }))?,
                reason: "Cadastro da obra para ensaio de orcamento".into(),
            },
        )
        .await
        .map_err(|error| format!("Portfolio fixture: {error:?}"))?;
    fixture_grant(
        &h,
        &owner,
        &editor,
        &work,
        AccessRole::Budgeter,
        vec![AccessAction::View],
    )
    .await?;
    let authorized = h.auth.estimating_context(&editor.session).await?;
    assert!(
        authorized.context.is_some()
            && authorized
                .scopes
                .iter()
                .any(|scope| scope.id == budget && scope.can_edit),
        "The editor must have an explicit, effective budget grant"
    );

    let browser = Browser::start(&h).await?;
    browser.navigate(&h.app_url).await?;
    browser
        .post(
            "cookie",
            json!({"cookie":{
                "name":"__Host-canteiro-session",
                "value":editor.session,
                "path":"/",
                "secure":true,
                "httpOnly":true,
                "sameSite":"Strict"
            }}),
        )
        .await?;
    browser
        .navigate(&format!("{}/orcamentos", h.app_url))
        .await?;

    let mut viewports: Vec<Value> = Vec::new();
    for width in [360, 1280] {
        browser.viewport(width, 900, width == 360).await?;
        let report = browser
            .execute(
                r#"const forms=[...document.querySelectorAll("form.record-form")];
const fields=forms.flatMap(f=>[...f.querySelectorAll("input:not([type='hidden']),select,textarea")])
  .filter(el=>el.getClientRects().length>0);
const unlabelled=fields.filter(el=>{
  const label=el.closest("label") || (el.id && document.querySelector('label[for="'+el.id+'"]'));
  return !label || !label.textContent.trim();
}).length;
const selector=document.querySelector("form[action='/orcamentos/conferir-csv'] select[name='scope_id']");
const budgetOptions=selector?[...selector.options].filter(x=>!x.disabled && x.value).length:0;
return {width:innerWidth,scroll:document.documentElement.scrollWidth,
  title:document.querySelector("h1")?.textContent?.trim(),
  fields:fields.length,unlabelled,budgetOptions,
  hasBudgetImport:!!selector,
  hasCatalogImport:!!document.querySelector("form[action='/orcamentos/catalogos/conferir']"),
  hasMain:!!document.querySelector("main")};"#,
            )
            .await?;
        assert_eq!(report["width"], width, "Unexpected CSS viewport");
        assert!(
            report["scroll"].as_u64().unwrap_or(u64::MAX) <= u64::from(width),
            "Horizontal overflow on estimating page: {report}"
        );
        assert_eq!(report["unlabelled"], 0, "Unlabelled estimating fields");
        assert!(
            report["fields"].as_u64().unwrap_or(0) >= 10
                && report["budgetOptions"].as_u64().unwrap_or(0) >= 1
                && report["hasBudgetImport"] == true
                && report["hasCatalogImport"] == true
                && report["hasMain"] == true,
            "Authorized import forms are not usable: {report}"
        );
        browser
            .tab_to("form[action='/orcamentos/conferir-csv'] select[name='scope_id']")
            .await?;
        browser.key(TAB).await?;
        assert_eq!(
            browser
                .execute(
                    "return document.activeElement?.matches(\"form[action='/orcamentos/conferir-csv'] select[name='locale']\");"
                )
                .await?,
            true,
            "A convenção numérica deve seguir o orçamento"
        );
        browser.key(TAB).await?;
        assert_eq!(
            browser
                .execute(
                    "return document.activeElement?.matches(\"form[action='/orcamentos/conferir-csv'] textarea[name='csv']\");"
                )
                .await?,
            true,
            "O campo CSV deve seguir a convenção numérica"
        );
        browser.key(TAB).await?;
        assert_eq!(
            browser
                .execute(
                    "return document.activeElement?.matches(\"form[action='/orcamentos/conferir-csv'] button[type='submit']\");"
                )
                .await?,
            true,
            "The preview action must be reachable immediately after the CSV field"
        );
        // A tabela de preços também deve ser navegável só pelo teclado.
        browser
            .tab_to("form[action='/orcamentos/catalogos/conferir'] select[name='scope_id']")
            .await?;
        browser.key(TAB).await?;
        assert_eq!(
            browser
                .execute(
                    "return document.activeElement?.matches(\"form[action='/orcamentos/catalogos/conferir'] input[name='catalog_id']\");"
                )
                .await?,
            true,
            "O identificador da fonte deve vir após o escopo, inclusive no mobile"
        );
        browser
            .tab_to("form[action='/orcamentos/catalogos/conferir'] select[name='locale']")
            .await?;
        browser.key(TAB).await?;
        assert_eq!(
            browser
                .execute(
                    "return document.activeElement?.matches(\"form[action='/orcamentos/catalogos/conferir'] textarea[name='csv']\");"
                )
                .await?,
            true,
            "O CSV de preços deve seguir a convenção numérica"
        );
        browser.key(TAB).await?;
        assert_eq!(
            browser
                .execute(
                    "return document.activeElement?.matches(\"form[action='/orcamentos/catalogos/conferir'] button[type='submit']\");"
                )
                .await?,
            true,
            "A conferência de preços deve seguir o CSV na ordem de teclado"
        );
        browser
            .full_screenshot(&h.evidence.join(format!("estimating-interface-{width}.png")))
            .await?;
        viewports.push(report);
    }
    // Publish two immutable editions through the authenticated application service.
    let context = authorized.context.ok_or("Missing estimating context")?;
    // Register a new composition through the actual form, not the JSON API.
    for width in [360, 1280] {
        browser.viewport(width, 900, width == 360).await?;
        browser
            .navigate(&format!("{}/orcamentos", h.app_url))
            .await?;
        browser
            .tab_to("details:has(form[action='/orcamentos/composicoes/criar']) > summary")
            .await?;
        browser.key(ENTER).await?;
        browser
            .tab_to("form[action='/orcamentos/composicoes/criar'] select[name='scope_id']")
            .await?;
        browser.key(TAB).await?;
        assert_eq!(
            browser
                .execute("return document.activeElement?.matches(\"form[action='/orcamentos/composicoes/criar'] input[name='code']\");")
                .await?,
            true
        );
        let code = format!("FORM-{width}");
        let fill = format!(
            r#"const form=document.querySelector("form[action='/orcamentos/composicoes/criar']");
const values={{scope_id:{scope},code:{code},description:'Composicao cadastrada por formulario',
unit:'un',informed_cost:'100',cost_reason:'Cotacao documentada',bdi:'20',discount:'10',
reason:'Cadastro de ensaio'}};
for(const [name,value] of Object.entries(values)) form.elements.namedItem(name).value=value;
return form.checkValidity() && document.documentElement.scrollWidth<=innerWidth;"#,
            scope = serde_json::to_string(&budget)?,
            code = serde_json::to_string(&code)?
        );
        assert_eq!(browser.execute(&fill).await?, true);
        browser
            .full_screenshot(&h.evidence.join(format!("composition-create-{width}.png")))
            .await?;
        browser
            .tab_to("form[action='/orcamentos/composicoes/criar'] button[type='submit']")
            .await?;
        browser.key(ENTER).await?;
        let heading = serde_json::to_string(&format!("{code} · revisão 1"))?;
        browser
            .wait(
                &format!(
                    "return Array.from(document.querySelectorAll('h3')).some(h=>h.textContent.trim()==={heading});"
                ),
                Duration::from_secs(5),
            )
            .await?;
        let (record, memory) = h
            .auth
            .estimating_composition_memory(&editor.session, &context, &budget, &code)
            .await?;
        assert_eq!(record.version, 1);
        assert!(memory.informed);
        assert_eq!(memory.selling_price.to_string(), "108.000000");

        // Reusing the creation form must never overwrite an existing revision.
        assert_eq!(browser.execute(&fill).await?, true);
        let rejected = browser
            .execute(
                r#"const form=document.querySelector("form[action='/orcamentos/composicoes/criar']");
const valid=new URLSearchParams(new FormData(form));
valid.set("informed_cost","999");
const invalid=new URLSearchParams(valid);
invalid.set("csrf","invalid");
const post=body=>fetch(form.action,{method:"POST",body}).then(r=>r.status);
return post(invalid).then(async csrf=>({csrf,duplicate:await post(valid)}));"#,
            )
            .await?;
        assert_eq!(rejected, json!({"csrf":403,"duplicate":409}));
        let (record, memory) = h
            .auth
            .estimating_composition_memory(&editor.session, &context, &budget, &code)
            .await?;
        assert_eq!(record.version, 1);
        assert_eq!(memory.selling_price.to_string(), "108.000000");
    }
    for edition in [1, 2] {
        let mut csv =
            String::from("CANTEIRO-CUSTOS-CSV-1\ncodigo;descricao;categoria;unidade;preco\n");
        for index in 1..=31 {
            let unit = if edition == 2 && index == 31 {
                "kg"
            } else {
                "m"
            };
            csv.push_str(&format!(
                "HIST-{index:02};Servico de ensaio;service;{unit};{edition}.00\n"
            ));
        }
        let input = CatalogCsvImportCommand {
            context: context.clone(),
            scope_id: budget.clone(),
            catalog_id: "historico-e2e".into(),
            edition,
            published_on: "2026-11-01".into(),
            source: CostSource {
                title: "Tabela de ensaio".into(),
                organization: if edition == 1 {
                    "Fonte de ensaio original"
                } else {
                    "Fonte de ensaio revisada"
                }
                .into(),
                license: "Uso interno".into(),
                locality: if edition == 1 { "RS" } else { "SC" }.into(),
                tax_regime: if edition == 1 {
                    "desonerado"
                } else {
                    "regular"
                }
                .into(),
                competence: if edition == 1 { "2021-11" } else { "2099-11" }.into(),
            },
            reason: "Teste de comparacao historica".into(),
            csv,
            locale: NumberLocale::Canonical,
        };
        let preview = h
            .auth
            .estimating_catalog_csv_preview(&editor.session, input.clone())
            .await?;
        assert_eq!(preview.items_total, 31);
        if edition == 1 {
            assert!(preview.previous_source.is_none());
        }
        if edition == 2 {
            assert_eq!(preview.changed, 31);
            assert_eq!(preview.previous_edition, Some(1));
            assert_eq!(preview.previous_competence.as_deref(), Some("2021-11"));
            let previous_source = preview.previous_source.as_ref().unwrap();
            assert_eq!(previous_source.locality, "RS");
            assert_eq!(previous_source.tax_regime, "desonerado");
            assert_eq!(previous_source.license, "Uso interno");
            assert_eq!(preview.pages, 4);
            let last = h
                .auth
                .estimating_catalog_csv_preview_page(&editor.session, input.clone(), 4)
                .await?;
            assert_eq!(last.page, 4);
            assert_eq!(last.changed_sample.len(), 1);
            assert_eq!(last.changed_sample[0].after.code, "HIST-31");
        }
        h.auth
            .estimating_catalog_csv_publish(&editor.session, input)
            .await?;
    }

    // A calculated composition can start directly from the published price.
    for width in [360, 1280] {
        browser.viewport(width, 900, width == 360).await?;
        browser
            .navigate(&format!("{}/orcamentos", h.app_url))
            .await?;
        browser
            .tab_to("details:has(form[action='/orcamentos/composicoes/criar-calculada']) > summary")
            .await?;
        browser.key(ENTER).await?;
        let code = format!("CALC-{width}");
        let fill = format!(
            r#"const form=document.querySelector("form[action='/orcamentos/composicoes/criar-calculada']");
const values={{scope_id:{scope},code:{code},description:'Composicao calculada por formulario',
unit:'un',new_line_id:'INS-01',catalog_id:'historico-e2e',catalog_edition:'1',
catalog_code:'HIST-01',coefficient:'2',line_unit:'m',bdi:'20',discount:'10',
reason:'Cadastro calculado de ensaio'}};
for(const [name,value] of Object.entries(values)) form.elements.namedItem(name).value=value;
return form.checkValidity() && document.documentElement.scrollWidth<=innerWidth;"#,
            scope = serde_json::to_string(&budget)?,
            code = serde_json::to_string(&code)?
        );
        assert_eq!(browser.execute(&fill).await?, true);
        let rejected = browser
            .execute(
                r#"const form=document.querySelector("form[action='/orcamentos/composicoes/criar-calculada']");
const data=new URLSearchParams(new FormData(form));
data.set("line_unit","kg");
return fetch(form.action,{method:"POST",body:data}).then(r=>r.status);"#,
            )
            .await?;
        assert_eq!(rejected, 400);
        if width == 1280 {
            browser
                .tab_to("form[action='/orcamentos/composicoes/criar-calculada'] details > summary")
                .await?;
            browser.key(ENTER).await?;
            assert_eq!(
                browser
                    .execute(
                        r#"const form=document.querySelector("form[action='/orcamentos/composicoes/criar-calculada']");
const values={catalog_edition:'2',catalog_code:'HIST-31',line_unit:'t',
conversion_from:'kg',conversion_factor:'1000',conversion_reference:'Mil quilogramas por tonelada'};
for(const [name,value] of Object.entries(values)) form.elements.namedItem(name).value=value;
return form.checkValidity() && document.documentElement.scrollWidth<=innerWidth;"#,
                    )
                    .await?,
                true
            );
        }
        browser
            .full_screenshot(
                &h.evidence
                    .join(format!("composition-create-calculated-{width}.png")),
            )
            .await?;
        browser
            .tab_to("form[action='/orcamentos/composicoes/criar-calculada'] button[type='submit']")
            .await?;
        browser.key(ENTER).await?;
        let heading = serde_json::to_string(&format!("{code} · revisão 1"))?;
        browser
            .wait(
                &format!(
                    "return Array.from(document.querySelectorAll('h3')).some(h=>h.textContent.trim()==={heading});"
                ),
                Duration::from_secs(5),
            )
            .await?;
        let (record, memory) = h
            .auth
            .estimating_composition_memory(&editor.session, &context, &budget, &code)
            .await?;
        assert_eq!(record.version, 1);
        assert!(!memory.informed);
        if width == 1280 {
            assert_eq!(memory.direct_cost.to_string(), "4000.000000");
            assert_eq!(memory.selling_price.to_string(), "4320.000000");
            assert!(record.composition.lines[0].conversion.is_some());
        } else {
            assert_eq!(memory.direct_cost.to_string(), "2.000000");
            assert_eq!(memory.selling_price.to_string(), "2.160000");
            assert!(record.composition.lines[0].conversion.is_none());
        }
        assert_eq!(memory.line_details.len(), 1);
    }

    // Correct an existing conversion without removing the catalog reference.
    for (width, version) in [(360, 2), (1280, 3)] {
        browser.viewport(width, 900, width == 360).await?;
        browser
            .navigate(&format!("{}/orcamentos", h.app_url))
            .await?;
        let selector = "form:has(input[name='code'][value='CALC-1280']):has(input[name='change_kind'][value='line_conversion'])";
        browser
            .tab_to("details:has(> form > input[name='code'][value='CALC-1280'] ~ input[name='change_kind'][value='line_conversion']) > summary")
            .await?;
        browser.key(ENTER).await?;
        if width == 1280 {
            browser
                .tab_to(&format!("{selector} > details > summary"))
                .await?;
            browser.key(ENTER).await?;
        }
        let fill = format!(
            r#"const form=document.querySelector({selector});
const values={values};
for(const [name,value] of Object.entries(values)) form.elements.namedItem(name).value=value;
return form.checkValidity() && document.documentElement.scrollWidth<=innerWidth;"#,
            selector = serde_json::to_string(selector)?,
            values = if width == 360 {
                r#"{line_id:'INS-01',unit:'kg',coefficient:'2000',reason:'Retirar conversao'}"#
            } else {
                r#"{line_id:'INS-01',unit:'t',coefficient:'2',conversion_from:'kg',conversion_factor:'1000',conversion_reference:'Mil quilogramas por tonelada',reason:'Restaurar conversao'}"#
            }
        );
        assert_eq!(browser.execute(&fill).await?, true);
        let rejected = format!(
            r#"const form=document.querySelector({selector});
const data=new URLSearchParams(new FormData(form));
data.set("unit","L");
data.set("conversion_from","");
data.set("conversion_factor","");
data.set("conversion_reference","");
return fetch(form.action,{{method:"POST",body:data}}).then(r=>r.status);"#,
            selector = serde_json::to_string(selector)?
        );
        assert_eq!(browser.execute(&rejected).await?, 400);
        let (unchanged, previous_memory) = h
            .auth
            .estimating_composition_memory(&editor.session, &context, &budget, "CALC-1280")
            .await?;
        assert_eq!(unchanged.version, version - 1);
        assert_eq!(unchanged.composition.lines[0].id, "INS-01");
        assert_eq!(
            unchanged.composition.lines[0].coefficient.to_string(),
            if width == 360 { "2" } else { "2000" }
        );
        assert_eq!(
            unchanged.composition.lines[0].conversion.is_some(),
            width == 360
        );
        assert_eq!(previous_memory.direct_cost.to_string(), "4000.000000");
        browser
            .full_screenshot(
                &h.evidence
                    .join(format!("composition-edit-conversion-{width}.png")),
            )
            .await?;
        browser
            .tab_to(&format!("{selector} button[type='submit']"))
            .await?;
        browser.key(ENTER).await?;
        let heading = serde_json::to_string(&format!("CALC-1280 · revisão {version}"))?;
        browser
            .wait(
                &format!(
                    "return Array.from(document.querySelectorAll('h3')).some(h=>h.textContent.trim()==={heading});"
                ),
                Duration::from_secs(5),
            )
            .await?;
        let (record, memory) = h
            .auth
            .estimating_composition_memory(&editor.session, &context, &budget, "CALC-1280")
            .await?;
        assert_eq!(record.version, version);
        assert_eq!(record.composition.lines[0].id, "INS-01");
        assert_eq!(
            record.composition.lines[0].coefficient.to_string(),
            if width == 360 { "2000" } else { "2" }
        );
        assert_eq!(
            record.composition.lines[0].conversion.is_some(),
            width == 1280
        );
        assert_eq!(memory.direct_cost.to_string(), "4000.000000");
    }

    // A nested source uses direct cost, not the child's negotiated selling price.
    for width in [360, 1280] {
        browser.viewport(width, 900, width == 360).await?;
        browser
            .navigate(&format!("{}/orcamentos", h.app_url))
            .await?;
        browser
            .tab_to("details:has(form[action='/orcamentos/composicoes/criar-calculada']) > summary")
            .await?;
        browser.key(ENTER).await?;
        let code = format!("NESTED-{width}");
        let fill = format!(
            r#"const form=document.querySelector("form[action='/orcamentos/composicoes/criar-calculada']");
const values={{scope_id:{scope},code:{code},description:'Composicao com fonte existente',
unit:'un',new_line_id:'SUB-01',source_kind:'composition',source_code:'CALC-360',
coefficient:'3',line_unit:'un',bdi:'10',discount:'0',reason:'Cadastro de subcomposicao'}};
for(const [name,value] of Object.entries(values)) form.elements.namedItem(name).value=value;
return form.checkValidity() && document.documentElement.scrollWidth<=innerWidth;"#,
            scope = serde_json::to_string(&budget)?,
            code = serde_json::to_string(&code)?
        );
        assert_eq!(browser.execute(&fill).await?, true);
        let rejected = browser
            .execute(
                r#"const form=document.querySelector("form[action='/orcamentos/composicoes/criar-calculada']");
const data=new URLSearchParams(new FormData(form));
data.set("source_code",data.get("code"));
return fetch(form.action,{method:"POST",body:data}).then(r=>r.status);"#,
            )
            .await?;
        assert_eq!(rejected, 400);
        browser
            .full_screenshot(
                &h.evidence
                    .join(format!("composition-create-nested-{width}.png")),
            )
            .await?;
        browser
            .tab_to("form[action='/orcamentos/composicoes/criar-calculada'] button[type='submit']")
            .await?;
        browser.key(ENTER).await?;
        let heading = serde_json::to_string(&format!("{code} · revisão 1"))?;
        browser
            .wait(
                &format!(
                    "return Array.from(document.querySelectorAll('h3')).some(h=>h.textContent.trim()==={heading});"
                ),
                Duration::from_secs(5),
            )
            .await?;
        let (record, memory) = h
            .auth
            .estimating_composition_memory(&editor.session, &context, &budget, &code)
            .await?;
        assert_eq!(record.version, 1);
        assert!(!memory.informed);
        assert_eq!(memory.direct_cost.to_string(), "6.000000");
        assert_eq!(memory.selling_price.to_string(), "6.600000");
        assert_eq!(memory.line_details.len(), 1);
    }

    for width in [360, 1280] {
        browser.viewport(width, 900, width == 360).await?;
        browser
            .navigate(&format!("{}/orcamentos", h.app_url))
            .await?;
        let fill = format!(
            r#"const form=document.querySelector("form[action='/orcamentos/catalogos/conferir']");
const values={{scope_id:{scope},catalog_id:'historico-e2e',edition:'3',
published_on:'2026-11-01',source_title:'Tabela de ensaio',source_organization:'Fonte de ensaio nova',
source_license:'Uso interno',source_locality:'PR',source_tax_regime:'desonerado',
source_competence:'2099-12',reason:'Teste de previa integral',
csv:'CANTEIRO-CUSTOS-CSV-1\ncodigo;descricao;categoria;unidade;preco\n'+
Array.from({{length:31}},(_,i)=>'HIST-'+String(i+1).padStart(2,'0')+
';Servico de ensaio;service;m;3,00').join('\n')}};
for(const [name,value] of Object.entries(values)) form.elements.namedItem(name).value=value;
return form.checkValidity();"#,
            scope = serde_json::to_string(&budget)?
        );
        assert_eq!(browser.execute(&fill).await?, true);
        browser
            .tab_to("form[action='/orcamentos/catalogos/conferir'] button[type='submit']")
            .await?;
        browser.key(ENTER).await?;
        browser
            .wait(
                "return document.querySelector('select[name=page]')?.value === '1';",
                Duration::from_secs(5),
            )
            .await?;
        assert_eq!(
            browser
                .execute("return document.body.innerText.includes('Competência futura:') && document.body.innerText.includes('Alterado: HIST-10') && !document.body.innerText.includes('Alterado: HIST-31') && document.body.innerText.includes('Bases diferentes:') && !document.body.innerText.includes('Variação do preço unitário (depois menos antes)') && document.body.innerText.includes('Localidade anterior: SC') && document.body.innerText.includes('Regime anterior: regular') && document.body.innerText.includes('Fonte de ensaio revisada') && document.body.innerText.includes('Fonte de ensaio nova') && document.body.innerText.includes('A identificação da fonte mudou') && document.body.innerText.includes('A localidade da fonte mudou') && document.body.innerText.includes('O regime tributário da fonte mudou');")
                .await?,
            true
        );
        browser.choose("select[name='page']", 3, "4").await?;
        browser
            .tab_to("button[formaction='/orcamentos/catalogos/conferir']")
            .await?;
        browser.key(ENTER).await?;
        // The select already has value 4 before submission. Wait for the
        // heading rendered by the server, not the locally selected option.
        browser
            .wait(
                "return Array.from(document.querySelectorAll('h3')).some(h => h.textContent.trim() === 'Diferenças: página 4 de 4');",
                Duration::from_secs(5),
            )
            .await?;
        let preview_report = browser
            .execute(
                "return {width:innerWidth,scroll:document.documentElement.scrollWidth,last:document.body.innerText.includes('Alterado: HIST-31'),first:document.body.innerText.includes('Alterado: HIST-01'),pending:document.body.innerText.includes('Nenhuma linha foi publicada'),incompatible:document.body.innerText.includes('Unidades diferentes: não há variação de preço comparável')};",
            )
            .await?;
        assert_eq!(preview_report["width"], width);
        assert_eq!(preview_report["last"], true);
        assert_eq!(preview_report["first"], false);
        assert_eq!(preview_report["pending"], true);
        assert_eq!(preview_report["incompatible"], true);
        assert!(preview_report["scroll"].as_u64().unwrap_or(u64::MAX) <= u64::from(width));
        browser
            .full_screenshot(&h.evidence.join(format!("catalog-preview-{width}.png")))
            .await?;

        // With the same source and unit, only genuinely equivalent descriptions
        // may show a price difference. The preview must still publish nothing.
        browser
            .navigate(&format!("{}/orcamentos", h.app_url))
            .await?;
        assert_eq!(browser.execute(&fill).await?, true);
        assert_eq!(
            browser
                .execute(
                    r#"const form=document.querySelector("form[action='/orcamentos/catalogos/conferir']");
const values={source_organization:'Fonte de ensaio revisada',source_locality:'SC',
source_tax_regime:'regular',csv:'CANTEIRO-CUSTOS-CSV-1\ncodigo;descricao;categoria;unidade;preco\n'+
Array.from({length:31},(_,i)=>'HIST-'+String(i+1).padStart(2,'0')+
';'+(i===0?'Especificacao revisada':'Servico de ensaio')+
';service;'+(i===30?'kg':'m')+';'+(i<2?'3,00':'2,00')).join('\n')};
for(const [name,value] of Object.entries(values)) form.elements.namedItem(name).value=value;
return form.checkValidity();"#,
                )
                .await?,
            true
        );
        browser
            .tab_to("form[action='/orcamentos/catalogos/conferir'] button[type='submit']")
            .await?;
        browser.key(ENTER).await?;
        browser
            .wait(
                "return Array.from(document.querySelectorAll('h4')).some(h=>h.textContent.trim()==='Alterado: HIST-01');",
                Duration::from_secs(5),
            )
            .await?;
        let compatibility = browser
            .execute(
                r#"const articles=Array.from(document.querySelectorAll('article.record-summary'));
const row=code=>articles.find(a=>a.querySelector('h4')?.textContent.trim()==='Alterado: '+code)?.innerText||'';
const changed=row('HIST-01'), equivalent=row('HIST-02');
return {changed:changed.includes('Descrição alterada:')&&!changed.includes('Variação do preço unitário'),
equivalent:equivalent.includes('Variação do preço unitário (depois menos antes)')&&!equivalent.includes('Descrição alterada:'),
pending:document.body.innerText.includes('Nenhuma linha foi publicada'),
scroll:document.documentElement.scrollWidth};"#,
            )
            .await?;
        assert_eq!(compatibility["changed"], true);
        assert_eq!(compatibility["equivalent"], true);
        assert_eq!(compatibility["pending"], true);
        assert!(compatibility["scroll"].as_u64().unwrap_or(u64::MAX) <= u64::from(width));
        browser
            .full_screenshot(
                &h.evidence
                    .join(format!("catalog-compatibility-{width}.png")),
            )
            .await?;

        // The banner alone is not proof: check the actual persisted edition
        // through the same authenticated read service used by the consultation.
        let original = h
            .auth
            .estimating_catalog(&editor.session, &context, &budget, "historico-e2e", 2)
            .await?;
        assert_eq!(original.items.len(), 31);
        let item = original.get("HIST-01").unwrap();
        assert_eq!(item.price.to_string(), "2.000000");
        assert_eq!(item.description, "Servico de ensaio");
        assert!(
            h.auth
                .estimating_catalog(&editor.session, &context, &budget, "historico-e2e", 3)
                .await
                .is_err(),
            "A preview must not publish edition 3"
        );

        browser
            .navigate(&format!("{}/orcamentos", h.app_url))
            .await?;
        browser
            .tab_to("form[action='/orcamentos/catalogos/comparar'] select[name='before']")
            .await?;
        browser.key(TAB).await?;
        browser.key(ENTER).await?;
        browser
            .wait(
                "return document.querySelector('select[name=page]')?.value === '1';",
                Duration::from_secs(5),
            )
            .await?;
        assert_eq!(
            browser
                .execute("return document.body.innerText.includes('HIST-30') && !document.body.innerText.includes('HIST-31') && document.body.innerText.includes('Base histórica anterior') && document.body.innerText.includes('Competência futura da edição posterior') && document.body.innerText.includes('competência 2021-11') && document.body.innerText.includes('Fonte de ensaio original') && document.body.innerText.includes('Fonte de ensaio revisada') && document.body.innerText.includes('A identificação da fonte mudou') && document.body.innerText.includes('Bases diferentes:') && !document.body.innerText.includes('Variação do preço unitário (depois menos antes)') && document.body.innerText.includes('A localidade da fonte mudou') && document.body.innerText.includes('O regime tributário da fonte mudou');")
                .await?,
            true
        );
        browser.choose("select[name='page']", 1, "2").await?;
        browser.key(TAB).await?;
        browser.key(ENTER).await?;
        browser
            .wait(
                "return document.querySelector('select[name=page]')?.value === '2' && location.search.includes('page=2');",
                Duration::from_secs(5),
            )
            .await?;
        let report = browser
            .execute(
                "return {width:innerWidth,scroll:document.documentElement.scrollWidth,last:document.body.innerText.includes('HIST-31'),first:document.body.innerText.includes('HIST-01'),historical:document.body.innerText.includes('Base histórica anterior'),incompatible:document.body.innerText.includes('Unidades diferentes: não há variação de preço comparável')};",
            )
            .await?;
        assert_eq!(report["width"], width);
        assert_eq!(report["last"], true);
        assert_eq!(report["first"], false);
        assert_eq!(report["historical"], true);
        assert_eq!(report["incompatible"], true);
        assert!(report["scroll"].as_u64().unwrap_or(u64::MAX) <= u64::from(width));
        browser
            .full_screenshot(&h.evidence.join(format!("catalog-history-{width}.png")))
            .await?;

        browser
            .navigate(&format!("{}/orcamentos", h.app_url))
            .await?;
        browser
            .tab_to("form[action='/orcamentos/catalogos/consultar']:has(input[name='edition'][value='1']) button")
            .await?;
        browser.key(ENTER).await?;
        browser
            .wait(
                "return document.querySelector('select[name=page]')?.value === '1' && document.body.innerText.includes('Competência: 2021-11');",
                Duration::from_secs(5),
            )
            .await?;
        assert_eq!(
            browser
                .execute("return document.body.innerText.includes('Base histórica') && document.body.innerText.includes('Localidade: RS') && document.body.innerText.includes('Regime: desonerado') && document.body.innerText.includes('HIST-30') && !document.body.innerText.includes('HIST-31');")
                .await?,
            true
        );
        browser.choose("select[name='page']", 1, "2").await?;
        browser.key(TAB).await?;
        browser.key(ENTER).await?;
        browser
            .wait(
                "return location.search.includes('page=2') && document.body.innerText.includes('HIST-31');",
                Duration::from_secs(5),
            )
            .await?;
        let edition_report = browser
            .execute(
                "return {width:innerWidth,scroll:document.documentElement.scrollWidth,historical:document.body.innerText.includes('Base histórica'),last:document.body.innerText.includes('HIST-31'),first:document.body.innerText.includes('HIST-01')};",
            )
            .await?;
        assert_eq!(edition_report["width"], width);
        assert_eq!(edition_report["historical"], true);
        assert_eq!(edition_report["last"], true);
        assert_eq!(edition_report["first"], false);
        assert!(edition_report["scroll"].as_u64().unwrap_or(u64::MAX) <= u64::from(width));
        browser
            .full_screenshot(&h.evidence.join(format!("catalog-edition-{width}.png")))
            .await?;

        browser
            .navigate(&format!("{}/orcamentos", h.app_url))
            .await?;
        browser
            .tab_to("details:has(input[name='before']) > summary")
            .await?;
        browser.key(ENTER).await?;
        browser
            .tab_to("form:has(input[name='before']) input[name='catalog_id']")
            .await?;
        for character in "historico-e2e".chars() {
            browser.key(&character.to_string()).await?;
        }
        browser.key(TAB).await?;
        browser.key("1").await?;
        browser.key(TAB).await?;
        browser.key("2").await?;
        browser.key(TAB).await?;
        browser.key(ENTER).await?;
        browser
            .wait(
                "return location.search.includes('before=1') && location.search.includes('after=2') && document.body.innerText.includes('HIST-30');",
                Duration::from_secs(5),
            )
            .await?;
    }

    // Exercise the real publication confirmation and direct read-only receipt
    // route, with a distinct immutable catalog for each viewport.
    tokio::time::sleep(Duration::from_secs(61)).await;
    for width in [360, 1280] {
        browser.viewport(width, 900, width == 360).await?;
        browser
            .navigate(&format!("{}/orcamentos", h.app_url))
            .await?;
        let catalog = format!("recibo-e2e-{width}");
        let (locale, price) = if width == 360 {
            ("pt_br", "1.234,56")
        } else {
            ("canonical", "1234.56")
        };
        let fill = format!(
            r#"const form=document.querySelector("form[action='/orcamentos/catalogos/conferir']");
const values={{scope_id:{scope},catalog_id:{catalog},edition:'1',
published_on:'2026-11-01',source_title:'Tabela de recibo',source_organization:'Fonte de ensaio',
source_license:'Uso interno',source_locality:'SC',source_tax_regime:'regular',
source_competence:'2021-11',reason:'Teste de publicacao por teclado',locale:'{locale}',
csv:'CANTEIRO-CUSTOS-CSV-1\ncodigo;descricao;categoria;unidade;preco\nREC-01;Servico publicado;service;m;{price}'}};
for(const [name,value] of Object.entries(values)) form.elements.namedItem(name).value=value;
return form.checkValidity();"#,
            scope = serde_json::to_string(&budget)?,
            catalog = serde_json::to_string(&catalog)?
        );
        assert_eq!(browser.execute(&fill).await?, true);
        browser
            .tab_to("form[action='/orcamentos/catalogos/conferir'] button[type='submit']")
            .await?;
        browser.key(ENTER).await?;
        browser
            .wait(
                "return !!document.querySelector(\"form[action='/orcamentos/catalogos/publicar-csv']\");",
                Duration::from_secs(5),
            )
            .await?;
        let preview = browser
            .execute(
                r#"const f=document.querySelector("form[action='/orcamentos/catalogos/publicar-csv']");
return {locale:f?.elements.locale.value,text:document.body.innerText};"#,
            )
            .await?;
        assert_eq!(preview["locale"], locale);
        assert!(
            preview["text"]
                .as_str()
                .unwrap_or_default()
                .contains("R$ 1234.56")
        );
        browser
            .tab_to("form[action='/orcamentos/catalogos/publicar-csv'] button.primary-button")
            .await?;
        browser.key(ENTER).await?;
        browser
            .wait(
                "return document.querySelector('h1')?.textContent.trim()==='Tabela publicada';",
                Duration::from_secs(5),
            )
            .await?;
        let receipt = browser
            .execute(
                r#"const f=document.querySelector("form[action='/orcamentos/catalogos/consultar']");
return {width:innerWidth,scroll:document.documentElement.scrollWidth,catalog:f?.elements.catalog_id.value,
edition:f?.elements.edition.value,scope:f?.elements.scope_id.value,method:f?.method,
historical:document.body.innerText.includes('Base histórica'),
source:document.body.innerText.includes('Competência: 2021-11')&&document.body.innerText.includes('Localidade: SC')&&document.body.innerText.includes('Regime: regular')};"#,
            )
            .await?;
        assert_eq!(receipt["width"], width);
        assert_eq!(receipt["catalog"], catalog);
        assert_eq!(receipt["edition"], "1");
        assert_eq!(receipt["scope"], budget);
        assert_eq!(receipt["method"], "get");
        assert_eq!(receipt["historical"], true);
        assert_eq!(receipt["source"], true);
        assert!(receipt["scroll"].as_u64().unwrap_or(u64::MAX) <= u64::from(width));
        browser
            .full_screenshot(&h.evidence.join(format!("catalog-published-{width}.png")))
            .await?;
        browser
            .tab_to("form[action='/orcamentos/catalogos/consultar'] button")
            .await?;
        browser.key(ENTER).await?;
        browser
            .wait(
                "return location.pathname==='/orcamentos/catalogos/consultar' && document.body.innerText.includes('REC-01');",
                Duration::from_secs(5),
            )
            .await?;
        let published = browser
            .execute(
                "return {catalog:new URLSearchParams(location.search).get('catalog_id'),text:document.body.innerText};",
            )
            .await?;
        assert_eq!(published["catalog"], catalog);
        let text = published["text"].as_str().unwrap_or_default();
        assert!(text.contains("R$ 1234.56"));
        assert!(text.contains("Consulta somente para leitura"));
    }
    tokio::time::sleep(Duration::from_secs(61)).await;

    // A memória deve mostrar a regra explícita e o preço histórico antes da conversão.
    h.auth
        .estimating_composition_write(
            &editor.session,
            serde_json::from_value(json!({
                "context": context.clone(),
                "scope_id": budget.clone(),
                "operation_key": uuid::Uuid::new_v4().to_string(),
                "expected_version": null,
                "reason": "Cadastro com conversao de unidade",
                "composition": {
                    "code": "CONV-E2E",
                    "description": "Servico com conversao explicita",
                    "unit": "un",
                    "cost_mode": {"mode":"formula"},
                    "lines": [{
                        "id": "insumo",
                        "source": {
                            "kind": "catalog",
                            "catalog_id": "historico-e2e",
                            "edition": 1,
                            "code": "HIST-01"
                        },
                        "coefficient": "3",
                        "unit": "un",
                        "conversion": {
                            "from": "m",
                            "to": "un",
                            "factor": "2",
                            "reference": "Peca de dois metros"
                        }
                    }],
                    "incidences": [],
                    "bdi": "20",
                    "discount": "10"
                }
            }))?,
        )
        .await?;

    // A consulta direta deve executar o servidor e manter a revisão da memória.
    let references = (1..=201)
        .map(|number| {
            json!({
                "id": format!("referencia-{number:03}"),
                "source": {
                    "kind": "catalog",
                    "catalog_id": "historico-e2e",
                    "edition": 1,
                    "code": "HIST-01"
                },
                "coefficient": "3",
                "unit": "un",
                "conversion": {
                    "from": "m",
                    "to": "un",
                    "factor": "2",
                    "reference": "Referencia inativa de dois metros"
                }
            })
        })
        .collect::<Vec<_>>();
    h.auth
        .estimating_composition_write(
            &editor.session,
            serde_json::from_value(json!({
                "context": context.clone(),
                "scope_id": budget.clone(),
                "operation_key": uuid::Uuid::new_v4().to_string(),
                "expected_version": null,
                "reason": "Cadastro para ensaio da memoria",
                "composition": {
                    "code": "MEM-E2E",
                    "description": "Composicao de ensaio",
                    "unit": "un",
                    "cost_mode": {"mode":"informed","cost":"12.50","reason":"Pesquisa de ensaio"},
                    "lines": references,
                    "incidences": (1..=201).map(|number| json!({
                        "id": format!("taxa-{number:03}"),
                        "percent": "5",
                        "base_lines": [format!("referencia-{number:03}")]
                    })).collect::<Vec<_>>(),
                    "bdi": "0",
                    "discount": "0"
                }
            }))?,
        )
        .await?;
    assert!(
        h.auth
            .estimating_composition_memory(
                &editor.session,
                &context,
                &uuid::Uuid::new_v4().to_string(),
                "MEM-E2E",
            )
            .await
            .is_err()
    );
    for width in [360, 1280] {
        browser.viewport(width, 900, width == 360).await?;
        browser
            .navigate(&format!("{}/orcamentos", h.app_url))
            .await?;
        browser
            .tab_to("details:has(#composition-lookup) > summary")
            .await?;
        browser.key(ENTER).await?;
        browser
            .tab_to("#composition-lookup select[name='scope_id']")
            .await?;
        browser.key(TAB).await?;
        for character in "MEM-E2E".chars() {
            browser.key(&character.to_string()).await?;
        }
        browser.key(TAB).await?;
        browser.key(ENTER).await?;
        browser
            .wait(
                "return document.querySelector('h1')?.textContent.includes('MEM-E2E');",
                Duration::from_secs(5),
            )
            .await?;
        let report = browser
            .execute(
                "return {width:innerWidth,scroll:document.documentElement.scrollWidth,revision:document.body.innerText.includes('revisão 1'),reason:document.body.innerText.includes('Pesquisa de ensaio'),conversion:document.body.innerText.includes('Referencia inativa de dois metros'),source:document.body.innerText.includes('HIST-01'),informed:document.body.innerText.includes('Custo unitário informado: R$ 12.500000'),inactive:document.body.innerText.includes('utilizadas para calcular o preço informado'),noCalculatedCost:!document.body.innerText.includes('parcela R$'),declaredIncidence:document.body.innerText.includes('Incidência inativa taxa-001') && document.body.innerText.includes('Base declarada: referencia-001') && document.body.innerText.includes('Alíquota declarada 5') && document.body.innerText.includes('não aplicada')};",
            )
            .await?;
        assert_eq!(report["width"], width);
        assert_eq!(report["revision"], true);
        assert_eq!(report["reason"], true);
        assert_eq!(report["conversion"], true);
        assert_eq!(report["source"], true);
        assert_eq!(report["informed"], true);
        assert_eq!(report["inactive"], true);
        assert_eq!(report["noCalculatedCost"], true);
        assert_eq!(report["declaredIncidence"], true);
        assert!(report["scroll"].as_u64().unwrap_or(u64::MAX) <= u64::from(width));
        browser
            .full_screenshot(&h.evidence.join(format!("composition-memory-{width}.png")))
            .await?;
        assert_eq!(
            browser
                .execute("return document.body.innerText.includes('referencia-001') && !document.body.innerText.includes('referencia-201');")
                .await?,
            true
        );
        browser
            .choose("#composition-memory-pagination select[name='page']", 6, "7")
            .await?;
        browser.key(TAB).await?;
        browser.key(ENTER).await?;
        browser
            .wait(
                "return location.search.includes('page=7') && location.search.includes('version=1') && document.body.innerText.includes('referencia-201');",
                Duration::from_secs(5),
            )
            .await?;
        let last_page = browser
            .execute(
                "return {width:innerWidth,scroll:document.documentElement.scrollWidth,first:document.body.innerText.includes('referencia-001'),last:document.body.innerText.includes('referencia-201'),lastIncidence:document.body.innerText.includes('Incidência inativa taxa-201') && !document.body.innerText.includes('Incidência inativa taxa-001'),informed:document.body.innerText.includes('Custo unitário informado: R$ 12.500000')};",
            )
            .await?;
        assert_eq!(last_page["width"], width);
        assert_eq!(last_page["first"], false);
        assert_eq!(last_page["last"], true);
        assert_eq!(last_page["lastIncidence"], true);
        assert_eq!(last_page["informed"], true);
        assert!(last_page["scroll"].as_u64().unwrap_or(u64::MAX) <= u64::from(width));
        browser
            .full_screenshot(
                &h.evidence
                    .join(format!("composition-memory-last-{width}.png")),
            )
            .await?;

        browser
            .navigate(&format!("{}/orcamentos", h.app_url))
            .await?;
        browser
            .tab_to("details:has(#composition-lookup) > summary")
            .await?;
        browser.key(ENTER).await?;
        browser
            .tab_to("#composition-lookup select[name='scope_id']")
            .await?;
        browser.key(TAB).await?;
        for character in "CONV-E2E".chars() {
            browser.key(&character.to_string()).await?;
        }
        browser.key(TAB).await?;
        browser.key(ENTER).await?;
        browser
            .wait(
                "return document.querySelector('h1')?.textContent.includes('CONV-E2E');",
                Duration::from_secs(5),
            )
            .await?;
        let report = browser
            .execute(
                "return {width:innerWidth,scroll:document.documentElement.scrollWidth,source:document.body.innerText.includes('HIST-01'),rule:document.body.innerText.includes('Peca de dois metros'),original:document.body.innerText.includes('1.000000 / m'),converted:document.body.innerText.includes('2.000000'),total:document.body.innerText.includes('6.000000'),unit:document.body.innerText.includes('Unidade da composição: un'),parameters:document.body.innerText.includes('BDI 20% · desconto 10%'),formula:document.body.innerText.includes('R$ 6.000000 × (1 + 20 / 100) × (1 − 10 / 100)'),selling:document.body.innerText.includes('R$ 6.480000 / un'),linked:document.body.innerText.includes('Composições vinculadas entram pelo custo direto, sem seu BDI ou desconto')};",
            )
            .await?;
        assert_eq!(report["width"], width);
        assert_eq!(report["source"], true);
        assert_eq!(report["rule"], true);
        assert_eq!(report["original"], true);
        assert_eq!(report["converted"], true);
        assert_eq!(report["total"], true);
        assert_eq!(report["unit"], true);
        assert_eq!(report["parameters"], true);
        assert_eq!(report["formula"], true);
        assert_eq!(report["selling"], true);
        assert_eq!(report["linked"], true);
        assert!(report["scroll"].as_u64().unwrap_or(u64::MAX) <= u64::from(width));
        browser
            .full_screenshot(
                &h.evidence
                    .join(format!("composition-conversion-{width}.png")),
            )
            .await?;
        browser
            .tab_to(".composition-source-navigation button")
            .await?;
        browser.key(ENTER).await?;
        browser
            .wait(
                "return location.pathname === '/orcamentos/catalogos/consultar' && document.querySelector('h1')?.textContent.includes('historico-e2e');",
                Duration::from_secs(5),
            )
            .await?;
        let origin = browser
            .execute(
                "return {edition:new URLSearchParams(location.search).get('edition'),scope:new URLSearchParams(location.search).get('scope_id'),text:document.body.innerText,scroll:document.documentElement.scrollWidth};",
            )
            .await?;
        assert_eq!(origin["edition"], "1");
        assert_eq!(origin["scope"], budget);
        assert!(
            origin["text"]
                .as_str()
                .unwrap_or_default()
                .contains("HIST-01")
        );
        assert!(origin["scroll"].as_u64().unwrap_or(u64::MAX) <= u64::from(width));
    }

    // O ciclo precisa chegar ao usuário e não pode alterar a revisão persistida.
    let mut child = json!({
        "code": "CYCLE-E2E",
        "description": "Dependencia de ensaio",
        "unit": "un",
        "cost_mode": {"mode":"formula"},
        "lines": [{
            "id": "parent",
            "source": {"kind":"composition","code":"MEM-E2E"},
            "coefficient": "1",
            "unit": "un",
            "conversion": null
        }],
        "incidences": [],
        "bdi": "0",
        "discount": "0"
    });
    // A composição dependente precisa de duas páginas reais para testar a
    // identificação da memória que acompanha o formulário de paginação.
    for index in 2..=31 {
        child["lines"]
            .as_array_mut()
            .expect("linhas da composição de ensaio")
            .push(json!({
                "id": format!("parent-{index:02}"),
                "source": {"kind":"composition","code":"MEM-E2E"},
                "coefficient": "1",
                "unit": "un",
                "conversion": null
            }));
    }
    h.auth
        .estimating_composition_write(
            &editor.session,
            canteiro_contracts::estimating::CompositionWriteCommand {
                context: context.clone(),
                scope_id: budget.clone(),
                operation_key: uuid::Uuid::new_v4().to_string(),
                expected_version: None,
                reason: "Dependencia valida para ensaio de ciclo".into(),
                composition: serde_json::from_value(child.clone())?,
            },
        )
        .await?;
    child["code"] = json!("MEM-E2E");
    child["lines"].as_array_mut().unwrap().truncate(1);
    child["lines"][0]["source"] = json!({"kind":"composition","code":"CYCLE-E2E"});
    let error = h
        .auth
        .estimating_composition_calculate(
            &editor.session,
            &context,
            &budget,
            serde_json::from_value(child.clone())?,
        )
        .await
        .err()
        .ok_or("Previa aceitou composicao circular")?;
    assert!(
        error
            .to_string()
            .contains("MEM-E2E -> CYCLE-E2E -> MEM-E2E")
    );
    let error = h
        .auth
        .estimating_composition_write(
            &editor.session,
            canteiro_contracts::estimating::CompositionWriteCommand {
                context: context.clone(),
                scope_id: budget.clone(),
                operation_key: uuid::Uuid::new_v4().to_string(),
                expected_version: Some(1),
                reason: "Tentativa de criar ciclo".into(),
                composition: serde_json::from_value(child)?,
            },
        )
        .await
        .err()
        .ok_or("Gravacao aceitou composicao circular")?;
    assert!(
        error
            .to_string()
            .contains("MEM-E2E -> CYCLE-E2E -> MEM-E2E")
    );
    let (record, memory) = h
        .auth
        .estimating_composition_memory(&editor.session, &context, &budget, "MEM-E2E")
        .await?;
    assert_eq!(record.version, 1);
    assert!(memory.informed);

    // Uma revisão da fonte vinculada altera a memória sem alterar a versão
    // do serviço consultado. A segunda página antiga não pode misturar custos.
    let memory_url = format!(
        "{}/orcamentos/composicoes/memoria?organization_id={}&context_version={}&scope_id={}&code=CYCLE-E2E",
        h.app_url, context.organization_id, context.context_version, budget
    );
    browser.navigate(&memory_url).await?;
    let fingerprint = browser
        .execute("return document.querySelector('input[name=fingerprint]').value;")
        .await?;
    let fingerprint = fingerprint.as_str().ok_or("Memória sem identificação")?;
    assert_eq!(fingerprint.len(), 43);
    browser
        .choose("#composition-memory-pagination select[name='page']", 1, "2")
        .await?;
    browser.key(TAB).await?;
    browser.key(ENTER).await?;
    browser
        .wait(
            "return location.search.includes('page=2') && document.body.innerText.includes('parent-31');",
            Duration::from_secs(5),
        )
        .await?;
    assert_eq!(
        browser
            .execute("return document.body.innerText.includes('Custo direto: R$ 387.500000');")
            .await?,
        true
    );
    let mut updated = serde_json::to_value(record.composition)?;
    updated["cost_mode"]["cost"] = json!("13.50");
    h.auth
        .estimating_composition_write(
            &editor.session,
            canteiro_contracts::estimating::CompositionWriteCommand {
                context: context.clone(),
                scope_id: budget.clone(),
                operation_key: uuid::Uuid::new_v4().to_string(),
                expected_version: Some(1),
                reason: "Atualizacao do custo da fonte vinculada".into(),
                composition: serde_json::from_value(updated)?,
            },
        )
        .await?;
    let (dependent, changed_memory) = h
        .auth
        .estimating_composition_memory(&editor.session, &context, &budget, "CYCLE-E2E")
        .await?;
    assert_eq!(dependent.version, 1);
    assert_eq!(changed_memory.direct_cost.to_string(), "418.500000");
    browser
        .navigate(&format!(
            "{memory_url}&version=1&page=2&fingerprint={fingerprint}"
        ))
        .await?;
    browser
        .wait(
            "return document.body.innerText.includes('A composição mudou desde a consulta');",
            Duration::from_secs(5),
        )
        .await?;
    browser.navigate(&memory_url).await?;
    let fresh = browser
        .execute("return document.querySelector('input[name=fingerprint]').value;")
        .await?;
    assert_eq!(fresh.as_str().map(str::len), Some(43));
    assert_ne!(fresh.as_str(), Some(fingerprint));
    browser
        .tab_to(".composition-source-navigation button")
        .await?;
    browser.key(ENTER).await?;
    browser
        .wait(
            "return new URLSearchParams(location.search).get('code') === 'MEM-E2E' && document.querySelector('h1')?.textContent.includes('MEM-E2E');",
            Duration::from_secs(5),
        )
        .await?;
    assert_eq!(
        browser
            .execute("return document.body.innerText.includes('revisão 2') && document.body.innerText.includes('Custo unitário informado: R$ 13.500000');")
            .await?,
        true
    );

    // Keep the same network and session, but let the real 120/60s context
    // quota renew between independent journeys. Do not reset its database bucket.
    tokio::time::sleep(Duration::from_secs(61)).await;

    // Stage a budget of 31 services and inspect the persisted batch, not a new upload.
    let actor = h
        .auth
        .access_context(&editor.session)
        .await?
        .state
        .current_user_id;
    let mut csv = String::from("CANTEIRO-ORCAMENTO-CSV-1\n");
    csv.push_str("tipo;orcamento;revisao;estado;responsavel;variacao;obra;escopo;grupo;etapa;subetapa;id;codigo;descricao;unidade;quantidade;preco;catalogo;edicao\n");
    let mut meta = vec![String::new(); 19];
    meta[0] = "META".into();
    meta[1] = budget.clone();
    meta[2] = "1".into();
    meta[3] = "draft".into();
    meta[4] = actor;
    csv.push_str(&format!("{}\n", meta.join(";")));
    let mut variation = vec![String::new(); 19];
    variation[0] = "VAR".into();
    variation[5] = "v1".into();
    variation[6] = work;
    variation[7] = "Obra de ensaio".into();
    csv.push_str(&format!("{}\n", variation.join(";")));
    for index in 1..=31 {
        let mut line = vec![String::new(); 19];
        line[0] = "ITEM".into();
        line[5] = "v1".into();
        line[8] = "Obra".into();
        line[9] = "Execucao".into();
        line[10] = "Servicos".into();
        line[11] = format!("import-{index:02}");
        line[12] = format!("IMP-{index:02}");
        line[13] = "Servico de ensaio".into();
        line[14] = "m".into();
        line[15] = "1".into();
        line[16] = "2".into();
        csv.push_str(&format!("{}\n", line.join(";")));
    }
    let mut schedule = vec![String::new(); 19];
    schedule[0] = "SCHEDULE".into();
    schedule[1] = "2026-11-01".into();
    schedule[2] = "89".into();
    schedule[3] = "fixed_30_days".into();
    csv.push_str(&format!("{}\n", schedule.join(";")));
    for (position, percentage) in ["33,34", "33,33", "33,33"].into_iter().enumerate() {
        let mut period = vec![String::new(); 19];
        period[0] = "PERIOD".into();
        period[5] = format!("periodo-{}", position + 1);
        period[6] = position.to_string();
        period[15] = percentage.into();
        csv.push_str(&format!("{}\n", period.join(";")));
    }
    // The preview must not stage an otherwise valid file for an unknown work.
    let unknown_work = uuid::Uuid::new_v4();
    let invalid_csv = csv.replacen(
        &format!(";v1;{};", variation[6]),
        &format!(";v1;{unknown_work};"),
        1,
    );
    assert_ne!(invalid_csv, csv);
    assert!(
        h.auth
            .estimating_budget_import_preview(
                &editor.session,
                canteiro_contracts::estimating::BudgetImportPreviewCommand {
                    context: context.clone(),
                    scope_id: budget.clone(),
                    locale: NumberLocale::PtBr,
                    csv: invalid_csv,
                },
            )
            .await
            .is_err(),
        "A preview must not stage a budget for an inaccessible work"
    );
    let mut batch = String::new();
    for width in [360, 1280] {
        browser.viewport(width, 900, width == 360).await?;
        browser
            .navigate(&format!("{}/orcamentos", h.app_url))
            .await?;
        let script = format!(
            "const f=document.querySelector(\"form[action='/orcamentos/conferir-csv']\"); f.elements.scope_id.value={}; f.elements.csv.value={}; f.requestSubmit(); return true;",
            serde_json::to_string(&budget)?,
            serde_json::to_string(&csv)?
        );
        browser.execute(&script).await?;
        browser
            .wait(
                "return location.pathname==='/orcamentos/conferir-csv' && !!document.querySelector(\"form[action='/orcamentos/publicar-lote'] input[name='batch_id']\");",
                Duration::from_secs(10),
            )
            .await?;
        let report = browser
            .execute(
                r#"const f=document.querySelector("form[action='/orcamentos/publicar-lote']");
return {batch:f.elements.batch_id.value,hasFile:!!f.elements.csv,scroll:document.documentElement.scrollWidth};"#,
            )
            .await?;
        assert_eq!(report["hasFile"], false);
        assert!(report["scroll"].as_u64().unwrap_or(u64::MAX) <= u64::from(width));
        let id = report["batch"]
            .as_str()
            .ok_or("Missing persisted preview")?;
        assert!(!uuid::Uuid::parse_str(id)?.is_nil());
        if batch.is_empty() {
            batch = id.to_owned();
        } else {
            assert_eq!(batch, id);
        }
        browser.tab_to("details > summary").await?;
        browser.key(ENTER).await?;
        let details = browser
            .execute(
                "return {open:document.querySelector('details').open,text:document.querySelector('details').innerText,scroll:document.documentElement.scrollWidth};",
            )
            .await?;
        assert_eq!(details["open"], true);
        let text = details["text"].as_str().ok_or("Missing import details")?;
        for expected in [
            "Variação: v1",
            "Grupo: Obra",
            "Etapa: Execucao",
            "Subetapa: Servicos",
            "Origem: preço manual",
        ] {
            assert!(text.contains(expected), "Missing {expected}");
        }
        assert!(details["scroll"].as_u64().unwrap_or(u64::MAX) <= u64::from(width));
        browser.key(ENTER).await?;
        browser
            .tab_to("form[action='/orcamentos/publicar-lote'] input[name='reason']")
            .await?;
        browser.key(TAB).await?;
        assert_eq!(
            browser
                .execute(
                    "return document.activeElement?.matches(\"form[action='/orcamentos/publicar-lote'] button[type='submit']\");",
                )
                .await?,
            true
        );
        browser
            .full_screenshot(
                &h.evidence
                    .join(format!("budget-import-preview-{width}.png")),
            )
            .await?;
    }
    let report_url = format!(
        "{}/orcamentos/importacao/diferencas?organization_id={}&context_version={}&scope_id={budget}&batch_id={batch}&page=1",
        h.app_url, context.organization_id, context.context_version
    );
    for width in [360, 1280] {
        browser.viewport(width, 900, width == 360).await?;
        browser.navigate(&report_url).await?;
        browser
            .wait(
                "return document.body.innerText.includes('IMP-30') && !document.body.innerText.includes('IMP-31');",
                Duration::from_secs(5),
            )
            .await?;
        browser.tab_to("input[name='page']").await?;
        browser.key("\u{e013}").await?;
        browser.key(TAB).await?;
        browser.key(ENTER).await?;
        browser
            .wait(
                "return location.search.includes('page=2') && document.body.innerText.includes('IMP-31');",
                Duration::from_secs(5),
            )
            .await?;
        let report = browser
            .execute(
                "return {width:innerWidth,scroll:document.documentElement.scrollWidth,first:document.body.innerText.includes('IMP-01')};",
            )
            .await?;
        assert_eq!(report["width"], width);
        assert_eq!(report["first"], false);
        assert!(report["scroll"].as_u64().unwrap_or(u64::MAX) <= u64::from(width));
        browser
            .full_screenshot(
                &h.evidence
                    .join(format!("budget-import-details-{width}.png")),
            )
            .await?;
    }

    // Confirm only the persisted snapshot, never a client-provided revision.
    let lease_key = uuid::Uuid::new_v4().to_string();
    let request = BudgetLeaseCommand {
        context: context.clone(),
        scope_id: budget.clone(),
        lease_key: lease_key.clone(),
    };
    let unknown_batch = uuid::Uuid::new_v4().to_string();
    assert!(
        h.auth
            .estimating_budget_import_lease(&editor.session, request.clone(), &unknown_batch, None)
            .await
            .is_err()
    );
    assert!(
        h.auth
            .estimating_budget_import_lease(&editor.session, request.clone(), &batch, Some(1))
            .await
            .is_err()
    );
    let lease = h
        .auth
        .estimating_budget_import_lease(&editor.session, request, &batch, None)
        .await?;
    assert_eq!(lease.revision, 1);
    let command = BudgetCommand {
        context: context.clone(),
        scope_id: budget.clone(),
        operation_key: batch,
        expected_version: None,
        lease_key: Some(lease_key),
        reason: "Confirmacao do lote conferido".into(),
        change: BudgetChange::ApplyImport {},
    };
    let mut forged = command.clone();
    forged.operation_key = uuid::Uuid::new_v4().to_string();
    assert!(
        h.auth
            .estimating_budget_execute(&editor.session, forged)
            .await
            .is_err()
    );
    // Even the exact client-side snapshot cannot consume a staged batch key.
    // Only the dedicated confirmation command may create the import receipt.
    let preview = h
        .auth
        .estimating_budget_import_preview(
            &editor.session,
            canteiro_contracts::estimating::BudgetImportPreviewCommand {
                context: context.clone(),
                scope_id: budget.clone(),
                locale: NumberLocale::PtBr,
                // O navegador envia o texto do formulário com quebras CRLF.
                csv: csv.replace('\n', "\r\n"),
            },
        )
        .await?;
    assert_eq!(
        preview.batch_id.as_deref(),
        Some(command.operation_key.as_str())
    );
    let mut forged = command.clone();
    forged.change = BudgetChange::Save {
        snapshot: preview.snapshot,
    };
    let rejected = h
        .auth
        .estimating_budget_execute(&editor.session, forged)
        .await
        .expect_err("A staged batch key must not authorize a client snapshot");
    assert!(
        rejected
            .message()
            .contains("A chave do lote exige o comando de confirmação")
    );
    let after_rejection = h.auth.estimating_context(&editor.session).await?;
    assert!(
        after_rejection
            .budgets
            .iter()
            .all(|record| record.scope_id != budget),
        "Rejecting the forged confirmation must leave the budget unwritten"
    );
    let saved = h
        .auth
        .estimating_budget_execute(&editor.session, command.clone())
        .await?;
    assert_eq!(saved.budget.version, 1);
    assert_eq!(saved.budget.snapshot.lines.len(), 31);
    let schedule = saved
        .budget
        .snapshot
        .schedule
        .as_ref()
        .ok_or("CSV confirmation lost the schedule")?;
    assert_eq!(schedule.deadline_days, 89);
    assert_eq!(schedule.periods.len(), 3);
    assert!(!saved.repeated);
    let replay = h
        .auth
        .estimating_budget_execute(&editor.session, command)
        .await?;
    assert!(replay.repeated);
    assert_eq!(replay.budget.operation_key, saved.budget.operation_key);
    let no_longer_ready = h
        .auth
        .estimating_budget_import_details(
            &editor.session,
            &context,
            &budget,
            &saved.budget.operation_key,
            1,
        )
        .await;
    assert!(no_longer_ready.is_err());

    // Download, preview and confirm the official workbook through the native forms.
    for (width, base_version) in [(360, 1), (1280, 2)] {
        browser.viewport(width, 900, width == 360).await?;
        browser
            .navigate(&format!("{}/orcamentos", h.app_url))
            .await?;
        let current = h.auth.estimating_context(&editor.session).await?;
        let record = current
            .budgets
            .iter()
            .find(|record| record.scope_id == budget)
            .ok_or("Committed budget missing from the authorized context")?;
        assert_eq!(record.version, base_version);
        assert_eq!(record.snapshot.schedule, saved.budget.snapshot.schedule);
        record.snapshot.summarize()?;
        let page_state = browser
            .execute(
                r#"return {path:location.pathname,type:document.contentType,
heading:document.querySelector("h1")?.textContent,
schedule:!!document.querySelector("details.budget-schedule-preview > summary"),
text:document.body.innerText.slice(0,400)};"#,
            )
            .await?;
        if page_state["schedule"] != true {
            browser
                .full_screenshot(
                    &h.evidence
                        .join(format!("budget-schedule-missing-{width}.png")),
                )
                .await?;
            return Err(format!("Schedule not rendered at width {width}: {page_state}").into());
        }
        browser
            .tab_to("details.budget-schedule-preview > summary")
            .await?;
        browser.key(ENTER).await?;
        assert_eq!(
            browser
                .execute(
                    r#"const d=document.querySelector("details.budget-schedule-preview");
return d.open && d.innerText.includes("89 dias") && d.innerText.includes("Período 1: 33.34% · R$ 20.67 · até 2026-12-01 (30 dias)") && d.innerText.includes("Período 3: 33.33% · R$ 20.66 · até 2027-01-29 (29 dias, período residual)");"#,
                )
                .await?,
            true
        );
        assert!(
            browser
                .execute("return document.documentElement.scrollWidth;")
                .await?
                .as_u64()
                .unwrap_or(u64::MAX)
                <= u64::from(width)
        );
        browser
            .tab_to("form[action='/orcamentos/cronograma/consultar'] button[type='submit']")
            .await?;
        browser.key(ENTER).await?;
        browser
            .wait(
                "return location.pathname==='/orcamentos/cronograma/consultar';",
                Duration::from_secs(10),
            )
            .await?;
        assert_eq!(
            browser
                .execute(
                    r#"const f=document.querySelector("form[action='/orcamentos/cronograma/consultar']");
const d=document.querySelector("details.budget-schedule-preview");
return !!f && d.open && d.innerText.includes("Página 1 de 1") && d.innerText.includes("Período 3: 33.33% · R$ 20.66");"#,
                )
                .await?,
            true
        );
        browser
            .full_screenshot(&h.evidence.join(format!("budget-schedule-{width}.png")))
            .await?;
        assert_eq!(
            browser
                .execute(
                    r#"const url=new URL(location.href);
url.searchParams.set("version","0");
return fetch(url).then(r=>r.status);"#,
                )
                .await?,
            400
        );
        assert_eq!(
            browser
                .execute(
                    r#"const url=new URL(location.href);
url.searchParams.set("scope_id","00000000-0000-0000-0000-000000000000");
return fetch(url).then(r=>r.status);"#,
                )
                .await?,
            400
        );
        assert!(
            browser
                .execute("return document.documentElement.scrollWidth;")
                .await?
                .as_u64()
                .unwrap_or(u64::MAX)
                <= u64::from(width)
        );
        browser
            .full_screenshot(&h.evidence.join(format!("budget-schedule-page-{width}.png")))
            .await?;
        browser.tab_to("a[href='/orcamentos']").await?;
        browser.key(ENTER).await?;
        browser
            .wait(
                "return location.pathname==='/orcamentos';",
                Duration::from_secs(10),
            )
            .await?;
        let script = format!(
            r#"const f=document.querySelector("form[action='/orcamentos/conferir-xlsx']");
f.elements.scope_id.value={};
const link=document.querySelector("a[href*='/export.xlsx']");
return fetch(link.href).then(async response => {{
 if (!response.ok) throw new Error("XLSX download failed");
 const transfer=new DataTransfer();
 transfer.items.add(new File([await response.blob()], "orcamento.xlsx", {{
  type:"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
 }}));
 f.elements.xlsx.files=transfer.files;
 return f.elements.xlsx.files.length;
}});"#,
            serde_json::to_string(&budget)?
        );
        assert_eq!(browser.execute(&script).await?, 1);
        browser
            .tab_to("form[action='/orcamentos/conferir-xlsx'] input[type='file']")
            .await?;
        browser.key(TAB).await?;
        browser.key(ENTER).await?;
        browser
            .wait(
                "return location.pathname==='/orcamentos/conferir-xlsx' && !!document.querySelector(\"form[action='/orcamentos/publicar-lote'] input[name='batch_id']\");",
                Duration::from_secs(10),
            )
            .await?;
        let report = browser
            .execute(
                r#"const f=document.querySelector("form[action='/orcamentos/publicar-lote']");
return {batch:f.elements.batch_id.value,version:f.elements.expected_version.value,hasFile:!!f.elements.xlsx||!!f.elements.csv,scroll:document.documentElement.scrollWidth,format:document.body.innerText.includes('CANTEIRO-ORCAMENTO-XLSX-1')};"#,
            )
            .await?;
        assert_eq!(report["version"], base_version.to_string());
        assert_eq!(report["hasFile"], false);
        assert_eq!(report["format"], true);
        assert!(report["scroll"].as_u64().unwrap_or(u64::MAX) <= u64::from(width));
        let id = report["batch"].as_str().ok_or("Missing XLSX batch")?;
        assert!(!uuid::Uuid::parse_str(id)?.is_nil());
        browser
            .full_screenshot(&h.evidence.join(format!("budget-xlsx-preview-{width}.png")))
            .await?;

        // Before confirming, the preview must not have changed the current revision.
        let before = h.auth.estimating_context(&editor.session).await?;
        let previous = before
            .budgets
            .iter()
            .find(|record| record.scope_id == budget)
            .ok_or("Missing current budget before XLSX confirmation")?;
        assert_eq!(previous.version, base_version);
        browser
            .tab_to("form[action='/orcamentos/publicar-lote'] input[name='reason']")
            .await?;
        for character in "Reimportacao XLSX".chars() {
            browser.key(&character.to_string()).await?;
        }
        browser.key(TAB).await?;
        assert_eq!(
            browser
                .execute("return document.activeElement?.matches(\"form[action='/orcamentos/publicar-lote'] button[type='submit']\");")
                .await?,
            true
        );
        browser.key(ENTER).await?;
        browser
            .wait(
                "return location.pathname==='/orcamentos/publicar-lote' && document.querySelector('h1')?.textContent.trim()==='Importação registrada';",
                Duration::from_secs(10),
            )
            .await?;
        let after = h.auth.estimating_context(&editor.session).await?;
        let persisted = after
            .budgets
            .iter()
            .find(|record| record.scope_id == budget)
            .ok_or("Missing committed XLSX revision")?;
        assert_eq!(persisted.version, base_version + 1);
        assert_eq!(persisted.operation_key, id);
        assert_eq!(persisted.reason, "Reimportacao XLSX");
        let mut expected = previous.snapshot.clone();
        expected.revision = u32::try_from(base_version + 1)?;
        assert_eq!(persisted.snapshot, expected);
        assert!(
            h.auth
                .estimating_budget_import_details(&editor.session, &context, &budget, id, 1)
                .await
                .is_err()
        );
        assert!(
            browser
                .execute("return document.documentElement.scrollWidth;")
                .await?
                .as_u64()
                .unwrap_or(u64::MAX)
                <= u64::from(width)
        );
        browser
            .full_screenshot(
                &h.evidence
                    .join(format!("budget-xlsx-published-{width}.png")),
            )
            .await?;
    }

    // The import journey performs many authenticated requests in seconds.
    // Respect the fixed 60-second window before the separate schedule journey.
    tokio::time::sleep(Duration::from_secs(61)).await;

    // A longer schedule must expose its final period without truncation.
    browser
        .navigate(&format!("{}/orcamentos", h.app_url))
        .await?;
    browser
        .execute(
            r#"const f=document.querySelector("form[action='/orcamentos/cronograma/salvar']");
f.closest("details").open=true;
f.elements.deadline_days.value="389";
f.elements.periods.value="13";
f.elements.reason.value="Cronograma com treze periodos";
f.elements.confirm_schedule.checked=true;
f.requestSubmit();
return true;"#,
        )
        .await?;
    browser
        .wait(
            "return location.pathname==='/orcamentos/cronograma/salvar' && document.body.innerText.includes('Revisão 4');",
            Duration::from_secs(10),
        )
        .await?;
    let revised = h.auth.estimating_context(&editor.session).await?;
    let revised_budget = revised
        .budgets
        .iter()
        .find(|record| record.scope_id == budget)
        .ok_or("Missing revised budget")?;
    assert_eq!(revised_budget.version, 4);
    let revised_schedule = revised_budget
        .snapshot
        .schedule
        .as_ref()
        .ok_or("Rescheduling removed the schedule")?;
    assert_eq!(revised_schedule.deadline_days, 389);
    assert_eq!(revised_schedule.periods.len(), 13);
    assert_eq!(revised_schedule.calendar_periods()?.len(), 13);
    let scoped = h
        .auth
        .estimating_budget_schedule(&editor.session, &context, &budget, 4)
        .await?
        .ok_or("Missing current schedule in scoped query")?;
    assert_eq!(scoped.snapshot, revised_budget.snapshot);
    assert!(
        h.auth
            .estimating_budget_schedule(&editor.session, &context, &budget, 3)
            .await?
            .is_none()
    );
    let mut stale_context = context.clone();
    stale_context.context_version += 1;
    assert!(
        h.auth
            .estimating_budget_schedule(&editor.session, &stale_context, &budget, 4)
            .await?
            .is_none()
    );
    for width in [360, 1280] {
        browser.viewport(width, 900, width == 360).await?;
        browser
            .navigate(&format!("{}/orcamentos", h.app_url))
            .await?;
        let state = browser
            .execute(
                r#"return {status:performance.getEntriesByType("navigation")[0]?.responseStatus,
type:document.contentType,path:location.pathname,
schedule:!!document.querySelector("details.budget-schedule-preview > summary"),
text:document.body.innerText.slice(0,500)};"#,
            )
            .await?;
        if state["schedule"] != true {
            browser
                .full_screenshot(
                    &h.evidence
                        .join(format!("budget-long-schedule-missing-{width}.png")),
                )
                .await?;
            return Err(format!("Missing schedule at width {width}: {state}").into());
        }
        browser
            .tab_to("details.budget-schedule-preview > summary")
            .await?;
        if browser
            .execute("return document.querySelector('details.budget-schedule-preview').open;")
            .await?
            != true
        {
            browser.key(ENTER).await?;
        }
        let query = browser
            .execute(
                r#"const f=document.querySelector("form[action='/orcamentos/cronograma/consultar']");
return {scope:f.elements.scope_id.value,version:f.elements.version.value,page:f.elements.page.value,open:f.closest("details").open};"#,
            )
            .await?;
        assert_eq!(query["scope"], budget.as_str());
        assert_eq!(query["version"], "4");
        assert_eq!(query["page"], "1");
        assert_eq!(query["open"], true);
        browser
            .tab_to("form[action='/orcamentos/cronograma/consultar'] button[type='submit']")
            .await?;
        browser.key(ENTER).await?;
        if let Err(error) = browser
            .wait(
                "return location.pathname==='/orcamentos/cronograma/consultar' && document.body.innerText.includes('Página 1 de 2');",
                Duration::from_secs(10),
            )
            .await
        {
            let state = browser
                .execute(
                    r#"const d=document.querySelector("details.budget-schedule-preview");
return {path:location.pathname,version:new URLSearchParams(location.search).get("version"),page:new URLSearchParams(location.search).get("page"),heading:document.querySelector("h1")?.textContent,open:d?.open,schedule:d?.textContent?.slice(0,1200),text:document.body.innerText.slice(0,500)};"#,
                )
                .await?;
            browser
                .full_screenshot(
                    &h.evidence
                        .join(format!("budget-long-schedule-failure-{width}.png")),
                )
                .await?;
            return Err(format!("{error}; width {width}; schedule page: {state}").into());
        }
        assert_eq!(
            browser
                .execute(
                    r#"const d=document.querySelector("details.budget-schedule-preview");
return d.innerText.includes("Período 12:") && !d.innerText.includes("Período 13:");"#,
                )
                .await?,
            true
        );
        assert_eq!(
            browser
                .execute(
                    r#"const nav=document.querySelector('nav[aria-label="Navegação do cronograma"]');
return !!nav && !nav.querySelector('a[rel="prev"]') && new URL(nav.querySelector('a[rel="next"]').href).searchParams.get('page')==='2';"#,
                )
                .await?,
            true
        );
        browser.tab_to("input[name='page']").await?;
        browser.key("\u{e013}").await?;
        browser.key(TAB).await?;
        browser.key(ENTER).await?;
        browser
            .wait(
                "return location.search.includes('page=2') && document.body.innerText.includes('Página 2 de 2');",
                Duration::from_secs(5),
            )
            .await?;
        assert_eq!(
            browser
                .execute(
                    r#"const d=document.querySelector("details.budget-schedule-preview");
return d.innerText.includes("Período 13:") && d.innerText.includes("29 dias, período residual") && !d.innerText.includes("Período 12:") && d.querySelectorAll("li").length===1;"#,
                )
                .await?,
            true
        );
        assert!(
            browser
                .execute("return document.documentElement.scrollWidth;")
                .await?
                .as_u64()
                .unwrap_or(u64::MAX)
                <= u64::from(width)
        );
        browser
            .full_screenshot(
                &h.evidence
                    .join(format!("budget-schedule-page-two-{width}.png")),
            )
            .await?;
        assert_eq!(
            browser
                .execute(
                    r#"const nav=document.querySelector('nav[aria-label="Navegação do cronograma"]');
return !!nav && !nav.querySelector('a[rel="next"]') && new URL(nav.querySelector('a[rel="prev"]').href).searchParams.get('page')==='1';"#,
                )
                .await?,
            true
        );
        browser.tab_to("a[rel='prev']").await?;
        browser.key(ENTER).await?;
        browser
            .wait(
                "return location.search.includes('page=1') && document.body.innerText.includes('Página 1 de 2');",
                Duration::from_secs(10),
            )
            .await?;
        browser.tab_to("a[rel='next']").await?;
        browser.key(ENTER).await?;
        browser
            .wait(
                "return location.search.includes('page=2') && document.body.innerText.includes('Página 2 de 2');",
                Duration::from_secs(10),
            )
            .await?;
    }
    let after_navigation = h.auth.estimating_context(&editor.session).await?;
    let unchanged_budget = after_navigation
        .budgets
        .iter()
        .find(|record| record.scope_id == budget)
        .ok_or("Missing budget after schedule navigation")?;
    assert_eq!(unchanged_budget.version, revised_budget.version);
    assert_eq!(unchanged_budget.snapshot, revised_budget.snapshot);

    // Exercise the new classification form against the real server, preserving
    // the price, quantity, history and schedule on both supported viewports.
    for (width, version, group) in [(360, 4, "Infraestrutura"), (1280, 5, "Fundacoes")] {
        browser.viewport(width, 900, width == 360).await?;
        browser
            .navigate(&format!("{}/orcamentos", h.app_url))
            .await?;
        browser
            .execute(
                r#"const f=document.querySelector("form[action='/orcamentos/servicos/editar']");
f.elements.item_id.value="import-01";
return true;"#,
            )
            .await?;
        browser
            .tab_to("form[action='/orcamentos/servicos/editar'] button[type='submit']")
            .await?;
        browser.key(ENTER).await?;
        browser
            .wait(
                "return location.pathname==='/orcamentos/servicos/editar' && !!document.querySelector('input[value=classify]');",
                Duration::from_secs(10),
            )
            .await?;
        let script = format!(
            r#"const f=document.querySelector("input[value=classify]").form;
f.elements.group.value={};
f.elements.stage.value="Estacas";
f.elements.substage.value="Perfuracao";
f.elements.reason.value="Reclassificacao de ensaio";
return f.elements.expected_version.value;"#,
            serde_json::to_string(group)?
        );
        assert_eq!(browser.execute(&script).await?, version.to_string());
        let rejected = browser
            .execute(
                r#"const form=document.querySelector("input[value=classify]").form;
const stale=new URLSearchParams(new FormData(form));
stale.set("expected_version",String(Number(stale.get("expected_version"))-1));
const invalid=new URLSearchParams(new FormData(form));
invalid.set("csrf","invalid");
const post=body=>fetch(form.action,{method:"POST",body}).then(r=>r.status);
return post(stale).then(async conflict=>({conflict,csrf:await post(invalid)}));"#,
            )
            .await?;
        assert_eq!(rejected, json!({"conflict":409,"csrf":403}));
        let before_classification = h.auth.estimating_context(&editor.session).await?;
        let before = before_classification
            .budgets
            .iter()
            .find(|record| record.scope_id == budget)
            .ok_or("Missing budget after rejected classifications")?;
        assert_eq!(before.version, version);
        // Simulate the race after the form read but before lease acquisition:
        // an outdated desired revision must not reserve the next valid one.
        assert!(
            h.auth
                .estimating_budget_lease_for_revision(
                    &editor.session,
                    BudgetLeaseCommand {
                        context: context.clone(),
                        scope_id: budget.clone(),
                        lease_key: uuid::Uuid::new_v4().to_string(),
                    },
                    u32::try_from(version)?,
                )
                .await
                .is_err()
        );
        // The keyboard submission below must still acquire the valid lease.
        assert!(
            browser
                .execute("return document.documentElement.scrollWidth;")
                .await?
                .as_u64()
                .unwrap_or(u64::MAX)
                <= u64::from(width)
        );
        browser.tab_to("input[name='group']").await?;
        browser
            .full_screenshot(
                &h.evidence
                    .join(format!("budget-classification-{width}.png")),
            )
            .await?;
        for _ in 0..4 {
            browser.key(TAB).await?;
        }
        assert_eq!(
            browser
                .execute(
                    "return document.activeElement===document.querySelector('input[value=classify]').form.querySelector('button[type=submit]');",
                )
                .await?,
            true
        );
        browser.key(ENTER).await?;
        browser
            .wait(
                "return location.pathname==='/orcamentos/servicos/salvar' && document.querySelector('h1')?.textContent.includes('Orçamento');",
                Duration::from_secs(10),
            )
            .await?;
        let current = h.auth.estimating_context(&editor.session).await?;
        let record = current
            .budgets
            .iter()
            .find(|record| record.scope_id == budget)
            .ok_or("Missing budget after classification")?;
        assert_eq!(record.version, version + 1);
        assert_eq!(record.reason, "Reclassificacao de ensaio");
        let mut expected = revised_budget.snapshot.clone();
        expected.revision = u32::try_from(version + 1)?;
        expected.edit_line_classification("import-01", group, "Estacas", "Perfuracao")?;
        assert_eq!(record.snapshot, expected);
    }

    let other_budget = create_scope(
        &h,
        &owner,
        ScopeKind::Budget,
        "Orcamento de outro escopo",
        Some(contract),
    )
    .await?;
    fixture_grant(
        &h,
        &owner,
        &editor,
        &other_budget,
        AccessRole::Budgeter,
        vec![AccessAction::View, AccessAction::EditBudget],
    )
    .await?;
    let other_context = h
        .auth
        .estimating_context(&editor.session)
        .await?
        .context
        .ok_or("Missing second estimating context")?;
    let mut other = CatalogCsvImportCommand {
        context: other_context,
        scope_id: other_budget,
        catalog_id: "historico-outro-e2e".into(),
        edition: 50,
        published_on: "2026-11-01".into(),
        source: CostSource {
            title: "Tabela de ensaio".into(),
            organization: "Fonte de ensaio".into(),
            license: "Uso interno".into(),
            locality: "SC".into(),
            tax_regime: "regular".into(),
            competence: "2026-11".into(),
        },
        reason: "Teste de identidade entre escopos".into(),
        csv: "CANTEIRO-CUSTOS-CSV-1\ncodigo;descricao;categoria;unidade;preco\nA;Servico;service;m;1.00".into(),
        locale: NumberLocale::Canonical,
    };
    let independent = h
        .auth
        .estimating_catalog_csv_preview(&editor.session, other.clone())
        .await?;
    assert_eq!(independent.items_total, 1);
    assert_eq!(independent.previous_edition, None);
    other.catalog_id = "historico-e2e".into();
    assert!(
        h.auth
            .estimating_catalog_csv_preview(&editor.session, other)
            .await
            .is_err(),
        "Uma identidade já vinculada não pode ter prévia em outro escopo"
    );

    write_json(
        &h.evidence.join("estimating-interface.json"),
        &json!({
            "status":"passed",
            "checks":[
                "authorized_budget_scope",
                "real_browser_360_1280",
                "no_horizontal_overflow",
                "labelled_import_controls",
                "budget_and_catalog_imports_visible",
                "tab_order_budget_csv_preview",
                "tab_order_catalog_csv_preview",
                "composition_initial_registration_keyboard_360_1280",
                "catalog_preview_rejects_cross_scope_identity",
                "historical_catalog_page_two_keyboard",
                "historical_catalog_edition_page_two_keyboard",
                "historical_catalog_explicit_edition_keyboard",
                "budget_import_page_two_keyboard",
                "persisted_batch_confirmation_and_replay",
                "financial_schedule_keyboard_and_exact_amounts_360_1280",
                "financial_schedule_page_two_keyboard_and_scope_revision_rejection",
                "classification_stale_lease_cannot_block_valid_keyboard_edit",
                "xlsx_download_native_upload_keyboard_preview",
                "xlsx_keyboard_confirmation_persisted_revision_and_consumed_batch"
            ],
            "viewports":viewports,
            "limitations":"Viewport emulation and keyboard checks, not physical device or full accessibility certification."
        }),
    )?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires built SSR/WASM server, PostgreSQL and WebDriver"]
async fn technical_notice_opens_exact_record_and_revoked_link_reveals_nothing() -> TestResult {
    use canteiro_contracts::obligations::{ObligationCommand, ObligationKind, ObligationSpec};

    let h = Harness::start("notice-destination").await?;
    let owner = account(&h, "notice-own", true).await?;
    let editor = account(&h, "notice-ed", false).await?;
    let company_id = company(&h, &owner, "Empresa de ensaio de avisos").await?;
    join(&h, &owner, &editor, &company_id).await?;
    let work = create_scope(&h, &owner, ScopeKind::Work, "Obra de avisos", None).await?;
    fixture_grant(
        &h,
        &owner,
        &editor,
        &work,
        AccessRole::TechnicalResponsible,
        vec![AccessAction::View, AccessAction::ManageTechnicalObligations],
    )
    .await?;
    let ctx = h.auth.obligations_context(&editor.session).await?;
    let description = "Licenca reservada para conferencia de aviso";
    let spec: ObligationSpec = serde_json::from_value(json!({
        "kind":"license",
        "activity":"execution",
        "discipline":"Civil",
        "description":description,
        "professional_id":null,
        "number":"",
        "issuer":"",
        "valid_from":"2026-01-01",
        "valid_until":ctx.today,
        "activity_on":"2026-11-01",
        "registered_on":null,
        "rrt_timing":null,
        "document_id":null,
        "document_version":null,
        "exception":null,
        "replaces_id":null
    }))?;
    assert_eq!(spec.kind, ObligationKind::License);
    let command = ObligationCommand {
        context: ctx.context.ok_or("Missing obligation context")?,
        operation_key: uuid::Uuid::new_v4().to_string(),
        scope_id: work.clone(),
        obligation_id: None,
        expected_version: None,
        reason: "Conferencia documental de ensaio".into(),
        spec,
        confirm: false,
    };
    let saved = h
        .auth
        .obligations_execute(&editor.session, command.clone())
        .await?;
    let repeated = h.auth.obligations_execute(&editor.session, command).await?;
    assert!(repeated.repeated);
    assert_eq!(saved.obligation.id, repeated.obligation.id);
    let destination = format!("/obrigacoes?obligation={}", saved.obligation.id);
    let notices = h.auth.notices_context(&editor.session).await?;
    assert_eq!(notices.notices.len(), 1);
    assert_eq!(notices.notices[0].destination, destination);
    assert!(notices.notices[0].essential);
    assert_eq!(
        notices.notices[0].due_on,
        saved.obligation.spec.valid_until.map(|day| day.to_string())
    );

    let http = reqwest::Client::new();
    let url = format!("{}/api/notices/context", h.app_url);
    let cookie = format!("__Host-canteiro-session={}", editor.session);
    let first = http
        .get(&url)
        .header(reqwest::header::COOKIE, &cookie)
        .send()
        .await?
        .error_for_status()?;
    assert!(!first.headers().contains_key(reqwest::header::LINK));
    let first: canteiro_contracts::notifications::NoticesContext = first.json().await?;
    // O consumidor pode comunicar a pendência entre as duas consultas.
    // A identidade e o destino, porém, são imutáveis.
    assert_eq!(first.notices.len(), 1);
    assert_eq!(first.notices[0].event_id, notices.notices[0].event_id);
    assert_eq!(first.notices[0].destination, destination);
    assert!(first.notices[0].essential);
    let second = http
        .get(format!("{url}?page=2"))
        .header(reqwest::header::COOKIE, &cookie)
        .send()
        .await?
        .error_for_status()?;
    assert_eq!(
        second.headers()[reqwest::header::LINK],
        "</api/notices/context?page=1>; rel=\"prev\""
    );
    let second: canteiro_contracts::notifications::NoticesContext = second.json().await?;
    assert!(second.notices.is_empty());
    assert_eq!(second.context, first.context);
    assert_eq!(
        http.get(format!("{url}?page=0"))
            .header(reqwest::header::COOKIE, &cookie)
            .send()
            .await?
            .status(),
        reqwest::StatusCode::BAD_REQUEST
    );

    let browser = Browser::start(&h).await?;
    browser.navigate(&h.app_url).await?;
    browser
        .post(
            "cookie",
            json!({"cookie":{
                "name":"__Host-canteiro-session",
                "value":editor.session,
                "path":"/",
                "secure":true,
                "httpOnly":true,
                "sameSite":"Strict"
            }}),
        )
        .await?;
    for width in [360, 1280] {
        browser.viewport(width, 900, width == 360).await?;
        browser
            .navigate(&format!("{}/pendencias", h.app_url))
            .await?;
        let report = browser
            .execute("return {width:innerWidth,scroll:document.documentElement.scrollWidth};")
            .await?;
        assert_eq!(report["width"], width);
        assert!(report["scroll"].as_u64().unwrap_or(u64::MAX) <= u64::from(width));
        assert_eq!(
            browser
                .execute("return document.body.innerText.includes('Vence hoje') || document.body.innerText.includes('Prazo vencido');")
                .await?,
            true
        );
        assert_eq!(
            browser
                .execute("return document.body.innerText.includes('Aviso essencial');")
                .await?,
            true
        );
        browser
            .full_screenshot(&h.evidence.join(format!("notice-destination-{width}.png")))
            .await?;
        assert_eq!(
            browser
                .execute("return document.querySelectorAll('[data-notice-day]').length;")
                .await?,
            1
        );
        browser
            .navigate(&format!("{}/pendencias?page=2", h.app_url))
            .await?;
        assert_eq!(
            browser
                .execute("return document.body.innerText.includes('Nenhuma pendência nesta página') && !document.querySelector('a[rel=next]');")
                .await?,
            true
        );
        browser
            .full_screenshot(&h.evidence.join(format!("notice-page-empty-{width}.png")))
            .await?;
        browser.tab_to("a[rel='prev']").await?;
        browser.key(ENTER).await?;
        browser
            .wait(
                "return location.search === '?page=1' && !!document.querySelector('[data-notice-day]');",
                Duration::from_secs(5),
            )
            .await?;
        browser.tab_to("input[name='group_by_day']").await?;
        browser.key("\u{e00d}").await?;
        browser
            .tab_to("form[action='/pendencias/preferencias'] button[type='submit']")
            .await?;
        browser.key(ENTER).await?;
        browser
            .wait(
                "return location.pathname === '/pendencias' && !document.querySelector('input[name=group_by_day]').checked && !document.querySelector('[data-notice-day]');",
                Duration::from_secs(5),
            )
            .await?;
        browser.tab_to("input[name='group_by_day']").await?;
        browser.key("\u{e00d}").await?;
        browser
            .tab_to("form[action='/pendencias/preferencias'] button[type='submit']")
            .await?;
        browser.key(ENTER).await?;
        browser
            .wait(
                "return location.pathname === '/pendencias' && document.querySelector('input[name=group_by_day]').checked && !!document.querySelector('[data-notice-day]');",
                Duration::from_secs(5),
            )
            .await?;
        let saved_preferences = h.auth.notices_context(&editor.session).await?.preferences;
        browser.tab_to("input[name='reminder_days']").await?;
        browser.key("\u{e010}").await?;
        browser.key("x").await?;
        browser
            .tab_to("form[action='/pendencias/preferencias'] button[type='submit']")
            .await?;
        browser.key(ENTER).await?;
        browser
            .wait(
                "return !!document.querySelector('[role=alert]') && document.querySelector('input[name=reminder_days]')?.value.endsWith('x');",
                Duration::from_secs(5),
            )
            .await?;
        assert_eq!(
            h.auth.notices_context(&editor.session).await?.preferences,
            saved_preferences
        );
        browser
            .full_screenshot(
                &h.evidence
                    .join(format!("notice-preferences-error-{width}.png")),
            )
            .await?;
        browser.tab_to("input[name='reminder_days']").await?;
        browser.key("\u{e010}").await?;
        browser.key("\u{e003}").await?;
        browser
            .tab_to("form[action='/pendencias/preferencias'] button[type='submit']")
            .await?;
        browser.key(ENTER).await?;
        browser
            .wait(
                "return location.pathname === '/pendencias' && !document.querySelector('[role=alert]');",
                Duration::from_secs(5),
            )
            .await?;
        browser.tab_to(&format!("a[href='{destination}']")).await?;
        browser.key(ENTER).await?;
        browser
            .wait(
                "return location.pathname === '/obrigacoes' && location.search.includes('obligation=') && document.body.innerText.includes('Licenca reservada para conferencia de aviso');",
                Duration::from_secs(5),
            )
            .await?;
    }
    let unchanged = h.auth.obligations_context(&editor.session).await?;
    assert!(!unchanged.obligations[0].confirmed);
    assert_eq!(unchanged.obligations[0].version, saved.obligation.version);

    let state = h.auth.access_context(&owner.session).await?.state;
    let grant = state
        .grants
        .iter()
        .find(|g| g.scope_id == work && g.user_email == editor.email)
        .ok_or("Missing technical grant")?;
    h.auth
        .access_execute(
            &owner.session,
            AccessCommand::RevokeGrant {
                context: scope(&state),
                grant_id: grant.id.clone(),
                grant_version: grant.version,
            },
        )
        .await?;
    assert!(
        h.auth
            .notices_context(&editor.session)
            .await?
            .notices
            .is_empty()
    );
    let revoked = http
        .get(&url)
        .header(reqwest::header::COOKIE, &cookie)
        .send()
        .await?
        .error_for_status()?;
    let revoked: canteiro_contracts::notifications::NoticesContext = revoked.json().await?;
    assert!(revoked.notices.is_empty());
    browser
        .navigate(&format!("{}{}", h.app_url, destination))
        .await?;
    assert_eq!(
        browser
            .execute(
                "return document.body.innerText.includes('Licenca reservada para conferencia de aviso');",
            )
            .await?,
        false
    );
    write_json(
        &h.evidence.join("notice-destination.json"),
        &json!({
            "status":"passed",
            "checks":[
                "idempotent_obligation_event",
                "exact_destination_keyboard_360_1280",
                "persisted_grouping_toggle_keyboard_360_1280",
                "deadline_reminder_visible_360_1280",
                "empty_inbox_page_and_return_keyboard_360_1280",
                "authorized_api_pagination_and_revocation",
                "get_does_not_confirm",
                "revoked_scope_hides_notice_and_target"
            ]
        }),
    )?;
    Ok(())
}
