use clap::Parser;
use eigenon::cli::protocol::{
    MAX_EXECUTION_QUBITS, MAX_EXECUTION_WORK_UNITS, MAX_OPENQASM_INPUT_BYTES,
};
use eigenon::cli::{Cli, Commands, OpenQasmVersion};
use serde_json::Value;
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

#[test]
fn export_openqasm_defaults_to_v2() {
    let cli = Cli::try_parse_from(["eigenon", "export-openqasm", "--qubits", "2"]).unwrap();

    match cli.command {
        Some(Commands::ExportOpenqasm { qasm_version, .. }) => {
            assert!(matches!(qasm_version, OpenQasmVersion::V2));
        }
        _ => panic!("Expected export-openqasm command"),
    }
}

#[test]
fn export_openqasm_accepts_v3() {
    let cli = Cli::try_parse_from([
        "eigenon",
        "export-openqasm",
        "--qubits",
        "2",
        "--qasm-version",
        "3",
    ])
    .unwrap();

    match cli.command {
        Some(Commands::ExportOpenqasm { qasm_version, .. }) => {
            assert!(matches!(qasm_version, OpenQasmVersion::V3));
        }
        _ => panic!("Expected export-openqasm command"),
    }
}

#[test]
fn export_openqasm_accepts_parameterized_gates() {
    let output = Command::new(env!("CARGO_BIN_EXE_eigenon"))
        .args([
            "export-openqasm",
            "--qubits",
            "1",
            "--gate",
            "rx:0.5,0",
            "--gate",
            "u:0.1,0.2,0.3,0",
            "--qasm-version",
            "3",
        ])
        .output()
        .unwrap();

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("rx(0.5) q[0];"));
    assert!(stdout.contains("U(0.1, 0.2, 0.3) q[0];"));
}

#[test]
fn import_openqasm_accepts_file_path() {
    let cli =
        Cli::try_parse_from(["eigenon", "import-openqasm", "--file", "circuit.qasm"]).unwrap();

    match cli.command {
        Some(Commands::ImportOpenqasm { file, stdin }) => {
            assert_eq!(file, Some(PathBuf::from("circuit.qasm")));
            assert!(!stdin);
        }
        _ => panic!("Expected import-openqasm command"),
    }
}

#[test]
fn import_openqasm_executes_imported_circuit() {
    let path = temporary_qasm_path("bell");
    fs::write(
        &path,
        "OPENQASM 2.0;\n\
         include \"qelib1.inc\";\n\
         qreg q[2];\n\
         h q[0];\n\
         cx q[0], q[1];\n",
    )
    .unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_eigenon"))
        .args(["import-openqasm", "--file"])
        .arg(&path)
        .output()
        .unwrap();
    let _ = fs::remove_file(&path);

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("Imported OpenQASM 2.0:"));
    assert!(stdout.contains("Qubits: 2, Classical bits: 0, Operations: 2"));
    assert!(stdout.contains("|00>"));
    assert!(stdout.contains("|11>"));
}

#[test]
fn import_openqasm_reports_source_errors() {
    let path = temporary_qasm_path("invalid");
    fs::write(&path, "OPENQASM 3.0;\nqubit q;\nreset q;\n").unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_eigenon"))
        .args(["import-openqasm", "--file"])
        .arg(&path)
        .output()
        .unwrap();
    let _ = fs::remove_file(&path);

    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("unsupported OpenQASM feature `reset` at 3:1"));
}

#[test]
fn import_openqasm_identifies_headerless_openqasm3() {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/openqasm3/inverseqft1.qasm");

    let output = Command::new(env!("CARGO_BIN_EXE_eigenon"))
        .args(["import-openqasm", "--file"])
        .arg(path)
        .output()
        .unwrap();

    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("unsupported OpenQASM feature `reset` at 6:1"));
}

