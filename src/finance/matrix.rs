//! Deterministically ordered covariance and correlation matrices.

use super::bounded::{BoundedString, BoundedVec};
use super::error::{FinanceError, require_non_empty, validate_tolerance};
use super::time::TransformationRecord;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Maximum matrix width accepted by the cubic PSD validator.
pub const MAX_FINANCIAL_MATRIX_DIMENSION: usize = 512;

/// Semantic interpretation of a financial matrix.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MatrixKind {
    /// Covariance matrix in the squared unit of its observations.
    Covariance,
    /// Unitless correlation matrix.
    Correlation,
}

/// A validated square matrix with stable row/column identifier order.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(try_from = "FinancialMatrixRaw")]
pub struct FinancialMatrix {
    identifiers: Vec<String>,
    values: Vec<Vec<f64>>,
    kind: MatrixKind,
    tolerance: f64,
    repair: Option<TransformationRecord>,
}

#[derive(Deserialize)]
struct FinancialMatrixRaw {
    identifiers: BoundedVec<BoundedString<4_096>, MAX_FINANCIAL_MATRIX_DIMENSION>,
    values:
        BoundedVec<BoundedVec<f64, MAX_FINANCIAL_MATRIX_DIMENSION>, MAX_FINANCIAL_MATRIX_DIMENSION>,
    kind: MatrixKind,
    tolerance: f64,
    repair: Option<TransformationRecord>,
}

impl TryFrom<FinancialMatrixRaw> for FinancialMatrix {
    type Error = FinanceError;

    fn try_from(value: FinancialMatrixRaw) -> Result<Self, Self::Error> {
        let identifiers = value
            .identifiers
            .into_vec()
            .into_iter()
            .map(BoundedString::into_string)
            .collect();
        let values = value
            .values
            .into_vec()
            .into_iter()
            .map(BoundedVec::into_vec)
            .collect();
        Self::new(
            identifiers,
            values,
            value.kind,
            value.tolerance,
            value.repair,
        )
    }
}

impl FinancialMatrix {
    /// Decodes a matrix at an untrusted JSON boundary with total and dimension caps.
    pub fn from_json(json: &str) -> Result<Self, FinanceError> {
        super::decode_json(json)
    }

    /// Validates a covariance matrix without modifying it.
    pub fn covariance(
        identifiers: Vec<String>,
        values: Vec<Vec<f64>>,
        tolerance: f64,
        repair: Option<TransformationRecord>,
    ) -> Result<Self, FinanceError> {
        Self::new(
            identifiers,
            values,
            MatrixKind::Covariance,
            tolerance,
            repair,
        )
    }

    /// Validates a correlation matrix without clipping or renormalizing it.
    pub fn correlation(
        identifiers: Vec<String>,
        values: Vec<Vec<f64>>,
        tolerance: f64,
        repair: Option<TransformationRecord>,
    ) -> Result<Self, FinanceError> {
        Self::new(
            identifiers,
            values,
            MatrixKind::Correlation,
            tolerance,
            repair,
        )
    }

    fn new(
        identifiers: Vec<String>,
        values: Vec<Vec<f64>>,
        kind: MatrixKind,
        tolerance: f64,
        repair: Option<TransformationRecord>,
    ) -> Result<Self, FinanceError> {
        let matrix = Self {
            identifiers,
            values,
            kind,
            tolerance,
            repair,
        };
        matrix.validate()?;
        Ok(matrix)
    }

