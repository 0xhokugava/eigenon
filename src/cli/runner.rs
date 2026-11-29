use crate::algorithms;
use crate::circuit::core::Circuit;
use crate::cli::commands::{
    Cli, Commands, DemoCommand, OpenQasmVersion, OutputFormat, VerifyCommand,
};
use crate::cli::gate_spec::GateSpec;
use crate::cli::protocol::{
    Diagnostic, DiagnosticCode, DiagnosticSource, MAX_EXECUTION_QUBITS, MAX_EXECUTION_WORK_UNITS,
    MAX_OPENQASM_INPUT_BYTES, ProtocolResponse, ProtocolResult, SourcePosition, capabilities,
    exit_code, state_result,
};
use crate::engine::utils::to_dirac;
use crate::experiments;
use crate::export::openqasm::{OpenQasmExportError, export_openqasm2, export_openqasm3};
use crate::import::openqasm::{
    OpenQasmImportError, OpenQasmResource, import_openqasm_for_execution,
};
use clap::error::ErrorKind;
use clap::{CommandFactory, Parser};
use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

struct CliFailure {
    exit_code: u8,
    diagnostic: Diagnostic,
}

impl CliFailure {
    fn new(exit_code: u8, code: DiagnosticCode, message: impl Into<String>) -> Self {
        Self {
            exit_code,
            diagnostic: Diagnostic::error(code, message),
        }
    }

    fn with_source(mut self, source: DiagnosticSource) -> Self {
        self.diagnostic = self.diagnostic.with_source(source);
        self
    }
}

/// Executes the CLI against explicit streams and returns a stable process exit
/// code. JSON mode writes exactly one protocol document to `output` and keeps
/// expected command diagnostics out of `error`.
pub fn run_cli<I, T, R, W, E>(arguments: I, input: &mut R, output: &mut W, error: &mut E) -> u8
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
    R: Read,
    W: Write,
    E: Write,
{
    let arguments: Vec<OsString> = arguments.into_iter().map(Into::into).collect();
    let json_requested = requests_json(&arguments);

    let cli = match Cli::try_parse_from(arguments) {
        Ok(cli) => cli,
        Err(parse_error) => {
            if parse_error.kind() == ErrorKind::DisplayHelp {
                if json_requested {
                    return write_json(
                        output,
                        error,
                        &ProtocolResponse::success(
                            "help",
                            ProtocolResult::Help {
                                text: parse_error.to_string(),
                            },
                        ),
                    );
                }
                let _ = write!(output, "{parse_error}");
                return exit_code::SUCCESS;
            }

            if !json_requested {
                let _ = write!(error, "{parse_error}");
                return exit_code::USAGE;
            }

            let failure = CliFailure::new(
                exit_code::USAGE,
                DiagnosticCode::InvalidArguments,
                parse_error.to_string(),
            );
            return emit_failure(json_requested, "cli", failure, output, error);
        }
    };

    let format = cli.format;
    if cli.version {
        if cli.command.is_some() {
            return emit_failure(
                format == OutputFormat::Json,
                "version",
                CliFailure::new(
                    exit_code::USAGE,
                    DiagnosticCode::InvalidArguments,
                    "--version cannot be combined with a command",
                ),
                output,
                error,
            );
        }
        return match format {
            OutputFormat::Human => {
                let _ = writeln!(output, "eigenon {}", env!("CARGO_PKG_VERSION"));
                exit_code::SUCCESS
            }
            OutputFormat::Json => write_json(
                output,
                error,
                &ProtocolResponse::success(
                    "version",
                    ProtocolResult::Version {
                        version: env!("CARGO_PKG_VERSION"),
                    },
                ),
            ),
        };
    }

    let Some(command) = cli.command else {
        if format == OutputFormat::Human {
            let parse_error = Cli::command().error(
                ErrorKind::MissingSubcommand,
                "a command or --version is required",
            );
            let _ = write!(error, "{parse_error}");
            return exit_code::USAGE;
        }
        return emit_failure(
            format == OutputFormat::Json,
            "cli",
            CliFailure::new(
                exit_code::USAGE,
                DiagnosticCode::InvalidArguments,
                "a command or --version is required",
            ),
            output,
            error,
        );
    };

    match format {
        OutputFormat::Human => run_human(command, input, output, error),
        OutputFormat::Json => run_json(command, input, output, error),
    }
}

