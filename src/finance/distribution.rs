//! Validated probability and non-negative loss distributions.

use super::bounded::BoundedVec;
use super::error::{FinanceError, require_finite, validate_tolerance};
use super::time::TransformationRecord;
use super::value::{FinancialUnit, Horizon};
use serde::{Deserialize, Serialize};

/// Maximum support size accepted during distribution deserialization.
pub const MAX_DISTRIBUTION_OUTCOMES: usize = 1_000_000;

/// A finite discrete probability distribution with explicit unit and horizon.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(try_from = "DiscreteDistributionRaw")]
pub struct DiscreteDistribution {
    outcomes: Vec<f64>,
    probabilities: Vec<f64>,
    unit: FinancialUnit,
    horizon: Horizon,
    normalization_tolerance: f64,
    transformation: Option<TransformationRecord>,
}

#[derive(Deserialize)]
struct DiscreteDistributionRaw {
    outcomes: BoundedVec<f64, MAX_DISTRIBUTION_OUTCOMES>,
    probabilities: BoundedVec<f64, MAX_DISTRIBUTION_OUTCOMES>,
    unit: FinancialUnit,
    horizon: Horizon,
    normalization_tolerance: f64,
    transformation: Option<TransformationRecord>,
}

impl TryFrom<DiscreteDistributionRaw> for DiscreteDistribution {
    type Error = FinanceError;

    fn try_from(value: DiscreteDistributionRaw) -> Result<Self, Self::Error> {
        Self::new(
            value.outcomes.into_vec(),
            value.probabilities.into_vec(),
            value.unit,
            value.horizon,
            value.normalization_tolerance,
            value.transformation,
        )
    }
}

impl DiscreteDistribution {
    /// Decodes a distribution at an untrusted JSON boundary with total and support caps.
    pub fn from_json(json: &str) -> Result<Self, FinanceError> {
        super::decode_json(json)
    }

    /// Validates a distribution without clipping or renormalizing it.
    pub fn new(
        outcomes: Vec<f64>,
        probabilities: Vec<f64>,
        unit: FinancialUnit,
        horizon: Horizon,
        normalization_tolerance: f64,
        transformation: Option<TransformationRecord>,
    ) -> Result<Self, FinanceError> {
        let value = Self {
            outcomes,
            probabilities,
            unit,
            horizon,
            normalization_tolerance,
            transformation,
        };
        value.validate()?;
        Ok(value)
    }

    /// Returns outcome values in their stored order.
    pub fn outcomes(&self) -> &[f64] {
        &self.outcomes
    }

    /// Returns probability masses corresponding one-to-one with outcomes.
    pub fn probabilities(&self) -> &[f64] {
        &self.probabilities
    }

    /// Returns the outcome unit.
    pub fn unit(&self) -> &FinancialUnit {
        &self.unit
    }

    /// Returns the distribution horizon.
    pub fn horizon(&self) -> Horizon {
        self.horizon
    }

    /// Returns any explicit preprocessing or repair record.
    pub fn transformation(&self) -> Option<&TransformationRecord> {
        self.transformation.as_ref()
    }

    /// Revalidates a deserialized distribution and nested metadata.
    pub fn validate(&self) -> Result<(), FinanceError> {
        self.unit.validate()?;
        self.horizon.validate()?;
        if let Some(transformation) = &self.transformation {
            transformation.validate()?;
        }
        validate_probability_mass(
            &self.outcomes,
            &self.probabilities,
            self.normalization_tolerance,
        )
    }
}

/// A distribution whose outcomes are non-negative financial losses or exposures.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(try_from = "DiscreteDistribution")]
pub struct LossDistribution(DiscreteDistribution);

impl TryFrom<DiscreteDistribution> for LossDistribution {
    type Error = FinanceError;

    fn try_from(value: DiscreteDistribution) -> Result<Self, Self::Error> {
        let result = Self(value);
        result.validate()?;
        Ok(result)
    }
}

impl LossDistribution {
    /// Decodes losses at an untrusted JSON boundary with total and support caps.
    pub fn from_json(json: &str) -> Result<Self, FinanceError> {
        super::decode_json(json)
    }

    /// Validates a non-negative loss distribution.
    pub fn new(
        losses: Vec<f64>,
        probabilities: Vec<f64>,
        unit: FinancialUnit,
        horizon: Horizon,
        normalization_tolerance: f64,
        transformation: Option<TransformationRecord>,
    ) -> Result<Self, FinanceError> {
        if losses.iter().any(|loss| *loss < 0.0) {
            return Err(FinanceError::InvalidValue {
                field: "loss outcome",
                reason: "must be non-negative",
            });
        }
        Ok(Self(DiscreteDistribution::new(
            losses,
            probabilities,
            unit,
            horizon,
            normalization_tolerance,
            transformation,
        )?))
    }

    /// Returns the validated underlying distribution.
    pub fn distribution(&self) -> &DiscreteDistribution {
        &self.0
    }

    /// Revalidates probability mass, unit, horizon, and non-negative support.
    pub fn validate(&self) -> Result<(), FinanceError> {
        self.0.validate()?;
        if self.0.outcomes.iter().any(|loss| *loss < 0.0) {
            Err(FinanceError::InvalidValue {
                field: "loss outcome",
                reason: "must be non-negative",
            })
        } else {
            Ok(())
        }
    }
}

fn validate_probability_mass(
    outcomes: &[f64],
    probabilities: &[f64],
    tolerance: f64,
) -> Result<(), FinanceError> {
    validate_tolerance(tolerance)?;
    if outcomes.is_empty() {
        return Err(FinanceError::InvalidValue {
            field: "distribution",
            reason: "must contain at least one outcome",
        });
    }
    if outcomes.len() != probabilities.len() {
        return Err(FinanceError::DimensionMismatch {
            field: "probabilities",
            expected: outcomes.len(),
            actual: probabilities.len(),
        });
    }
    for outcome in outcomes {
        require_finite(*outcome, "distribution outcome")?;
    }
    if probabilities
        .iter()
        .any(|probability| !probability.is_finite() || *probability < 0.0)
    {
        return Err(FinanceError::InvalidValue {
            field: "probability mass",
            reason: "entries must be finite and non-negative",
        });
    }
    let sum: f64 = probabilities.iter().sum();
    if (sum - 1.0).abs() > tolerance {
        return Err(FinanceError::InvalidProbabilityMass { sum, tolerance });
    }
    Ok(())
}
