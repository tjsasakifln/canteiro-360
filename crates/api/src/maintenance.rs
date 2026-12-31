//! Rotas de acordos (#51) e da trilha de manutenção (#52 a #54).
use crate::{
    record_form::{Fields, Submission, new_key},
    record_page::{RecordPage, routes as record_routes},
};
use axum::Router;
use canteiro_application::auth::{AuthError, AuthService};
use canteiro_contracts::{
    forms::{DecimalKind, parse_decimal_pt_br},
    maintenance::*,
    reliability::ReliabilityScope,
};
use canteiro_domain::{
    EntityId,
    maintenance::{
        LotRegime, LotTerms, MaintenanceRole, MeasurementState, OrderState, Priority,
        ReportOutcome, RequestInput, RequestKind, RequestState, ServiceQuantity,
    },
    measurement_review::EvidenceDocument,
};
use canteiro_web::maintenance::{PHOTOS, agreements, trail};
use serde::Deserialize;

pub fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    record_routes::<Agreements, S>().merge(record_routes::<Trail, S>())
}

/// Uma linha por serviço, no formato `código;quantidade`.
pub(crate) fn service_lines(text: &str) -> Result<Vec<ServiceQuantity>, String> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|line| {
            let (code, quantity) = line
                .rsplit_once(';')
                .ok_or_else(|| format!("Use código;quantidade na linha \"{line}\"."))?;
            let quantity = parse_decimal_pt_br(quantity.trim(), DecimalKind::Quantity)
                .map_err(|e| format!("Confira a quantidade de {}. {}", code.trim(), e.message))?;
            Ok(ServiceQuantity {
                code: code.trim().to_owned(),
                quantity: quantity
                    .canonical
                    .parse()
                    .map_err(|_| format!("Confira a quantidade de {}.", code.trim()))?,
            })
        })
        .collect()
}

fn photos(s: &Submission) -> Result<Vec<EvidenceDocument>, String> {
    let mut out = Vec::new();
    for i in 0..PHOTOS {
        if let Some(photo) = s.optional_document(&format!("photo_{i}"), "a foto")? {
            out.push(photo);
        }
    }
    Ok(out)
}

#[derive(Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AgreementSelection {
    contrato: Option<EntityId>,
}

struct Agreements;
impl RecordPage for Agreements {
    type Selection = AgreementSelection;
    type Command = AgreementCommand;
    type Receipt = MaintenanceReceipt;
    type Page = AgreementPage;
    const PAGE: &'static str = agreements::PAGE;
    const ACTION: &'static str = agreements::ACTION;
    const API: &'static str = "/api/maintenance-agreements";
    const COMMAND: &'static str = "/api/maintenance-agreements/command";
    const LIMIT: usize = 400_000;