fn requests_json(arguments: &[OsString]) -> bool {
    arguments.windows(2).any(|pair| {
        pair[0] == OsStr::new("--format") && pair[1].eq_ignore_ascii_case(OsStr::new("json"))
    }) || arguments
        .iter()
        .any(|argument| argument.eq_ignore_ascii_case(OsStr::new("--format=json")))
}

fn run_json<R: Read, W: Write, E: Write>(
    command: Commands,
    input: &mut R,
    output: &mut W,
    error: &mut E,
) -> u8 {
    let command_name = command_name(&command);
    let result = match command {
        Commands::Capabilities => Ok(ProtocolResult::Capabilities {
            capabilities: capabilities(),
        }),
        Commands::Run { qubits, gates } => run_result(qubits, &gates),
        Commands::ExportOpenqasm {
            qubits,
            gates,
            qasm_version,
        } => export_result(qubits, &gates, qasm_version),
        Commands::ImportOpenqasm { file, stdin } => import_result(file, stdin, input),
        Commands::Demo { .. } | Commands::Verify { .. } => Err(CliFailure::new(
            exit_code::VALIDATION,
            DiagnosticCode::UnsupportedJsonCommand,
            format!(
                "`{command_name}` writes interactive demonstration output and does not support JSON mode"
            ),
        )),
    };

    match result {
        Ok(result) => write_json(
            output,
            error,
            &ProtocolResponse::success(command_name, result),
        ),
        Err(failure) => emit_failure(true, command_name, failure, output, error),
    }
}

fn run_human<R: Read, W: Write, E: Write>(
    command: Commands,
    input: &mut R,
    output: &mut W,
    error: &mut E,
) -> u8 {
    if !matches!(command, Commands::ExportOpenqasm { .. }) {
        let _ = writeln!(output, "\n🐈  Eigenon 🐈‍⬛\n");
    }

    let result: Result<(), CliFailure> = match command {
        Commands::Capabilities => {
            let capability = capabilities();
            let _ = writeln!(output, "Eigenon {}", env!("CARGO_PKG_VERSION"));
            let _ = writeln!(output, "Protocol version: 1");
            let _ = writeln!(output, "Commands: {}", capability.commands.join(", "));
            let _ = writeln!(
                output,
                "OpenQASM import: {}; export: {}",
                capability.openqasm_import.join(", "),
                capability.openqasm_export.join(", ")
            );
            Ok(())
        }
        Commands::Run { qubits, gates } => {
            match ensure_execution_size(qubits)
                .and_then(|()| build_circuit(qubits, &gates))
                .and_then(|circuit| {
                    ensure_execution_budget(qubits, circuit.operations().len())?;
                    Ok(circuit)
                }) {
                Ok(circuit) => {
                    let state = circuit.run();
                    let _ = writeln!(output, "Qubits: {qubits}, Gates: {gates:?}");
                    let _ = writeln!(output, "State: {}", to_dirac(&state));
                    Ok(())
                }
                Err(failure) => Err(failure),
            }
        }
        Commands::ExportOpenqasm {
            qubits,
            gates,
            qasm_version,
        } => match export_result(qubits, &gates, qasm_version) {
            Ok(ProtocolResult::ExportOpenqasm { source, .. }) => {
                let _ = writeln!(output, "{source}");
                Ok(())
            }
            Ok(_) => unreachable!(),
            Err(failure) => Err(failure),
        },
        Commands::ImportOpenqasm { file, stdin } => {
            let loaded = read_openqasm(file.as_deref(), stdin, input);
            match loaded.and_then(|(source, source_path)| {
                let imported = import_openqasm_for_execution(
                    &source,
                    MAX_EXECUTION_QUBITS,
                    MAX_EXECUTION_WORK_UNITS,
                )
                .map_err(|import_error| import_failure(import_error, &source_path))?;
                let circuit = imported.circuit;
                ensure_execution_size(circuit.n_qubits())?;
                ensure_execution_budget(circuit.n_qubits(), circuit.operations().len())?;
                let state = circuit.run();
                let _ = writeln!(
                    output,
                    "Imported OpenQASM {}: {source_path}",
                    imported.dialect.as_str()
                );
                let _ = writeln!(
                    output,
                    "Qubits: {}, Classical bits: {}, Operations: {}",
                    circuit.n_qubits(),
                    circuit.n_classical_bits(),
                    circuit.operations().len()
                );
                let _ = writeln!(output, "State: {}", to_dirac(&state));
                Ok(())
            }) {
                Ok(()) => Ok(()),
                Err(failure) => Err(failure),
            }
        }
        Commands::Demo { command } => {
            match command {
                DemoCommand::All => experiments::run_all_demos(),
                DemoCommand::SingleQubit => experiments::circuit_demos::single_qubit::run(),
                DemoCommand::TensorProduct => {
                    experiments::foundations::tensor_product_example::run()
                }
                DemoCommand::Cnot => experiments::circuit_demos::cnot_verification::run(),
                DemoCommand::Entanglement => experiments::circuit_demos::entanglement::run(),
                DemoCommand::Deutsch => algorithms::deutsch::run_deutsch_demo(),
                DemoCommand::DeutschJozsa => algorithms::deutsch_jozsa::run_deutsch_jozsa_demo(),
                DemoCommand::Grover => algorithms::grover_search::run_grover_demo(),
            }
            Ok(())
        }
        Commands::Verify { command } => {
            match command {
                VerifyCommand::All => experiments::run_all_verifications(),
                VerifyCommand::Inplace => {
                    experiments::engine_verification::inplace_verification::run()
                }
                VerifyCommand::CnotInplace => {
                    experiments::engine_verification::cnot_inplace_verification::run()
                }
            }
            Ok(())
        }
    };

    match result {
        Ok(()) => exit_code::SUCCESS,
        Err(failure) => emit_failure(false, "cli", failure, output, error),
    }
}

