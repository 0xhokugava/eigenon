//! Feasibility checks and original-domain accounting reconciliation.

use super::bounded::{BoundedMap, BoundedString, BoundedVec};
use super::error::{FinanceError, require_finite, require_non_empty, validate_tolerance};
use super::value::{CurrencyCode, FinancialId, Money};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Maximum positions accepted by allocation and accounting contracts.
pub const MAX_FINANCIAL_POSITIONS: usize = 100_000;
const MAX_CONSTRAINT_RESIDUALS: usize = 100_000;

/// Budget, cardinality, bound, shorting, and leverage constraints.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(try_from = "AllocationConstraintsRaw")]
pub struct AllocationConstraints {
    /// Stable instrument order shared by bounds and evaluated weights.
    pub instrument_ids: Vec<FinancialId>,
    /// Required sum of allocation weights.
    pub budget: f64,
    /// Per-position inclusive lower bounds.
    pub lower_bounds: Vec<f64>,
    /// Per-position inclusive upper bounds.
    pub upper_bounds: Vec<f64>,
    /// Maximum number of positions with absolute weight above tolerance.
    pub max_cardinality: Option<usize>,
    /// Whether negative allocation weights are allowed.
    pub allow_short: bool,
    /// Optional maximum sum of absolute weights.
    pub max_leverage: Option<f64>,
    /// Explicit validation tolerance.
    pub tolerance: f64,
}

#[derive(Deserialize)]
struct AllocationConstraintsRaw {
    instrument_ids: BoundedVec<FinancialId, MAX_FINANCIAL_POSITIONS>,
    budget: f64,
    lower_bounds: BoundedVec<f64, MAX_FINANCIAL_POSITIONS>,
    upper_bounds: BoundedVec<f64, MAX_FINANCIAL_POSITIONS>,
    max_cardinality: Option<usize>,
    allow_short: bool,
    max_leverage: Option<f64>,
    tolerance: f64,
}

impl TryFrom<AllocationConstraintsRaw> for AllocationConstraints {
    type Error = FinanceError;

    fn try_from(value: AllocationConstraintsRaw) -> Result<Self, Self::Error> {
        let result = Self {
            instrument_ids: value.instrument_ids.into_vec(),
            budget: value.budget,
            lower_bounds: value.lower_bounds.into_vec(),
            upper_bounds: value.upper_bounds.into_vec(),
            max_cardinality: value.max_cardinality,
            allow_short: value.allow_short,
            max_leverage: value.max_leverage,
            tolerance: value.tolerance,
        };
        result.validate()?;
        Ok(result)
    }
}

impl AllocationConstraints {
    /// Validates the constraint definition.
    pub fn validate(&self) -> Result<(), FinanceError> {
        require_finite(self.budget, "allocation budget")?;
        validate_tolerance(self.tolerance)?;
        if self.lower_bounds.is_empty() {
            return Err(FinanceError::InvalidValue {
                field: "allocation bounds",
                reason: "must not be empty",
            });
        }
        validate_instrument_order(&self.instrument_ids, self.lower_bounds.len())?;
        if self.lower_bounds.len() != self.upper_bounds.len() {
            return Err(FinanceError::DimensionMismatch {
                field: "upper bounds",
                expected: self.lower_bounds.len(),
                actual: self.upper_bounds.len(),
            });
        }
        for (lower, upper) in self.lower_bounds.iter().zip(&self.upper_bounds) {
            require_finite(*lower, "lower bound")?;
            require_finite(*upper, "upper bound")?;
            if lower > upper {
                return Err(FinanceError::InvalidValue {
                    field: "allocation bounds",
                    reason: "lower bound must not exceed upper bound",
                });
            }
            if !self.allow_short && *lower < -self.tolerance {
                return Err(FinanceError::InvalidValue {
                    field: "lower bound",
                    reason: "must be non-negative when shorting is disabled",
                });
            }
        }
        if matches!(self.max_cardinality, Some(0)) {
            return Err(FinanceError::InvalidValue {
                field: "max cardinality",
                reason: "must be greater than zero",
            });
        }
        if let Some(max_leverage) = self.max_leverage {
            require_finite(max_leverage, "max leverage")?;
            if max_leverage < 0.0 {
                return Err(FinanceError::InvalidValue {
                    field: "max leverage",
                    reason: "must be non-negative",
                });
            }
        }
        Ok(())
    }

