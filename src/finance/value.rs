//! Financial scalar values with explicit units and conventions.

use super::error::{FinanceError, require_finite, require_non_empty};
use super::time::Timestamp;
use serde::{Deserialize, Serialize};
use std::fmt;

/// A stable domain identifier whose serialized value is never empty.
#[derive(Clone, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(try_from = "String")]
pub struct FinancialId(String);

impl TryFrom<String> for FinancialId {
    type Error = FinanceError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl FinancialId {
    /// Creates a stable identifier.
    pub fn new(value: impl Into<String>) -> Result<Self, FinanceError> {
        let value = value.into();
        require_non_empty(&value, "financial identifier")?;
        Ok(Self(value))
    }

    /// Returns the identifier text.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Revalidates a deserialized identifier.
    pub fn validate(&self) -> Result<(), FinanceError> {
        require_non_empty(&self.0, "financial identifier")
    }
}

/// An ISO-style three-letter uppercase currency code.
#[derive(Clone, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(try_from = "String")]
pub struct CurrencyCode(String);

impl TryFrom<String> for CurrencyCode {
    type Error = FinanceError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl CurrencyCode {
    /// Validates a three-letter ASCII currency code such as `USD` or `EUR`.
    pub fn new(value: impl Into<String>) -> Result<Self, FinanceError> {
        let value = value.into();
        if value.len() != 3 || !value.bytes().all(|byte| byte.is_ascii_uppercase()) {
            return Err(FinanceError::InvalidValue {
                field: "currency",
                reason: "must contain exactly three uppercase ASCII letters",
            });
        }
        Ok(Self(value))
    }

    /// Returns the currency code.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Revalidates a deserialized currency code.
    pub fn validate(&self) -> Result<(), FinanceError> {
        if self.0.len() != 3 || !self.0.bytes().all(|byte| byte.is_ascii_uppercase()) {
            Err(FinanceError::InvalidValue {
                field: "currency",
                reason: "must contain exactly three uppercase ASCII letters",
            })
        } else {
            Ok(())
        }
    }
}

impl fmt::Display for CurrencyCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// A finite monetary amount in one explicit currency.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(try_from = "MoneyRaw")]
pub struct Money {
    amount: f64,
    currency: CurrencyCode,
    scale: MonetaryScale,
}

#[derive(Deserialize)]
struct MoneyRaw {
    amount: f64,
    currency: CurrencyCode,
    scale: MonetaryScale,
}

impl TryFrom<MoneyRaw> for Money {
    type Error = FinanceError;

    fn try_from(value: MoneyRaw) -> Result<Self, Self::Error> {
        Self::with_scale(value.amount, value.currency, value.scale)
    }
}

impl Money {
    /// Creates a monetary amount.
    pub fn new(amount: f64, currency: CurrencyCode) -> Result<Self, FinanceError> {
        Self::with_scale(amount, currency, MonetaryScale::Units)
    }

    /// Creates a monetary amount with an explicit magnitude scale.
    pub fn with_scale(
        amount: f64,
        currency: CurrencyCode,
        scale: MonetaryScale,
    ) -> Result<Self, FinanceError> {
        require_finite(amount, "money amount")?;
        Ok(Self {
            amount,
            currency,
            scale,
        })
    }

    /// Returns the numeric amount.
    pub fn amount(&self) -> f64 {
        self.amount
    }

    /// Returns the currency.
    pub fn currency(&self) -> &CurrencyCode {
        &self.currency
    }

    /// Returns whether the amount is expressed in units, thousands, or millions.
    pub fn scale(&self) -> MonetaryScale {
        self.scale
    }

    /// Revalidates a deserialized amount and currency.
    pub fn validate(&self) -> Result<(), FinanceError> {
        require_finite(self.amount, "money amount")?;
        self.currency.validate()
    }

    /// Adds amounts only when their currencies match.
    pub fn checked_add(&self, other: &Self) -> Result<Self, FinanceError> {
        self.validate()?;
        other.validate()?;
        self.require_compatible(other)?;
        Self::with_scale(
            self.amount + other.amount,
            self.currency.clone(),
            self.scale,
        )
    }

    /// Subtracts amounts only when their currencies match.
    pub fn checked_sub(&self, other: &Self) -> Result<Self, FinanceError> {
        self.validate()?;
        other.validate()?;
        self.require_compatible(other)?;
        Self::with_scale(
            self.amount - other.amount,
            self.currency.clone(),
            self.scale,
        )
    }