fn run_result(qubits: usize, gates: &[GateSpec]) -> Result<ProtocolResult, CliFailure> {
    ensure_execution_size(qubits)?;
    let circuit = build_circuit(qubits, gates)?;
    ensure_execution_budget(qubits, circuit.operations().len())?;
    let state = circuit.run();
    Ok(ProtocolResult::Run {
        qubits,
        gate_count: gates.len(),
        state: state_result(&state),
    })
}

fn build_circuit(qubits: usize, gates: &[GateSpec]) -> Result<Circuit, CliFailure> {
    if qubits == 0 {
        return Err(CliFailure::new(
            exit_code::VALIDATION,
            DiagnosticCode::InvalidQubitCount,
            "Circuit must contain at least one qubit",
        ));
    }
    for gate in gates {
        gate.validate(qubits).map_err(|message| {
            CliFailure::new(exit_code::VALIDATION, DiagnosticCode::InvalidGate, message)
        })?;
    }
    let mut circuit = Circuit::new(qubits);
    for gate in gates {
        gate.apply(&mut circuit);
    }
    Ok(circuit)
}

fn export_result(
    qubits: usize,
    gates: &[GateSpec],
    version: OpenQasmVersion,
) -> Result<ProtocolResult, CliFailure> {
    let circuit = build_circuit(qubits, gates)?;
    let (openqasm_version, result) = match version {
        OpenQasmVersion::V2 => ("2.0", export_openqasm2(&circuit)),
        OpenQasmVersion::V3 => ("3.0", export_openqasm3(&circuit)),
    };
    let source = result.map_err(export_failure)?;
    Ok(ProtocolResult::ExportOpenqasm {
        openqasm_version,
        source,
    })
}

fn export_failure(error: OpenQasmExportError) -> CliFailure {
    CliFailure::new(
        exit_code::VALIDATION,
        DiagnosticCode::UnsupportedExportOperation,
        error.to_string(),
    )
}

fn import_result<R: Read>(
    file: Option<PathBuf>,
    stdin: bool,
    input: &mut R,
) -> Result<ProtocolResult, CliFailure> {
    let (source, source_path) = read_openqasm(file.as_deref(), stdin, input)?;
    let imported =
        import_openqasm_for_execution(&source, MAX_EXECUTION_QUBITS, MAX_EXECUTION_WORK_UNITS)
            .map_err(|import_error| import_failure(import_error, &source_path))?;
    let circuit = imported.circuit;
    ensure_execution_size(circuit.n_qubits())
        .map_err(|failure| failure.with_source(path_source(&source_path)))?;
    ensure_execution_budget(circuit.n_qubits(), circuit.operations().len())
        .map_err(|failure| failure.with_source(path_source(&source_path)))?;
    let state = circuit.run();
    Ok(ProtocolResult::ImportOpenqasm {
        source_path,
        openqasm_version: imported.dialect.as_str(),
        qubits: circuit.n_qubits(),
        classical_bits: circuit.n_classical_bits(),
        operation_count: circuit.operations().len(),
        state: state_result(&state),
    })
}

