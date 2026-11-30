use crate::engine::constants::{gate_x, gate_z};
use ndarray::{Array, Array2, ArrayD, Dimension, IntoDimension, IxDyn};
use num_complex::Complex64;
use rayon::prelude::*;

const PARALLEL_MIN_AMPLITUDES: usize = 1 << 15;
const PARALLEL_CHUNK_AMPLITUDES: usize = 1 << 12;

fn parallel_chunk_len(independent_span: usize, state_len: usize) -> usize {
    independent_span
        .max(PARALLEL_CHUNK_AMPLITUDES)
        .min(state_len)
}

fn should_parallel(state_len: usize, chunk_len: usize) -> bool {
    state_len >= PARALLEL_MIN_AMPLITUDES
        && state_len / chunk_len >= 2
        && rayon::current_num_threads() > 1
}

fn apply_single_qubit_gate_to_slice(
    state: &mut [Complex64],
    gate: &Array2<Complex64>,
    stride: usize,
) {
    let independent_span = stride * 2;
    for block in state.chunks_exact_mut(independent_span) {
        let (zeros, ones) = block.split_at_mut(stride);
        for (a, b) in zeros.iter_mut().zip(ones.iter_mut()) {
            let old_a = *a;
            let old_b = *b;
            *a = gate[[0, 0]] * old_a + gate[[0, 1]] * old_b;
            *b = gate[[1, 0]] * old_a + gate[[1, 1]] * old_b;
        }
    }
}

/// Computes the universal Kronecker product (tensor product) of two arrays.
/// Works for state vectors (1D), gates/matrices (2D), and higher-dimensional arrays.
/// The resulting array's shape is the element-wise product of the input shapes.
pub fn tensor_product<D1, D2>(
    v1: &Array<Complex64, D1>,
    v2: &Array<Complex64, D2>,
) -> ArrayD<Complex64>
where
    D1: Dimension,
    D2: Dimension,
{
    let shape_v1 = v1.shape();
    let shape_v2 = v2.shape();

    let new_shape: Vec<usize> = shape_v1
        .iter()
        .zip(shape_v2.iter())
        .map(|(a, b)| a * b)
        .collect();

    let mut res = ArrayD::zeros(IxDyn(&new_shape));

    for (idx_v1, &val_v1) in v1.indexed_iter() {
        for (idx_v2, &val_v2) in v2.indexed_iter() {
            let dyn_idx_v1 = idx_v1.clone().into_dimension();
            let dyn_idx_v2 = idx_v2.clone().into_dimension();
            let mut new_idx = Vec::new();
            for i in 0..shape_v1.len() {
                new_idx.push(dyn_idx_v1[i] * shape_v2[i] + dyn_idx_v2[i]);
            }
            res[IxDyn(&new_idx)] = val_v1 * val_v2;
        }
    }

    res
}

/// Applies a single-qubit gate to a multi-qubit state vector in-place.
///
/// This is a high-performance, matrix-free implementation that manipulates
/// the state vector directly. It avoids the exponential memory overhead of
/// constructing a global operator matrix via Kronecker product.
///
/// The algorithm identifies and updates pairs of amplitudes (i0, i1)
/// that correspond to the target qubit's 0 and 1 states.
///
/// Qubit indexing is little-endian with respect to state-vector indices:
/// qubit 0 is the least significant bit. For example, in a 3-qubit system,
/// applying X to qubit 0 maps |000> to |001> (index 1), while applying X
/// to qubit 2 maps |000> to |100> (index 4).
///
/// Large contiguous statevectors are divided into aligned, independent
/// chunks and updated in parallel. Smaller inputs use the same arithmetic on
/// the calling thread to avoid parallel scheduling overhead.
pub fn apply_gate_inplace(state: &mut ArrayD<Complex64>, gate: &Array2<Complex64>, target: usize) {
    assert_eq!(state.ndim(), 1);
    assert_eq!(gate.shape(), &[2, 2]);
    assert!(!state.is_empty());
    assert!(state.len().is_power_of_two());

    let n_qubits = state.len().ilog2() as usize;
    assert!(target < n_qubits, "Target qubit {target} is out of range");

    let stride = 1 << target;
    let size = state.len();
    let independent_span = stride * 2;

    if let Some(state) = state.as_slice_mut() {
        let chunk_len = parallel_chunk_len(independent_span, size);
        if should_parallel(size, chunk_len) {
            state
                .par_chunks_mut(chunk_len)
                .for_each(|chunk| apply_single_qubit_gate_to_slice(chunk, gate, stride));
        } else {
            apply_single_qubit_gate_to_slice(state, gate, stride);
        }
        return;
    }

    for i in (0..size).step_by(stride * 2) {
        for j in 0..stride {
            let i0 = i + j;
            let i1 = i0 + stride;

            let a = state[i0];
            let b = state[i1];

            state[i0] = gate[[0, 0]] * a + gate[[0, 1]] * b;
            state[i1] = gate[[1, 0]] * a + gate[[1, 1]] * b;
        }
    }
}