    /// Recomputes feasibility from decoded allocations after verifying their
    /// instrument order against the constraint definition.
    pub fn evaluate(
        &self,
        allocation: &OrderedAllocation,
    ) -> Result<FeasibilityReport, FinanceError> {
        self.validate()?;
        allocation.validate()?;
        if self.instrument_ids != allocation.instrument_ids {
            return Err(FinanceError::ComparisonMismatch(
                "allocation and constraints must use the same instrument order",
            ));
        }
        let weights = &allocation.weights;
        if weights.len() != self.lower_bounds.len() {
            return Err(FinanceError::DimensionMismatch {
                field: "allocation weights",
                expected: self.lower_bounds.len(),
                actual: weights.len(),
            });
        }
        if weights.iter().any(|weight| !weight.is_finite()) {
            return Err(FinanceError::InvalidValue {
                field: "allocation weight",
                reason: "must be finite",
            });
        }

        let weight_sum: f64 = weights.iter().sum();
        let leverage: f64 = weights.iter().map(|weight| weight.abs()).sum();
        if !weight_sum.is_finite() || !leverage.is_finite() {
            return Err(FinanceError::InvalidValue {
                field: "allocation aggregate",
                reason: "sum and leverage must remain finite",
            });
        }
        let cardinality = weights
            .iter()
            .filter(|weight| weight.abs() > self.tolerance)
            .count();
        let bound_violations = weights
            .iter()
            .enumerate()
            .filter_map(|(index, weight)| {
                let below = *weight < self.lower_bounds[index] - self.tolerance;
                let above = *weight > self.upper_bounds[index] + self.tolerance;
                (below || above).then_some(index)
            })
            .collect::<Vec<_>>();
        let short_violation =
            !self.allow_short && weights.iter().any(|weight| *weight < -self.tolerance);
        let cardinality_violation = self
            .max_cardinality
            .is_some_and(|maximum| cardinality > maximum);
        let leverage_violation = self
            .max_leverage
            .is_some_and(|maximum| leverage > maximum + self.tolerance);
        let budget_residual = weight_sum - self.budget;
        require_finite(budget_residual, "budget residual")?;
        let feasible = budget_residual.abs() <= self.tolerance
            && bound_violations.is_empty()
            && !short_violation
            && !cardinality_violation
            && !leverage_violation;

        Ok(FeasibilityReport {
            feasible,
            weight_sum,
            budget_residual,
            cardinality,
            leverage,
            bound_violations,
            short_violation,
            cardinality_violation,
            leverage_violation,
        })
    }
}

/// Decoded allocation weights in an explicit stable instrument order.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(try_from = "OrderedAllocationRaw")]
pub struct OrderedAllocation {
    /// Stable instrument order corresponding one-to-one with weights.
    pub instrument_ids: Vec<FinancialId>,
    /// Decoded allocation weights.
    pub weights: Vec<f64>,
}

#[derive(Deserialize)]
struct OrderedAllocationRaw {
    instrument_ids: BoundedVec<FinancialId, MAX_FINANCIAL_POSITIONS>,
    weights: BoundedVec<f64, MAX_FINANCIAL_POSITIONS>,
}

impl TryFrom<OrderedAllocationRaw> for OrderedAllocation {
    type Error = FinanceError;

    fn try_from(value: OrderedAllocationRaw) -> Result<Self, Self::Error> {
        Self::new(value.instrument_ids.into_vec(), value.weights.into_vec())
    }
}

impl OrderedAllocation {
    /// Creates an ordered decoded allocation.
    pub fn new(instrument_ids: Vec<FinancialId>, weights: Vec<f64>) -> Result<Self, FinanceError> {
        let value = Self {
            instrument_ids,
            weights,
        };
        value.validate()?;
        Ok(value)
    }

    /// Revalidates identifiers, dimensions, and finite weights.
    pub fn validate(&self) -> Result<(), FinanceError> {
        validate_instrument_order(&self.instrument_ids, self.weights.len())?;
        if self.weights.iter().any(|weight| !weight.is_finite()) {
            Err(FinanceError::InvalidValue {
                field: "allocation weight",
                reason: "must be finite",
            })
        } else {
            Ok(())
        }
    }
}

