//! Projeção de leitura do contrato com os aditivos já formalizados. O
//! instrumento original e sua versão gravada nunca são substituídos.
use super::{Contract, ContractError, ContractService, ServicePriceOrigin};
use crate::{
    decimal::{ExactDecimal, Money, Quantity},
    formal_amendments::FormalAmendment,
};

impl Contract {
    pub fn amended(mut self, acts: &[FormalAmendment]) -> Result<Self, ContractError> {
        for act in acts {
            let calculation = &act.calculation;
            self.draft.dates.valid_to = self
                .draft
                .dates
                .valid_to
                .max(calculation.proposed_valid_until);
            self.draft.declared_value = calculation.proposed_total;
            for line in &calculation.lines {
                let work = self
                    .works
                    .get_mut(&line.work)
                    .ok_or(ContractError::MissingWorks)?;
                let mut quantity = line.after_quantity.value();
                if let Some(extra) = line.proportional_quantity {
                    quantity = quantity.checked_add(extra.value())?;
                }
                let quantity = Quantity::new(quantity)?;
                if let Some(service) = work
                    .services
                    .iter_mut()
                    .find(|s| s.budget_line_id == line.service)
                {
                    service.quantity = quantity;
                    service.amount = line.after;
                } else {
                    work.services.push(ContractService {
                        budget_line_id: line.service.clone(),
                        title: line.group.clone(),
                        stage: String::new(),
                        substage: String::new(),
                        item: line.service.clone(),
                        description: line.label.clone(),
                        quantity,
                        unit: line.unit,
                        unit_price: line.unit_price,
                        priced_on: line.price_on,
                        origin: ServicePriceOrigin::JustifiedBudgetPrice {
                            justification: format!(
                                "Preço do aditivo {} · {}",
                                act.sequence, act.title
                            ),
                        },
                        price_adjustment: None,
                        amount: line.after,
                        incidence: None,
                    });
                }
                work.total = Money::new(
                    work.services
                        .iter()
                        .try_fold(ExactDecimal::ZERO, |sum, s| {
                            sum.checked_add(s.amount.value())
                        })?,
                )?;
            }
        }
        Ok(self)
    }
}
