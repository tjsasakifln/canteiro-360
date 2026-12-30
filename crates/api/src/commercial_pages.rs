//! Apresentação dos registros privados conferidos pelo serviço da aplicação.
use canteiro_contracts::{
    commercial::{
        BuyerQuote, CommercialChoice, CommercialContext, CommercialRecordKind, ContractView,
        QuoteView, SupplierQuoteView,
    },
    forms::format_decimal_pt_br,
};
use canteiro_domain::{
    CivilDate, EntityId,
    contracts::{
        AdjustmentMode, AdjustmentPolicy, ContractDocumentKind, ContractDraft, InstrumentState,
        RetentionPolicy, ServicePriceOrigin, TermDuration,
    },
};
use canteiro_web::commercial::{
    CommercialForm, CommercialPage, DataTable, Detail, Field, FieldKind, OptionItem, RecordKind,
    RecordSummary, TablePaging,
};
use std::fmt::Display;

fn base(ctx: &CommercialContext, title: &str, intro: &str) -> CommercialPage {
    CommercialPage {
        title: title.into(),
        intro: intro.into(),
        organization_name: ctx.organization_name.clone(),
        scope: ctx.context.clone(),
        csrf: ctx.csrf.clone(),
        ..CommercialPage::default()
    }
}

fn text(name: &str, label: &str, max: usize, required: bool) -> Field {
    Field::new(name, label, FieldKind::Text { max }, required)
}
fn long(name: &str, label: &str, max: usize, required: bool) -> Field {
    Field::new(name, label, FieldKind::Textarea { max }, required)
}
fn select(name: &str, label: &str, options: Vec<OptionItem>, required: bool) -> Field {
    Field::new(name, label, FieldKind::Select { options }, required)
}
fn date(name: &str, label: &str, required: bool) -> Field {
    Field::new(name, label, FieldKind::Date, required)
}
fn check(name: &str, label: &str, required: bool) -> Field {
    Field::new(name, label, FieldKind::Checkbox, required)
}
fn why(label: &str) -> Field {
    text("reason", label, 500, true)
}
fn options(items: &[(&str, &str)]) -> Vec<OptionItem> {
    items
        .iter()
        .map(|(id, label)| OptionItem::new(*id, *label))
        .collect()
}
fn choices(items: &[CommercialChoice]) -> Vec<OptionItem> {
    items
        .iter()
        .map(|pick| OptionItem::new(&pick.id, &pick.label))
        .collect()
}
fn name_for(items: &[CommercialChoice], id: EntityId) -> String {
    let id = id.to_string();
    items
        .iter()
        .find(|pick| pick.id == id)
        .map_or(id, |pick| pick.label.clone())
}
fn money(value: impl Display) -> String {
    format!("R$ {}", format_decimal_pt_br(&value.to_string()))
}
fn decimal(value: impl Display) -> String {
    format_decimal_pt_br(&value.to_string())
}
fn input_decimal(value: impl Display) -> String {
    value.to_string().replace('.', ",")
}
fn on(date: CivilDate) -> String {
    let (year, month, day) = date.as_naive_date().to_calendar_date();
    format!("{day:02}/{:02}/{year:04}", month as u8)
}
fn labels(values: &[String], empty: &str) -> String {
    if values.is_empty() {
        empty.into()
    } else {
        values.join("\n")
    }
}
fn facts(values: &[(&str, String)]) -> Vec<(String, String)> {
    values
        .iter()
        .map(|(label, value)| ((*label).into(), value.clone()))
        .collect()
}
fn command(
    action: &str,
    title: &str,
    description: &str,
    submit: &str,
    fields: Vec<Field>,
) -> CommercialForm {
    CommercialForm {
        title: title.into(),
        description: description.into(),
        action: action.into(),
        operation_key: uuid::Uuid::new_v4().to_string(),
        fields,
        submit_label: submit.into(),
        ..CommercialForm::default()
    }
}
fn target(
    mut form: CommercialForm,
    scope: EntityId,
    entity: EntityId,
    version: i64,
) -> CommercialForm {
    form.scope_id = Some(scope.to_string());
    form.entity_id = Some(entity.to_string());
    form.expected_version = Some(version);
    form
}
fn table(title: &str, headings: &[&str], rows: Vec<Vec<String>>, empty_message: &str) -> DataTable {
    DataTable {
        title: title.into(),
        headings: headings.iter().map(|heading| (*heading).into()).collect(),
        rows,
        empty_message: empty_message.into(),
        paging: None,
    }
}

const SERVICE_PAGE_SIZE: usize = 50;

fn service_page(
    total: usize,
    requested: usize,
    kind: &str,
    scope: EntityId,
    id: EntityId,
) -> (usize, Option<TablePaging>) {
    let pages = total.div_ceil(SERVICE_PAGE_SIZE).max(1);
    let current = requested.clamp(1, pages);
    let url = |page| {
        format!("/privado/contratacao?scope_id={scope}&kind={kind}&id={id}&table_page={page}")
    };
    let paging = (pages > 1).then(|| TablePaging {
        label: format!("Página {current} de {pages} · {total} registros"),
        previous: (current > 1).then(|| url(current - 1)),
        next: (current < pages).then(|| url(current + 1)),
    });
    ((current - 1) * SERVICE_PAGE_SIZE, paging)
}

