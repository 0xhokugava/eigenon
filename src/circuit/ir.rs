use crate::circuit::operation::Operation;

/// Backend-independent intermediate representation of a numeric circuit.
///
/// Operations retain semantic gate identity and insertion order. Qubit `0` is
/// the least-significant statevector bit, and controlled operations store
/// controls before their target. The representation contains no execution
/// matrices or statevector storage, so the same value can be consumed by
/// simulators, exporters, analyzers, and future optimization passes.
#[derive(Clone, Debug, PartialEq)]
pub struct CircuitIr {
    n_qubits: usize,
    n_classical_bits: usize,
    operations: Vec<Operation>,
}

impl CircuitIr {
    pub(crate) fn new(n_qubits: usize, n_classical_bits: usize) -> Self {
        Self {
            n_qubits,
            n_classical_bits,
            operations: Vec::new(),
        }
    }

    /// Returns the number of qubits declared by the circuit.
    pub fn n_qubits(&self) -> usize {
        self.n_qubits
    }

    /// Returns the number of classical bits declared by the circuit.
    pub fn n_classical_bits(&self) -> usize {
        self.n_classical_bits
    }

    /// Returns semantic operations in execution order.
    pub fn operations(&self) -> &[Operation] {
        &self.operations
    }

    pub(crate) fn push(&mut self, operation: Operation) {
        self.operations.push(operation);
    }
}
