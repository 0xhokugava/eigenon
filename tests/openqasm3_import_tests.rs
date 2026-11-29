use eigenon::circuit::core::Circuit;
use eigenon::circuit::operation::{GateKind, Operation};
use eigenon::export::openqasm::export_openqasm3;
use eigenon::import::openqasm::{
    MAX_OPENQASM_TOKENS, OpenQasmDialect, OpenQasmImportError, OpenQasmResource, import_openqasm,
    import_openqasm2, import_openqasm3,
};

const HEADER: &str = "OPENQASM 3.0;\ninclude \"stdgates.inc\";\n";

#[test]
fn imports_phase_one_example_with_and_without_header() {
    for header in ["OPENQASM 3.1;\n", "OPENQASM 3;\n", ""] {
        let source = format!(
            "{header}include \"stdgates.inc\";\n\
             qubit[2] q;\n\
             bit[2] c;\n\
             h q[0];\n\
             cx q[0], q[1];\n\
             c[0] = measure q[0];\n\
             c[1] = measure q[1];\n"
        );
        let circuit = import_openqasm3(&source).unwrap();
        assert_eq!(circuit.n_qubits(), 2);
        assert_eq!(circuit.n_classical_bits(), 2);
        assert_eq!(
            circuit.operations(),
            &[
                Operation::SingleQubit {
                    gate: GateKind::H,
                    target: 0,
                },
                Operation::Cnot {
                    control: 0,
                    target: 1,
                },
                Operation::Measure {
                    qubit: 0,
                    classical_bit: 0,
                },
                Operation::Measure {
                    qubit: 1,
                    classical_bit: 1,
                },
            ]
        );
    }
}

#[test]
fn accepts_single_quoted_standard_library_include() {
    let circuit = import_openqasm3("OPENQASM 3.0; include 'stdgates.inc'; qubit q; h q;").unwrap();
    assert_eq!(
        circuit.operations(),
        &[Operation::SingleQubit {
            gate: GateKind::H,
            target: 0,
        }]
    );
}

#[test]
fn imports_fixed_gates_scalars_unicode_and_block_comments() {
    let source = format!(
        "{HEADER}/* fixed gates */\n\
         qubit α; qubit β; qubit γ;\n\
         id α; x β; y γ; z α; h β; s γ; t α;\n\
         CX α, β; cz γ, α; ccx γ, α, β;\n"
    );
    let circuit = import_openqasm3(&source).unwrap();
    assert_eq!(circuit.n_qubits(), 3);
    assert_eq!(circuit.operations().len(), 10);
    assert_eq!(
        &circuit.operations()[7..],
        &[
            Operation::Cnot {
                control: 0,
                target: 1,
            },
            Operation::Cz {
                control: 2,
                target: 0,
            },
            Operation::Mcx {
                controls: vec![2, 0],
                target: 1,
            },
        ]
    );
}

#[test]
fn flattens_multiple_registers_in_declaration_order() {
    let source = format!(
        "{HEADER}\
         qubit[2] low; qubit middle; qubit[2] high;\n\
         bit first; bit[2] rest;\n\
         x high[1]; cx low[1], middle;\n\
         first = measure high[0]; rest[1] = measure low[0];\n"
    );
    let circuit = import_openqasm3(&source).unwrap();
    assert_eq!(circuit.n_qubits(), 5);
    assert_eq!(circuit.n_classical_bits(), 3);
    assert_eq!(
        circuit.operations(),
        &[
            Operation::SingleQubit {
                gate: GateKind::X,
                target: 4,
            },
            Operation::Cnot {
                control: 1,
                target: 2,
            },
            Operation::Measure {
                qubit: 3,
                classical_bit: 0,
            },
            Operation::Measure {
                qubit: 0,
                classical_bit: 2,
            },
        ]
    );
}

