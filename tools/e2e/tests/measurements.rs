//! Verificação autenticada de execução e medição no navegador, com dados fictícios.
#[path = "measurements/closing_journey.rs"]
mod closing_journey;
#[path = "measurements/collaboration_journey.rs"]
mod collaboration_journey;
#[path = "measurements/finance_journey.rs"]
mod finance_journey;
#[path = "measurements/integrations_journey.rs"]
mod integrations_journey;
#[path = "measurements/opening_journey.rs"]
mod opening_journey;
#[allow(dead_code)]
mod support;

use canteiro_contracts::{
    access::{AccessAction as A, AccessCommand, AccessRole as R, ScopeKind},
    commercial::CommercialCommand,
    contract_start::{StartConfirm, StartInput},
    execution_planning::{PlanningChange, PlanningCommand},
    measurement_records::{MeasurementPage, MeasurementQuery, MeasurementReceipt},
    obligations::{ObligationCommand, ObligationKind, TechnicalActivity},
    parties::{PartyCommand, PartyInput, PartyKind, PartyRole, Professional},
    portfolio::PortfolioCommand,
    reliability::ReliabilityScope,
};
use canteiro_persistence::{
    Database, DatabaseEnvironment, DatabaseSettings, TransactionLimits,
    auth::AuthStore,
    budgets::{BudgetTransition, BudgetWrite},
    documents::NewDocumentUpload,
};
use serde_json::{Value, json};
use std::{fmt::Write as _, time::Duration};
use support::{
    Browser, ENTER, Harness, TestResult,
    access_fixture::{AccountFixture, account, company, fixture_grant, join, scope},
    write_json,
};
use uuid::Uuid;

const REPORT: &str = "measurement-workflows";
const CONTRACT: &str = "Contrato sintético de pavimentação";
const WORK: &str = "Pavimentação de ensaio";
const SERVICE: &str = "Regularização do subleito";
const COMPANY: &str = "Empresa sintética Medições Aurora";
const WAIT: Duration = Duration::from_secs(20);

struct Graph {
    owner: AccountFixture,
    approver: AccountFixture,
    stranger: AccountFixture,
    work: String,
    contract: String,
    start: String,
    measurement_end: String,
}

async fn database() -> TestResult<Database> {
    Ok(Database::connect(
        &DatabaseSettings::from_external_url(&std::env::var("CANTEIRO_DATABASE_URL")?)?,
        DatabaseEnvironment::Development,
        TransactionLimits::default(),
    )
    .await?)
}

async fn new_scope(
    h: &Harness,
    owner: &AccountFixture,
    kind: ScopeKind,
    label: &str,
    parent: Option<&str>,
) -> TestResult<String> {
    let state = h.auth.access_context(&owner.session).await?.state;
    let result = h
        .auth
        .access_execute(
            &owner.session,
            AccessCommand::CreateScope {
                context: scope(&state),
                kind,
                name: label.into(),
                parent_id: parent.map(str::to_owned),
            },
        )
        .await?;
    Ok(result
        .state
        .scopes
        .into_iter()
        .find(|item| item.name == label && item.kind == kind)
        .ok_or("Referência de escopo sintética ausente")?
        .id)
}

async fn reliability(h: &Harness, person: &AccountFixture) -> TestResult<ReliabilityScope> {
    let selection = scope(&h.auth.access_context(&person.session).await?.state);
    Ok(ReliabilityScope {
        organization_id: selection.organization_id,
        context_version: selection.context_version,
    })
}

async fn party(
    h: &Harness,
    owner: &AccountFixture,
    name: &str,
    role: PartyRole,
    professional: Option<Professional>,
) -> TestResult<String> {
    let context = scope(&h.auth.access_context(&owner.session).await?.state);
    let reply = h
        .auth
        .parties_execute(
            &owner.session,
            PartyCommand::Save {
                context,
                key: Uuid::new_v4().to_string(),
                id: None,
                expected_version: None,
                input: PartyInput {
                    kind: if professional.is_some() {
                        PartyKind::Person
                    } else {
                        PartyKind::Company
                    },
                    name: name.into(),
                    tax_id: None,
                    roles: vec![role],
                    contacts: vec![],
                    address: String::new(),
                    professional,
                    active: true,
                },
                reason: "Cadastro sintético para ensaio de medição".into(),
            },
        )
        .await?;
    Ok(reply
        .ids
        .into_iter()
        .next()
        .ok_or("Cadastro sintético não gravado")?)
}

