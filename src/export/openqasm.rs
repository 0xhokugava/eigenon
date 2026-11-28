//! OpenQASM 2.0 and OpenQASM 3.0 circuit export.
//!
//! Export preserves Eigenon's qubit indices. Qubit `0` remains the least
//! significant bit when the generated circuit is interpreted by compatible
//! tooling such as Qiskit.
//!
//! # Supported operations
//!
//! Both exporters support the built-in `I`, `X`, `Y`, `Z`, `H`, `S` and `T`
//! gates, the parameterized `Rx`, `Ry`, `Rz` and universal `U` single-qubit
//! gates, plus CNOT, CZ and measurement operations. Angles are emitted in
//! radians. A classical register is emitted only when the circuit declares
//! classical bits.
//!
//! OpenQASM 2.0 exports one- and two-control MCX/MCZ operations using `cx`,
//! `cz`, `ccx` and an H/CCX/H decomposition. Operations with more than two
//! controls return [`OpenQasmExportError::UnsupportedOperation`] because they
//! require an explicit ancilla and decomposition policy. OpenQASM 3.0 exports
//! any supported control count with the standard `ctrl(n) @` modifier.
//! The circuit model does not currently represent custom gates.

use crate::circuit::core::Circuit;
use crate::circuit::ir::CircuitIr;
use crate::circuit::operation::Operation;
use crate::export::openqasm_helper::{OpenQasmVersion, write_operations};
use std::fmt;

/// Error returned when a circuit cannot be represented by an exporter.
#[derive(Debug, Clone, PartialEq)]
pub enum OpenQasmExportError {
    /// The circuit contains an operation unsupported by the selected format.
    UnsupportedOperation(Operation),
}

impl fmt::Display for OpenQasmExportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OpenQasmExportError::UnsupportedOperation(operation) => {
                write!(f, "Unsupported OpenQASM operation: {:?}", operation)
            }
        }
    }
}

impl std::error::Error for OpenQasmExportError {}

/// Exports a circuit as OpenQASM 2.0 source text.
///
/// The output includes `qelib1.inc`, a quantum register and a classical
/// register when the circuit uses classical bits.
///
/// # Example
///
/// ```
/// use eigenon::circuit::core::Circuit;
/// use eigenon::export::openqasm::export_openqasm2;
///
/// let mut circuit = Circuit::new(2);
/// circuit.h(0).cnot(0, 1);
///
/// let qasm = export_openqasm2(&circuit)?;
/// assert!(qasm.contains("h q[0];"));
/// assert!(qasm.contains("cx q[0], q[1];"));
///
/// # Ok::<(), eigenon::export::openqasm::OpenQasmExportError>(())
/// ```
///
/// # Errors
///
/// Returns [`OpenQasmExportError::UnsupportedOperation`] when the circuit
/// contains an MCX or MCZ operation with more than two controls.
pub fn export_openqasm2(circuit: &Circuit) -> Result<String, OpenQasmExportError> {
    export_openqasm2_ir(circuit.ir())
}

/// Exports a backend-independent circuit IR as OpenQASM 2.0 source text.
pub fn export_openqasm2_ir(circuit: &CircuitIr) -> Result<String, OpenQasmExportError> {
    let mut output = String::new();

    output.push_str("OPENQASM 2.0;\n");
    output.push_str("include \"qelib1.inc\";\n\n");
    output.push_str(&format!("qreg q[{}];\n", circuit.n_qubits()));

    if circuit.n_classical_bits() > 0 {
        output.push_str(&format!("creg c[{}];\n", circuit.n_classical_bits()));
    }

    output.push('\n');

    write_operations(circuit, &mut output, OpenQasmVersion::V2)?;

    Ok(output)
}

/// Exports a circuit as OpenQASM 3.0 source text.
///
/// The output includes `stdgates.inc`, a qubit register and a classical bit
/// register when the circuit uses classical bits.
///
pub fn export_openqasm3(circuit: &Circuit) -> Result<String, OpenQasmExportError> {
    export_openqasm3_ir(circuit.ir())
}

/// Exports a backend-independent circuit IR as OpenQASM 3.0 source text.
pub fn export_openqasm3_ir(circuit: &CircuitIr) -> Result<String, OpenQasmExportError> {
    let mut output = String::new();

    output.push_str("OPENQASM 3.0;\n");
    output.push_str("include \"stdgates.inc\";\n\n");
    output.push_str(&format!("qubit[{}] q;\n", circuit.n_qubits()));

    if circuit.n_classical_bits() > 0 {
        output.push_str(&format!("bit[{}] c;\n", circuit.n_classical_bits()));
    }

    output.push('\n');

    write_operations(circuit, &mut output, OpenQasmVersion::V3)?;

    Ok(output)
}