/// Exact diagnostics from decoded allocation validation.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct FeasibilityReport {
    /// Whether every configured constraint passed.
    pub feasible: bool,
    /// Sum of decoded weights.
    pub weight_sum: f64,
    /// `weight_sum - budget`.
    pub budget_residual: f64,
    /// Number of active positions.
    pub cardinality: usize,
    /// Sum of absolute weights.
    pub leverage: f64,
    /// Indices outside their inclusive bounds.
    pub bound_violations: Vec<usize>,
    /// Whether a negative position violated the shorting policy.
    pub short_violation: bool,
    /// Whether maximum cardinality was exceeded.
    pub cardinality_violation: bool,
    /// Whether maximum leverage was exceeded.
    pub leverage_violation: bool,
}

/// Holdings and cash at one accounting boundary.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(try_from = "PortfolioSnapshotRaw")]
pub struct PortfolioSnapshot {
    /// Stable instrument order corresponding one-to-one with holdings.
    pub instrument_ids: Vec<FinancialId>,
    /// Position quantities in stable instrument order.
    pub holdings: Vec<f64>,
    /// Cash balance in the accounting currency.
    pub cash: Money,
}

#[derive(Deserialize)]
struct PortfolioSnapshotRaw {
    instrument_ids: BoundedVec<FinancialId, MAX_FINANCIAL_POSITIONS>,
    holdings: BoundedVec<f64, MAX_FINANCIAL_POSITIONS>,
    cash: Money,
}

impl TryFrom<PortfolioSnapshotRaw> for PortfolioSnapshot {
    type Error = FinanceError;

    fn try_from(value: PortfolioSnapshotRaw) -> Result<Self, Self::Error> {
        Self::new(
            value.instrument_ids.into_vec(),
            value.holdings.into_vec(),
            value.cash,
        )
    }
}

impl PortfolioSnapshot {
    /// Validates stable identifiers, finite holdings, and cash.
    pub fn new(
        instrument_ids: Vec<FinancialId>,
        holdings: Vec<f64>,
        cash: Money,
    ) -> Result<Self, FinanceError> {
        let value = Self {
            instrument_ids,
            holdings,
            cash,
        };
        value.validate()?;
        Ok(value)
    }

    /// Revalidates deserialized holdings and cash.
    pub fn validate(&self) -> Result<(), FinanceError> {
        validate_instrument_order(&self.instrument_ids, self.holdings.len())?;
        if self.holdings.iter().any(|holding| !holding.is_finite()) {
            return Err(FinanceError::InvalidValue {
                field: "holding",
                reason: "must be finite",
            });
        }
        self.cash.validate()
    }
}

/// Prices in an explicit stable instrument order.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(try_from = "PositionPricesRaw")]
pub struct PositionPrices {
    /// Stable instrument order corresponding one-to-one with prices.
    pub instrument_ids: Vec<FinancialId>,
    /// Non-negative position prices in one accounting currency and scale.
    pub prices: Vec<Money>,
}

#[derive(Deserialize)]
struct PositionPricesRaw {
    instrument_ids: BoundedVec<FinancialId, MAX_FINANCIAL_POSITIONS>,
    prices: BoundedVec<Money, MAX_FINANCIAL_POSITIONS>,
}

impl TryFrom<PositionPricesRaw> for PositionPrices {
    type Error = FinanceError;

    fn try_from(value: PositionPricesRaw) -> Result<Self, Self::Error> {
        Self::new(value.instrument_ids.into_vec(), value.prices.into_vec())
    }
}

impl PositionPrices {
    /// Creates an ordered price vector.
    pub fn new(instrument_ids: Vec<FinancialId>, prices: Vec<Money>) -> Result<Self, FinanceError> {
        let value = Self {
            instrument_ids,
            prices,
        };
        value.validate()?;
        Ok(value)
    }

    /// Revalidates identifiers and finite non-negative prices.
    pub fn validate(&self) -> Result<(), FinanceError> {
        validate_instrument_order(&self.instrument_ids, self.prices.len())?;
        for price in &self.prices {
            price.validate()?;
            if price.amount() < 0.0 {
                return Err(FinanceError::InvalidValue {
                    field: "position price",
                    reason: "must be non-negative",
                });
            }
        }
        Ok(())
    }
}