#[test]
fn broadcasts_gates_and_repeats_scalar_operands() {
    let source = format!(
        "{HEADER}\
         qubit control; qubit[3] left; qubit[3] right; qubit target;\n\
         h left;\n\
         cx control, right;\n\
         ccx left, right, target;\n"
    );
    let circuit = import_openqasm3(&source).unwrap();
    assert_eq!(circuit.operations().len(), 9);
    assert_eq!(
        &circuit.operations()[..3],
        &[
            Operation::SingleQubit {
                gate: GateKind::H,
                target: 1,
            },
            Operation::SingleQubit {
                gate: GateKind::H,
                target: 2,
            },
            Operation::SingleQubit {
                gate: GateKind::H,
                target: 3,
            },
        ]
    );
    assert_eq!(
        &circuit.operations()[3..6],
        &[
            Operation::Cnot {
                control: 0,
                target: 4,
            },
            Operation::Cnot {
                control: 0,
                target: 5,
            },
            Operation::Cnot {
                control: 0,
                target: 6,
            },
        ]
    );
}

#[test]
fn imports_register_wide_measurement() {
    let source = format!("{HEADER}qubit[3] q; bit[3] c; h q; c = measure q;\n");
    let circuit = import_openqasm3(&source).unwrap();
    assert_eq!(
        &circuit.operations()[3..],
        &[
            Operation::Measure {
                qubit: 0,
                classical_bit: 0,
            },
            Operation::Measure {
                qubit: 1,
                classical_bit: 1,
            },
            Operation::Measure {
                qubit: 2,
                classical_bit: 2,
            },
        ]
    );
}

#[test]
fn auto_detection_reports_the_selected_dialect() {
    let qasm2 = import_openqasm("// leading comment\nOPENQASM 2.0; qreg q[1];").unwrap();
    assert_eq!(qasm2.dialect, OpenQasmDialect::V2);

    let qasm3 = import_openqasm("qubit q;").unwrap();
    assert_eq!(qasm3.dialect, OpenQasmDialect::V3);

    assert!(matches!(
        import_openqasm("OPENQASM 4.0; qubit q;"),
        Err(OpenQasmImportError::UnsupportedVersion { version, .. }) if version == "4.0"
    ));
}

#[test]
fn dialect_detection_accepts_comments_between_header_and_version() {
    let qasm2 = import_openqasm("OPENQASM // version follows\n2.0; qreg q[1];").unwrap();
    assert_eq!(qasm2.dialect, OpenQasmDialect::V2);

    let qasm3 = import_openqasm("OPENQASM /* version follows */ 3.0; qubit q;").unwrap();
    assert_eq!(qasm3.dialect, OpenQasmDialect::V3);
}

#[test]
fn headerless_unsupported_openqasm3_is_not_misreported_as_openqasm2() {
    assert!(matches!(
        import_openqasm("gate custom a { x a; }"),
        Err(OpenQasmImportError::UnsupportedFeature { feature, line: 1, column: 1 })
            if feature == "gate"
    ));
}

#[test]
fn accepts_empty_parameter_lists_on_fixed_gates() {
    let circuit = import_openqasm3(&format!("{HEADER}qubit q; x() q;")).unwrap();
    assert_eq!(
        circuit.operations(),
        &[Operation::SingleQubit {
            gate: GateKind::X,
            target: 0,
        }]
    );
}

#[test]
fn openqasm3_export_round_trips_for_the_phase_one_subset() {
    let mut original = Circuit::with_classical_bits(3, 3);
    original
        .i(0)
        .x(1)
        .y(2)
        .z(0)
        .h(1)
        .s(2)
        .t(0)
        .cnot(0, 1)
        .cz(2, 0)
        .measure(1, 2);
    let source = export_openqasm3(&original).unwrap();
    let imported = import_openqasm3(&source).unwrap();
    assert_eq!(imported.n_qubits(), original.n_qubits());
    assert_eq!(imported.n_classical_bits(), original.n_classical_bits());
    assert_eq!(imported.operations(), original.operations());
}

#[test]
fn rejects_later_phase_features_at_their_source_locations() {
    for (statement, feature, line, column) in [
        ("reset q;", "reset", 4, 1),
        ("barrier q;", "barrier", 4, 1),
        ("if (true) x q;", "if", 4, 1),
        ("rz(pi / 2) q;", "parameterized gate `rz`", 4, 1),
        ("bit c; c = 1;", "classical assignment", 4, 12),
    ] {
        let source = format!("{HEADER}qubit q;\n{statement}\n");
        assert!(matches!(
            import_openqasm3(&source),
            Err(OpenQasmImportError::UnsupportedFeature {
                feature: actual,
                line: actual_line,
                column: actual_column,
            }) if actual == feature && actual_line == line && actual_column == column
        ));
    }
}