fn read_openqasm<R: Read>(
    file: Option<&Path>,
    stdin: bool,
    input: &mut R,
) -> Result<(String, String), CliFailure> {
    match (file, stdin) {
        (Some(path), false) => {
            let source_path = path.display().to_string();
            let metadata = fs::metadata(path).map_err(|io_error| {
                CliFailure::new(
                    exit_code::INPUT_IO,
                    DiagnosticCode::InputIo,
                    format!(
                        "Failed to read OpenQASM file `{}`: {io_error}",
                        path.display()
                    ),
                )
                .with_source(path_source(&source_path))
            })?;
            if !metadata.is_file() {
                return Err(CliFailure::new(
                    exit_code::INPUT_IO,
                    DiagnosticCode::InputIo,
                    format!("OpenQASM input `{}` must be a regular file", path.display()),
                )
                .with_source(path_source(&source_path)));
            }
            let mut file = File::open(path).map_err(|io_error| {
                CliFailure::new(
                    exit_code::INPUT_IO,
                    DiagnosticCode::InputIo,
                    format!(
                        "Failed to read OpenQASM file `{}`: {io_error}",
                        path.display()
                    ),
                )
                .with_source(path_source(&source_path))
            })?;
            if !file
                .metadata()
                .map(|opened_metadata| opened_metadata.is_file())
                .unwrap_or(false)
            {
                return Err(CliFailure::new(
                    exit_code::INPUT_IO,
                    DiagnosticCode::InputIo,
                    format!(
                        "OpenQASM input `{}` must remain a regular file while it is read",
                        path.display()
                    ),
                )
                .with_source(path_source(&source_path)));
            }
            read_limited_source(&mut file, &source_path).map(|source| (source, source_path))
        }
        (None, true) => {
            read_limited_source(input, "<stdin>").map(|source| (source, "<stdin>".to_string()))
        }
        _ => Err(CliFailure::new(
            exit_code::USAGE,
            DiagnosticCode::InvalidArguments,
            "import-openqasm requires exactly one of --file <FILE> or --stdin",
        )),
    }
}