    async fn load(
        service: &AuthService,
        token: &str,
        context: Option<&ReliabilityScope>,
        selection: Self::Selection,
    ) -> Result<Self::Page, AuthError> {
        service
            .agreement_page(token, context, selection.contrato)
            .await
    }
    async fn execute(
        service: &AuthService,
        token: &str,
        command: Self::Command,
    ) -> Result<Self::Receipt, AuthError> {
        service.agreement_execute(token, command).await
    }
    fn render(page: &Self::Page, fields: &Fields, message: Option<&str>) -> String {
        agreements::page(page, fields, message, &new_key)
    }
    fn selection(s: &Submission) -> Option<Self::Selection> {
        s.parse("contract", "o contrato")
            .ok()
            .map(|contrato| AgreementSelection {
                contrato: Some(contrato),
            })
    }
    fn read(s: &Submission) -> Result<Self::Command, String> {
        let version = || s.parse("expected_version", "a versão do lote");
        let change = match s.text("action") {
            "save_lot" => AgreementChange::SaveLot {
                lot: s.optional("lot", "o lote")?,
                expected_version: version()?,
                terms: LotTerms {
                    name: s.owned("name"),
                    supplier: s.parse("supplier", "o fornecedor")?,
                    regime: LotRegime::parse(s.text("regime")).ok_or("Selecione o regime.")?,
                    limit: s.decimal("limit", DecimalKind::Money, "o limite")?,
                    bdi: s.decimal("bdi", DecimalKind::Percent, "o BDI")?,
                    discount: s.decimal("discount", DecimalKind::Percent, "o desconto")?,
                },
            },
            "activate" => AgreementChange::Activate {
                lot: s.parse("lot", "o lote")?,
                expected_version: version()?,
            },
            "load" => {
                let (catalog, edition) = s
                    .text("catalog")
                    .rsplit_once(':')
                    .ok_or("Selecione a base e a edição.")?;
                AgreementChange::Load {
                    lot: s.parse("lot", "o lote")?,
                    expected_version: version()?,
                    catalog: catalog.to_owned(),
                    edition: edition
                        .parse()
                        .map_err(|_| "Selecione a base e a edição.")?,
                    quantities: service_lines(s.text("quantities"))?,
                }
            }
            _ => return Err("Escolha uma operação disponível.".into()),
        };
        Ok(AgreementCommand {
            context: s.context.clone(),
            contract: s.parse("contract", "o contrato")?,
            operation_key: s.owned("operation_key"),
            reason: s.owned("reason"),
            change,
        })
    }
    fn next(selection: &Self::Selection, _: &Self::Receipt) -> String {
        selection
            .contrato
            .map_or_else(|| Self::PAGE.to_owned(), agreements::link)
    }
}

#[derive(Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TrailSelection {
    ativo: Option<EntityId>,
    pedido: Option<EntityId>,
    /// Preenchido só quando o envio cria um pedido novo.
    #[serde(skip)]
    created: bool,
}

struct Trail;
impl RecordPage for Trail {
    type Selection = TrailSelection;
    type Command = MaintenanceCommand;
    type Receipt = MaintenanceReceipt;
    type Page = MaintenancePage;
    const PAGE: &'static str = trail::PAGE;
    const ACTION: &'static str = trail::ACTION;
    const API: &'static str = "/api/maintenance";
    const COMMAND: &'static str = "/api/maintenance/command";
    const LIMIT: usize = 120_000;