pub(crate) fn hub(ctx: CommercialContext) -> CommercialPage {
    let mut page = base(
        &ctx,
        "Contratação privada",
        "Compare propostas de fornecedores, prepare o instrumento e confira o orçamento de referência antes de formalizar.",
    );
    page.listings = ctx
        .records
        .iter()
        .map(|record| RecordSummary {
            title: record.title.clone(),
            scope_id: record.scope_id.to_string(),
            id: record.id.to_string(),
            kind: match record.kind {
                CommercialRecordKind::Quote => RecordKind::Quote,
                CommercialRecordKind::Contract => RecordKind::Contract,
            },
            status: record.version.map_or_else(
                || "Convite recebido".into(),
                |version| format!("Versão salva {version}"),
            ),
            description: match record.kind {
                CommercialRecordKind::Quote if record.version.is_none() => {
                    "Ver serviços e enviar sua proposta."
                }
                CommercialRecordKind::Quote => "Abrir propostas e conferir a seleção.",
                CommercialRecordKind::Contract => {
                    "Conferir partes, vigência e serviços contratados."
                }
            }
            .into(),
        })
        .collect();
    if !ctx.budget_scopes.is_empty() {
        let mut create = command(
            "create_quote", "Abrir cotação", "Os convidados receberão o mesmo escopo para cotar. Cada fornecedor vê apenas sua proposta.",
            "Registrar cotação",
            vec![
                select("scope_id", "Orçamento de referência", choices(&ctx.budget_scopes), true),
                text("budget_version", "Revisão do orçamento", 12, true),
                text("variation_id", "Identificação da variação", 120, true),
                date("opens_on", "Abertura para propostas", true),
                date("closes_on", "Último dia de envio", true),
                long("invitations", "Fornecedores convidados", 50_000, true)
                    .help("Informe um por linha: identificação do fornecedor; identificação da conta convidada. Consulte os cadastros e os acessos antes de enviar."),
                check("publish_reference_prices", "Mostrar preços unitários de referência aos convidados", false),
                why("Motivo da abertura"),
            ],
        );
        create.entity_id = Some(uuid::Uuid::new_v4().to_string());
        page.forms.push(create);
    }
    let new_contracts = ctx
        .contract_scopes
        .iter()
        .filter(|scope| {
            !ctx.records.iter().any(|record| {
                record.kind == CommercialRecordKind::Contract && record.id.to_string() == scope.id
            })
        })
        .map(|scope| OptionItem::new(&scope.id, &scope.label))
        .collect::<Vec<_>>();
    if !new_contracts.is_empty() {
        let mut fields = vec![select(
            "scope_id",
            "Cadastro de contrato",
            new_contracts,
            true,
        )];
        fields.extend(draft_fields(&ctx, None));
        fields.extend([
            text("quote_origin", "Cotação aprovada (se houver)", 120, false)
                .help("Informe: identificação do orçamento; identificação da cotação; versão da cotação aprovada."),
            why("Motivo do cadastro"),
        ]);
        page.forms.push(command(
            "create_contract",
            "Preparar contrato",
            "O contrato será salvo em rascunho. Para cadastrar, é preciso ter vínculo permanente de gestão. O rascunho não autoriza execução, medição nem cobrança.",
            "Salvar contrato em rascunho",
            fields,
        ));
    }
    page
}

pub(crate) fn quote(
    ctx: CommercialContext,
    scope: EntityId,
    id: EntityId,
    view: QuoteView,
    requested: usize,
) -> CommercialPage {
    match view {
        QuoteView::Buyer(view) => buyer_quote(&ctx, scope, id, view, requested),
        QuoteView::Supplier(view) => supplier_quote(&ctx, scope, id, view, requested),
    }
}

