//! ATA01 a ATA05 e OP07 a OP13. Demanda, ordem, execução e medição têm
//! efeitos próprios. O saldo do lote segue a política de cálculos, seção 8.1.
use crate::{
    CivilDate, EntityId,
    decimal::{DecimalError, Money, Percent, Quantity, UnitPrice, unit_measurement},
    finance::{add, sub},
    measurement_review::{EvidenceDocument, valid_text},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

macro_rules! keyed {
    ($(#[$meta:meta])* $name:ident { $($item:ident => $key:literal, $label:literal;)+ }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum $name { $($item),+ }
        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$item),+];
            pub const fn key(self) -> &'static str { match self { $(Self::$item => $key),+ } }
            pub const fn label(self) -> &'static str { match self { $(Self::$item => $label),+ } }
            pub fn parse(value: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|v| v.key() == value)
            }
        }
    };
}
#[allow(unused_imports)]
pub(crate) use keyed;

keyed!(LotRegime {
    Value => "value", "Por valor, sem quantidade contratada";
    Quantity => "quantity", "Por quantidade de cada serviço";
});
keyed!(LotState {
    Preparing => "preparing", "Em preparação";
    Active => "active", "Liberado para pedidos";
});
keyed!(MaintenanceRole {
    Requester => "requester", "Solicitante";
    Coordinator => "coordinator", "Coordenação";
    Inspector => "inspector", "Fiscalização";
    Executor => "executor", "Executora";
});
keyed!(RequestKind {
    Corrective => "corrective", "Correção de defeito";
    Emergency => "emergency", "Emergência";
    Preventive => "preventive", "Prevenção";
    Improvement => "improvement", "Melhoria";
});
keyed!(Priority {
    Low => "low", "Baixa";
    Normal => "normal", "Normal";
    High => "high", "Alta";
    Urgent => "urgent", "Urgente";
});
keyed!(RequestState {
    Draft => "draft", "Rascunho";
    Forwarded => "forwarded", "Em análise da demanda";
    Approved => "approved", "Aprovado para elaborar a ordem";
    Cancelled => "cancelled", "Cancelado";
    Discarded => "discarded", "Rascunho descartado";
});
keyed!(OrderState {
    Preparing => "preparing", "Ordem em elaboração";
    Submitted => "submitted", "Ordem em análise";
    Returned => "returned", "Devolvida para adequação";
    Issued => "issued", "Autorizada para execução";
    Cancelled => "cancelled", "Cancelada";
    Concluded => "concluded", "Concluída";
});
keyed!(ReportOutcome {
    Pending => "pending", "Em conferência";
    Divergent => "divergent", "Em divergência";
    Confirmed => "confirmed", "Confirmada";
    Refused => "refused", "Recusada";
});
keyed!(MeasurementState {
    Conference => "conference", "Em conferência com a executora";
    Divergent => "divergent", "Divergência apontada pela executora";
    Validated => "validated", "Validada";
    Billed => "billed", "Enviada ao financeiro";
    Cancelled => "cancelled", "Cancelada";
});

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum MaintenanceError {
    #[error("Informe nome do lote, limite positivo, BDI de 0% a 1.000% e desconto de 0% a 100%.")]
    Lot,
    #[error("No regime por quantidade, informe cada código uma vez, com quantidade positiva.")]
    Quantities,
    #[error(
        "Descreva a necessidade em 5 a 2.000 caracteres e use uma data de hoje ou anterior, com até 20 fotos."
    )]
    Request,
    #[error(
        "Este tipo de pedido exige ao menos uma foto do problema. Anexe a foto ao rascunho antes de encaminhar."
    )]
    PhotoRequired,
    #[error("Inclua de 1 a 500 serviços da base, sem repetir códigos e com quantidade positiva.")]
    Items,
    #[error(
        "O saldo disponível do lote não cobre esta ordem. Reduza as quantidades ou escolha outro lote."
    )]
    Balance,
    #[error(transparent)]
    Decimal(#[from] DecimalError),
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LotTerms {
    pub name: String,
    pub supplier: EntityId,
    pub regime: LotRegime,
    pub limit: Money,
    pub bdi: Percent,
    pub discount: Percent,
}

impl LotTerms {
    pub fn validate(&self) -> Result<(), MaintenanceError> {
        let above = |value: Percent, max: u32| {
            max.to_string()
                .parse::<Percent>()
                .is_ok_and(|max| value > max)
        };
        if !valid_text(&self.name, 2, 120)
            || self.limit.value().is_zero()
            || self.limit.value().is_negative()
            || above(self.bdi, 1000)
            || above(self.discount, 100)
        {
            return Err(MaintenanceError::Lot);
        }
        Ok(())
    }
    /// BDI, desconto e regime definem a base. Mudar um deles exige nova carga.
    pub fn same_prices(&self, other: &Self) -> bool {
        (self.regime, self.bdi, self.discount) == (other.regime, other.bdi, other.discount)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServiceQuantity {
    pub code: String,
    pub quantity: Quantity,
}

pub fn validate_quantities(items: &[ServiceQuantity], max: usize) -> Result<(), MaintenanceError> {
    let codes = items.iter().map(|i| &i.code).collect::<BTreeSet<_>>();
    if items.is_empty()
        || items.len() > max
        || codes.len() != items.len()
        || items
            .iter()
            .any(|i| i.quantity.value().is_zero() || !valid_text(&i.code, 1, 80))
    {
        return Err(MaintenanceError::Quantities);
    }
    Ok(())
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RequestInput {
    pub kind: RequestKind,
    pub priority: Priority,
    pub observed_on: CivilDate,
    pub description: String,
    pub photos: Vec<EvidenceDocument>,
}

impl RequestInput {
    pub fn validate(&self, today: CivilDate) -> Result<(), MaintenanceError> {
        if !valid_text(&self.description, 5, 2_000)
            || self.observed_on > today
            || self.photos.len() > 20
        {
            return Err(MaintenanceError::Request);
        }
        Ok(())
    }
    pub fn ready(&self) -> Result<(), MaintenanceError> {
        if self.photos.is_empty()
            && matches!(self.kind, RequestKind::Corrective | RequestKind::Emergency)
        {
            return Err(MaintenanceError::PhotoRequired);
        }
        Ok(())
    }
}

/// Valor do serviço na ordem: quantidade autorizada vezes preço, em centavos truncados.
pub fn order_amount(quantity: Quantity, price: UnitPrice) -> Result<Money, MaintenanceError> {
    let zero = "0".parse().map_err(|_| DecimalError::Range)?;
    Ok(unit_measurement(quantity, zero, quantity, price)?.current_accumulated)
}

/// Dimensões financeiras do lote. Medido e faturado não entram nesta conta.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct LotBalance {
    pub limit: Money,
    pub consumed: Money,
    pub reserved: Money,
}

impl LotBalance {
    pub fn available(&self) -> Result<Money, MaintenanceError> {
        Ok(sub(sub(self.limit, self.consumed)?, self.reserved)?)
    }
    /// Troca a reserva que a ordem já tem pela nova, em um só passo.
    pub fn revise(self, held: Money, wanted: Money) -> Result<Self, MaintenanceError> {
        let next = Self {
            reserved: add(sub(self.reserved, held)?, wanted)?,
            ..self
        };
        if next.available()?.value().is_negative() {
            return Err(MaintenanceError::Balance);
        }
        Ok(next)
    }
    /// Confirmação técnica: sai da reserva e entra no consumo pelo mesmo valor.
    pub fn confirm(self, held: Money, amount: Money) -> Result<Self, MaintenanceError> {
        if amount > held {
            return Err(MaintenanceError::Balance);
        }
        Ok(Self {
            consumed: add(self.consumed, amount)?,
            reserved: sub(self.reserved, amount)?,
            ..self
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decimal::negotiated_unit_price;

    fn m(v: &str) -> Money {
        v.parse().unwrap()
    }

    #[test]
    fn partial_execution_and_cancellation_follow_the_reference_case() {
        let lot = LotBalance {
            limit: m("100"),
            consumed: m("0"),
            reserved: m("0"),
        };
        let lot = lot.revise(m("0"), m("80")).unwrap();
        assert_eq!(lot.available().unwrap(), m("20"));
        let lot = lot.confirm(m("80"), m("50")).unwrap();
        assert_eq!((lot.consumed, lot.reserved), (m("50"), m("30")));
        assert_eq!(lot.available().unwrap(), m("20"));
        assert_eq!(
            lot.confirm(m("30"), m("30.01")),
            Err(MaintenanceError::Balance)
        );
        let lot = lot.revise(m("30"), m("0")).unwrap();
        assert_eq!(lot.available().unwrap(), m("50"));
        assert_eq!(lot.revise(m("0"), m("60")), Err(MaintenanceError::Balance));
    }

    #[test]
    fn revision_moves_only_the_difference_and_two_orders_do_not_exceed_the_limit() {
        let lot = LotBalance {
            limit: m("30000"),
            consumed: m("0"),
            reserved: m("0"),
        };
        let first = lot.revise(m("0"), m("20000")).unwrap();
        assert_eq!(
            first.revise(m("0"), m("15000")),
            Err(MaintenanceError::Balance)
        );
        assert_eq!(
            first.revise(m("20000"), m("29000")).unwrap().reserved,
            m("29000")
        );
    }

    #[test]
    fn price_and_amount_use_the_product_policy() {
        let price = negotiated_unit_price(
            "100".parse().unwrap(),
            "20".parse().unwrap(),
            "10".parse().unwrap(),
        )
        .unwrap();
        assert_eq!(price, "108".parse().unwrap());
        assert_eq!(
            order_amount("0.333".parse().unwrap(), "10.999999".parse().unwrap()).unwrap(),
            m("3.66")
        );
    }

    #[test]
    fn photo_rule_depends_on_the_kind_and_keeps_the_draft_valid() {
        let today: CivilDate = "2030-02-10".parse().unwrap();
        let mut input = RequestInput {
            kind: RequestKind::Corrective,
            priority: Priority::High,
            observed_on: today,
            description: "Infiltração na sala de reunião".into(),
            photos: vec![],
        };
        input.validate(today).unwrap();
        assert_eq!(input.ready(), Err(MaintenanceError::PhotoRequired));
        input.kind = RequestKind::Preventive;
        input.ready().unwrap();
        input.observed_on = "2030-02-11".parse().unwrap();
        assert_eq!(input.validate(today), Err(MaintenanceError::Request));
    }

    #[test]
    fn terms_limits_and_quantities_are_checked() {
        let terms = LotTerms {
            name: "Lote 1".into(),
            supplier: EntityId::from_uuid(uuid::Uuid::from_u128(1)).unwrap(),
            regime: LotRegime::Value,
            limit: m("100"),
            bdi: "20".parse().unwrap(),
            discount: "10".parse().unwrap(),
        };
        terms.validate().unwrap();
        let more = LotTerms {
            discount: "100.01".parse().unwrap(),
            ..terms.clone()
        };
        assert_eq!(more.validate(), Err(MaintenanceError::Lot));
        assert!(!terms.same_prices(&more));
        let item = ServiceQuantity {
            code: "A".into(),
            quantity: "1".parse().unwrap(),
        };
        validate_quantities(std::slice::from_ref(&item), 10).unwrap();
        assert!(validate_quantities(&[item.clone(), item], 10).is_err());
        assert!(validate_quantities(&[], 10).is_err());
    }
}