#[test]
fn official_dynamic_example_reaches_first_unsupported_statement() {
    let source = include_str!("fixtures/openqasm3/inverseqft1.qasm");
    assert!(matches!(
        import_openqasm(source),
        Err(OpenQasmImportError::UnsupportedFeature { feature, line: 6, column: 1 })
            if feature == "reset"
    ));
}

#[test]
fn rejects_invalid_broadcasts_measurements_and_references() {
    for source in [
        format!("{HEADER}qubit[2] a; qubit[3] b; cx a, b;"),
        format!("{HEADER}qubit[2] q; bit[3] c; c = measure q;"),
        format!("{HEADER}qubit q; bit c; h c;"),
        format!("{HEADER}qubit q; bit c; q = measure q;"),
        format!("{HEADER}qubit[2] q; x q[2];"),
        format!("{HEADER}qubit q; x q[0];"),
        format!("{HEADER}qubit[2] q; cx q[0], q[0];"),
        format!("{HEADER}qubit q; x missing;"),
        format!("{HEADER}qubit q; qubit q;"),
        format!("{HEADER}qubit[0] q;"),
        format!("{HEADER}qubit cal;"),
        format!("{HEADER}qubit duration;"),
        format!("{HEADER}bit return; qubit q;"),
        format!("{HEADER}qubit in;"),
        format!("{HEADER}qubit pragma;"),
        format!("{HEADER}qubit im;"),
    ] {
        assert!(import_openqasm3(&source).is_err(), "accepted: {source}");
    }
}

#[test]
fn rejects_missing_or_duplicate_standard_library_and_unknown_gates() {
    assert!(matches!(
        import_openqasm3("qubit q; h q;"),
        Err(OpenQasmImportError::Semantic { message, .. }) if message.contains("stdgates.inc")
    ));
    assert!(matches!(
        import_openqasm3(&format!("{HEADER}include \"stdgates.inc\"; qubit q;")),
        Err(OpenQasmImportError::Semantic { message, .. }) if message.contains("duplicate")
    ));
    assert!(matches!(
        import_openqasm3(&format!("{HEADER}qubit q; foo q;")),
        Err(OpenQasmImportError::UnknownGate { gate, .. }) if gate == "foo"
    ));
    assert!(matches!(
        import_openqasm3(&format!("{HEADER}qubit q; sdg q;")),
        Err(OpenQasmImportError::UnsupportedFeature { feature, .. }) if feature == "standard gate `sdg`"
    ));
}

#[test]
fn bounds_register_expansion_before_allocating_operations() {
    let source = format!("{HEADER}qubit[1000001] q; h q;");
    assert!(matches!(
        import_openqasm3(&source),
        Err(OpenQasmImportError::ResourceLimit {
            requested: 1_000_001,
            limit: 1_000_000,
            ..
        })
    ));
}

#[test]
fn bounds_token_memory_for_punctuation_dense_input() {
    let source = ";".repeat(MAX_OPENQASM_TOKENS + 1);
    assert!(matches!(
        import_openqasm3(&source),
        Err(OpenQasmImportError::ResourceLimit {
            resource: OpenQasmResource::Tokens,
            requested,
            limit: MAX_OPENQASM_TOKENS,
            ..
        }) if requested == MAX_OPENQASM_TOKENS + 1
    ));
}

#[test]
fn malformed_prefixes_never_panic() {
    let source = format!("{HEADER}qubit[2] q; bit[2] c; h q; c = measure q; /* trailing */");
    for boundary in 0..=source.len() {
        if !source.is_char_boundary(boundary) {
            continue;
        }
        let prefix = &source[..boundary];
        let result = std::panic::catch_unwind(|| import_openqasm3(prefix));
        assert!(result.is_ok(), "panicked for prefix {prefix:?}");
    }
}

#[test]
fn direct_openqasm2_import_still_rejects_openqasm3() {
    assert!(matches!(
        import_openqasm2("OPENQASM 3.0; qubit q;"),
        Err(OpenQasmImportError::UnsupportedOpenQasm3 { .. })
    ));
}