fn buyer_quote(
    ctx: &CommercialContext,
    scope: EntityId,
    id: EntityId,
    view: BuyerQuote,
    requested: usize,
) -> CommercialPage {
    let mut page = base(
        ctx,
        "Cotação privada",
        "Compare preço, prazo, serviços não cotados e exclusões antes de propor uma escolha.",
    );
    let same_scope = view.budget_version == view.live_budget_version;
    let chosen = view.selection.is_some();
    let pending = view.pending_proposal.is_some();
    page.details.push(Detail {
            links: vec![],
        title: "Escopo de comparação".into(),
        facts: facts(&[
            ("Variação de orçamento", view.variation_id.clone()),
            ("Revisão usada na cotação", view.budget_version.to_string()),
            ("Revisão atual do orçamento", view.live_budget_version.to_string()),
            ("Identificação da cotação", id.to_string()),
            ("Versão salva da cotação", view.version.to_string()),
            ("Estado", if chosen { "Fornecedor escolhido" } else if !same_scope {
                "Escopo alterado"
            } else if pending { "Escolha aguardando aprovação" } else {
                "Em comparação"
            }.into()),
        ]),
        message: (!same_scope && !chosen).then(|| {
            "O orçamento mudou. Reconferir o escopo abre uma nova rodada; valores da rodada anterior não serão tratados como equivalentes.".into()
        }),
    });
    if let Some(selected) = view.selection {
        page.details.push(Detail {
            links: vec![],
            title: "Fornecedor escolhido".into(),
            facts: facts(&[
                ("Fornecedor", name_for(&ctx.party_choices, selected.supplier_id)),
                ("Proposta", selected.decision.proposal_id.to_string()),
                ("Subtotal cotado", money(selected.offered_total)),
                ("Motivo da escolha", selected.decision.reason),
                ("Orçamento da cotação", scope.to_string()),
                ("Identificação da cotação", id.to_string()),
                ("Versão para vincular ao contrato", view.version.to_string()),
            ]),
            message: Some("A escolha fica registrada para o contrato. Não formaliza o instrumento nem autoriza o início da obra.".into()),
        });
    }
    if let Some(proposal) = view.pending_proposal {
        page.details.push(Detail {
            links: vec![],
            title: "Escolha aguardando aprovação".into(),
            facts: facts(&[
                ("Proposta", proposal.to_string()),
                ("Motivo", view.pending_reason.unwrap_or_default()),
            ]),
            message: Some("A decisão respeita o limite de valor e pode depender de outra pessoa ou de mais de uma aprovação.".into()),
        });
    }
    if same_scope {
        let rows = view
            .proposals
            .iter()
            .map(|offer| {
                vec![
                    name_for(&ctx.party_choices, offer.supplier_id),
                    money(offer.offered_total),
                    offer
                        .equivalent_total
                        .map_or_else(|| "Não equivalente".into(), money),
                    if offer.omitted_items.is_empty() {
                        "Nenhum".into()
                    } else {
                        format!("{} · confira por serviço", offer.omitted_items.len())
                    },
                    labels(&offer.exclusions, "Nenhuma"),
                    format!("{} dias", offer.lead_time_days),
                    format!(
                        "{} ({})",
                        on(offer.valid_until),
                        if offer.in_force { "vigente" } else { "vencida" }
                    ),
                ]
            })
            .collect();
        page.tables.push(table(
            "Propostas comparadas",
            &[
                "Fornecedor",
                "Subtotal cotado",
                "Total equivalente",
                "Serviços omitidos",
                "Exclusões",
                "Prazo",
                "Validade",
            ],
            rows,
            "Nenhum fornecedor enviou proposta para esta versão do escopo.",
        ));
        let count = view.proposals.iter().map(|offer| offer.items.len()).sum();
        let (offset, paging) = service_page(count, requested, "quote", scope, id);
        let rows = view
            .proposals
            .iter()
            .flat_map(|offer| {
                offer
                    .items
                    .iter()
                    .map(move |item| (offer.supplier_id, item))
            })
            .skip(offset)
            .take(SERVICE_PAGE_SIZE)
            .map(|(supplier, item)| {
                vec![
                    item.item_id.clone(),
                    name_for(&ctx.party_choices, supplier),
                    item.unit_price.map_or_else(|| "Omitido".into(), money),
                    item.amount.map_or_else(|| "Omitido".into(), money),
                ]
            })
            .collect();
        let mut items = table(
            "Serviços cotados",
            &[
                "Identificação do serviço",
                "Fornecedor",
                "Preço unitário",
                "Valor no escopo comum",
            ],
            rows,
            "Nenhum serviço precificado.",
        );
        items.paging = paging;
        page.tables.push(items);
        for offer in &view.proposals {
            let label = name_for(&ctx.party_choices, offer.supplier_id);
            if !offer.attachments.is_empty() {
                page.details.push(Detail {
            links: ctx.context.as_ref().map_or_else(Vec::new, |context| {
                        offer.attachments.iter().enumerate().map(|(i, doc)| (
                            format!(
                                "/api/commercial/quotes/{scope}/{id}/attachments/{}/{}?organization_id={}&context_version={}",
                                doc.document_id, doc.version, context.organization_id, context.context_version,
                            ),
                            format!("Baixar documento {} · {label}", i + 1),
                        )).collect()
                    }),
                    title: format!("Documentos da proposta · {label}"),
                    facts: facts(&offer.attachments.iter().map(|doc| ("Documento", format!("{} · versão {}", doc.document_id, doc.version))).collect::<Vec<_>>()),
                    message: Some("As versões ficam registradas junto à proposta. O acesso ao conteúdo segue a permissão do documento.".into()),
                });
            }
        }
    }
    if view.can_edit && !chosen && !same_scope {
        page.forms.push(target(command(
            "reconfirm_quote", "Reconferir escopo e abrir nova rodada",
            "A nova rodada exige que os fornecedores confirmem seus preços para o escopo atual.",
            "Registrar nova rodada",
            vec![
                text("budget_version", "Revisão atual do orçamento", 12, true).value(view.live_budget_version.to_string()),
                date("opens_on", "Abertura para propostas", true),
                date("closes_on", "Último dia de envio", true),
                why("Motivo da reconferência"),
            ],
        ), scope, id, view.version));
    }
    let proposal_choices = view
        .proposals
        .iter()
        .filter(|offer| offer.in_force)
        .map(|offer| {
            let summary = if offer.equivalent_total.is_none() {
                format!(
                    "{} · {} · escopo com ressalvas",
                    name_for(&ctx.party_choices, offer.supplier_id),
                    money(offer.offered_total)
                )
            } else {
                format!(
                    "{} · {}",
                    name_for(&ctx.party_choices, offer.supplier_id),
                    money(offer.offered_total)
                )
            };
            OptionItem::new(offer.proposal_id.to_string(), summary)
        })
        .collect::<Vec<_>>();
    if view.can_edit && !chosen && same_scope && !proposal_choices.is_empty() {
        page.forms.push(target(command(
            "propose_supplier", "Propor escolha para aprovação",
            "Confira o escopo e justifique a escolha. Uma oferta com itens omitidos continua não equivalente.",
            "Enviar escolha para aprovação",
            vec![
                select("proposal_id", "Proposta escolhida", proposal_choices, true),
                check("acknowledged_exclusions", "Conferi as ressalvas e os serviços omitidos", false),
                why("Motivo da escolha"),
            ],
        ), scope, id, view.version));
    }
    if view.can_decide && pending && !chosen && same_scope {
        page.forms.push(target(command(
            "select_supplier", "Aprovar escolha do fornecedor",
            "A aprovação se refere à escolha e à versão apresentadas acima. Não formaliza contrato.",
            "Registrar aprovação",
            vec![why("Motivo da aprovação")],
        ), scope, id, view.version));
    }
    page
}