// As etapas anteriores à medição têm seus próprios testes. A semente abaixo
// preserva os guardas e papéis PostgreSQL, sem compartilhar credenciais.
async fn prepared_budget(
    store: &AuthStore,
    tenant: Uuid,
    actors: (Uuid, Uuid),
    scopes: (&str, &str),
    start: &str,
) -> TestResult {
    let (owner, reviewer) = actors;
    let (work, budget) = scopes;
    let budget_id = budget.parse()?;
    let approval = Uuid::new_v4();
    let hash = "c".repeat(64);
    let mut snapshot = json!({
        "budget_id":budget, "responsible_id":owner,
        "variations":[{"id":"principal","work_id":work,"scope":"Infraestrutura de ensaio"}],
        "lines":[{"id":"regularizacao","variation_id":"principal","group":"Pavimentação",
            "stage":"Terraplenagem","substage":"Preparação","code":"SV-001","description":SERVICE,
            "unit":"un","quantity":"100","price":"10","catalog_id":null,"catalog_edition":null,
            "price_adjustment":null}],
        "schedule":{"starts_on":start,"deadline_days":30,"basis":"fixed30_days",
            "periods":[{"id":"periodo-1","position":0,"percentage":"100"}]}
    });
    for (idx, (actor, state, transition, evidence)) in [
        (owner, "draft", None, json!({})),
        (
            owner,
            "review",
            Some(BudgetTransition::StartReview),
            json!({}),
        ),
        (
            owner,
            "finalized",
            Some(BudgetTransition::Finalize),
            json!({"proposer_id":owner}),
        ),
        (
            reviewer,
            "approved",
            Some(BudgetTransition::Approve),
            json!({"approval_id":approval,"approved_hash":hash}),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let previous = i64::try_from(idx)?;
        snapshot["revision"] = json!(previous + 1);
        snapshot["status"] = json!(state);
        let payload = snapshot.to_string();
        let mut tx = store.begin().await?;
        tx.org_set_actor(actor).await?;
        tx.org_set_tenant(tenant).await?;
        let write = BudgetWrite {
            tenant,
            scope: budget_id,
            actor,
            expected: (previous > 0).then_some(previous),
            operation_key: Uuid::new_v4(),
            fingerprint: &[43; 32],
            reason: "Semente de orçamento de ensaio",
            state,
            payload: &payload,
        };
        let result = if let Some(action) = transition {
            tx.budget_write_transition(&write, action, &evidence.to_string())
                .await?
        } else {
            tx.budget_write(&write).await?
        };
        assert_eq!(
            result.ok_or("Revisão sintética não gravada")?.version,
            previous + 1
        );
        tx.commit().await?;
    }
    Ok(())
}

fn fixture_pdf(marker: u8) -> TestResult<(String, &'static str)> {
    let hash = match marker {
        17 => "30f3a5e3836c656891b51c3a729686a48d4cc5ce3fee2806e56e5b7b6d48f8b0",
        18 => "ae72a6a51f69387f26479bced2697b9914128b42d687f61054471b41d00d0f66",
        19 => "eaec99ce5bd17a8b63853e5f99c0adb25f98c4cd544a66e350f0633ac33f6962",
        _ => return Err("Arquivo sintético não mapeado".into()),
    };
    let mut bytes = format!("%PDF-1.4\n% Documento sintetico {marker}\n");
    let mut offsets = Vec::new();
    for (index, body) in [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] >>",
    ]
    .into_iter()
    .enumerate()
    {
        offsets.push(bytes.len());
        writeln!(bytes, "{} 0 obj\n{body}\nendobj", index + 1)?;
    }
    let xref = bytes.len();
    bytes.push_str("xref\n0 4\n0000000000 65535 f \n");
    for offset in offsets {
        writeln!(bytes, "{offset:010} 00000 n ")?;
    }
    write!(
        bytes,
        "trailer\n<< /Size 4 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n"
    )?;
    Ok((bytes, hash))
}

async fn accepted_pdf(
    store: &AuthStore,
    tenant: Uuid,
    actor: Uuid,
    scope_id: &str,
    fixture: (u8, &str, &str),
) -> TestResult<Uuid> {
    let (marker, label, category) = fixture;
    // Simula a saída aceita da quarentena, não um scanner de produção.
    let (content, hash) = fixture_pdf(marker)?;
    let upload_id = Uuid::new_v4();
    let document_id = Uuid::new_v4();
    let mut tx = store.begin().await?;
    tx.org_set_actor(actor).await?;
    tx.org_set_tenant(tenant).await?;
    tx.org_get(tenant, true).await?.ok_or("Empresa ausente")?;
    tx.insert_document_upload(&NewDocumentUpload {
        tenant,
        id: upload_id,
        operation_key: Uuid::new_v4(),
        scope: scope_id.parse()?,
        actor,
        target: None,
        expected_version: 0,
        fingerprint: &[marker; 32],
        sha256: hash,
        content: content.as_bytes(),
        content_type: "application/pdf",
        file_name: label,
        description: "Arquivo sintético de teste",
        category,
    })
    .await?;
    let prepared = tx
        .document_upload(tenant, upload_id)
        .await?
        .ok_or("Ficha de arquivo ausente")?;
    tx.accept_document_upload(tenant, &prepared, document_id, 1, actor)
        .await?;
    tx.commit().await?;
    Ok(document_id)
}