    async fn load(
        service: &AuthService,
        token: &str,
        context: Option<&ReliabilityScope>,
        selection: Self::Selection,
    ) -> Result<Self::Page, AuthError> {
        service
            .maintenance_page(
                token,
                context,
                selection.ativo.map(|work| (work, selection.pedido)),
            )
            .await
    }
    async fn execute(
        service: &AuthService,
        token: &str,
        command: Self::Command,
    ) -> Result<Self::Receipt, AuthError> {
        service.maintenance_execute(token, command).await
    }
    fn render(page: &Self::Page, fields: &Fields, message: Option<&str>) -> String {
        trail::page(page, fields, message, &new_key)
    }
    fn selection(s: &Submission) -> Option<Self::Selection> {
        Some(TrailSelection {
            ativo: Some(s.parse("work", "o ativo").ok()?),
            pedido: s.optional("request", "o pedido").ok()?,
            created: s.text("action") == "save_request" && s.text("request").is_empty(),
        })
    }
    fn read(s: &Submission) -> Result<Self::Command, String> {
        let target = |field: &str| -> Result<Target, String> {
            Ok(Target {
                id: s.parse(field, "o registro")?,
                expected_version: s.parse("expected_version", "a versão do registro")?,
            })
        };
        let optional = |field: &str| -> Result<Option<Target>, String> {
            if s.text(field).is_empty() {
                Ok(None)
            } else {
                target(field).map(Some)
            }
        };
        let change = match s.text("action") {
            "link" => MaintenanceChange::Link {
                user: s.parse("user", "a pessoa")?,
                role: MaintenanceRole::parse(s.text("role")).ok_or("Selecione o papel.")?,
                starts_on: s.parse("starts_on", "o início do vínculo")?,
                ends_on: s.optional("ends_on", "o fim do vínculo")?,
                approval_limit: if s.text("approval_limit").trim().is_empty() {
                    None
                } else {
                    Some(s.decimal("approval_limit", DecimalKind::Money, "a alçada")?)
                },
                supplier: s.optional("supplier", "a fornecedora")?,
            },
            "end_link" => MaintenanceChange::EndLink {
                link: s.parse("link", "o vínculo")?,
                on: s.parse("on", "a data")?,
            },
            "save_request" => MaintenanceChange::SaveRequest {
                request: optional("request")?,
                input: RequestInput {
                    kind: RequestKind::parse(s.text("kind")).ok_or("Selecione o tipo.")?,
                    priority: Priority::parse(s.text("priority"))
                        .ok_or("Selecione a prioridade.")?,
                    observed_on: s.parse("observed_on", "a data")?,
                    description: s.text("description").replace("\r\n", "\n"),
                    photos: photos(s)?,
                },
            },
            "move_request" => MaintenanceChange::MoveRequest {
                request: target("request")?,
                to: RequestState::parse(s.text("to")).ok_or("Escolha a decisão.")?,
            },
            "save_order" => MaintenanceChange::SaveOrder {
                request: s.parse("request", "o pedido")?,
                order: optional("order")?,
                lot: s.parse("lot", "o lote")?,
                due_on: s.parse("due_on", "o prazo")?,
                items: service_lines(s.text("items"))?,
            },
            "move_order" => MaintenanceChange::MoveOrder {
                order: target("order")?,
                to: OrderState::parse(s.text("to")).ok_or("Escolha a decisão.")?,
            },
            "report" => MaintenanceChange::Report {
                order: s.parse("order", "a ordem")?,
                performed_on: s.parse("performed_on", "a data da execução")?,
                items: service_lines(s.text("items"))?,
                evidence: photos(s)?,
            },
            "decide" => MaintenanceChange::Decide {
                report: s.parse("report", "a execução")?,
                expected_version: s.parse("expected_version", "a versão da execução")?,
                outcome: ReportOutcome::parse(s.text("outcome")).ok_or("Escolha a decisão.")?,
            },
            "measure" => MaintenanceChange::Measure {
                reports: s
                    .fields
                    .iter()
                    .filter(|(name, value)| name.starts_with("report_") && *value == "yes")
                    .map(|(name, _)| crate::record_form::parsed(&name[7..], "a execução"))
                    .collect::<Result<_, _>>()?,
            },
            "move_measurement" => MaintenanceChange::MoveMeasurement {
                measurement: target("measurement")?,
                to: MeasurementState::parse(s.text("to")).ok_or("Escolha a decisão.")?,
            },
            "bill" => MaintenanceChange::Bill {
                measurement: target("measurement")?,
                cost_centre: s.owned("cost_centre"),
            },
            "return_billing" => MaintenanceChange::ReturnBilling {
                measurement: target("measurement")?,
            },
            _ => return Err("Escolha uma operação disponível.".into()),
        };
        Ok(MaintenanceCommand {
            context: s.context.clone(),
            work: s.parse("work", "o ativo")?,
            operation_key: s.owned("operation_key"),
            reason: s.owned("reason"),
            change,
        })
    }
    fn next(selection: &Self::Selection, receipt: &Self::Receipt) -> String {
        let Some(work) = selection.ativo else {
            return Self::PAGE.to_owned();
        };
        trail::link(
            work,
            if selection.created {
                Some(receipt.id)
            } else {
                selection.pedido
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::service_lines;

    #[test]
    fn service_lines_accept_brazilian_quantities_and_name_the_wrong_line() {
        let lines = service_lines("ALV-1;12,5\r\n\n PIS;2 \n").unwrap();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].quantity, "12.5".parse().unwrap());
        assert_eq!(lines[1].code, "PIS");
        assert!(service_lines("ALV-1 3").unwrap_err().contains("ALV-1 3"));
        assert!(service_lines("PIS;x").unwrap_err().contains("PIS"));
    }
}