fn supplier_quote(
    ctx: &CommercialContext,
    scope: EntityId,
    id: EntityId,
    view: SupplierQuoteView,
    requested: usize,
) -> CommercialPage {
    let mut page = base(
        ctx,
        "Minha proposta",
        "Confira o escopo e informe apenas os serviços que sua empresa irá oferecer.",
    );
    if let Some(context) = &ctx.context {
        page.links.push((format!(
            "/api/commercial/quotes/{scope}/{id}/services.csv?organization_id={}&context_version={}",
            context.organization_id, context.context_version,
        ), "Baixar serviços para cotar (CSV)".into()));
    }
    let quote = view.quote;
    page.details.push(Detail {
        links: vec![],
        title: "Cotação recebida".into(),
        facts: facts(&[
            ("Versão do escopo convidado", quote.key.version.to_string()),
            (
                "Recebimento de propostas",
                format!("{} a {}", on(quote.opens_on), on(quote.closes_on)),
            ),
            (
                "Estado",
                if view.open {
                    "Recebendo propostas"
                } else {
                    "Envio indisponível"
                }
                .into(),
            ),
        ]),
        message: Some("Esta página mostra somente o seu convite e sua própria proposta.".into()),
    });
    let proposal = view.own_proposal;
    let reference = quote
        .items
        .iter()
        .any(|item| item.reference_price.is_some());
    let mut headings = vec![
        "Identificação",
        "Código",
        "Serviço",
        "Unidade",
        "Quantidade",
    ];
    if reference {
        headings.push("Preço unitário de referência");
    }
    if proposal.is_some() {
        headings.push("Preço unitário enviado");
    }
    let supplied = proposal.as_ref().map(|offer| {
        offer
            .items
            .iter()
            .map(|item| (item.item_id.as_str(), item.unit_price))
            .collect::<std::collections::BTreeMap<_, _>>()
    });
    let (offset, paging) = service_page(quote.items.len(), requested, "quote", scope, id);
    let mut services = table(
        "Serviços para cotar",
        &headings,
        quote
            .items
            .iter()
            .skip(offset)
            .take(SERVICE_PAGE_SIZE)
            .map(|item| {
                let mut row = vec![
                    item.id.clone(),
                    item.code.clone(),
                    item.description.clone(),
                    item.unit.to_string(),
                    decimal(item.quantity),
                ];
                if reference {
                    row.push(
                        item.reference_price
                            .map_or_else(|| "Não divulgado".into(), money),
                    );
                }
                if let Some(supplied) = &supplied {
                    row.push(
                        supplied
                            .get(item.id.as_str())
                            .map_or_else(|| "Omitido".into(), money),
                    );
                }
                row
            })
            .collect(),
        "Nenhum serviço disponível para esta rodada.",
    );
    services.paging = paging;
    page.tables.push(services);
    if let Some(saved) = &proposal {
        page.details.push(Detail {
            links: vec![],
            title: "Sua última proposta nesta rodada".into(),
            facts: facts(&[
                ("Validade", on(saved.valid_until)),
                ("Prazo", format!("{} dias", saved.lead_time_days)),
                ("Exclusões", labels(&saved.exclusions, "Nenhuma")),
            ]),
            message: None,
        });
    }
    if view.open {
        let terms = |render: fn(&canteiro_domain::quotes::ProposalInput) -> String| {
            proposal.as_ref().map_or_else(String::new, render)
        };
        page.forms.push(target(command("submit_proposal", "Enviar proposta",
            "O envio registra sua oferta para esta rodada. Itens que não forem precificados ficarão como omitidos.",
            "Registrar minha proposta",
            vec![
                date("valid_until", "Proposta válida até", true).value(terms(|p| p.valid_until.to_string())),
                text("lead_time_days", "Prazo de entrega em dias", 10, true).value(terms(|p| p.lead_time_days.to_string())),
                long("items", "Preços por serviço", 180_000, true)
                    .help("Informe um serviço por linha: identificação do serviço; preço unitário. Exemplo: SERV-01; 1234,56")
                    .value(terms(|p| p.items.iter().map(|item| format!("{};{}", item.item_id, input_decimal(item.unit_price))).collect::<Vec<_>>().join("\n"))),
                long("exclusions", "Exclusões (se houver)", 25_000, false)
                    .help("Informe uma exclusão por linha.").value(terms(|p| p.exclusions.join("\n"))),
                long("attachments", "Documentos complementares (opcional)", 4_000, false)
                    .help("Informe por linha: identificação do documento; versão.")
                    .value(terms(|p| p.attachments.iter().map(|doc| format!("{};{}", doc.document_id, doc.version)).collect::<Vec<_>>().join("\n"))),
                why("Motivo do envio"),
            ],
        ), scope, id, quote.key.version.get()));
    }
    page
}

const PROSPECTS: &[(&str, &str)] = &[("revenue", "Receita"), ("expense", "Despesa")];
const KINDS: &[(&str, &str)] = &[
    ("construction", "Obra"),
    ("technical_services", "Serviços técnicos"),
    ("supervision", "Supervisão ou consultoria"),
    ("direct_administration", "Administração direta"),
];
const REGIMES: &[(&str, &str)] = &[
    ("unit_price", "Preço unitário"),
    ("global_price", "Preço global"),
    ("direct_administration", "Administração direta"),
];
const DURATIONS: &[(&str, &str)] = &[
    ("days", "Dias"),
    ("months", "Meses civis"),
    ("years", "Anos civis"),
];
const CALENDARS: &[(&str, &str)] = &[
    ("CALENDARIO_CIVIL", "Calendário civil"),
    ("DIAS_FIXOS_SICOP", "Períodos de dias fixos"),
];
const ADJUSTMENTS: &[(&str, &str)] = &[
    ("none", "Sem reajuste"),
    ("per_work", "Reajuste por obra"),
    ("per_service", "Reajuste por serviço"),
];
const SIGNATURES: &[(&str, &str)] = &[
    ("physical", "Física"),
    ("electronic_agreed", "Eletrônica convencionada"),
    ("electronic_qualified", "Eletrônica qualificada"),
];