async fn graph(h: &Harness) -> TestResult<Graph> {
    let owner = account(h, "med-own", true).await?;
    let approver = account(h, "med-app", true).await?;
    let stranger = account(h, "med-member", false).await?;
    let company_id = company(h, &owner, COMPANY).await?;
    for member in [&approver, &stranger] {
        join(h, &owner, member, &company_id).await?;
    }
    let work = new_scope(h, &owner, ScopeKind::Work, WORK, None).await?;
    let contract = new_scope(h, &owner, ScopeKind::Contract, CONTRACT, Some(&work)).await?;
    let budget = new_scope(
        h,
        &owner,
        ScopeKind::Budget,
        "Orçamento sintético",
        Some(&contract),
    )
    .await?;
    let state = h.auth.access_context(&owner.session).await?.state;
    h.auth
        .access_execute(
            &owner.session,
            AccessCommand::Grant {
                context: scope(&state),
                scope_id: contract.clone(),
                user_email: owner.email.clone(),
                role: R::Manager,
                actions: vec![A::View, A::EditContractRecord],
                max_amount: "1000".parse()?,
                valid_from: "2020-01-01T00:00:00Z".into(),
                valid_until: None,
                required: true,
            },
        )
        .await?;
    for (member, scope_id, role, acts) in [
        (
            &owner,
            work.as_str(),
            R::Manager,
            vec![A::View, A::ManagePortfolio],
        ),
        (
            &owner,
            work.as_str(),
            R::TechnicalResponsible,
            vec![
                A::View,
                A::ManageTechnicalObligations,
                A::RecordExecution,
                A::ReviewMeasurement,
                A::TechnicalAccept,
            ],
        ),
        (
            &owner,
            contract.as_str(),
            R::Inspector,
            vec![A::View, A::RecordExecution, A::ReviewMeasurement],
        ),
        (
            &owner,
            contract.as_str(),
            R::Approver,
            vec![A::View, A::ApproveChange],
        ),
        (
            &owner,
            budget.as_str(),
            R::Budgeter,
            vec![A::View, A::EditBudget],
        ),
        (&approver, work.as_str(), R::Viewer, vec![A::View]),
        (
            &approver,
            contract.as_str(),
            R::Approver,
            vec![A::View, A::AuthorizeContractStart, A::ApproveChange],
        ),
    ] {
        fixture_grant(h, &owner, member, scope_id, role, acts)
            .await
            .map_err(|e| format!("Concessão sintética de {}: {e}", role.label()))?;
    }
    let state = h.auth.access_context(&owner.session).await?.state;
    h.auth
        .access_execute(
            &owner.session,
            AccessCommand::SetPolicy {
                context: scope(&state),
                scope_id: contract.clone(),
                action: A::ApproveChange,
                threshold: "1000".parse()?,
                approvals_above_threshold: 1,
                segregate_proposer: true,
                expected_version: None,
            },
        )
        .await?;
    let state = h.auth.access_context(&owner.session).await?.state;
    h.auth.portfolio_execute(
        &owner.session,
        PortfolioCommand {
            context: scope(&state), key: Uuid::new_v4().to_string(),
            work_id: work.clone(), expected_version: None, reason: "Carteira sintética de ensaio".into(),
            input: serde_json::from_value(json!({
                "title":WORK, "development":"", "asset_name":"", "ownership":"owned", "cost_center":"",
                "external_reference":"", "status":"planned", "address":"", "latitude":null,
                "longitude":null,"section":"","dimension":"1","unit":"un",
                "localities":[{"municipality":"Florianópolis","uf":"SC","percentage":"100","dimension":"1"}],
                "contract_ids":[contract]
            }))?,
        },
    ).await?;
    let owner_id = state.current_user_id.parse::<Uuid>()?;
    let approver_id = h
        .auth
        .access_context(&approver.session)
        .await?
        .state
        .current_user_id
        .parse::<Uuid>()?;
    let store = AuthStore::new(database().await?);
    let mut tx = store.begin().await?;
    let today = tx.now().await?.date();
    tx.commit().await?;
    let start = (0..5).fold(today, |day, _| day.previous_day().unwrap());
    let signed = (0..5).fold(start, |day, _| day.previous_day().unwrap());
    let end = (0..30).fold(start, |day, _| day.next_day().unwrap());
    let until = (0..60).fold(end, |day, _| day.next_day().unwrap());
    let measured_end = start.next_day().unwrap();
    let start = start.to_string();
    let signed = signed.to_string();
    let end = end.to_string();
    let until = until.to_string();
    let measurement_end = measured_end.to_string();
    let tenant = company_id.parse::<Uuid>()?;
    prepared_budget(
        &store,
        tenant,
        (owner_id, approver_id),
        (&work, &budget),
        &start,
    )
    .await?;

    let instrument = accepted_pdf(
        &store,
        tenant,
        owner_id,
        &contract,
        (17, "Instrumento de ensaio.pdf", "contractual"),
    )
    .await?;
    let order = accepted_pdf(
        &store,
        tenant,
        owner_id,
        &contract,
        (18, "Ordem de início de ensaio.pdf", "contractual"),
    )
    .await?;
    let art = accepted_pdf(
        &store,
        tenant,
        owner_id,
        &work,
        (19, "ART de ensaio.pdf", "technical"),
    )
    .await?;
    let client = party(
        h,
        &owner,
        "Contratante sintético",
        PartyRole::Customer,
        None,
    )
    .await?;
    let supplier = party(h, &owner, "Contratada sintética", PartyRole::Supplier, None).await?;
    let professional = party(
        h,
        &owner,
        "Profissional responsável sintético",
        PartyRole::Professional,
        Some(Professional {
            council: "CREA".into(),
            registration: "234567-8".into(),
            uf: "SC".into(),
            valid_from: Some(signed.parse()?),
            valid_until: Some(until.parse()?),
        }),
    )
    .await?;
    let owner_context = reliability(h, &owner).await?;
    h.auth.obligations_execute(
        &owner.session,
        ObligationCommand {
            context: owner_context.clone(), operation_key:Uuid::new_v4().to_string(),
            scope_id:work.clone(), obligation_id:None, expected_version:None,
            reason:"Conferir ART fictícia para início".into(), confirm:true,
            spec:serde_json::from_value(json!({
              "kind":ObligationKind::Art,"activity":TechnicalActivity::Execution,
              "discipline":"Pavimentação","description":"Responsabilidade pela execução de ensaio",
              "professional_id":professional,"number":"2620261234567","issuer":"CREA-SC",
              "valid_from":signed,"valid_until":until,"activity_on":start,"registered_on":signed,
              "rrt_timing":null,"document_id":art,"document_version":1,"exception":null,"replaces_id":null
            }))?,
        },
    ).await?;
    let reference = |id: &str| json!({"tenant":company_id,"id":id});
    for (prev, change) in [
        (
            None,
            json!({"action":"create_contract","quote":null,"draft":{
              "external_reference":null,"perspective":"expense","kind":"construction","regime":"unit_price",
              "object":CONTRACT,"parties":{"client":reference(&client),"contractor":reference(&supplier)},
              "proposal":null,"accepted_proposal_on":null,
              "dates":{"signed_on":signed,"valid_from":signed,"valid_to":until,
                 "execution":{"start_on":start,"duration":{"days":30},"formal_end_on":end}},
              "conditions":"Escopo e prazos fictícios para o teste autenticado.",
              "documents":[{"document":reference(&instrument.to_string()),"version":"1","kind":"instrument"}],
              "policies":{"calendar":"DIAS_FIXOS_SICOP","calculation":"C360-DECIMAL-1",
                  "authority":reference(&contract),"adjustment":"none","retention":"none","signature":"physical"},
              "work_allocations":[{"work":reference(&work),"declared_percent":"100"}],"declared_value":"1000"
            }}),
        ),
        (
            Some(1),
            json!({"action":"bind_budget","budget_scope":budget,"budget_version":4,
            "variation_id":"principal","priced_on":signed,"origins":{"regularizacao":"Pesquisa de preços fictícia"},
            "incidences":[]}),
        ),
        (Some(2), json!({"action":"formalize"})),
    ] {
        let stage = change["action"]
            .as_str()
            .ok_or("Ato sintético ausente")?
            .to_owned();
        let cmd: CommercialCommand = serde_json::from_value(json!({
            "context":owner_context,"scope_id":contract,"entity_id":contract,
            "expected_version":prev,"operation_key":Uuid::new_v4(),
            "reason":"Preparar contrato sintético","change":change
        }))
        .map_err(|e| format!("{stage} DTO: {e}"))?;
        h.auth
            .commercial_execute(&owner.session, cmd)
            .await
            .map_err(|e| format!("{stage}: {e:?}"))?;
    }
    let approver_context = reliability(h, &approver).await?;
    for (member, context, change) in [
        (
            &owner,
            &owner_context,
            PlanningChange::CreateOriginalSchedule,
        ),
        (
            &approver,
            &approver_context,
            PlanningChange::ApproveSchedule {
                schedule_version: 0,
            },
        ),
    ] {
        h.auth
            .execution_planning_execute(
                &member.session,
                PlanningCommand {
                    context: context.clone(),
                    contract_id: contract.parse()?,
                    expected_contract_version: 3,
                    operation_key: Uuid::new_v4().to_string(),
                    reason: "Planejamento sintético da execução".into(),
                    change,
                },
            )
            .await?;
    }
    let input: StartInput = serde_json::from_value(json!({
        "context":approver_context,"contract_id":contract,"contract_version":3,"schedule_version":0,
        "operation_key":Uuid::new_v4(),"number":"OS-031","issued_on":start,"starts_on":start,
        "document":{"id":order,"version":1},"reason":"Início formal da execução fictícia",
        "license_explanations":[{"work_id":work,"reason":"Ensaio sintético interno sem licença aplicável."}]
    }))?;
    let preview = h
        .auth
        .contract_start_preview(&approver.session, &input)
        .await?;
    assert_eq!(preview.order.window.ends_on.to_string(), end);
    h.auth
        .contract_start_confirm(
            &approver.session,
            StartConfirm {
                input,
                confirmation: preview.confirmation,
            },
        )
        .await?;
    Ok(Graph {
        owner,
        approver,
        stranger,
        work,
        contract,
        start,
        measurement_end,
    })
}