/// Applies a CNOT (controlled-X) gate to a multi-qubit state vector in-place.
///
/// This function is a single-control wrapper around
/// `apply_mcx_inplace`.
///
/// The Pauli-X gate is applied to `target` only when `control` is in state `1`.
/// Execution is matrix-free and does not construct a full-system operator.
pub fn apply_cnot_inplace(state: &mut ArrayD<Complex64>, control: usize, target: usize) {
    apply_mcx_inplace(state, &[control], target);
}

/// Applies a multi-controlled X gate to a multi-qubit state vector in-place.
///
/// The Pauli-X gate is applied to `target` only when all qubits in `controls`
/// are in state `1`.
///
/// This is a convenience wrapper around
/// `apply_controlled_single_qubit_gate_inplace`.
pub fn apply_mcx_inplace(state: &mut ArrayD<Complex64>, controls: &[usize], target: usize) {
    let gate = gate_x();
    apply_controlled_single_qubit_gate_inplace(state, &gate, controls, target);
}

/// Applies a multi-controlled Z gate to a multi-qubit state vector in-place.
///
/// The Pauli-Z gate is applied to `target` only when all qubits in `controls`
/// are in state `1`.
///
/// This is a convenience wrapper around
/// `apply_controlled_single_qubit_gate_inplace`.
pub fn apply_mcz_inplace(state: &mut ArrayD<Complex64>, controls: &[usize], target: usize) {
    let gate = gate_z();
    apply_controlled_single_qubit_gate_inplace(state, &gate, controls, target);
}

/// Applies an arbitrary k-qubit gate to a multi-qubit state vector in-place.
///
/// The gate must have the shape 2^k × 2^k, where k = targets.len().
/// The state is expected to be a flattened 1D state vector of length 2^n.
///
/// This is the generic version of the in-place gate application:
/// - k = 1 covers single-qubit gates
/// - k = 2 covers two-qubit gates such as CNOT
///
/// Target order defines local gate-bit order: the first target is the most
/// significant local bit, while global qubit indices remain little-endian.
/// Large contiguous statevectors are split at a power-of-two boundary above
/// the highest target bit, so every chunk owns complete amplitude blocks and
/// can be processed without synchronization.
///
/// # Panics
///
/// Panics when the state is not a non-empty, power-of-two 1D vector, when the
/// gate shape does not match the target count, or when a target is duplicated
/// or outside the statevector's qubit range.
pub fn apply_k_qubit_gate_inplace(
    state: &mut ArrayD<Complex64>,
    gate: &Array2<Complex64>,
    targets: &[usize],
) {
    assert_eq!(state.ndim(), 1);
    assert!(!state.is_empty());
    assert!(state.len().is_power_of_two());

    let k = targets.len();
    assert!(k < usize::BITS as usize, "Too many target qubits: {k}");
    let dim = 1usize << k;

    assert_eq!(gate.shape(), &[dim, dim]);

    let size = state.len();
    let n_qubits = size.ilog2() as usize;

    let mut target_mask = 0usize;
    for &t in targets {
        assert!(t < n_qubits, "Target qubit {t} is out of range");
        let target_bit = 1usize << t;
        assert_eq!(target_mask & target_bit, 0, "Duplicate target qubit: {t}");
        target_mask |= target_bit;
    }

    let independent_span = targets
        .iter()
        .copied()
        .max()
        .map_or(1, |target| 1usize << (target + 1));

    if let Some(state) = state.as_slice_mut() {
        let chunk_len = parallel_chunk_len(independent_span, size);
        if should_parallel(size, chunk_len) {
            state.par_chunks_mut(chunk_len).for_each_init(
                || GateScratch::new(dim),
                |scratch, chunk| {
                    apply_k_qubit_gate_to_slice(chunk, gate, targets, target_mask, scratch);
                },
            );
        } else {
            let mut scratch = GateScratch::new(dim);
            apply_k_qubit_gate_to_slice(state, gate, targets, target_mask, &mut scratch);
        }
        return;
    }

    apply_k_qubit_gate_to_array(state, gate, targets, target_mask, dim);
}

struct GateScratch {
    indices: Vec<usize>,
    block: Vec<Complex64>,
    result: Vec<Complex64>,
}

impl GateScratch {
    fn new(dim: usize) -> Self {
        Self {
            indices: vec![0usize; dim],
            block: vec![Complex64::new(0.0, 0.0); dim],
            result: vec![Complex64::new(0.0, 0.0); dim],
        }
    }
}