fn serialized(value: impl serde::Serialize) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|item| item.as_str().map(str::to_owned))
        .unwrap_or_default()
}
fn enum_label(items: &[(&str, &'static str)], value: impl serde::Serialize) -> &'static str {
    let value = serialized(value);
    items
        .iter()
        .find(|(key, _)| *key == value)
        .map_or("Não configurado", |(_, label)| *label)
}
fn document_value(kind: ContractDocumentKind) -> &'static str {
    match kind {
        ContractDocumentKind::Instrument => "instrument",
        ContractDocumentKind::Conditions => "conditions",
        ContractDocumentKind::Proposal => "proposal",
        ContractDocumentKind::LegalReview => "legal_review",
        ContractDocumentKind::Evidence => "evidence",
    }
}
fn document_label(kind: ContractDocumentKind) -> &'static str {
    match kind {
        ContractDocumentKind::Instrument => "Instrumento",
        ContractDocumentKind::Conditions => "Condições",
        ContractDocumentKind::Proposal => "Proposta",
        ContractDocumentKind::LegalReview => "Parecer jurídico",
        ContractDocumentKind::Evidence => "Evidência",
    }
}

fn draft_fields(ctx: &CommercialContext, draft: Option<&ContractDraft>) -> Vec<Field> {
    let saved = |render: fn(&ContractDraft) -> String| draft.map_or_else(String::new, render);
    let dates = draft.map(|draft| draft.dates);
    let term = dates.map(|d| match d.execution.duration {
        TermDuration::Days(count) => ("days", count),
        TermDuration::Months(count) => ("months", count),
        TermDuration::Years(count) => ("years", count),
    });
    let mut index_source = String::new();
    let mut price_base_on = String::new();
    let mut reference_on = String::new();
    let mut interval_months = String::new();
    let mut allow_negative = false;
    let mut adjustment = "none";
    if let Some(AdjustmentPolicy::Index {
        mode,
        source,
        price_base_on: base,
        reference_on: reference,
        interval_months: interval,
        allow_negative: negative,
    }) = draft.map(|draft| &draft.policies.adjustment)
    {
        adjustment = match mode {
            AdjustmentMode::PerWork => "per_work",
            AdjustmentMode::PerService => "per_service",
        };
        index_source = source.clone();
        price_base_on = base.to_string();
        reference_on = reference.to_string();
        interval_months = interval.to_string();
        allow_negative = *negative;
    }
    let available_works = ctx
        .work_choices
        .iter()
        .take(30)
        .map(|work| format!("{}: {}", work.label, work.id))
        .collect::<Vec<_>>();
    let mut work_help =
        "Informe uma obra por linha: identificação da obra; percentual. O total precisa ser 100%."
            .to_owned();
    if !available_works.is_empty() {
        work_help.push_str("\nIdentificações de obras com acesso nesta empresa:\n");
        work_help.push_str(&available_works.join("\n"));
    }
    let selected_party = |id: Option<EntityId>| id.map_or_else(String::new, |id| id.to_string());
    let party_input = |field, label, id, required| {
        if ctx.party_choices.is_empty() {
            text(field, label, 36, required)
                .value(selected_party(id))
                .help("Informe a identificação do cadastro da parte.")
        } else {
            select(field, label, choices(&ctx.party_choices), required).value(selected_party(id))
        }
    };
    vec![
        text("object", "Objeto do contrato", 800, true).value(saved(|d| d.object.clone())),
        text("external_reference", "Referência externa (se houver)", 160, false)
            .value(saved(|d| d.external_reference.clone().unwrap_or_default())),
        select("perspective", "Como o contrato entra nas contas da empresa", options(PROSPECTS), true)
            .value(saved(|d| serialized(d.perspective))),
        select("contract_kind", "Tipo de contrato", options(KINDS), true).value(saved(|d| serialized(d.kind))),
        select("regime", "Regime", options(REGIMES), true).value(saved(|d| serialized(d.regime))),
        party_input("client_id", "Contratante", draft.map(|d| d.parties.client.id), true),
        party_input("contractor_id", "Contratada", draft.and_then(|d| d.parties.contractor.map(|p| p.id)), false)
            .help("Obrigatória, salvo em administração direta."),
        date("accepted_proposal_on", "Aceite da proposta (se houver)", false)
            .value(saved(|d| d.accepted_proposal_on.map_or_else(String::new, |value| value.to_string()))),
        date("signed_on", "Assinatura do instrumento", false)
            .help("A assinatura é exigida para formalizar. A aprovação interna não é uma assinatura.")
            .value(dates.and_then(|d| d.signed_on).map_or_else(String::new, |value| value.to_string())),
        date("valid_from", "Início da vigência", true).value(dates.map_or_else(String::new, |d| d.valid_from.to_string())),
        date("valid_to", "Fim da vigência", true).value(dates.map_or_else(String::new, |d| d.valid_to.to_string())),
        date("start_on", "Início da execução previsto no instrumento", true)
            .value(dates.map_or_else(String::new, |d| d.execution.start_on.to_string())),
        text("duration", "Prazo original de execução", 10, true).value(term.map_or_else(String::new, |(_, count)| count.to_string())),
        select("term_unit", "Unidade do prazo", options(DURATIONS), true).value(term.map_or("", |(unit, _)| unit)),
        date("formal_end_on", "Término da execução no instrumento", true)
            .help("Informe a data registrada no instrumento. O prazo, a data e a vigência precisam ser compatíveis.")
            .value(dates.map_or_else(String::new, |d| d.execution.formal_end_on.to_string())),
        long("conditions", "Condições acordadas", 8_000, true).value(saved(|d| d.conditions.clone())),
        long("documents", "Documentos e suas versões", 20_000, false)
            .help("Informe por linha: identificação do documento; versão; tipo. Tipos aceitos: instrument (instrumento), conditions (condições), proposal (proposta), legal_review (parecer jurídico) e evidence (evidência).")
            .value(saved(|d| d.documents.iter().map(|doc| format!("{};{};{}", doc.document.id, doc.version, document_value(doc.kind))).collect::<Vec<_>>().join("\n"))),
        select("calendar", "Como contar os períodos do contrato", options(CALENDARS), true)
            .value(draft.map_or_else(|| "CALENDARIO_CIVIL".into(), |d| serialized(d.policies.calendar))),
        select("adjustment_mode", "Regra de reajuste", options(ADJUSTMENTS), true).value(adjustment),
        text("index_source", "Índice e fonte do reajuste", 180, false).value(index_source)
            .help("Preencha este e os próximos quatro campos se houver reajuste."),
        date("price_base_on", "Data-base dos preços", false).value(price_base_on),
        date("reference_on", "Data de referência do reajuste", false).value(reference_on),
        text("interval_months", "Intervalo entre reajustes, em meses", 5, false).value(interval_months),
        check("allow_negative", "Permitir reajuste negativo quando previsto no instrumento", false)
            .value(allow_negative.to_string()),
        text("retention_percent", "Retenção contratual em % (se houver)", 26, false)
            .value(saved(|d| match d.policies.retention {
                RetentionPolicy::None => String::new(),
                RetentionPolicy::Contractual { percent } => input_decimal(percent),
            })),
        select("signature", "Forma de assinatura", options(SIGNATURES), true)
            .value(saved(|d| serialized(d.policies.signature))),
        long("works", "Obras e rateio de valor", 50_000, true).help(work_help)
            .value(saved(|d| d.work_allocations.iter().map(|work| format!("{};{}", work.work.id, input_decimal(work.declared_percent))).collect::<Vec<_>>().join("\n"))),
        text("declared_value", "Valor registrado no instrumento (R$)", 34, true)
            .value(saved(|d| input_decimal(d.declared_value)))
            .help("Use, por exemplo, 15000,00. O valor calculado será conferido a partir dos serviços vinculados."),
    ]
}

pub(crate) fn contract(
    ctx: CommercialContext,
    scope: EntityId,
    view: ContractView,
    requested: usize,
) -> CommercialPage {
    let mut page = base(
        &ctx,
        "Ficha de contrato",
        "Confira partes, vigência, valor e serviços. A formalização do instrumento não inicia a execução.",
    );
    let contract = view.contract;
    let id = contract.id();
    let draft = contract.draft();
    let code = contract.code().to_string();
    let editable = view.editable;
    let is_draft = contract.instrument_state() == InstrumentState::Draft;
    page.details.push(Detail {
        links: vec![
            (
                format!("/privado/planejamento?contract={id}"),
                "Planejamento contratual".into(),
            ),
            (
                format!("/privado/inicio?contrato={id}"),
                "Ordem de início".into(),
            ),
        ],
        title: code,
        facts: facts(&[
            ("Objeto", draft.object.clone()),
            (
                "Instrumento",
                if is_draft { "Rascunho" } else { "Formalizado" }.into(),
            ),
            ("Execução", view.execution_state.label().into()),
            ("Versão", view.version.to_string()),
            (
                "Perspectiva",
                enum_label(PROSPECTS, draft.perspective).into(),
            ),
            ("Tipo", enum_label(KINDS, draft.kind).into()),
            ("Regime", enum_label(REGIMES, draft.regime).into()),
            (
                "Contratante",
                name_for(&ctx.party_choices, draft.parties.client.id),
            ),
            (
                "Contratada",
                draft.parties.contractor.map_or_else(
                    || "Não aplicável".into(),
                    |party| name_for(&ctx.party_choices, party.id),
                ),
            ),
            (
                "Assinatura",
                draft.dates.signed_on.map_or_else(|| "Pendente".into(), on),
            ),
            (
                "Vigência",
                format!(
                    "{} a {}",
                    on(draft.dates.valid_from),
                    on(draft.dates.valid_to)
                ),
            ),
            (
                "Execução prevista",
                format!(
                    "{} a {}",
                    on(draft.dates.execution.start_on),
                    on(draft.dates.execution.formal_end_on)
                ),
            ),
            (
                "Conversão do prazo",
                draft.dates.execution.equivalent_days().map_or_else(
                    |_| "Prazo inconsistente".into(),
                    |days| format!("{days} dias"),
                ),
            ),
            ("Condicionantes", draft.conditions.clone()),
            (
                "Assinatura prevista",
                enum_label(SIGNATURES, draft.policies.signature).into(),
            ),
        ]),
        message: Some(
            if is_draft {
                "Nenhuma execução, medição ou cobrança autorizada por este rascunho."
            } else if view.execution_state == canteiro_domain::contracts::ExecutionState::NotStarted
            {
                "A execução começa somente após uma ordem de início."
            } else if view.execution_state == canteiro_domain::contracts::ExecutionState::Paused {
                "A obra tem paralisação de todo o contrato. Consulte os termos e a situação do reinício."
            } else {
                "Consulte as datas e os documentos na ordem de início vinculada."
            }
            .into(),
        ),
    });
    let (adjustment, adjustment_detail) = match &draft.policies.adjustment {
        AdjustmentPolicy::None => ("Sem reajuste".into(), String::new()),
        AdjustmentPolicy::Index {
            mode,
            source,
            price_base_on,
            reference_on,
            interval_months,
            allow_negative,
        } => (
            match mode {
                AdjustmentMode::PerWork => "Por obra",
                AdjustmentMode::PerService => "Por serviço",
            }
            .into(),
            format!(
                "{source} · data-base {} · referência {} · intervalo de {} meses · índice negativo {}",
                on(*price_base_on),
                on(*reference_on),
                interval_months,
                if *allow_negative {
                    "admitido"
                } else {
                    "não admitido"
                }
            ),
        ),
    };
    page.details.push(Detail {
        title: "Condições do cálculo contratual".into(),
        facts: facts(&[
            (
                "Calendário",
                enum_label(CALENDARS, draft.policies.calendar).into(),
            ),
            ("Reajuste", adjustment),
            (
                "Retenção",
                match draft.policies.retention {
                    RetentionPolicy::None => "Sem retenção contratual".into(),
                    RetentionPolicy::Contractual { percent } => format!("{}%", decimal(percent)),
                },
            ),
        ]),
        links: vec![],
        message: (!adjustment_detail.is_empty()).then_some(adjustment_detail),
    });
    if let Some(quote) = view.source_quote {
        page.details.push(Detail {
            links: vec![],
            title: "Origem da seleção do fornecedor".into(),
            facts: facts(&[
                ("Cotação", quote.id.to_string()),
                ("Versão da decisão", quote.version.to_string()),
            ]),
            message: Some("O fornecedor escolhido fica vinculado a este contrato, mas a escolha e a formalização são atos distintos.".into()),
        });
        page.links.push((
            format!(
                "/privado/contratacao?scope_id={}&kind=quote&id={}",
                quote.scope_id, quote.id
            ),
            "Consultar cotação de origem".into(),
        ));
    }
    if !draft.documents.is_empty() {
        page.details.push(Detail {
            links: vec![],
            title: "Documentos e versões registrados".into(),
            facts: facts(
                &draft
                    .documents
                    .iter()
                    .map(|doc| {
                        (
                            document_label(doc.kind),
                            format!("{} · versão {}", doc.document.id, doc.version),
                        )
                    })
                    .collect::<Vec<_>>(),
            ),
            message: None,
        });
    }
    let values = contract.values().ok();
    let all_linked = values
        .as_ref()
        .is_some_and(|values| values.all_works_linked);
    let amounts_match = values
        .as_ref()
        .is_some_and(|values| values.difference.value().is_zero());
    let instrument_signed = draft.dates.signed_on.is_some()
        && draft
            .documents
            .iter()
            .filter(|doc| doc.kind == ContractDocumentKind::Instrument)
            .count()
            == 1;
    let mut blockers = Vec::new();
    if !all_linked {
        blockers.push("Vincule os serviços aprovados de todas as obras.");
    }
    if !amounts_match {
        blockers.push("Resolva a diferença entre o valor registrado e o calculado.");
    }
    if !instrument_signed {
        blockers.push("Informe a assinatura e vincule uma versão do instrumento.");
    }
    let can_formalize = blockers.is_empty();

    page.details.push(Detail {
        links: vec![],
        title: "Conferência de valores".into(),
        facts: facts(&[
            ("Valor registrado", money(draft.declared_value)),
            (
                "Valor calculado pelos serviços",
                values
                    .as_ref()
                    .map_or_else(|| "Indisponível".into(), |v| money(v.calculated)),
            ),
            (
                "Saldo dos serviços antes do início",
                values.as_ref().filter(|v| v.all_works_linked).map_or_else(
                    || "Aguardando vínculo completo".into(),
                    |v| money(v.calculated),
                ),
            ),
            (
                "Diferença, registrado menos calculado",
                values
                    .as_ref()
                    .map_or_else(|| "Indisponível".into(), |v| money(v.difference)),
            ),
            (
                "Comparação",
                if !all_linked {
                    "Vínculo incompleto"
                } else if amounts_match {
                    "Valores conciliados"
                } else {
                    "Valores diferentes"
                }
                .into(),
            ),
        ]),
        message: (is_draft && !can_formalize).then(|| blockers.join("\n")),
    });
    if let Some(values) = &values {
        page.tables.push(table(
            "Rateio entre obras",
            &[
                "Obra",
                "Rateio informado",
                "Valor no rateio informado",
                "Participação calculada",
                "Valor dos serviços",
            ],
            values
                .works
                .iter()
                .map(|work| {
                    vec![
                        name_for(&ctx.work_choices, work.work),
                        format!("{}%", decimal(work.declared_percent)),
                        money(work.value_at_declared_percent),
                        format!(
                            "{}%{}",
                            decimal(work.calculated_percent),
                            if work.percentage_residual {
                                " · inclui centésimo residual"
                            } else {
                                ""
                            }
                        ),
                        money(work.calculated_value),
                    ]
                })
                .collect(),
            "Nenhuma obra registrada.",
        ));
    }
    for (work_id, work) in contract.works() {
        let budget = work.budget_link();
        let name = name_for(&ctx.work_choices, *work_id);
        page.details.push(Detail {
            links: vec![],
            title: format!("Origem dos serviços · {name}"),
            facts: facts(&[
                ("Orçamento", budget.budget_id.clone()),
                ("Variação", budget.variation_id.clone()),
                ("Revisão aprovada", budget.revision.to_string()),
                ("Identificação da aprovação", budget.approval_id.to_string()),
                ("Valor contratado nesta obra", money(work.total())),
            ]),
            message: Some("Os serviços desta versão não mudam se o orçamento ou a tabela de preços forem revisados.".into()),
        });
    }
    let count = contract
        .works()
        .values()
        .map(|work| work.services().len())
        .sum();
    if count > 0 {
        let (offset, paging) = service_page(count, requested, "contract", scope, id);
        let rows = contract
            .works()
            .iter()
            .flat_map(|(work_id, work)| work.services().iter().map(move |line| (work_id, line)))
            .skip(offset)
            .take(SERVICE_PAGE_SIZE)
            .map(|(work_id, line)| {
                let mut origin = match &line.origin {
                    ServicePriceOrigin::PublishedCatalog {
                        catalog_id,
                        edition,
                    } => format!("{catalog_id} · edição {edition}"),
                    ServicePriceOrigin::JustifiedBudgetPrice { justification } => {
                        justification.clone()
                    }
                };
                if let Some(incidence) = &line.incidence {
                    origin.push_str(&format!(
                        "\nIncidência: {}% · base {} · versão {}\nTítulos incluídos: {}",
                        decimal(incidence.rule.rate),
                        money(incidence.base_value),
                        incidence.rule.version,
                        incidence.rule.eligible_titles.join(", ")
                    ));
                }
                vec![
                    format!("{} · {}", line.item, line.description),
                    format!("{} · {} · {}", line.title, line.stage, line.substage),
                    name_for(&ctx.work_choices, *work_id),
                    format!("{} {}", decimal(line.quantity), line.unit),
                    money(line.unit_price),
                    on(line.priced_on),
                    money(line.amount),
                    origin,
                ]
            })
            .collect();
        let mut services = table(
            "Serviços contratados",
            &[
                "Serviço",
                "Título e etapa",
                "Obra",
                "Quantidade",
                "Preço unitário",
                "Data do preço",
                "Total",
                "Origem",
            ],
            rows,
            "Nenhum serviço vinculado.",
        );
        services.paging = paging;
        page.tables.push(services);
    }
    if !is_draft {
        page.tables.push(table(
            "Histórico de pendências administrativas",
            &["Data do fato", "Data de registro (UTC)", "Autor", "Motivo"],
            contract
                .pending_events()
                .iter()
                .rev()
                .map(|event| {
                    vec![
                        on(event.effective_on),
                        event.recorded_at.to_string(),
                        event.actor.to_string(),
                        event.reason.clone(),
                    ]
                })
                .collect(),
            "Nenhuma pendência administrativa registrada.",
        ));
    }
    if editable && is_draft {
        let mut fields = draft_fields(&ctx, Some(draft));
        fields.push(why("Motivo da revisão"));
        page.forms.push(target(
            command(
                "update_contract",
                "Revisar rascunho",
                "O próximo salvamento mantém as versões anteriores no histórico.",
                "Salvar revisão do rascunho",
                fields,
            ),
            scope,
            id,
            view.version,
        ));
        {
            let budget = if ctx.budget_scopes.is_empty() {
                text("budget_scope", "Identificação do orçamento", 36, true)
            } else {
                select(
                    "budget_scope",
                    "Orçamento aprovado",
                    choices(&ctx.budget_scopes),
                    true,
                )
            };
            page.forms.push(target(command(
                "bind_budget", "Vincular ou substituir serviços de uma obra",
                "A variação precisa corresponder a uma obra deste contrato. O vínculo preserva a origem, a revisão e os valores usados no instrumento.",
                "Vincular pacote aprovado",
                vec![
                    budget,
                    text("budget_version", "Revisão aprovada", 12, true),
                    text("variation_id", "Identificação da variação aprovada", 120, true),
                    date("priced_on", "Data dos preços registrados", true),
                    long("origins", "Origem dos preços não tabelados", 120_000, false)
                        .help("Registre por linha: identificação do serviço; justificativa do preço."),
                    long("incidences", "Serviços percentuais (se houver)", 120_000, false)
                        .help("Informe por linha: serviço; versão; taxa em %; títulos elegíveis separados por |; true para incluir outras incidências, ou false para excluir."),
                    why("Motivo do vínculo"),
                ],
            ), scope, id, view.version));
        }
        if can_formalize {
            page.forms.push(target(command(
                "formalize", "Formalizar contrato",
                "Verifique o valor, a vigência e o documento assinado. A formalização exige política de aprovação no escopo do contrato. Este ato não autoriza o início da execução.",
                "Registrar formalização", vec![why("Motivo da formalização")],
            ), scope, id, view.version));
        }
    } else if editable {
        page.forms.push(target(command(
            "record_pending", "Registrar pendência administrativa",
            "Use uma data dentro da vigência. O registro não libera medição, não altera execução e não quita título.",
            "Registrar pendência", vec![date("effective_on", "Data do fato", true), why("Motivo da pendência")],
        ), scope, id, view.version));
    }
    page
}

#[cfg(test)]
mod tests {
    use super::*;
    use canteiro_contracts::{commercial::CommercialListing, reliability::ReliabilityScope};
    use canteiro_domain::{
        EntityVersion,
        quotes::{QuoteItem, QuoteKey, SupplierQuote},
        units::MeasureUnit,
    };

    fn id(n: u8) -> EntityId {
        format!("118a33e8-2a8c-4af7-a535-903db7866f{n:02x}")
            .parse()
            .unwrap()
    }
    fn context() -> CommercialContext {
        CommercialContext {
            context: Some(ReliabilityScope {
                organization_id: id(1).to_string(),
                context_version: 8,
            }),
            csrf: "csrf-teste".into(),
            organization_name: "Empresa fictícia".into(),
            records: vec![],
            budget_scopes: vec![],
            contract_scopes: vec![],
            party_choices: vec![],
            work_choices: vec![],
        }
    }

    #[test]
    fn supplier_uses_round_version_and_never_renders_internal_comparison() {
        let part = SupplierQuote {
            key: QuoteKey {
                id: id(3),
                version: EntityVersion::new(2).unwrap(),
            },
            opens_on: "2027-02-01".parse().unwrap(),
            closes_on: "2027-02-07".parse().unwrap(),
            items: vec![QuoteItem {
                id: "serv-10".into(),
                code: "MTR".into(),
                description: "Material fictício".into(),
                unit: MeasureUnit::Unit,
                quantity: "5".parse().unwrap(),
                reference_price: None,
            }],
        };
        let model = quote(
            context(),
            id(2),
            id(3),
            QuoteView::Supplier(SupplierQuoteView {
                quote: part,
                own_proposal: None,
                open: true,
            }),
            1,
        );
        assert_eq!(model.forms.len(), 1);
        assert_eq!(model.forms[0].action, "submit_proposal");
        assert_eq!(model.forms[0].expected_version, Some(2));
        let html = canteiro_web::commercial::page(&model);
        assert!(html.contains("Baixar serviços para cotar (CSV)"));
        assert!(html.contains("Material fictício"));
        assert!(!html.contains("Preço unitário de referência"));
        assert!(!html.contains("Propostas comparadas"));
        assert!(!html.contains("Propor escolha"));
    }

    #[test]
    fn supplier_table_pages_only_fifty_out_of_ten_thousand_services() {
        let part = SupplierQuote {
            key: QuoteKey {
                id: id(3),
                version: EntityVersion::new(2).unwrap(),
            },
            opens_on: "2027-02-01".parse().unwrap(),
            closes_on: "2027-02-07".parse().unwrap(),
            items: (1..=10_000)
                .map(|index| QuoteItem {
                    id: format!("serv-{index:05}"),
                    code: "MTR".into(),
                    description: "Material fictício".into(),
                    unit: MeasureUnit::Unit,
                    quantity: "5".parse().unwrap(),
                    reference_price: None,
                })
                .collect(),
        };
        let model = quote(
            context(),
            id(2),
            id(3),
            QuoteView::Supplier(SupplierQuoteView {
                quote: part,
                own_proposal: None,
                open: true,
            }),
            2,
        );
        let table = &model.tables[0];
        assert_eq!(table.rows.len(), 50);
        assert_eq!(table.rows[0][0], "serv-00051");
        assert_eq!(table.rows[49][0], "serv-00100");
        let paging = table.paging.as_ref().unwrap();
        assert!(paging.previous.as_ref().unwrap().ends_with("&table_page=1"));
        assert!(paging.next.as_ref().unwrap().ends_with("&table_page=3"));
        assert!(paging.label.contains("Página 2 de 200"));
        let html = canteiro_web::commercial::page(&model);
        assert!(!html.contains("serv-00050"));
        assert!(!html.contains("serv-00101"));
        assert!(html.contains("Próxima página"));
    }

    #[test]
    fn stale_buyer_page_only_offers_reconfirmation() {
        let view = BuyerQuote {
            version: 31,
            scope_id: id(2),
            id: id(3),
            budget_version: 2,
            live_budget_version: 3,
            variation_id: "instalacoes".into(),
            proposals: vec![],
            selection: None,
            pending_reason: Some("Motivo fictício".into()),
            pending_proposal: Some(id(4)),
            can_edit: true,
            can_decide: true,
        };
        let model = quote(context(), id(2), id(3), QuoteView::Buyer(view), 1);
        assert_eq!(model.forms.len(), 1);
        assert_eq!(model.forms[0].action, "reconfirm_quote");
        assert_eq!(model.forms[0].expected_version, Some(31));
        assert_eq!(
            model.forms[0]
                .fields
                .iter()
                .find(|field| field.name == "budget_version")
                .unwrap()
                .value,
            "3"
        );
        assert!(model.tables.is_empty());
    }

    #[test]
    fn invitations_in_index_do_not_reveal_internal_record_version() {
        let mut ctx = context();
        ctx.records.push(CommercialListing {
            kind: CommercialRecordKind::Quote,
            scope_id: id(2),
            id: id(3),
            title: "Cotação fictícia".into(),
            version: None,
        });
        let model = hub(ctx);
        assert_eq!(model.listings[0].status, "Convite recebido");
        assert!(model.forms.is_empty());
        let html = canteiro_web::commercial::page(&model);
        assert!(!html.contains("Versão salva"));
    }
}
