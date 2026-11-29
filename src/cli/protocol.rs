//! Versioned JSON protocol shared by the CLI and editor integrations.

use crate::engine::utils::to_dirac;
use crate::import::openqasm::{MAX_OPENQASM_OPERATIONS, MAX_OPENQASM_TOKENS};
use ndarray::ArrayD;
use num_complex::Complex64;
use serde::Serialize;

/// Current machine-readable protocol version.
pub const PROTOCOL_VERSION: u32 = 1;

/// Maximum statevector width executed by CLI commands. The library API remains
/// available to callers that deliberately manage larger allocations.
pub const MAX_EXECUTION_QUBITS: usize = 16;

/// Maximum estimated statevector work (`operation_count * 2^qubits`) accepted
/// by CLI execution commands.
pub const MAX_EXECUTION_WORK_UNITS: usize = 16 * 1024 * 1024;

/// Maximum OpenQASM source size accepted from a file or standard input.
pub const MAX_OPENQASM_INPUT_BYTES: usize = 8 * 1024 * 1024;

/// Stable CLI process exit codes.
pub mod exit_code {
    /// Command completed successfully.
    pub const SUCCESS: u8 = 0;
    /// Command-line syntax or required arguments were invalid.
    pub const USAGE: u8 = 2;
    /// A requested input could not be read.
    pub const INPUT_IO: u8 = 3;
    /// Source text could not be parsed.
    pub const PARSE: u8 = 4;
    /// Parsed input or requested behavior is unsupported or invalid.
    pub const VALIDATION: u8 = 5;
    /// Execution or protocol serialization failed unexpectedly.
    pub const EXECUTION: u8 = 6;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ResponseStatus {
    Success,
    Error,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticSeverity {
    Error,
    Warning,
}

/// Stable diagnostic identifiers. New codes may be added in protocol version
/// 1, but existing meanings do not change.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticCode {
    InvalidArguments,
    InvalidQubitCount,
    InvalidGate,
    InputIo,
    InputTooLarge,
    InvalidInputEncoding,
    QubitLimitExceeded,
    ExecutionBudgetExceeded,
    OpenqasmSyntax,
    UnsupportedOpenqasmVersion,
    UnsupportedOpenqasmFeature,
    UnsupportedOpenqasmInclude,
    UnknownOpenqasmGate,
    OpenqasmSemantic,
    MissingQuantumRegister,
    UnsupportedExportOperation,
    UnsupportedJsonCommand,
    ExecutionFailed,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct SourcePosition {
    pub line: usize,
    pub column: usize,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct DiagnosticSource {
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start: Option<SourcePosition>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end: Option<SourcePosition>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Diagnostic {
    pub severity: DiagnosticSeverity,
    pub code: DiagnosticCode,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<DiagnosticSource>,
}

impl Diagnostic {
    pub(crate) fn error(code: DiagnosticCode, message: impl Into<String>) -> Self {
        Self {
            severity: DiagnosticSeverity::Error,
            code,
            message: message.into(),
            source: None,
        }
    }

    pub(crate) fn with_source(mut self, source: DiagnosticSource) -> Self {
        self.source = Some(source);
        self
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ProtocolResponse {
    pub protocol_version: u32,
    pub eigenon_version: &'static str,
    pub status: ResponseStatus,
    pub command: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<ProtocolResult>,
    pub diagnostics: Vec<Diagnostic>,
}

impl ProtocolResponse {
    pub(crate) fn success(command: impl Into<String>, result: ProtocolResult) -> Self {
        Self {
            protocol_version: PROTOCOL_VERSION,
            eigenon_version: env!("CARGO_PKG_VERSION"),
            status: ResponseStatus::Success,
            command: command.into(),
            result: Some(result),
            diagnostics: Vec::new(),
        }
    }

    pub(crate) fn error(command: impl Into<String>, diagnostic: Diagnostic) -> Self {
        Self {
            protocol_version: PROTOCOL_VERSION,
            eigenon_version: env!("CARGO_PKG_VERSION"),
            status: ResponseStatus::Error,
            command: command.into(),
            result: None,
            diagnostics: vec![diagnostic],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ProtocolResult {
    Help {
        text: String,
    },
    Version {
        version: &'static str,
    },
    Capabilities {
        capabilities: Capabilities,
    },
    Run {
        qubits: usize,
        gate_count: usize,
        state: StateResult,
    },
    ExportOpenqasm {
        openqasm_version: &'static str,
        source: String,
    },
    ImportOpenqasm {
        source_path: String,
        openqasm_version: &'static str,
        qubits: usize,
        classical_bits: usize,
        operation_count: usize,
        state: StateResult,
    },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Capabilities {
    pub commands: Vec<&'static str>,
    pub output_formats: Vec<&'static str>,
    pub openqasm_import: Vec<&'static str>,
    pub openqasm_export: Vec<&'static str>,
    pub gates: Vec<&'static str>,
    pub stdin_commands: Vec<&'static str>,
    pub qubit_ordering: &'static str,
    pub max_execution_qubits: usize,
    pub max_execution_work_units: usize,
    pub max_openqasm_input_bytes: usize,
    pub max_openqasm_operations: usize,
    pub max_openqasm_tokens: usize,
}

pub(crate) fn capabilities() -> Capabilities {
    Capabilities {
        commands: vec![
            "version",
            "capabilities",
            "run",
            "export-openqasm",
            "import-openqasm",
        ],
        output_formats: vec!["human", "json"],
        openqasm_import: vec!["2.0", "3.0"],
        openqasm_export: vec!["2.0", "3.0"],
        gates: vec![
            "i", "x", "y", "z", "h", "s", "t", "rx", "ry", "rz", "u", "u3", "cnot", "cz", "mcx",
            "mcz",
        ],
        stdin_commands: vec!["import-openqasm"],
        qubit_ordering: "little_endian_lsb0",
        max_execution_qubits: MAX_EXECUTION_QUBITS,
        max_execution_work_units: MAX_EXECUTION_WORK_UNITS,
        max_openqasm_input_bytes: MAX_OPENQASM_INPUT_BYTES,
        max_openqasm_operations: MAX_OPENQASM_OPERATIONS,
        max_openqasm_tokens: MAX_OPENQASM_TOKENS,
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StateResult {
    pub dirac: String,
    pub amplitudes: Vec<AmplitudeResult>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AmplitudeResult {
    pub index: usize,
    pub basis: String,
    pub real: f64,
    pub imaginary: f64,
    pub probability: f64,
}

pub(crate) fn state_result(state: &ArrayD<Complex64>) -> StateResult {
    let width = state.len().ilog2() as usize;
    let amplitudes = state
        .iter()
        .enumerate()
        .map(|(index, amplitude)| AmplitudeResult {
            index,
            basis: format!("{index:0width$b}"),
            real: amplitude.re,
            imaginary: amplitude.im,
            probability: amplitude.norm_sqr(),
        })
        .collect();

    StateResult {
        dirac: to_dirac(state),
        amplitudes,
    }
}