    pub(crate) fn require_currency(&self, currency: &CurrencyCode) -> Result<(), FinanceError> {
        if self.currency == *currency {
            Ok(())
        } else {
            Err(FinanceError::CurrencyMismatch {
                expected: self.currency.to_string(),
                actual: currency.to_string(),
            })
        }
    }

    pub(crate) fn require_compatible(&self, other: &Self) -> Result<(), FinanceError> {
        self.require_currency(&other.currency)?;
        if self.scale == other.scale {
            Ok(())
        } else {
            Err(FinanceError::ScaleMismatch {
                expected: self.scale.as_str(),
                actual: other.scale.as_str(),
            })
        }
    }
}

/// Magnitude applied to a monetary amount.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MonetaryScale {
    /// Individual currency units.
    Units,
    /// Thousands of currency units.
    Thousands,
    /// Millions of currency units.
    Millions,
}

impl MonetaryScale {
    /// Returns the multiplier relative to currency units.
    pub const fn multiplier(self) -> f64 {
        match self {
            Self::Units => 1.0,
            Self::Thousands => 1_000.0,
            Self::Millions => 1_000_000.0,
        }
    }

    const fn as_str(self) -> &'static str {
        match self {
            Self::Units => "units",
            Self::Thousands => "thousands",
            Self::Millions => "millions",
        }
    }
}

/// A directional, time-stamped foreign-exchange rate.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(try_from = "ExchangeRateRaw")]
pub struct ExchangeRate {
    base: CurrencyCode,
    quote: CurrencyCode,
    quote_per_base: f64,
    as_of: Timestamp,
}

#[derive(Deserialize)]
struct ExchangeRateRaw {
    base: CurrencyCode,
    quote: CurrencyCode,
    quote_per_base: f64,
    as_of: Timestamp,
}

impl TryFrom<ExchangeRateRaw> for ExchangeRate {
    type Error = FinanceError;

    fn try_from(value: ExchangeRateRaw) -> Result<Self, Self::Error> {
        Self::new(value.base, value.quote, value.quote_per_base, value.as_of)
    }
}

impl ExchangeRate {
    /// Creates a rate that converts one unit of `base` into
    /// `quote_per_base` units of `quote` at `as_of`.
    pub fn new(
        base: CurrencyCode,
        quote: CurrencyCode,
        quote_per_base: f64,
        as_of: Timestamp,
    ) -> Result<Self, FinanceError> {
        require_finite(quote_per_base, "exchange rate")?;
        if base == quote {
            return Err(FinanceError::InvalidValue {
                field: "exchange rate currencies",
                reason: "base and quote must be different",
            });
        }
        if quote_per_base <= 0.0 {
            return Err(FinanceError::InvalidValue {
                field: "exchange rate",
                reason: "must be greater than zero",
            });
        }
        Ok(Self {
            base,
            quote,
            quote_per_base,
            as_of,
        })
    }

    /// Converts a base-currency amount in the declared direction.
    pub fn convert(&self, money: &Money) -> Result<Money, FinanceError> {
        self.validate()?;
        money.validate()?;
        if money.currency != self.base {
            return Err(FinanceError::CurrencyMismatch {
                expected: self.base.to_string(),
                actual: money.currency.to_string(),
            });
        }
        Money::with_scale(
            money.amount * self.quote_per_base,
            self.quote.clone(),
            money.scale,
        )
    }

    /// Returns the observation time of the rate.
    pub fn as_of(&self) -> Timestamp {
        self.as_of
    }

    /// Revalidates deserialized currencies and the directional rate.
    pub fn validate(&self) -> Result<(), FinanceError> {
        self.base.validate()?;
        self.quote.validate()?;
        require_finite(self.quote_per_base, "exchange rate")?;
        if self.base == self.quote {
            return Err(FinanceError::InvalidValue {
                field: "exchange rate currencies",
                reason: "base and quote must be different",
            });
        }
        if self.quote_per_base <= 0.0 {
            return Err(FinanceError::InvalidValue {
                field: "exchange rate",
                reason: "must be greater than zero",
            });
        }
        Ok(())
    }
}

/// Unit attached to a scalar, vector, distribution, or objective value.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "currency")]
pub enum FinancialUnit {
    /// Monetary values denominated in one currency.
    Currency {
        /// Currency code.
        code: CurrencyCode,
        /// Magnitude scale.
        scale: MonetaryScale,
    },
    /// Unitless fractional value.
    Fraction,
    /// One ten-thousandth of a unit.
    BasisPoints,
    /// Discrete count.
    Count,
}

impl FinancialUnit {
    /// Creates a monetary unit with explicit currency and magnitude.
    pub fn currency(code: CurrencyCode, scale: MonetaryScale) -> Self {
        Self::Currency { code, scale }
    }