fn validate_instrument_order(
    instrument_ids: &[FinancialId],
    value_count: usize,
) -> Result<(), FinanceError> {
    if instrument_ids.len() != value_count {
        return Err(FinanceError::DimensionMismatch {
            field: "instrument identifiers",
            expected: value_count,
            actual: instrument_ids.len(),
        });
    }
    let mut unique = std::collections::BTreeSet::new();
    for identifier in instrument_ids {
        identifier.validate()?;
        if !unique.insert(identifier.as_str()) {
            return Err(FinanceError::DuplicateIdentifier(
                identifier.as_str().to_string(),
            ));
        }
    }
    Ok(())
}

/// Gross turnover, costs, and cash reconciliation for a holdings transition.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AccountingReport {
    /// Sum of absolute position-value changes before costs.
    pub gross_turnover: Money,
    /// Costs deducted separately from the gross transition.
    pub transaction_costs: Money,
    /// External capital added to the portfolio; negative means withdrawal.
    pub external_flow: Money,
    /// `actual_cash_after - expected_cash_after`.
    pub cash_residual: Money,
    /// Whether the residual is within tolerance.
    pub self_financing: bool,
}

impl AccountingReport {
    /// Returns a typed error when the transition is not self-financing.
    pub fn require_self_financing(&self, tolerance: f64) -> Result<(), FinanceError> {
        validate_tolerance(tolerance)?;
        self.gross_turnover.validate()?;
        self.transaction_costs.validate()?;
        self.external_flow.validate()?;
        self.cash_residual.validate()?;
        if self.cash_residual.amount().abs() <= tolerance {
            Ok(())
        } else {
            Err(FinanceError::AccountingMismatch {
                residual: self.cash_residual.amount(),
                tolerance,
            })
        }
    }
}

/// Reconciles a holdings/cash transition in one explicit accounting currency.
pub fn reconcile_transition(
    before: &PortfolioSnapshot,
    after: &PortfolioSnapshot,
    prices: &PositionPrices,
    transaction_costs: Money,
    external_flow: Money,
    tolerance: f64,
) -> Result<AccountingReport, FinanceError> {
    validate_tolerance(tolerance)?;
    before.validate()?;
    after.validate()?;
    prices.validate()?;
    transaction_costs.validate()?;
    external_flow.validate()?;
    if before.instrument_ids != after.instrument_ids
        || before.instrument_ids != prices.instrument_ids
    {
        return Err(FinanceError::ComparisonMismatch(
            "holdings and prices must use the same instrument order",
        ));
    }
    let position_count = before.holdings.len();
    if after.holdings.len() != position_count {
        return Err(FinanceError::DimensionMismatch {
            field: "after holdings",
            expected: position_count,
            actual: after.holdings.len(),
        });
    }
    let currency = before.cash.currency().clone();
    before.cash.require_compatible(&after.cash)?;
    before.cash.require_compatible(&transaction_costs)?;
    before.cash.require_compatible(&external_flow)?;
    if transaction_costs.amount() < 0.0 {
        return Err(FinanceError::InvalidValue {
            field: "transaction costs",
            reason: "must be non-negative",
        });
    }

    let mut signed_trade_value = 0.0;
    let mut gross_turnover = 0.0;
    for ((before_holding, after_holding), price) in before
        .holdings
        .iter()
        .zip(&after.holdings)
        .zip(&prices.prices)
    {
        before.cash.require_compatible(price)?;
        let trade_value = (after_holding - before_holding) * price.amount();
        signed_trade_value += trade_value;
        gross_turnover += trade_value.abs();
        if !signed_trade_value.is_finite() || !gross_turnover.is_finite() {
            return Err(FinanceError::InvalidValue {
                field: "trade-value aggregate",
                reason: "must remain finite",
            });
        }
    }

    let expected_cash_after =
        before.cash.amount() - signed_trade_value - transaction_costs.amount()
            + external_flow.amount();
    let residual = after.cash.amount() - expected_cash_after;
    Ok(AccountingReport {
        gross_turnover: Money::with_scale(gross_turnover, currency.clone(), before.cash.scale())?,
        transaction_costs,
        external_flow,
        cash_residual: Money::with_scale(residual, currency, before.cash.scale())?,
        self_financing: residual.abs() <= tolerance,
    })
}