#[test]
fn import_openqasm_reports_file_read_errors() {
    let path = temporary_qasm_path("missing");

    let output = Command::new(env!("CARGO_BIN_EXE_eigenon"))
        .args(["import-openqasm", "--file"])
        .arg(&path)
        .output()
        .unwrap();

    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("Failed to read OpenQASM file"));
    assert!(stderr.contains(path.to_string_lossy().as_ref()));
}

#[test]
fn json_version_is_a_single_machine_readable_document() {
    let output = eigenon(["--version", "--format", "json"]);

    assert!(output.status.success());
    assert!(output.stderr.is_empty());
    let response = json_stdout(&output);
    assert_eq!(response["protocol_version"], 1);
    assert_eq!(response["eigenon_version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(response["status"], "success");
    assert_eq!(response["command"], "version");
    assert_eq!(response["result"]["kind"], "version");
}

#[test]
fn json_capabilities_describe_supported_integration_surface() {
    let output = eigenon(["capabilities", "--format=json"]);

    assert!(output.status.success());
    assert!(output.stderr.is_empty());
    let response = json_stdout(&output);
    let capabilities = &response["result"]["capabilities"];
    assert_eq!(response["result"]["kind"], "capabilities");
    assert!(
        capabilities["commands"]
            .as_array()
            .unwrap()
            .contains(&Value::from("run"))
    );
    assert_eq!(
        capabilities["openqasm_import"],
        serde_json::json!(["2.0", "3.0"])
    );
    assert_eq!(
        capabilities["openqasm_export"],
        serde_json::json!(["2.0", "3.0"])
    );
    assert_eq!(
        capabilities["stdin_commands"],
        serde_json::json!(["import-openqasm"])
    );
    assert_eq!(capabilities["qubit_ordering"], "little_endian_lsb0");
    assert_eq!(capabilities["max_execution_qubits"], MAX_EXECUTION_QUBITS);
    assert_eq!(
        capabilities["max_execution_work_units"],
        MAX_EXECUTION_WORK_UNITS
    );
    assert_eq!(
        capabilities["max_openqasm_input_bytes"],
        MAX_OPENQASM_INPUT_BYTES
    );
    assert_eq!(capabilities["max_openqasm_operations"], 1_000_000);
    assert_eq!(capabilities["max_openqasm_tokens"], 1_000_000);
    assert!(
        capabilities["gates"]
            .as_array()
            .unwrap()
            .contains(&Value::from("u3"))
    );
}

#[test]
fn json_run_contains_structured_amplitudes_without_terminal_banner() {
    let output = eigenon([
        "run", "--qubits", "2", "--gate", "h:0", "--gate", "cnot:0,1", "--format", "json",
    ]);

    assert!(output.status.success());
    assert!(output.stderr.is_empty());
    let stdout = String::from_utf8(output.stdout.clone()).unwrap();
    assert!(!stdout.contains("Eigenon"));
    let response = json_stdout(&output);
    assert_eq!(response["result"]["kind"], "run");
    assert_eq!(response["result"]["gate_count"], 2);
    assert_eq!(response["result"]["state"]["amplitudes"][0]["basis"], "00");
    assert_eq!(response["result"]["state"]["amplitudes"][3]["basis"], "11");
    assert!(
        response["result"]["state"]["amplitudes"][0]["probability"]
            .as_f64()
            .unwrap()
            > 0.49
    );
}

#[test]
fn json_export_wraps_openqasm_source_without_extra_stdout() {
    let output = eigenon([
        "export-openqasm",
        "--qubits",
        "1",
        "--gate",
        "rx:0.5,0",
        "--qasm-version",
        "3",
        "--format",
        "json",
    ]);

    assert!(output.status.success());
    assert!(output.stderr.is_empty());
    let response = json_stdout(&output);
    assert_eq!(response["result"]["kind"], "export_openqasm");
    assert_eq!(response["result"]["openqasm_version"], "3.0");
    assert!(
        response["result"]["source"]
            .as_str()
            .unwrap()
            .contains("rx(0.5) q[0];")
    );
}

#[test]
fn json_import_supports_file_input() {
    let path = temporary_qasm_path("json_file");
    fs::write(&path, bell_source()).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_eigenon"))
        .args(["import-openqasm", "--file"])
        .arg(&path)
        .args(["--format", "json"])
        .output()
        .unwrap();
    let _ = fs::remove_file(&path);

    assert!(output.status.success());
    assert!(output.stderr.is_empty());
    let response = json_stdout(&output);
    assert_eq!(response["result"]["kind"], "import_openqasm");
    assert_eq!(response["result"]["qubits"], 2);
    assert_eq!(response["result"]["operation_count"], 2);
}

#[test]
fn import_openqasm_auto_detects_and_executes_openqasm3() {
    let path = temporary_qasm_path("qasm3_bell");
    fs::write(
        &path,
        "include \"stdgates.inc\";\n\
         qubit[2] q;\n\
         h q[0];\n\
         cx q[0], q[1];\n",
    )
    .unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_eigenon"))
        .args(["import-openqasm", "--file"])
        .arg(&path)
        .output()
        .unwrap();
    let _ = fs::remove_file(&path);

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("Imported OpenQASM 3.0:"));
    assert!(stdout.contains("Qubits: 2, Classical bits: 0, Operations: 2"));
    assert!(stdout.contains("|00>"));
    assert!(stdout.contains("|11>"));
}

#[test]
fn json_import_reports_detected_openqasm3_version() {
    let source = "OPENQASM 3.1;\ninclude \"stdgates.inc\";\nqubit q;\nh q;\n";
    let output = eigenon_with_stdin(
        ["import-openqasm", "--stdin", "--format", "json"],
        source.as_bytes(),
    );

    assert!(output.status.success());
    let response = json_stdout(&output);
    assert_eq!(response["result"]["openqasm_version"], "3.0");
    assert_eq!(response["result"]["qubits"], 1);
    assert_eq!(response["result"]["operation_count"], 1);
}

#[test]
fn json_import_supports_stdin_without_leaking_text_output() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_eigenon"))
        .args(["import-openqasm", "--stdin", "--format", "json"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(bell_source().as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();

    assert!(output.status.success());
    assert!(output.stderr.is_empty());
    let response = json_stdout(&output);
    assert_eq!(response["result"]["source_path"], "<stdin>");
    assert_eq!(
        response["result"]["state"]["amplitudes"]
            .as_array()
            .unwrap()
            .len(),
        4
    );
}

#[test]
fn json_source_diagnostics_have_stable_code_path_and_range() {
    let path = temporary_qasm_path("json_openqasm3");
    fs::write(&path, "OPENQASM 4.0;\n").unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_eigenon"))
        .args(["import-openqasm", "--file"])
        .arg(&path)
        .args(["--format", "json"])
        .output()
        .unwrap();
    let _ = fs::remove_file(&path);

    assert_eq!(output.status.code(), Some(5));
    assert!(output.stderr.is_empty());
    let response = json_stdout(&output);
    let diagnostic = &response["diagnostics"][0];
    assert_eq!(response["status"], "error");
    assert_eq!(diagnostic["severity"], "error");
    assert_eq!(diagnostic["code"], "unsupported_openqasm_version");
    assert_eq!(diagnostic["source"]["path"], path.display().to_string());
    assert_eq!(
        diagnostic["source"]["start"],
        serde_json::json!({"line": 1, "column": 10})
    );
    assert_eq!(
        diagnostic["source"]["end"],
        serde_json::json!({"line": 1, "column": 11})
    );
}

#[test]
fn json_parse_errors_use_exit_four() {
    let path = temporary_qasm_path("json_syntax");
    fs::write(&path, "OPENQASM 2.0;\nqreg q[2]\n").unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_eigenon"))
        .args(["import-openqasm", "--file"])
        .arg(&path)
        .args(["--format", "json"])
        .output()
        .unwrap();
    let _ = fs::remove_file(&path);

    assert_eq!(output.status.code(), Some(4));
    assert!(output.stderr.is_empty());
    let response = json_stdout(&output);
    assert_eq!(response["diagnostics"][0]["code"], "openqasm_syntax");
}

#[test]
fn json_usage_errors_use_exit_two_and_keep_stderr_clean() {
    let output = eigenon(["run", "--qubits", "--format", "json"]);

    assert_eq!(output.status.code(), Some(2));
    assert!(output.stderr.is_empty());
    let response = json_stdout(&output);
    assert_eq!(response["status"], "error");
    assert_eq!(response["diagnostics"][0]["code"], "invalid_arguments");
}

#[test]
fn json_input_errors_use_exit_three_and_structured_source() {
    let path = temporary_qasm_path("json_missing");
    let output = Command::new(env!("CARGO_BIN_EXE_eigenon"))
        .args(["import-openqasm", "--file"])
        .arg(&path)
        .args(["--format", "json"])
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(3));
    assert!(output.stderr.is_empty());
    let response = json_stdout(&output);
    assert_eq!(response["diagnostics"][0]["code"], "input_io");
    assert_eq!(
        response["diagnostics"][0]["source"]["path"],
        path.display().to_string()
    );
}

#[test]
fn json_rejects_interactive_demo_before_it_can_write_unstructured_stdout() {
    let output = eigenon(["demo", "single-qubit", "--format", "json"]);

    assert_eq!(output.status.code(), Some(5));
    assert!(output.stderr.is_empty());
    let response = json_stdout(&output);
    assert_eq!(response["command"], "demo");
    assert_eq!(
        response["diagnostics"][0]["code"],
        "unsupported_json_command"
    );
}

#[test]
fn json_rejects_execution_above_the_advertised_qubit_limit() {
    let qubits = (MAX_EXECUTION_QUBITS + 1).to_string();
    let output = eigenon(["run", "--qubits", &qubits, "--format", "json"]);

    assert_eq!(output.status.code(), Some(5));
    assert!(output.stderr.is_empty());
    let response = json_stdout(&output);
    assert_eq!(response["diagnostics"][0]["code"], "qubit_limit_exceeded");
}

#[test]
fn json_import_rejects_a_circuit_above_the_qubit_limit_before_execution() {
    let source = format!(
        "OPENQASM 2.0;\ninclude \"qelib1.inc\";\nqreg q[{}];\n",
        MAX_EXECUTION_QUBITS + 1
    );
    let output = eigenon_with_stdin(
        ["import-openqasm", "--stdin", "--format", "json"],
        source.as_bytes(),
    );

    assert_eq!(output.status.code(), Some(5));
    assert!(output.stderr.is_empty());
    let response = json_stdout(&output);
    assert_eq!(response["diagnostics"][0]["code"], "qubit_limit_exceeded");
    assert_eq!(response["diagnostics"][0]["source"]["path"], "<stdin>");
}

#[test]
fn json_openqasm3_import_rejects_qubit_limit_before_broadcast_expansion() {
    let source = "include \"stdgates.inc\"; qubit[1000000] q; h q;";
    let output = eigenon_with_stdin(
        ["import-openqasm", "--stdin", "--format", "json"],
        source.as_bytes(),
    );

    assert_eq!(output.status.code(), Some(5));
    let response = json_stdout(&output);
    assert_eq!(response["diagnostics"][0]["code"], "qubit_limit_exceeded");
    assert!(
        response["diagnostics"][0]["message"]
            .as_str()
            .unwrap()
            .contains("limit is 16")
    );
}

#[test]
fn json_import_rejects_execution_above_the_advertised_work_budget() {
    let operation_limit = MAX_EXECUTION_WORK_UNITS / (1 << MAX_EXECUTION_QUBITS);
    let mut source =
        format!("OPENQASM 2.0;\ninclude \"qelib1.inc\";\nqreg q[{MAX_EXECUTION_QUBITS}];\n");
    for _ in 0..=operation_limit {
        source.push_str("x q[0];\n");
    }
    let output = eigenon_with_stdin(
        ["import-openqasm", "--stdin", "--format", "json"],
        source.as_bytes(),
    );

    assert_eq!(output.status.code(), Some(5));
    assert!(output.stderr.is_empty());
    let response = json_stdout(&output);
    assert_eq!(
        response["diagnostics"][0]["code"],
        "execution_budget_exceeded"
    );
    assert_eq!(response["diagnostics"][0]["source"]["path"], "<stdin>");
}

#[test]
fn json_import_rejects_oversized_files_with_a_structured_error() {
    let path = temporary_qasm_path("oversized");
    let file = fs::File::create(&path).unwrap();
    file.set_len((MAX_OPENQASM_INPUT_BYTES + 1) as u64).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_eigenon"))
        .args(["import-openqasm", "--file"])
        .arg(&path)
        .args(["--format", "json"])
        .output()
        .unwrap();
    let _ = fs::remove_file(&path);

    assert_eq!(output.status.code(), Some(5));
    assert!(output.stderr.is_empty());
    let response = json_stdout(&output);
    assert_eq!(response["diagnostics"][0]["code"], "input_too_large");
}

#[cfg(unix)]
#[test]
fn json_import_rejects_non_regular_files_before_reading() {
    let output = eigenon(["import-openqasm", "--file", "/dev/null", "--format", "json"]);

    assert_eq!(output.status.code(), Some(3));
    assert!(output.stderr.is_empty());
    let response = json_stdout(&output);
    assert_eq!(response["diagnostics"][0]["code"], "input_io");
    assert!(
        response["diagnostics"][0]["message"]
            .as_str()
            .unwrap()
            .contains("regular file")
    );
}

#[test]
fn json_import_rejects_non_utf8_input_with_a_structured_error() {
    let output = eigenon_with_stdin(["import-openqasm", "--stdin", "--format", "json"], &[0xff]);

    assert_eq!(output.status.code(), Some(4));
    assert!(output.stderr.is_empty());
    let response = json_stdout(&output);
    assert_eq!(response["diagnostics"][0]["code"], "invalid_input_encoding");
}

#[test]
fn human_clap_errors_keep_standard_error_and_usage_formatting() {
    let output = eigenon(["run", "--qubits"]);

    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.starts_with("error:"));
    assert!(!stderr.contains("Error: error:"));
    assert!(stderr.contains("try '--help'"));
}

#[test]
fn human_no_argument_error_includes_clap_usage() {
    let output = eigenon([]);

    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.starts_with("error:"));
    assert!(stderr.contains("Usage:"));
    assert!(stderr.contains("[COMMAND]"));
}

