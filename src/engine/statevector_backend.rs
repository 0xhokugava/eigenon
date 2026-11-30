use crate::circuit::backend::CircuitBackend;
use crate::circuit::ir::CircuitIr;
use crate::circuit::operation::{GateKind, Operation};
use crate::engine::constants::{
    gate_cnot, gate_cz, gate_h, gate_rx, gate_ry, gate_rz, gate_s, gate_t, gate_u, gate_x, gate_y,
    gate_z, identity,
};
use crate::engine::measurement::measure_qubit_inplace;
use crate::engine::ops::{
    apply_controlled_single_qubit_gate_inplace, apply_gate_inplace, apply_k_qubit_gate_inplace,
};
use crate::engine::utils::q0_n;
use ndarray::{Array2, ArrayD};
use num_complex::Complex64;
use std::convert::Infallible;

/// Matrix-free statevector implementation of [`CircuitBackend`].
///
/// Every execution starts from `|0...0>`. Measurement operations use the
/// existing Born-rule sampler and therefore remain stochastic.
#[derive(Clone, Copy, Debug, Default)]
pub struct StateVectorBackend;

fn matrix_for_gate(gate: GateKind) -> Array2<Complex64> {
    match gate {
        GateKind::X => gate_x(),
        GateKind::Y => gate_y(),
        GateKind::Z => gate_z(),
        GateKind::H => gate_h(),
        GateKind::S => gate_s(),
        GateKind::T => gate_t(),
        GateKind::I => identity(),
        GateKind::Rx(theta) => gate_rx(theta),
        GateKind::Ry(theta) => gate_ry(theta),
        GateKind::Rz(theta) => gate_rz(theta),
        GateKind::U { theta, phi, lambda } => gate_u(theta, phi, lambda),
    }
}

impl CircuitBackend for StateVectorBackend {
    type Output = ArrayD<Complex64>;
    type Error = Infallible;

    fn execute(&mut self, circuit: &CircuitIr) -> Result<Self::Output, Self::Error> {
        let mut state = q0_n(circuit.n_qubits());

        for operation in circuit.operations() {
            match operation {
                Operation::SingleQubit { gate, target } => {
                    let matrix = matrix_for_gate(*gate);
                    apply_gate_inplace(&mut state, &matrix, *target);
                }
                Operation::Cnot { control, target } => {
                    apply_k_qubit_gate_inplace(&mut state, &gate_cnot(), &[*control, *target]);
                }
                Operation::Cz { control, target } => {
                    apply_k_qubit_gate_inplace(&mut state, &gate_cz(), &[*control, *target]);
                }
                Operation::Mcx { controls, target } => {
                    apply_controlled_single_qubit_gate_inplace(
                        &mut state,
                        &gate_x(),
                        controls,
                        *target,
                    );
                }
                Operation::Mcz { controls, target } => {
                    apply_controlled_single_qubit_gate_inplace(
                        &mut state,
                        &gate_z(),
                        controls,
                        *target,
                    );
                }
                Operation::Measure { qubit, .. } => {
                    measure_qubit_inplace(&mut state, *qubit);
                }
            }
        }

        Ok(state)
    }
}
