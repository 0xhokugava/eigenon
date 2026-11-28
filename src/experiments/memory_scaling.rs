//! Deterministic memory models for dense and matrix-free gate application.

use num_complex::Complex64;
use std::error::Error;
use std::fmt;
use std::mem::size_of;

/// Number of bytes in one statevector amplitude.
pub const AMPLITUDE_BYTES: u128 = size_of::<Complex64>() as u128;

/// Number of amplitudes in a one-qubit local gate matrix.
pub const SINGLE_QUBIT_GATE_ELEMENTS: u128 = 4;

/// One modeled memory-scaling point.
///
/// Values count numeric heap buffers only. Container metadata, allocator
/// bookkeeping, alignment, and unrelated process memory are intentionally
/// excluded so the model is deterministic across platforms.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MemoryScalingPoint {
    /// Number of simulated qubits.
    pub n_qubits: usize,
    /// Number of complex amplitudes in the statevector.
    pub statevector_elements: u128,
    /// Bytes occupied by one statevector buffer.
    pub statevector_bytes: u128,
    /// Bytes occupied by the dense full-system operator.
    pub dense_operator_bytes: u128,
    /// Peak modeled dense working set: operator, input, and output buffers.
    pub dense_peak_bytes: u128,
    /// Peak modeled in-place working set: statevector and local 2x2 gate.
    pub inplace_peak_bytes: u128,
}

impl MemoryScalingPoint {
    /// Returns the dense-to-in-place modeled peak-memory ratio.
    pub fn dense_to_inplace_ratio(self) -> f64 {
        self.dense_peak_bytes as f64 / self.inplace_peak_bytes as f64
    }
}

/// Execution strategy used for a modeled memory budget.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MemoryStrategy {
    /// Full `2^n x 2^n` operator plus input and output statevectors.
    Dense,
    /// One mutable statevector plus a local 2x2 gate.
    MatrixFree,
}

/// Errors produced by deterministic memory modeling.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MemoryScalingError {
    /// At least one qubit is required.
    ZeroQubits,
    /// The requested range is empty or reversed.
    InvalidRange,
    /// The modeled element or byte count cannot be represented by `u128`.
    ModelOverflow { n_qubits: usize },
    /// A memory budget of zero bytes cannot hold a simulation.
    ZeroBudget,
}

impl fmt::Display for MemoryScalingError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ZeroQubits => formatter.write_str("memory models require at least one qubit"),
            Self::InvalidRange => formatter.write_str("memory-model range must be non-empty"),
            Self::ModelOverflow { n_qubits } => write!(
                formatter,
                "memory model for {n_qubits} qubits exceeds u128 capacity"
            ),
            Self::ZeroBudget => formatter.write_str("memory budget must be greater than zero"),
        }
    }
}

impl Error for MemoryScalingError {}

/// Models the numeric buffers required for one single-qubit gate application.
///
/// The dense path contains a `2^n x 2^n` complex operator, an input
/// statevector, and an output statevector. The matrix-free path mutates one
/// statevector and retains only the local 2x2 complex gate.
pub fn model_single_qubit_gate_memory(
    n_qubits: usize,
) -> Result<MemoryScalingPoint, MemoryScalingError> {
    let (statevector_elements, statevector_bytes) = statevector_layout(n_qubits)?;
    let dense_operator_elements = statevector_elements
        .checked_mul(statevector_elements)
        .ok_or(MemoryScalingError::ModelOverflow { n_qubits })?;
    let dense_operator_bytes = dense_operator_elements
        .checked_mul(AMPLITUDE_BYTES)
        .ok_or(MemoryScalingError::ModelOverflow { n_qubits })?;
    let dense_peak_bytes = dense_operator_bytes
        .checked_add(
            statevector_bytes
                .checked_mul(2)
                .ok_or(MemoryScalingError::ModelOverflow { n_qubits })?,
        )
        .ok_or(MemoryScalingError::ModelOverflow { n_qubits })?;
    let local_gate_bytes = SINGLE_QUBIT_GATE_ELEMENTS * AMPLITUDE_BYTES;
    let inplace_peak_bytes = statevector_bytes
        .checked_add(local_gate_bytes)
        .ok_or(MemoryScalingError::ModelOverflow { n_qubits })?;

    Ok(MemoryScalingPoint {
        n_qubits,
        statevector_elements,
        statevector_bytes,
        dense_operator_bytes,
        dense_peak_bytes,
        inplace_peak_bytes,
    })
}