#[test]
fn human_execution_uses_the_same_documented_qubit_safety_limit() {
    let qubits = (MAX_EXECUTION_QUBITS + 1).to_string();
    let output = eigenon(["run", "--qubits", &qubits]);

    assert_eq!(output.status.code(), Some(5));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("supports at most 16 qubits"));
}

#[test]
fn human_output_remains_the_default() {
    let output = eigenon(["run", "--qubits", "1", "--gate", "x:0"]);

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("🐈  Eigenon"));
    assert!(stdout.contains("Qubits: 1, Gates:"));
    assert!(stdout.contains("|1>"));
}

fn eigenon<const N: usize>(arguments: [&str; N]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_eigenon"))
        .args(arguments)
        .output()
        .unwrap()
}

fn eigenon_with_stdin<const N: usize>(arguments: [&str; N], stdin: &[u8]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_eigenon"))
        .args(arguments)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(stdin).unwrap();
    child.wait_with_output().unwrap()
}

fn json_stdout(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "stdout was not one JSON document: {error}; stdout={}",
            String::from_utf8_lossy(&output.stdout)
        )
    })
}

fn bell_source() -> &'static str {
    "OPENQASM 2.0;\ninclude \"qelib1.inc\";\nqreg q[2];\nh q[0];\ncx q[0], q[1];\n"
}

fn temporary_qasm_path(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("eigenon_cli_{name}_{}.qasm", std::process::id()))
}
