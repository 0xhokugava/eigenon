use std::error::Error;
use std::fmt;

/// A typed violation of a financial experiment invariant.
#[derive(Clone, Debug, PartialEq)]
pub enum FinanceError {
    /// JSON could not be decoded into a finance contract.
    InvalidJson(String),
    /// A required textual field was empty.
    EmptyField(&'static str),
    /// A scalar value was outside its documented domain.
    InvalidValue {
        /// Name of the invalid field.
        field: &'static str,
        /// Human-readable invariant.
        reason: &'static str,
    },
    /// A vector or matrix had an unexpected dimension.
    DimensionMismatch {
        /// Name of the affected value.
        field: &'static str,
        /// Required length.
        expected: usize,
        /// Observed length.
        actual: usize,
    },
    /// A supposedly stable identifier occurred more than once.
    DuplicateIdentifier(String),
    /// An operation mixed two currencies without an explicit exchange rate.
    CurrencyMismatch {
        /// Currency required by the operation.
        expected: String,
        /// Currency supplied by the caller.
        actual: String,
    },
    /// Two monetary values used different magnitude scales.
    ScaleMismatch {
        /// Required scale.
        expected: &'static str,
        /// Supplied scale.
        actual: &'static str,
    },
    /// A time interval or split was not ordered correctly.
    InvalidTimeOrder(&'static str),
    /// Two temporal data splits overlap.
    OverlappingSplits {
        /// Earlier split name.
        earlier: &'static str,
        /// Later split name.
        later: &'static str,
    },
    /// A feature was not available at the declared decision time.
    FutureFeature(String),
    /// A fitted transformation used information outside the training split.
    PreprocessingLeakage(String),
    /// A square matrix was not symmetric within its declared tolerance.
    MatrixNotSymmetric { row: usize, column: usize },
    /// A covariance or correlation matrix was not positive semidefinite.
    MatrixNotPositiveSemidefinite { pivot: usize },
    /// A probability vector did not represent probability mass one.
    InvalidProbabilityMass { sum: f64, tolerance: f64 },
    /// A decoded financial candidate violates one or more constraints.
    InfeasibleCandidate,
    /// A holdings/cash transition did not reconcile.
    AccountingMismatch { residual: f64, tolerance: f64 },
    /// A controlled comparison changed information or resource assumptions.
    ComparisonMismatch(&'static str),
}

impl fmt::Display for FinanceError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidJson(message) => write!(formatter, "invalid finance JSON: {message}"),
            Self::EmptyField(field) => write!(formatter, "{field} must not be empty"),
            Self::InvalidValue { field, reason } => {
                write!(formatter, "invalid {field}: {reason}")
            }
            Self::DimensionMismatch {
                field,
                expected,
                actual,
            } => write!(
                formatter,
                "{field} dimension mismatch: expected {expected}, found {actual}"
            ),
            Self::DuplicateIdentifier(identifier) => {
                write!(formatter, "duplicate identifier `{identifier}`")
            }
            Self::CurrencyMismatch { expected, actual } => write!(
                formatter,
                "currency mismatch: expected {expected}, found {actual}"
            ),
            Self::ScaleMismatch { expected, actual } => write!(
                formatter,
                "monetary scale mismatch: expected {expected}, found {actual}"
            ),
            Self::InvalidTimeOrder(message) => write!(formatter, "invalid time order: {message}"),
            Self::OverlappingSplits { earlier, later } => {
                write!(formatter, "{earlier} and {later} data splits overlap")
            }
            Self::FutureFeature(name) => write!(
                formatter,
                "feature `{name}` becomes available after the decision time"
            ),
            Self::PreprocessingLeakage(name) => write!(
                formatter,
                "transformation `{name}` was not fitted entirely on the training split"
            ),
            Self::MatrixNotSymmetric { row, column } => write!(
                formatter,
                "matrix entries ({row}, {column}) and ({column}, {row}) are not symmetric"
            ),
            Self::MatrixNotPositiveSemidefinite { pivot } => write!(
                formatter,
                "matrix is not positive semidefinite at pivot {pivot}"
            ),
            Self::InvalidProbabilityMass { sum, tolerance } => write!(
                formatter,
                "probability mass sums to {sum}, outside 1 +/- {tolerance}"
            ),
            Self::InfeasibleCandidate => write!(formatter, "decoded candidate is infeasible"),
            Self::AccountingMismatch {
                residual,
                tolerance,
            } => write!(
                formatter,
                "accounting residual {residual} exceeds tolerance {tolerance}"
            ),
            Self::ComparisonMismatch(message) => {
                write!(formatter, "comparison contract mismatch: {message}")
            }
        }
    }
}

impl Error for FinanceError {}

impl From<serde_json::Error> for FinanceError {
    fn from(error: serde_json::Error) -> Self {
        Self::InvalidJson(error.to_string())
    }
}

pub(crate) fn require_finite(value: f64, field: &'static str) -> Result<(), FinanceError> {
    if value.is_finite() {
        Ok(())
    } else {
        Err(FinanceError::InvalidValue {
            field,
            reason: "must be finite",
        })
    }
}

pub(crate) fn require_non_empty(value: &str, field: &'static str) -> Result<(), FinanceError> {
    if value.trim().is_empty() {
        Err(FinanceError::EmptyField(field))
    } else {
        Ok(())
    }
}

pub(crate) fn validate_tolerance(tolerance: f64) -> Result<(), FinanceError> {
    const MAX_TOLERANCE: f64 = 1e-6;
    if tolerance.is_finite() && (0.0..=MAX_TOLERANCE).contains(&tolerance) {
        Ok(())
    } else {
        Err(FinanceError::InvalidValue {
            field: "tolerance",
            reason: "must be finite and in [0, 1e-6]",
        })
    }
}