    /// Revalidates identifiers, dimensions, entries, symmetry, and PSD.
    pub fn validate(&self) -> Result<(), FinanceError> {
        validate_tolerance(self.tolerance)?;
        if self.identifiers.is_empty() {
            return Err(FinanceError::InvalidValue {
                field: "matrix identifiers",
                reason: "must not be empty",
            });
        }
        if self.identifiers.len() > MAX_FINANCIAL_MATRIX_DIMENSION {
            return Err(FinanceError::InvalidValue {
                field: "matrix dimension",
                reason: "exceeds the PSD validation safety limit",
            });
        }
        if let Some(repair) = &self.repair {
            repair.validate()?;
            if !repair.is_repair {
                return Err(FinanceError::InvalidValue {
                    field: "matrix repair provenance",
                    reason: "must be marked as a repair",
                });
            }
        }

        let mut unique = BTreeSet::new();
        for identifier in &self.identifiers {
            require_non_empty(identifier, "matrix identifier")?;
            if !unique.insert(identifier) {
                return Err(FinanceError::DuplicateIdentifier(identifier.clone()));
            }
        }

        let size = self.identifiers.len();
        if self.values.len() != size {
            return Err(FinanceError::DimensionMismatch {
                field: "matrix rows",
                expected: size,
                actual: self.values.len(),
            });
        }
        for row in &self.values {
            if row.len() != size {
                return Err(FinanceError::DimensionMismatch {
                    field: "matrix columns",
                    expected: size,
                    actual: row.len(),
                });
            }
            if row.iter().any(|entry| !entry.is_finite()) {
                return Err(FinanceError::InvalidValue {
                    field: "matrix entry",
                    reason: "must be finite",
                });
            }
        }

        for row in 0..size {
            for column in 0..row {
                if (self.values[row][column] - self.values[column][row]).abs() > self.tolerance {
                    return Err(FinanceError::MatrixNotSymmetric { row, column });
                }
            }

            match self.kind {
                MatrixKind::Covariance if self.values[row][row] < -self.tolerance => {
                    return Err(FinanceError::InvalidValue {
                        field: "covariance diagonal",
                        reason: "must be non-negative within tolerance",
                    });
                }
                MatrixKind::Correlation => {
                    if (self.values[row][row] - 1.0).abs() > self.tolerance {
                        return Err(FinanceError::InvalidValue {
                            field: "correlation diagonal",
                            reason: "must equal one within tolerance",
                        });
                    }
                    if self.values[row].iter().any(|entry| {
                        *entry < -1.0 - self.tolerance || *entry > 1.0 + self.tolerance
                    }) {
                        return Err(FinanceError::InvalidValue {
                            field: "correlation entry",
                            reason: "must be in [-1, 1] within tolerance",
                        });
                    }
                }
                MatrixKind::Covariance => {}
            }
        }

        validate_positive_semidefinite(&self.values, self.tolerance)
    }

    /// Returns the exact row/column order.
    pub fn identifiers(&self) -> &[String] {
        &self.identifiers
    }

    /// Returns the matrix values without copying them.
    pub fn values(&self) -> &[Vec<f64>] {
        &self.values
    }

    /// Returns whether this is covariance or correlation.
    pub fn kind(&self) -> MatrixKind {
        self.kind
    }

    /// Returns the numerical validation tolerance.
    pub fn tolerance(&self) -> f64 {
        self.tolerance
    }

    /// Returns explicit repair provenance, if the caller supplied repaired data.
    pub fn repair(&self) -> Option<&TransformationRecord> {
        self.repair.as_ref()
    }
}

fn validate_positive_semidefinite(matrix: &[Vec<f64>], tolerance: f64) -> Result<(), FinanceError> {
    let size = matrix.len();
    let mut lower = vec![vec![0.0; size]; size];

    for row in 0..size {
        for column in 0..=row {
            let product_sum: f64 = (0..column)
                .map(|index| lower[row][index] * lower[column][index])
                .sum();
            let residual = matrix[row][column] - product_sum;
            if !product_sum.is_finite() || !residual.is_finite() {
                return Err(FinanceError::InvalidValue {
                    field: "PSD decomposition",
                    reason: "intermediate value must remain finite",
                });
            }

            if row == column {
                if residual < -tolerance {
                    return Err(FinanceError::MatrixNotPositiveSemidefinite { pivot: row });
                }
                lower[row][column] = if residual > 0.0 { residual.sqrt() } else { 0.0 };
            } else if lower[column][column] > 0.0 {
                lower[row][column] = residual / lower[column][column];
                if !lower[row][column].is_finite() {
                    return Err(FinanceError::InvalidValue {
                        field: "PSD decomposition",
                        reason: "intermediate value must remain finite",
                    });
                }
            } else if residual.abs() > tolerance {
                return Err(FinanceError::MatrixNotPositiveSemidefinite { pivot: column });
            }
        }
    }
    Ok(())
}
