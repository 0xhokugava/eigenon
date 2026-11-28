use eigenon::circuit::backend::CircuitBackend;
use eigenon::circuit::core::Circuit;
use eigenon::circuit::ir::CircuitIr;
use eigenon::circuit::operation::{GateKind, Operation};
use eigenon::engine::statevector_backend::StateVectorBackend;
use eigenon::engine::utils::assert_states_close;
use eigenon::export::openqasm::{
    export_openqasm2, export_openqasm2_ir, export_openqasm3, export_openqasm3_ir,
};

#[derive(Default)]
struct RecordingBackend {
    executions: usize,
}

impl CircuitBackend for RecordingBackend {
    type Output = (usize, usize, Vec<Operation>);
    type Error = std::convert::Infallible;

    fn execute(&mut self, circuit: &CircuitIr) -> Result<Self::Output, Self::Error> {
        self.executions += 1;
        Ok((
            circuit.n_qubits(),
            circuit.n_classical_bits(),
            circuit.operations().to_vec(),
        ))
    }
}

#[test]
fn custom_backend_receives_backend_independent_ir() {
    let mut circuit = Circuit::with_classical_bits(3, 2);
    circuit.h(0).cnot(0, 2).measure(2, 1);
    let mut backend = RecordingBackend::default();

    let (n_qubits, n_classical_bits, operations) = circuit.run_with(&mut backend).unwrap();

    assert_eq!(backend.executions, 1);
    assert_eq!(n_qubits, 3);
    assert_eq!(n_classical_bits, 2);
    assert_eq!(
        operations,
        vec![
            Operation::SingleQubit {
                gate: GateKind::H,
                target: 0,
            },
            Operation::Cnot {
                control: 0,
                target: 2,
            },
            Operation::Measure {
                qubit: 2,
                classical_bit: 1,
            },
        ]
    );
}

#[derive(Debug, Eq, PartialEq)]
struct BackendError;

struct RejectingBackend;

impl CircuitBackend for RejectingBackend {
    type Output = ();
    type Error = BackendError;

    fn execute(&mut self, _circuit: &CircuitIr) -> Result<Self::Output, Self::Error> {
        Err(BackendError)
    }
}

#[test]
fn run_with_preserves_backend_errors() {
    let circuit = Circuit::new(1);

    assert_eq!(circuit.run_with(&mut RejectingBackend), Err(BackendError));
}

#[test]
fn default_run_is_statevector_backend_compatibility_wrapper() {
    let mut circuit = Circuit::new(4);
    circuit
        .h(0)
        .rx(0.37, 2)
        .cnot(0, 3)
        .cz(2, 1)
        .mcx(&[0, 1], 2)
        .mcz(&[1, 2], 3);

    let expected = circuit.run();
    let actual = circuit.run_with(&mut StateVectorBackend).unwrap();

    assert_states_close(&actual, &expected);
}

#[test]
fn openqasm_exporters_consume_the_same_ir_as_legacy_wrappers() {
    let mut circuit = Circuit::with_classical_bits(2, 2);
    circuit.h(0).cnot(0, 1).measure_all();

    assert_eq!(
        export_openqasm2_ir(circuit.ir()).unwrap(),
        export_openqasm2(&circuit).unwrap()
    );
    assert_eq!(
        export_openqasm3_ir(circuit.ir()).unwrap(),
        export_openqasm3(&circuit).unwrap()
    );
}

#[test]
fn ir_clone_is_a_stable_snapshot_of_circuit_metadata_and_operations() {
    let mut circuit = Circuit::new(2);
    circuit.h(0);
    let snapshot = circuit.ir().clone();

    circuit.cnot(0, 1);

    assert_eq!(snapshot.n_qubits(), 2);
    assert_eq!(snapshot.n_classical_bits(), 0);
    assert_eq!(snapshot.operations().len(), 1);
    assert_eq!(circuit.operations().len(), 2);
}