async fn authenticate(h: &Harness, browser: &Browser, person: &AccountFixture) -> TestResult {
    browser.navigate(&h.app_url).await?;
    browser
        .post(
            "cookie",
            json!({"cookie":{
                "name":"__Host-canteiro-session","value":person.session,"path":"/",
                "secure":true,"httpOnly":true,"sameSite":"Strict"
            }}),
        )
        .await?;
    Ok(())
}

async fn geometry(browser: &Browser, path: &str, width: u32) -> TestResult<Value> {
    let state = browser.execute(r#"
        const main = document.querySelector("main");
        const visible = el => !!el.getClientRects().length && getComputedStyle(el).visibility !== "hidden";
        const fields = [...(main?.querySelectorAll("input:not([type=hidden]),select,textarea") ?? [])].filter(visible);
        return {
            width: innerWidth, layout: document.documentElement.clientWidth,
            scroll: document.documentElement.scrollWidth,
            headings: document.querySelectorAll("main h1").length,
            fields: fields.length,
            forms: [...(main?.querySelectorAll("form") ?? [])].filter(visible).length,
            unlabelled: fields.filter(el => {
                const labels=[...el.labels ?? []];
                const aria=el.getAttribute("aria-label");
                const labelledBy=(el.getAttribute("aria-labelledby") ?? "").split(" ").filter(Boolean);
                return !aria?.trim() && !labels.some(l=>l.textContent.trim()) &&
                    !labelledBy.some(id=>document.getElementById(id)?.textContent?.trim());
            }).map(el=>el.name || el.id || el.tagName)
        };
    "#).await?;
    assert_eq!(state["width"], width, "viewport {path}: {state}");
    assert!(
        state["scroll"]
            .as_u64()
            .zip(state["layout"].as_u64())
            .is_some_and(|(scroll, layout)| scroll <= layout),
        "Horizontal overflow in {path}: {state}",
    );
    assert_eq!(
        state["headings"], 1,
        "Título principal ausente ou ambíguo em {path}"
    );
    assert_eq!(
        state["unlabelled"],
        json!([]),
        "Controles sem rótulo em {path}: {state}"
    );
    Ok(state)
}

#[tokio::test]
#[ignore = "requer PostgreSQL, servidor, WASM e Chrome/ChromeDriver fixados"]
async fn measurement_hubs_require_scope_and_work_by_keyboard_at_two_widths() -> TestResult {
    let h = Harness::start(REPORT).await?;
    let graph = graph(&h).await?;
    let result = journey(&h, &graph).await;
    if result.is_err() {
        // Não registrar corpos da aplicação, sessão ou detalhes de ambiente como evidência.
        write_json(
            &h.evidence.join(format!("{REPORT}.json")),
            &json!({"status":"failed"}),
        )?;
    }
    result
}

// A captura de página inteira começa no topo mesmo após o foco rolar
// até o formulário. Não altera o foco nem os valores da página.
async fn scroll_for_full_capture(browser: &Browser) -> TestResult {
    browser
        .execute("window.scrollTo({top:0,left:0,behavior:'instant'}); return true;")
        .await?;
    Ok(())
}

async fn focus_record_controls(browser: &Browser, stem: &str) -> TestResult<String> {
    let selector = match stem {
        "paralisacoes" => {
            let order = "main details:has(input[name='action'][value='pause'])";
            browser.tab_to(&format!("{order} > summary")).await?;
            browser.key(ENTER).await?;
            assert_eq!(browser.property(order, "open").await?, true);
            "main details[open]:has(input[name='action'][value='pause']) button[type='submit']"
        }
        "medicoes" => "form[method='post'][action='/privado/medicoes/acao'] button[type='submit']",
        "conferencia" => "main a[href*='/privado/medicoes'], main form button[type='submit']",
        _ => return Err("Tela de execução inesperada".into()),
    };
    browser.tab_to(selector).await?;
    let label = browser
        .execute(r#"return document.activeElement?.textContent?.trim() ?? "";"#)
        .await?;
    let label = label
        .as_str()
        .filter(|v| !v.is_empty())
        .ok_or("Ação em foco sem título")?;
    Ok(label.to_owned())
}

async fn journey(h: &Harness, graph: &Graph) -> TestResult {
    let pages = [
        (
            "/privado/paralisacoes",
            "Paralisação e retomada",
            "paralisacoes",
        ),
        ("/privado/medicoes", "Medições", "medicoes"),
        (
            "/privado/conferencia-medicoes",
            "Conferência de medições",
            "conferencia",
        ),
    ];
    let browser = Browser::start(h).await?;
    let denied = Browser::start(h).await?;
    authenticate(h, &denied, &graph.stranger).await?;
    authenticate(h, &browser, &graph.owner).await?;
    let mut measurements = Vec::new();
    for (path, heading, stem) in pages {
        let plain = format!("{}{path}", h.app_url);
        let selection = if stem == "paralisacoes" {
            format!("contrato={}", graph.contract)
        } else {
            format!("obra={}&contrato={}", graph.work, graph.contract)
        };
        let target = format!("{plain}?{selection}");
        let anonymous = h.http.get(&plain).send().await?;
        assert!(
            !anonymous.status().is_success(),
            "Resposta privada disponível sem sessão em {path}"
        );
        let response = h
            .http
            .get(&target)
            .header(
                "Cookie",
                format!("__Host-canteiro-session={}", graph.stranger.session),
            )
            .send()
            .await?;
        let status = response.status();
        let body = response.text().await?;
        assert!(
            !body.contains(CONTRACT) && !body.contains(WORK) && !body.contains(SERVICE),
            "Dados de outro escopo expostos em {path} ({status})"
        );
        denied.navigate(&plain).await?;
        assert_eq!(denied.text("main h1").await?, heading);
        let only_self=denied.execute(r#"return ![...document.querySelectorAll("main form")].some(f=>f.method.toLowerCase()==="post");"#).await?;
        assert_eq!(
            only_self, true,
            "Só estar na empresa não concede gravação em {path}"
        );
        for width in [360, 1280] {
            browser.viewport(width, 900, width == 360).await?;
            browser
                .navigate(&format!("{}/privado/inicio", h.app_url))
                .await?;
            browser
                .tab_to(&format!(r#"nav[aria-label="Áreas"] a[href="{path}"]"#))
                .await?;
            browser.key(ENTER).await?;
            browser
                .wait(
                    &format!(
                        "return location.pathname==={};",
                        serde_json::to_string(path)?
                    ),
                    WAIT,
                )
                .await?;
            assert_eq!(browser.text("main h1").await?, heading);
            let state = geometry(&browser, path, width).await?;
            browser
                .full_screenshot(
                    &h.evidence
                        .join(format!("medicoes-{stem}-inicio-{width}.png")),
                )
                .await?;
            measurements.push(json!({"route":path,"width":width,"state":"hub","layout":state}));
            if stem == "conferencia" {
                // A conferência não tem seleção sem uma medição específica.
                focus_record_controls(&browser, stem).await?;
                continue;
            }
            browser.navigate(&target).await?;
            assert_eq!(browser.text("main h1").await?, heading);
            let focused = focus_record_controls(&browser, stem).await?;
            let state = geometry(&browser, path, width).await?;
            scroll_for_full_capture(&browser).await?;
            browser
                .full_screenshot(
                    &h.evidence
                        .join(format!("medicoes-{stem}-selecao-{width}.png")),
                )
                .await?;
            measurements.push(json!({"route":path,"width":width,"state":"selected","layout":state,"keyboard":focused}));
        }
    }
    let focused_data = native_measurements(h, &browser, graph).await?;
    measurements.extend(focused_data);
    browser.close().await?;
    denied.close().await?;
    write_json(
        &h.evidence.join(format!("{REPORT}.json")),
        &json!({"status":"passed","scope":"rotas autenticadas, controles selecionados, rascunhos e prévia WASM/servidor por teclado; nenhum pagamento ou aceite financeiro",
            "environment":h.environment,"browser":browser.versions,"layouts":measurements}),
    )?;
    Ok(())
}

const RECORDS: &str = "/privado/medicoes";
const CALC: &str = "/privado/medicoes/quantidades";
const REVIEW: &str = "/privado/conferencia-medicoes";

fn scoped_url(h: &Harness, path: &str, graph: &Graph, id: Option<Uuid>) -> String {
    let root = format!(
        "{}{path}?obra={}&contrato={}",
        h.app_url, graph.work, graph.contract
    );
    id.map_or_else(|| root.clone(), |id| format!("{root}&medicao={id}"))
}

async fn active_receipt(
    h: &Harness,
    browser: &Browser,
    graph: &Graph,
) -> TestResult<MeasurementReceipt> {
    browser.wait(
        "return new URLSearchParams(location.search).has('medicao') || !!document.querySelector('main [role=alert]');",
        WAIT,
    ).await?;
    let error = browser
        .execute("return document.querySelector('main [role=alert]')?.textContent.trim() ?? '';")
        .await?;
    if let Some(message) = error.as_str().filter(|v| !v.is_empty()) {
        return Err(format!("A capa sintética não foi gravada: {message}").into());
    }
    let selection = browser
        .execute("return new URLSearchParams(location.search).get('medicao');")
        .await?;
    let id = selection
        .as_str()
        .ok_or("A sequência não informa a medição criada")?;
    let query = MeasurementQuery {
        work_id: Some(graph.work.parse()?),
        contract_id: Some(graph.contract.parse()?),
        measurement_id: Some(id.parse()?),
        ..MeasurementQuery::default()
    };
    let page: MeasurementPage = h.auth.measurement_page(&graph.owner.session, query).await?;
    Ok(page
        .detail
        .ok_or("A medição criada não está disponível para consulta")?
        .summary
        .receipt)
}

async fn submit_creation(
    h: &Harness,
    browser: &Browser,
    graph: &Graph,
    kind: &str,
) -> TestResult<MeasurementReceipt> {
    browser
        .navigate(&scoped_url(h, RECORDS, graph, None))
        .await?;
    if kind == "no_progress" {
        let details = "main details:has([name='kind'][value='no_progress'])";
        if browser.property(details, "open").await? == false {
            browser.tab_to(&format!("{details} > summary")).await?;
            browser.key(ENTER).await?;
        }
        assert_eq!(browser.property(details, "open").await?, true);
    }
    let form = format!("form[action='/privado/medicoes/acao']:has([name='kind'][value='{kind}'])");
    let reason = format!("{form} [name='reason']");
    browser.tab_to(&reason).await?;
    browser
        .fill(&reason, "Registro sintético pela jornada autenticada")
        .await?;
    if kind == "no_progress" {
        let field = format!("{form} [name='explanation']");
        browser.tab_to(&field).await?;
        browser
            .fill(&field, "Etapa sem avanço na competência de ensaio.")
            .await?;
    }
    let submit = format!("{form} button[type='submit']");
    browser.tab_to(&submit).await?;
    browser.key(ENTER).await?;
    active_receipt(h, browser, graph).await
}

async fn native_measurements(
    h: &Harness,
    browser: &Browser,
    graph: &Graph,
) -> TestResult<Vec<Value>> {
    let readonly = h
        .http
        .get(scoped_url(h, RECORDS, graph, None))
        .header(
            "Cookie",
            format!("__Host-canteiro-session={}", graph.approver.session),
        )
        .send()
        .await?;
    assert!(readonly.status().is_success());
    let reader = readonly.text().await?;
    assert!(
        !reader.contains("Abrir rascunho financeiro")
            && !reader.contains("Registrar período sem avanço")
    );
    browser.viewport(360, 900, true).await?;
    let zero = submit_creation(h, browser, graph, "no_progress").await?;
    assert_eq!(zero.sequence, 1);
    assert_eq!(zero.state.as_str(), "no_progress");
    assert!(
        browser
            .text("main")
            .await?
            .contains("R$ 0,00 · não gera parcela faturável")
    );
    let draft = submit_creation(h, browser, graph, "financial").await?;
    assert_eq!(draft.sequence, 2);
    assert_eq!(draft.state.as_str(), "draft");
    let draft_id = draft.id.as_uuid();
    for path in [RECORDS, CALC, REVIEW] {
        let response = h
            .http
            .get(scoped_url(h, path, graph, Some(draft_id)))
            .header(
                "Cookie",
                format!("__Host-canteiro-session={}", graph.stranger.session),
            )
            .send()
            .await?;
        assert!(
            !response.status().is_success(),
            "Referência de outra obra não pode selecionar dados em {path}"
        );
        let body = response.text().await?;
        assert!(!body.contains(WORK) && !body.contains(CONTRACT) && !body.contains(SERVICE));
    }
    let detail = h
        .auth
        .measurement_page(
            &graph.owner.session,
            MeasurementQuery {
                work_id: Some(graph.work.parse()?),
                contract_id: Some(graph.contract.parse()?),
                measurement_id: Some(draft.id),
                ..MeasurementQuery::default()
            },
        )
        .await?
        .detail
        .ok_or("Medição financeira ausente")?;
    assert_eq!(detail.header.starts_on.to_string(), graph.measurement_end);
    assert!(detail.header.starts_on.to_string() > graph.start);
    assert!(!detail.has_calculation);

    let calc_url = scoped_url(h, CALC, graph, Some(draft_id));
    browser
        .navigate(&scoped_url(h, RECORDS, graph, Some(draft_id)))
        .await?;
    let measure_link = "main a[href*='/privado/medicoes/quantidades']";
    browser.tab_to(measure_link).await?;
    browser.key(ENTER).await?;
    browser
        .wait(
            "return location.pathname==='/privado/medicoes/quantidades';",
            WAIT,
        )
        .await?;
    assert!(browser.text("main h1").await?.contains("Quantitativos"));
    let calc_form = "form[aria-label='Editar acumulados']";
    let qty = format!("{calc_form} [data-qty]");
    let why = format!("{calc_form} input[name='reason']");
    let preview = format!("{calc_form} button[name='action'][value='preview']");
    let save = format!("{calc_form} button[name='action'][value='save']");

    browser.wait("return document.querySelector('#measurement-workbench')?.dataset.browserPreview === 'ready';", WAIT).await?;
    browser.tab_to(&qty).await?;
    browser.fill(&qty, "101").await?;
    browser.wait("return /ultrapassa|limite/i.test(document.querySelector('[data-measure-output]')?.textContent ?? '');", WAIT).await?;
    browser
        .fill(&why, "Conferência sintética dos quantitativos")
        .await?;
    browser.tab_to(&preview).await?;
    browser.key(ENTER).await?;
    browser.wait("return /ultrapassa|limite/i.test(document.querySelector('main [role=alert]')?.textContent ?? '');", WAIT).await?;
    assert_eq!(browser.property(&qty, "value").await?, "101");
    assert_eq!(
        browser
            .execute(&format!(
                "return !document.querySelector({});",
                serde_json::to_string(&save)?
            ))
            .await?,
        true
    );

    browser.tab_to(&qty).await?;
    browser.fill(&qty, "35").await?;
    browser.wait("return document.querySelector('[data-measure-output]')?.textContent.includes('350,00');", WAIT).await?;
    browser.tab_to(&preview).await?;
    browser.key(ENTER).await?;
    browser
        .wait(
            "return document.querySelector('#resultado')?.textContent.includes('350,00');",
            WAIT,
        )
        .await?;
    let layout = geometry(browser, CALC, 360).await?;
    browser
        .full_screenshot(&h.evidence.join("medicoes-quantitativos-previa-360.png"))
        .await?;
    browser.tab_to(&save).await?;
    browser.key(ENTER).await?;
    browser.wait("return document.querySelector('#resultado h2')?.textContent.includes('Cálculo salvo');", WAIT).await?;
    let persisted = active_receipt(h, browser, graph).await?;
    assert_eq!(persisted.id, draft.id);
    assert_eq!(persisted.version, draft.version + 1);
    assert_eq!(persisted.state.as_str(), "draft");

    let mut result = vec![
        json!({"route":CALC,"width":360,"state":"preview","layout":layout,
        "localPreview":true,"serverPreview":true,"invalidDraftRetained":true,"nativeSave":true}),
    ];
    for width in [360, 1280] {
        browser.viewport(width, 900, width == 360).await?;
        browser.navigate(&calc_url).await?;
        assert!(browser.text("#resultado").await?.contains("350,00"));
        let state = geometry(browser, CALC, width).await?;
        browser
            .full_screenshot(
                &h.evidence
                    .join(format!("medicoes-quantitativos-salvo-{width}.png")),
            )
            .await?;
        result.push(json!({"route":CALC,"width":width,"state":"savedDraft","layout":state}));
        browser
            .tab_to("main a[href*='/privado/conferencia-medicoes']")
            .await?;
        browser.key(ENTER).await?;
        browser
            .wait(
                "return location.pathname==='/privado/conferencia-medicoes';",
                WAIT,
            )
            .await?;
        assert_eq!(browser.text("main h1").await?, "Conferência de medições");
        let content = browser.text("main").await?;
        assert!(content.contains(SERVICE) && content.contains("1 pendente"));
        assert_eq!(
            browser
                .execute("return !document.querySelector('form[data-review-item]');")
                .await?,
            true,
            "Sem comissão válida não se registra avaliação"
        );
        let settings = "main details:has(form[aria-label='Comissão da obra']) > summary";
        browser.tab_to(settings).await?;
        browser.key(ENTER).await?;
        browser.wait("return !!document.querySelector(\"details[open] form[aria-label='Comissão da obra']\");", WAIT).await?;
        let state = geometry(browser, REVIEW, width).await?;
        scroll_for_full_capture(browser).await?;
        browser
            .full_screenshot(
                &h.evidence
                    .join(format!("medicoes-conferencia-calculo-{width}.png")),
            )
            .await?;
        result.push(json!({"route":REVIEW,"width":width,"state":"savedDraftWithoutCommission","layout":state}));
    }
    Ok(result)
}