fn statevector_layout(n_qubits: usize) -> Result<(u128, u128), MemoryScalingError> {
    if n_qubits == 0 {
        return Err(MemoryScalingError::ZeroQubits);
    }
    let shift =
        u32::try_from(n_qubits).map_err(|_| MemoryScalingError::ModelOverflow { n_qubits })?;
    let elements = 1u128
        .checked_shl(shift)
        .ok_or(MemoryScalingError::ModelOverflow { n_qubits })?;
    let bytes = elements
        .checked_mul(AMPLITUDE_BYTES)
        .ok_or(MemoryScalingError::ModelOverflow { n_qubits })?;
    Ok((elements, bytes))
}

fn modeled_peak_bytes(
    n_qubits: usize,
    strategy: MemoryStrategy,
) -> Result<u128, MemoryScalingError> {
    let (statevector_elements, statevector_bytes) = statevector_layout(n_qubits)?;
    match strategy {
        MemoryStrategy::Dense => {
            let operator_bytes = statevector_elements
                .checked_mul(statevector_elements)
                .and_then(|elements| elements.checked_mul(AMPLITUDE_BYTES))
                .ok_or(MemoryScalingError::ModelOverflow { n_qubits })?;
            operator_bytes
                .checked_add(
                    statevector_bytes
                        .checked_mul(2)
                        .ok_or(MemoryScalingError::ModelOverflow { n_qubits })?,
                )
                .ok_or(MemoryScalingError::ModelOverflow { n_qubits })
        }
        MemoryStrategy::MatrixFree => statevector_bytes
            .checked_add(SINGLE_QUBIT_GATE_ELEMENTS * AMPLITUDE_BYTES)
            .ok_or(MemoryScalingError::ModelOverflow { n_qubits }),
    }
}

/// Models every qubit count in the inclusive range `minimum..=maximum`.
pub fn memory_scaling_series(
    minimum: usize,
    maximum: usize,
) -> Result<Vec<MemoryScalingPoint>, MemoryScalingError> {
    if minimum == 0 || minimum > maximum {
        return Err(MemoryScalingError::InvalidRange);
    }
    (minimum..=maximum)
        .map(model_single_qubit_gate_memory)
        .collect()
}

/// Finds the largest modeled qubit count whose peak buffers fit `budget_bytes`.
///
/// Each strategy is modeled independently, so overflow in the dense model does
/// not cap matrix-free projections. The function does not allocate the modeled
/// buffers.
pub fn maximum_qubits_for_budget(
    budget_bytes: u128,
    strategy: MemoryStrategy,
) -> Result<usize, MemoryScalingError> {
    if budget_bytes == 0 {
        return Err(MemoryScalingError::ZeroBudget);
    }

    let mut maximum = 0;
    for n_qubits in 1.. {
        let Ok(required) = modeled_peak_bytes(n_qubits, strategy) else {
            break;
        };
        if required > budget_bytes {
            break;
        }
        maximum = n_qubits;
    }
    Ok(maximum)
}

/// Renders deterministic CSV for analysis and plotting.
pub fn memory_scaling_csv(points: &[MemoryScalingPoint]) -> String {
    let mut output = String::from(
        "n_qubits,statevector_elements,statevector_bytes,dense_operator_bytes,dense_peak_bytes,inplace_peak_bytes,dense_to_inplace_ratio\n",
    );
    for point in points {
        output.push_str(&format!(
            "{},{},{},{},{},{},{:.9}\n",
            point.n_qubits,
            point.statevector_elements,
            point.statevector_bytes,
            point.dense_operator_bytes,
            point.dense_peak_bytes,
            point.inplace_peak_bytes,
            point.dense_to_inplace_ratio(),
        ));
    }
    output
}