fn read_limited_source<R: Read>(reader: &mut R, source_path: &str) -> Result<String, CliFailure> {
    let mut bytes = Vec::new();
    reader
        .take((MAX_OPENQASM_INPUT_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|io_error| {
            CliFailure::new(
                exit_code::INPUT_IO,
                DiagnosticCode::InputIo,
                format!("Failed to read OpenQASM from `{source_path}`: {io_error}"),
            )
            .with_source(path_source(source_path))
        })?;

    if bytes.len() > MAX_OPENQASM_INPUT_BYTES {
        return Err(CliFailure::new(
            exit_code::VALIDATION,
            DiagnosticCode::InputTooLarge,
            format!("OpenQASM input exceeds the {MAX_OPENQASM_INPUT_BYTES}-byte limit"),
        )
        .with_source(path_source(source_path)));
    }

    String::from_utf8(bytes).map_err(|utf8_error| {
        CliFailure::new(
            exit_code::PARSE,
            DiagnosticCode::InvalidInputEncoding,
            format!("OpenQASM input is not valid UTF-8: {utf8_error}"),
        )
        .with_source(path_source(source_path))
    })
}

fn ensure_execution_size(qubits: usize) -> Result<(), CliFailure> {
    if qubits > MAX_EXECUTION_QUBITS {
        return Err(CliFailure::new(
            exit_code::VALIDATION,
            DiagnosticCode::QubitLimitExceeded,
            format!(
                "CLI statevector execution supports at most {MAX_EXECUTION_QUBITS} qubits; requested {qubits}"
            ),
        ));
    }
    Ok(())
}

fn ensure_execution_budget(qubits: usize, operation_count: usize) -> Result<(), CliFailure> {
    let work_units = 1usize
        .checked_shl(qubits as u32)
        .and_then(|state_size| operation_count.checked_mul(state_size))
        .ok_or_else(|| {
            CliFailure::new(
                exit_code::VALIDATION,
                DiagnosticCode::ExecutionBudgetExceeded,
                "CLI execution work estimate overflowed",
            )
        })?;

    if work_units > MAX_EXECUTION_WORK_UNITS {
        return Err(CliFailure::new(
            exit_code::VALIDATION,
            DiagnosticCode::ExecutionBudgetExceeded,
            format!(
                "CLI execution requires an estimated {work_units} work units; limit is {MAX_EXECUTION_WORK_UNITS} (operations × 2^qubits)"
            ),
        ));
    }
    Ok(())
}

fn import_failure(error: OpenQasmImportError, path: &str) -> CliFailure {
    let message = error.to_string();
    let (exit, code, location) = match error {
        OpenQasmImportError::Syntax { line, column, .. } => (
            exit_code::PARSE,
            DiagnosticCode::OpenqasmSyntax,
            Some((line, column)),
        ),
        OpenQasmImportError::UnsupportedVersion { line, column, .. }
        | OpenQasmImportError::UnsupportedOpenQasm3 { line, column } => (
            exit_code::VALIDATION,
            DiagnosticCode::UnsupportedOpenqasmVersion,
            Some((line, column)),
        ),
        OpenQasmImportError::UnsupportedInclude { line, column, .. } => (
            exit_code::VALIDATION,
            DiagnosticCode::UnsupportedOpenqasmInclude,
            Some((line, column)),
        ),
        OpenQasmImportError::UnsupportedFeature { line, column, .. } => (
            exit_code::VALIDATION,
            DiagnosticCode::UnsupportedOpenqasmFeature,
            Some((line, column)),
        ),
        OpenQasmImportError::UnknownGate { line, column, .. } => (
            exit_code::VALIDATION,
            DiagnosticCode::UnknownOpenqasmGate,
            Some((line, column)),
        ),
        OpenQasmImportError::Semantic { line, column, .. } => (
            exit_code::VALIDATION,
            DiagnosticCode::OpenqasmSemantic,
            Some((line, column)),
        ),
        OpenQasmImportError::MissingQuantumRegister => (
            exit_code::VALIDATION,
            DiagnosticCode::MissingQuantumRegister,
            None,
        ),
        OpenQasmImportError::ResourceLimit {
            resource,
            line,
            column,
            ..
        } => (
            exit_code::VALIDATION,
            match resource {
                OpenQasmResource::Qubits => DiagnosticCode::QubitLimitExceeded,
                OpenQasmResource::Tokens
                | OpenQasmResource::Operations
                | OpenQasmResource::ExecutionWork => DiagnosticCode::ExecutionBudgetExceeded,
            },
            Some((line, column)),
        ),
    };

    let mut failure = CliFailure::new(exit, code, message);
    failure.diagnostic.source = Some(match location {
        Some((line, column)) => range_source(path, line, column),
        None => path_source(path),
    });
    failure
}

fn range_source(path: impl Into<String>, line: usize, column: usize) -> DiagnosticSource {
    DiagnosticSource {
        path: path.into(),
        start: Some(SourcePosition { line, column }),
        end: Some(SourcePosition {
            line,
            column: column.saturating_add(1),
        }),
    }
}

fn path_source(path: impl Into<String>) -> DiagnosticSource {
    DiagnosticSource {
        path: path.into(),
        start: None,
        end: None,
    }
}

fn command_name(command: &Commands) -> &'static str {
    match command {
        Commands::Capabilities => "capabilities",
        Commands::Demo { .. } => "demo",
        Commands::Verify { .. } => "verify",
        Commands::Run { .. } => "run",
        Commands::ExportOpenqasm { .. } => "export-openqasm",
        Commands::ImportOpenqasm { .. } => "import-openqasm",
    }
}

fn emit_failure<W: Write, E: Write>(
    json: bool,
    command: &str,
    failure: CliFailure,
    output: &mut W,
    error: &mut E,
) -> u8 {
    if json {
        let write_code = write_json(
            output,
            error,
            &ProtocolResponse::error(command, failure.diagnostic),
        );
        if write_code != exit_code::SUCCESS {
            return write_code;
        }
    } else {
        let _ = writeln!(error, "Error: {}", failure.diagnostic.message);
    }
    failure.exit_code
}

fn write_json<W: Write, E: Write>(
    output: &mut W,
    error: &mut E,
    response: &ProtocolResponse,
) -> u8 {
    match serde_json::to_writer(&mut *output, response) {
        Ok(()) => match output.write_all(b"\n") {
            Ok(()) => exit_code::SUCCESS,
            Err(io_error) => {
                let _ = writeln!(error, "Failed to write JSON protocol response: {io_error}");
                exit_code::EXECUTION
            }
        },
        Err(serialization_error) => {
            let _ = writeln!(
                error,
                "Failed to serialize JSON protocol response: {serialization_error}"
            );
            exit_code::EXECUTION
        }
    }
}