    /// Revalidates nested unit metadata.
    pub fn validate(&self) -> Result<(), FinanceError> {
        match self {
            Self::Currency { code, .. } => code.validate(),
            Self::Fraction | Self::BasisPoints | Self::Count => Ok(()),
        }
    }
}

/// A strictly positive duration measured in seconds.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(try_from = "u64")]
pub struct Horizon(u64);

impl TryFrom<u64> for Horizon {
    type Error = FinanceError;

    fn try_from(value: u64) -> Result<Self, Self::Error> {
        Self::from_seconds(value)
    }
}

impl Horizon {
    /// Creates a non-zero duration.
    pub fn from_seconds(seconds: u64) -> Result<Self, FinanceError> {
        if seconds == 0 {
            Err(FinanceError::InvalidValue {
                field: "horizon",
                reason: "must be greater than zero",
            })
        } else {
            Ok(Self(seconds))
        }
    }

    /// Returns the duration in seconds.
    pub fn as_seconds(self) -> u64 {
        self.0
    }

    /// Revalidates a deserialized horizon.
    pub fn validate(self) -> Result<(), FinanceError> {
        if self.0 == 0 {
            Err(FinanceError::InvalidValue {
                field: "horizon",
                reason: "must be greater than zero",
            })
        } else {
            Ok(())
        }
    }
}

/// Convention used to interpret a return value.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReturnConvention {
    /// `(ending / beginning) - 1`.
    Simple,
    /// `ln(ending / beginning)`.
    Logarithmic,
}

/// A finite return over an explicit horizon.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(try_from = "ReturnValueRaw")]
pub struct ReturnValue {
    /// Numeric return.
    pub value: f64,
    /// Simple or logarithmic interpretation.
    pub convention: ReturnConvention,
    /// Observation horizon.
    pub horizon: Horizon,
}

#[derive(Deserialize)]
struct ReturnValueRaw {
    value: f64,
    convention: ReturnConvention,
    horizon: Horizon,
}

impl TryFrom<ReturnValueRaw> for ReturnValue {
    type Error = FinanceError;

    fn try_from(value: ReturnValueRaw) -> Result<Self, Self::Error> {
        Self::new(value.value, value.convention, value.horizon)
    }
}

impl ReturnValue {
    /// Creates a return value without silently converting conventions.
    pub fn new(
        value: f64,
        convention: ReturnConvention,
        horizon: Horizon,
    ) -> Result<Self, FinanceError> {
        require_finite(value, "return")?;
        if convention == ReturnConvention::Simple && value < -1.0 {
            return Err(FinanceError::InvalidValue {
                field: "simple return",
                reason: "must not be below -1",
            });
        }
        Ok(Self {
            value,
            convention,
            horizon,
        })
    }

    /// Revalidates a deserialized return and its horizon.
    pub fn validate(&self) -> Result<(), FinanceError> {
        require_finite(self.value, "return")?;
        self.horizon.validate()?;
        if self.convention == ReturnConvention::Simple && self.value < -1.0 {
            Err(FinanceError::InvalidValue {
                field: "simple return",
                reason: "must not be below -1",
            })
        } else {
            Ok(())
        }
    }
}

/// Compounding convention for an interest or discount rate.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "periods_per_year")]
#[serde(try_from = "CompoundingRaw")]
pub enum Compounding {
    /// No intra-period compounding.
    Simple,
    /// A fixed positive number of compounding periods per year.
    Discrete(u32),
    /// Continuous compounding.
    Continuous,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "periods_per_year")]
enum CompoundingRaw {
    Simple,
    Discrete(u32),
    Continuous,
}

impl TryFrom<CompoundingRaw> for Compounding {
    type Error = FinanceError;

    fn try_from(value: CompoundingRaw) -> Result<Self, Self::Error> {
        match value {
            CompoundingRaw::Simple => Ok(Self::Simple),
            CompoundingRaw::Continuous => Ok(Self::Continuous),
            CompoundingRaw::Discrete(0) => Err(FinanceError::InvalidValue {
                field: "periods_per_year",
                reason: "must be greater than zero",
            }),
            CompoundingRaw::Discrete(periods) => Ok(Self::Discrete(periods)),
        }
    }
}

/// Whether a rate is stated for its period or annualized.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RateBasis {
    /// Value applies directly to the attached horizon.
    Periodic,
    /// Value is expressed per year.
    Annualized,
}

