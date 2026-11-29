use super::gate_spec::GateSpec;
use clap::{ArgAction, Parser, Subcommand, ValueEnum};
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    version,
    about,
    long_about = None,
    disable_version_flag = true
)]
pub struct Cli {
    /// Select terminal-oriented text or the versioned JSON protocol
    #[arg(long, value_enum, global = true, default_value_t = OutputFormat::Human)]
    pub format: OutputFormat,

    /// Print Eigenon version information
    #[arg(short = 'V', long, action = ArgAction::SetTrue)]
    pub version: bool,

    #[command(subcommand)]
    pub command: Option<Commands>,
}

#[derive(Debug, Clone, Copy, Default, Eq, PartialEq, ValueEnum)]
pub enum OutputFormat {
    #[default]
    Human,
    Json,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum OpenQasmVersion {
    #[value(name = "2")]
    V2,

    #[value(name = "3")]
    V3,
}

#[derive(Subcommand)]
pub enum DemoCommand {
    All,
    SingleQubit,
    TensorProduct,
    Cnot,
    Entanglement,
    Deutsch,
    DeutschJozsa,
    Grover,
}

#[derive(Subcommand)]
pub enum VerifyCommand {
    All,
    Inplace,
    CnotInplace,
}

#[derive(Subcommand)]
pub enum Commands {
    /// Report supported commands, formats and OpenQASM features
    Capabilities,
    /// Run an existing demo
    Demo {
        #[command(subcommand)]
        command: DemoCommand,
    },
    /// Run verifications
    Verify {
        #[command(subcommand)]
        command: VerifyCommand,
    },
    /// Build and execute a quantum circuit
    Run {
        #[arg(short, long)]
        qubits: usize,
        #[arg(long = "gate", value_name = "GATE")]
        gates: Vec<GateSpec>,
    },
    /// Export a quantum circuit to OpenQASM
    #[command(name = "export-openqasm")]
    ExportOpenqasm {
        #[arg(short, long)]
        qubits: usize,

        #[arg(long = "gate", value_name = "GATE")]
        gates: Vec<GateSpec>,

        #[arg(long = "qasm-version", value_enum, default_value_t = OpenQasmVersion::V2)]
        qasm_version: OpenQasmVersion,
    },
    /// Import and execute an OpenQASM 2.0 or supported OpenQASM 3 circuit
    #[command(name = "import-openqasm")]
    ImportOpenqasm {
        /// OpenQASM source file
        #[arg(short, long, value_name = "FILE")]
        file: Option<PathBuf>,

        /// Read OpenQASM source from standard input
        #[arg(long, conflicts_with = "file")]
        stdin: bool,
    },
}
