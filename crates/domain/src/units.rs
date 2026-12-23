//! Quantities carry their unit. Conversion requires a separate explicit rule.
use crate::decimal::{DecimalError, Quantity};
use serde::{Deserialize, Serialize};
use std::{fmt, str::FromStr};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum MeasureUnit {
    #[serde(rename = "un")]
    Unit,
    #[serde(rename = "m")]
    Metre,
    #[serde(rename = "m²")]
    SquareMetre,
    #[serde(rename = "m³")]
    CubicMetre,
    #[serde(rename = "kg")]
    Kilogram,
    #[serde(rename = "t")]
    Tonne,
    #[serde(rename = "L")]
    Litre,
    #[serde(rename = "h")]
    Hour,
    /// Issue 16: mês de mão de obra ou equipamento.
    #[serde(rename = "mês")]
    Month,
    /// Issue 16: distância de transporte.
    #[serde(rename = "km")]
    Kilometre,
    /// Issue 16: momento de transporte por massa.
    #[serde(rename = "t·km")]
    TonneKilometre,
    /// Issue 16: momento de transporte por volume.
    #[serde(rename = "m³·km")]
    CubicMetreKilometre,
}

impl MeasureUnit {
    pub const ALL: [Self; 12] = [
        Self::Unit,
        Self::Metre,
        Self::SquareMetre,
        Self::CubicMetre,
        Self::Kilogram,
        Self::Tonne,
        Self::Litre,
        Self::Hour,
        Self::Month,
        Self::Kilometre,
        Self::TonneKilometre,
        Self::CubicMetreKilometre,
    ];

    pub const fn symbol(self) -> &'static str {
        match self {
            Self::Unit => "un",
            Self::Metre => "m",
            Self::SquareMetre => "m²",
            Self::CubicMetre => "m³",
            Self::Kilogram => "kg",
            Self::Tonne => "t",
            Self::Litre => "L",
            Self::Hour => "h",
            Self::Month => "mês",
            Self::Kilometre => "km",
            Self::TonneKilometre => "t·km",
            Self::CubicMetreKilometre => "m³·km",
        }
    }
}

impl FromStr for MeasureUnit {
    type Err = UnitError;
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "un" => Ok(Self::Unit),
            "m" => Ok(Self::Metre),
            "m²" => Ok(Self::SquareMetre),
            "m³" => Ok(Self::CubicMetre),
            "kg" => Ok(Self::Kilogram),
            "t" => Ok(Self::Tonne),
            "L" => Ok(Self::Litre),
            "h" => Ok(Self::Hour),
            "mês" => Ok(Self::Month),
            "km" => Ok(Self::Kilometre),
            "t·km" => Ok(Self::TonneKilometre),
            "m³·km" => Ok(Self::CubicMetreKilometre),
            _ => Err(UnitError::Unknown),
        }
    }
}

impl fmt::Display for MeasureUnit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.symbol())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum UnitError {
    #[error("Informe uma unidade conhecida para a quantidade.")]
    Unknown,
    #[error(
        "As unidades são diferentes. Converta a quantidade explicitamente antes de combinar os valores."
    )]
    Incompatible,
    #[error(transparent)]
    Decimal(#[from] DecimalError),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuantityWithUnit {
    pub value: Quantity,
    pub unit: MeasureUnit,
}

impl QuantityWithUnit {
    pub fn checked_add(self, other: Self) -> Result<Self, UnitError> {
        self.require_same_unit(other)?;
        Ok(Self {
            value: Quantity::new(self.value.value().checked_add(other.value.value())?)?,
            unit: self.unit,
        })
    }

    pub fn checked_sub(self, other: Self) -> Result<Self, UnitError> {
        self.require_same_unit(other)?;
        Ok(Self {
            value: Quantity::new(self.value.value().checked_sub(other.value.value())?)?,
            unit: self.unit,
        })
    }

    fn require_same_unit(self, other: Self) -> Result<(), UnitError> {
        if self.unit == other.unit {
            Ok(())
        } else {
            Err(UnitError::Incompatible)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quantities_require_units_and_never_convert_them_implicitly() {
        let first = QuantityWithUnit {
            value: "1.234567".parse().unwrap(),
            unit: MeasureUnit::Metre,
        };
        let second = QuantityWithUnit {
            value: "2.000001".parse().unwrap(),
            unit: MeasureUnit::Metre,
        };
        assert_eq!(
            first.checked_add(second).unwrap().value.to_string(),
            "3.234568"
        );
        assert_eq!(
            first.checked_add(QuantityWithUnit {
                unit: MeasureUnit::SquareMetre,
                ..second
            }),
            Err(UnitError::Incompatible)
        );
        assert!(first.checked_sub(second).is_err());
        assert!(serde_json::from_str::<QuantityWithUnit>(r#"{"value":"1"}"#).is_err());
        assert!(serde_json::from_str::<QuantityWithUnit>(r#"{"value":1,"unit":"m"}"#).is_err());
        assert!(serde_json::from_str::<QuantityWithUnit>(r#"{"value":"1","unit":"m2"}"#).is_err());
        let encoded = serde_json::to_string(&first).unwrap();
        assert_eq!(
            serde_json::from_str::<QuantityWithUnit>(&encoded).unwrap(),
            first
        );
    }

    #[test]
    fn catalog_units_round_trip_and_never_convert_between_themselves() {
        for unit in MeasureUnit::ALL {
            assert_eq!(unit.symbol().parse::<MeasureUnit>(), Ok(unit));
            let json = serde_json::to_string(&unit).unwrap();
            assert_eq!(serde_json::from_str::<MeasureUnit>(&json).unwrap(), unit);
        }
        let freight = QuantityWithUnit {
            value: "10".parse().unwrap(),
            unit: MeasureUnit::TonneKilometre,
        };
        let distance = QuantityWithUnit {
            unit: MeasureUnit::Kilometre,
            ..freight
        };
        assert_eq!(freight.checked_add(distance), Err(UnitError::Incompatible));
        // Grafias alternativas só existem no formato de arquivo do catálogo.
        for alias in ["tkm", "mes", "m3km", "M2"] {
            assert!(alias.parse::<MeasureUnit>().is_err(), "{alias}");
            assert!(serde_json::from_str::<MeasureUnit>(&format!("\"{alias}\"")).is_err());
        }
    }
}