/// A finite rate with explicit basis, compounding, and horizon.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(try_from = "RateRaw")]
pub struct Rate {
    /// Numeric rate as a fraction, not basis points.
    pub value: f64,
    /// Periodic or annualized statement.
    pub basis: RateBasis,
    /// Compounding convention.
    pub compounding: Compounding,
    /// Period or projection horizon to which the rate is applied.
    pub horizon: Horizon,
}

#[derive(Deserialize)]
struct RateRaw {
    value: f64,
    basis: RateBasis,
    compounding: Compounding,
    horizon: Horizon,
}

impl TryFrom<RateRaw> for Rate {
    type Error = FinanceError;

    fn try_from(value: RateRaw) -> Result<Self, Self::Error> {
        Self::new(value.value, value.basis, value.compounding, value.horizon)
    }
}

impl Rate {
    /// Creates a rate without applying implicit annualization or compounding.
    pub fn new(
        value: f64,
        basis: RateBasis,
        compounding: Compounding,
        horizon: Horizon,
    ) -> Result<Self, FinanceError> {
        require_finite(value, "rate")?;
        if matches!(compounding, Compounding::Discrete(0)) {
            return Err(FinanceError::InvalidValue {
                field: "periods_per_year",
                reason: "must be greater than zero",
            });
        }
        Ok(Self {
            value,
            basis,
            compounding,
            horizon,
        })
    }

    /// Revalidates a deserialized rate and its horizon.
    pub fn validate(&self) -> Result<(), FinanceError> {
        require_finite(self.value, "rate")?;
        self.horizon.validate()?;
        if matches!(self.compounding, Compounding::Discrete(0)) {
            Err(FinanceError::InvalidValue {
                field: "periods_per_year",
                reason: "must be greater than zero",
            })
        } else {
            Ok(())
        }
    }
}

/// A probability in the closed interval `[0, 1]`.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(try_from = "f64")]
pub struct Probability(f64);

impl TryFrom<f64> for Probability {
    type Error = FinanceError;

    fn try_from(value: f64) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl Probability {
    /// Validates a probability.
    pub fn new(value: f64) -> Result<Self, FinanceError> {
        require_finite(value, "probability")?;
        if !(0.0..=1.0).contains(&value) {
            Err(FinanceError::InvalidValue {
                field: "probability",
                reason: "must be in [0, 1]",
            })
        } else {
            Ok(Self(value))
        }
    }

    /// Returns the probability.
    pub fn get(self) -> f64 {
        self.0
    }

    /// Revalidates a deserialized probability.
    pub fn validate(self) -> Result<(), FinanceError> {
        Self::new(self.0).map(|_| ())
    }
}

/// A confidence or quantile level in the open interval `(0, 1)`.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(try_from = "f64")]
pub struct ConfidenceLevel(f64);

impl TryFrom<f64> for ConfidenceLevel {
    type Error = FinanceError;

    fn try_from(value: f64) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl ConfidenceLevel {
    /// Validates a confidence or quantile level.
    pub fn new(value: f64) -> Result<Self, FinanceError> {
        require_finite(value, "confidence level")?;
        if value <= 0.0 || value >= 1.0 {
            Err(FinanceError::InvalidValue {
                field: "confidence level",
                reason: "must be in (0, 1)",
            })
        } else {
            Ok(Self(value))
        }
    }

    /// Returns the confidence level.
    pub fn get(self) -> f64 {
        self.0
    }

    /// Revalidates a deserialized confidence level.
    pub fn validate(self) -> Result<(), FinanceError> {
        Self::new(self.0).map(|_| ())
    }
}

/// Tail associated with a quantile level.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum QuantileTail {
    /// Lower-tail quantile, where mass below the threshold is `level`.
    Lower,
    /// Upper-tail exceedance convention, where tail mass is `1 - level`.
    Upper,
}

/// A quantile level whose tail interpretation cannot be omitted.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(try_from = "QuantileConventionRaw")]
pub struct QuantileConvention {
    /// Probability level in `(0, 1)`.
    pub level: ConfidenceLevel,
    /// Lower- or upper-tail interpretation.
    pub tail: QuantileTail,
}

#[derive(Deserialize)]
struct QuantileConventionRaw {
    level: ConfidenceLevel,
    tail: QuantileTail,
}

impl TryFrom<QuantileConventionRaw> for QuantileConvention {
    type Error = FinanceError;

    fn try_from(value: QuantileConventionRaw) -> Result<Self, Self::Error> {
        let result = Self {
            level: value.level,
            tail: value.tail,
        };
        result.validate()?;
        Ok(result)
    }
}

impl QuantileConvention {
    /// Revalidates the nested probability level.
    pub fn validate(self) -> Result<(), FinanceError> {
        self.level.validate()
    }
}