fn apply_k_qubit_gate_to_slice(
    state: &mut [Complex64],
    gate: &Array2<Complex64>,
    targets: &[usize],
    target_mask: usize,
    scratch: &mut GateScratch,
) {
    let dim = scratch.indices.len();
    let k = targets.len();
    let mut base = 0usize;

    loop {
        for j in 0..dim {
            let mut index = base;
            for (bit_position, &target) in targets.iter().enumerate() {
                if (j >> (k - 1 - bit_position)) & 1 == 1 {
                    index |= 1usize << target;
                }
            }
            scratch.indices[j] = index;
            scratch.block[j] = state[index];
        }

        for row in 0..dim {
            let mut accumulator = Complex64::new(0.0, 0.0);
            for column in 0..dim {
                accumulator += gate[[row, column]] * scratch.block[column];
            }
            scratch.result[row] = accumulator;
        }

        for j in 0..dim {
            state[scratch.indices[j]] = scratch.result[j];
        }

        let Some(next) = (base | target_mask).checked_add(1) else {
            break;
        };
        base = next & !target_mask;
        if base >= state.len() {
            break;
        }
    }
}

fn apply_k_qubit_gate_to_array(
    state: &mut ArrayD<Complex64>,
    gate: &Array2<Complex64>,
    targets: &[usize],
    target_mask: usize,
    dim: usize,
) {
    let mut scratch = GateScratch::new(dim);
    let k = targets.len();
    let mut base = 0usize;

    loop {
        for j in 0..dim {
            let mut index = base;
            for (bit_position, &target) in targets.iter().enumerate() {
                if (j >> (k - 1 - bit_position)) & 1 == 1 {
                    index |= 1usize << target;
                }
            }
            scratch.indices[j] = index;
            scratch.block[j] = state[index];
        }

        for row in 0..dim {
            let mut accumulator = Complex64::new(0.0, 0.0);
            for column in 0..dim {
                accumulator += gate[[row, column]] * scratch.block[column];
            }
            scratch.result[row] = accumulator;
        }

        for j in 0..dim {
            state[scratch.indices[j]] = scratch.result[j];
        }

        let Some(next) = (base | target_mask).checked_add(1) else {
            break;
        };
        base = next & !target_mask;
        if base >= state.len() {
            break;
        }
    }
}

/// Applies a single-qubit gate conditionally to a target qubit in-place.
///
/// The `2 × 2` gate is applied to `target` only for basis-state components
/// in which every qubit listed in `controls` is set to `1`.
///
/// The implementation updates matching amplitude pairs directly and does not
/// construct a full controlled-gate matrix. Contiguous statevectors are split
/// above the highest involved qubit, which makes their chunks independent and
/// safe to update in parallel without locks.
pub fn apply_controlled_single_qubit_gate_inplace(
    state: &mut ArrayD<Complex64>,
    gate: &Array2<Complex64>,
    controls: &[usize],
    target: usize,
) {
    assert_eq!(state.ndim(), 1);
    assert_eq!(gate.shape(), &[2, 2]);
    assert!(!state.is_empty());
    assert!(state.len().is_power_of_two());

    let n_qubits = state.len().ilog2() as usize;
    assert!(target < n_qubits);
    assert!(!controls.is_empty());
    assert!(!controls.contains(&target));

    let mut control_mask = 0usize;
    for &control in controls {
        assert!(control < n_qubits);
        let control_bit = 1usize << control;
        assert_eq!(
            control_mask & control_bit,
            0,
            "Duplicate control qubit: {control}"
        );

        control_mask |= control_bit;
    }
    let target_mask = 1usize << target;

    let highest_involved = controls
        .iter()
        .copied()
        .chain(std::iter::once(target))
        .max()
        .expect("target is always present");
    let independent_span = 1usize << (highest_involved + 1);
    let size = state.len();

    if let Some(state) = state.as_slice_mut() {
        let chunk_len = parallel_chunk_len(independent_span, size);
        if should_parallel(size, chunk_len) {
            state.par_chunks_mut(chunk_len).for_each(|chunk| {
                apply_controlled_single_qubit_gate_to_slice(chunk, gate, control_mask, target_mask);
            });
        } else {
            apply_controlled_single_qubit_gate_to_slice(state, gate, control_mask, target_mask);
        }
        return;
    }

    for i0 in 0..state.len() {
        if i0 & target_mask != 0 {
            continue;
        }
        if i0 & control_mask != control_mask {
            continue;
        }

        let i1 = i0 | target_mask;

        let a = state[i0];
        let b = state[i1];

        state[i0] = gate[[0, 0]] * a + gate[[0, 1]] * b;
        state[i1] = gate[[1, 0]] * a + gate[[1, 1]] * b;
    }
}

fn apply_controlled_single_qubit_gate_to_slice(
    state: &mut [Complex64],
    gate: &Array2<Complex64>,
    control_mask: usize,
    target_mask: usize,
) {
    for i0 in 0..state.len() {
        if i0 & target_mask != 0 || i0 & control_mask != control_mask {
            continue;
        }

        let i1 = i0 | target_mask;
        let a = state[i0];
        let b = state[i1];
        state[i0] = gate[[0, 0]] * a + gate[[0, 1]] * b;
        state[i1] = gate[[1, 0]] * a + gate[[1, 1]] * b;
    }
}
