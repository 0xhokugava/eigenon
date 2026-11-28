use eigenon::experiments::memory_scaling::{
    AMPLITUDE_BYTES, MemoryScalingError, MemoryStrategy, maximum_qubits_for_budget,
    memory_scaling_csv, memory_scaling_series, model_single_qubit_gate_memory,
};

#[test]
fn exact_buffer_sizes_match_three_qubit_layout() {
    let point = model_single_qubit_gate_memory(3).unwrap();

    assert_eq!(AMPLITUDE_BYTES, 16);
    assert_eq!(point.statevector_elements, 8);
    assert_eq!(point.statevector_bytes, 128);
    assert_eq!(point.dense_operator_bytes, 1_024);
    assert_eq!(point.dense_peak_bytes, 1_280);
    assert_eq!(point.inplace_peak_bytes, 192);
}

#[test]
fn every_qubit_doubles_state_and_quadruples_dense_operator() {
    let points = memory_scaling_series(1, 20).unwrap();

    for window in points.windows(2) {
        assert_eq!(window[1].statevector_bytes, 2 * window[0].statevector_bytes);
        assert_eq!(
            window[1].dense_operator_bytes,
            4 * window[0].dense_operator_bytes
        );
    }
}

#[test]
fn dense_to_inplace_ratio_grows_quickly() {
    let eight = model_single_qubit_gate_memory(8).unwrap();
    let sixteen = model_single_qubit_gate_memory(16).unwrap();

    assert!(eight.dense_to_inplace_ratio() > 250.0);
    assert!(sixteen.dense_to_inplace_ratio() > 65_000.0);
}

#[test]
fn practical_limits_are_derived_from_peak_working_sets() {
    const GIB: u128 = 1 << 30;

    assert_eq!(
        maximum_qubits_for_budget(GIB, MemoryStrategy::Dense).unwrap(),
        12
    );
    assert_eq!(
        maximum_qubits_for_budget(GIB, MemoryStrategy::MatrixFree).unwrap(),
        25
    );
    assert_eq!(
        maximum_qubits_for_budget(16 * GIB, MemoryStrategy::Dense).unwrap(),
        14
    );
    assert_eq!(
        maximum_qubits_for_budget(16 * GIB, MemoryStrategy::MatrixFree).unwrap(),
        29
    );
}

#[test]
fn invalid_ranges_and_budgets_are_typed() {
    assert_eq!(
        model_single_qubit_gate_memory(0),
        Err(MemoryScalingError::ZeroQubits)
    );
    assert_eq!(
        memory_scaling_series(0, 4),
        Err(MemoryScalingError::InvalidRange)
    );
    assert_eq!(
        memory_scaling_series(5, 4),
        Err(MemoryScalingError::InvalidRange)
    );
    assert_eq!(
        maximum_qubits_for_budget(0, MemoryStrategy::Dense),
        Err(MemoryScalingError::ZeroBudget)
    );
}

#[test]
fn overflowing_models_are_rejected_without_allocating() {
    assert!(matches!(
        model_single_qubit_gate_memory(62),
        Err(MemoryScalingError::ModelOverflow { n_qubits: 62 })
    ));
}

#[test]
fn matrix_free_budget_is_not_limited_by_dense_model_overflow() {
    assert_eq!(
        maximum_qubits_for_budget(u128::MAX, MemoryStrategy::Dense).unwrap(),
        61
    );
    assert_eq!(
        maximum_qubits_for_budget(u128::MAX, MemoryStrategy::MatrixFree).unwrap(),
        123
    );
}

#[test]
fn csv_is_deterministic_and_machine_readable() {
    let points = memory_scaling_series(1, 2).unwrap();
    let csv = memory_scaling_csv(&points);

    assert!(csv.starts_with("n_qubits,statevector_elements,statevector_bytes"));
    assert!(csv.contains("1,2,32,64,128,96,1.333333333\n"));
    assert!(csv.contains("2,4,64,256,384,128,3.000000000\n"));
    assert_eq!(csv.lines().count(), 3);
}

#[test]
fn large_projected_series_does_not_allocate_modeled_buffers() {
    let points = memory_scaling_series(50, 50).unwrap();

    assert_eq!(points.len(), 1);
    assert_eq!(points[0].statevector_elements, 1u128 << 50);
    assert_eq!(points[0].dense_operator_bytes, 1u128 << 104);
}
