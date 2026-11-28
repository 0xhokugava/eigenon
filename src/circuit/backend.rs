use crate::circuit::ir::CircuitIr;

/// A consumer that executes a backend-independent [`CircuitIr`].
///
/// Backends own their configuration and execution-specific state. The circuit
/// builder does not need to know whether a backend uses a statevector, GPU,
/// tensor network, remote service, or a test recorder.
pub trait CircuitBackend {
    /// Successful value produced after execution.
    type Output;
    /// Backend-specific execution error.
    type Error;

    /// Executes `circuit` without mutating its intermediate representation.
    fn execute(&mut self, circuit: &CircuitIr) -> Result<Self::Output, Self::Error>;
}