/// Recomputed original-domain objective and named constraint residuals.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(try_from = "CandidateEvaluationRaw")]
pub struct CandidateEvaluation {
    /// Stable candidate identifier.
    pub candidate_id: String,
    /// Original financial objective, not an encoded Hamiltonian energy.
    pub objective: f64,
    /// Residuals where positive values mean constraint violation.
    pub constraint_residuals: BTreeMap<String, f64>,
    /// Whether every residual is at most tolerance.
    pub feasible: bool,
    /// Tolerance used to classify residuals.
    pub tolerance: f64,
}

#[derive(Deserialize)]
struct CandidateEvaluationRaw {
    candidate_id: BoundedString<4_096>,
    objective: f64,
    constraint_residuals: BoundedMap<BoundedString<4_096>, f64, MAX_CONSTRAINT_RESIDUALS>,
    feasible: bool,
    tolerance: f64,
}

impl TryFrom<CandidateEvaluationRaw> for CandidateEvaluation {
    type Error = FinanceError;

    fn try_from(value: CandidateEvaluationRaw) -> Result<Self, Self::Error> {
        let residuals = value
            .constraint_residuals
            .into_map()
            .into_iter()
            .map(|(name, residual)| (name.into_string(), residual))
            .collect();
        let result = Self::new(
            value.candidate_id.into_string(),
            value.objective,
            residuals,
            value.tolerance,
        )?;
        if result.feasible != value.feasible {
            return Err(FinanceError::InvalidValue {
                field: "candidate feasibility",
                reason: "must agree with the recorded constraint residuals",
            });
        }
        Ok(result)
    }
}

impl CandidateEvaluation {
    /// Records a domain-level recomputation and derives feasibility.
    pub fn new(
        candidate_id: impl Into<String>,
        objective: f64,
        constraint_residuals: BTreeMap<String, f64>,
        tolerance: f64,
    ) -> Result<Self, FinanceError> {
        let candidate_id = candidate_id.into();
        require_non_empty(&candidate_id, "candidate identifier")?;
        require_finite(objective, "candidate objective")?;
        validate_tolerance(tolerance)?;
        if constraint_residuals
            .iter()
            .any(|(name, residual)| name.trim().is_empty() || !residual.is_finite())
        {
            return Err(FinanceError::InvalidValue {
                field: "constraint residual",
                reason: "names must be non-empty and values must be finite",
            });
        }
        let feasible = constraint_residuals
            .values()
            .all(|residual| *residual <= tolerance);
        Ok(Self {
            candidate_id,
            objective,
            constraint_residuals,
            feasible,
            tolerance,
        })
    }

    /// Turns a recorded infeasible result into a typed error when required.
    pub fn require_feasible(&self) -> Result<(), FinanceError> {
        self.validate()?;
        if self.feasible {
            Ok(())
        } else {
            Err(FinanceError::InfeasibleCandidate)
        }
    }

    /// Revalidates a deserialized domain-level evaluation.
    pub fn validate(&self) -> Result<(), FinanceError> {
        require_non_empty(&self.candidate_id, "candidate identifier")?;
        require_finite(self.objective, "candidate objective")?;
        validate_tolerance(self.tolerance)?;
        if self
            .constraint_residuals
            .iter()
            .any(|(name, residual)| name.trim().is_empty() || !residual.is_finite())
        {
            return Err(FinanceError::InvalidValue {
                field: "constraint residual",
                reason: "names must be non-empty and values must be finite",
            });
        }
        let computed = self
            .constraint_residuals
            .values()
            .all(|residual| *residual <= self.tolerance);
        if computed != self.feasible {
            return Err(FinanceError::InvalidValue {
                field: "candidate feasibility",
                reason: "must agree with the recorded constraint residuals",
            });
        }
        Ok(())
    }
}

/// Validates that every monetary value uses the selected accounting currency.
pub fn require_accounting_currency(
    values: &[Money],
    currency: &CurrencyCode,
) -> Result<(), FinanceError> {
    for value in values {
        value.validate()?;
        if value.currency() != currency {
            return Err(FinanceError::CurrencyMismatch {
                expected: currency.to_string(),
                actual: value.currency().to_string(),
            });
        }
    }
    Ok(())
}
