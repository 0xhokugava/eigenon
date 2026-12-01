use eigenon::finance::FinanceError;
use eigenon::finance::evidence::{
    ApproachBudget, ApproachRole, ComparisonContract, ComparisonEvidence, ComparisonIdentity,
    ConfidenceInterval, ExecutionTarget, ResourceCounts, RunEvidence, RunStatus, TimingBreakdown,
};
use eigenon::finance::value::{CurrencyCode, FinancialUnit, Horizon, MonetaryScale};

fn budget(name: &str, role: ApproachRole, samples: usize, features: usize) -> ApproachBudget {
    let execution_target = if matches!(role, ApproachRole::Quantum | ApproachRole::Hybrid) {
        ExecutionTarget::StatevectorSimulator
    } else {
        ExecutionTarget::ClassicalCpu
    };
    ApproachBudget {
        name: name.into(),
        role,
        execution_target,
        sample_count: samples,
        feature_count: features,
        tuning_trials: 20,
        stopping_rule: "20 trials or no improvement for 5 trials".into(),
    }
}

fn contract() -> ComparisonContract {
    ComparisonContract {
        identity: ComparisonIdentity {
            instance_id: "sha256:frozen-instance".into(),
            information_set_id: "features-v3-as-of-2026-01-01".into(),
            objective_id: "net-risk-adjusted-return-v1".into(),
            constraints_id: "portfolio-constraints-v2".into(),
            cost_model_id: "linear-costs-v1".into(),
            unit: FinancialUnit::currency(CurrencyCode::new("USD").unwrap(), MonetaryScale::Units),
            horizon: Horizon::from_seconds(86_400 * 30).unwrap(),
        },
        candidate: budget("hybrid-qaoa", ApproachRole::Hybrid, 1_000, 8),
        controlled_baseline: budget(
            "controlled-classical",
            ApproachRole::ClassicalControlled,
            1_000,
            8,
        ),
        unrestricted_baseline: budget(
            "strong-classical",
            ApproachRole::ClassicalUnrestricted,
            10_000,
            40,
        ),
        seeds: vec![7, 11],
        repeats: 2,
    }
}

fn timing() -> TimingBreakdown {
    TimingBreakdown {
        encoding_ns: 10,
        algorithm_ns: 50,
        execution_ns: 40,
        end_to_end_ns: 100,
    }
}

fn evidence() -> ComparisonEvidence {
    let contract = contract();
    let mut runs = Vec::new();
    for approach in [
        contract.candidate.name.clone(),
        contract.controlled_baseline.name.clone(),
        contract.unrestricted_baseline.name.clone(),
    ] {
        for seed in &contract.seeds {
            for repeat in 0..contract.repeats {
                let failed = approach == "hybrid-qaoa" && *seed == 11 && repeat == 1;
                runs.push(RunEvidence {
                    approach: approach.clone(),
                    seed: *seed,
                    repeat,
                    status: if failed {
                        RunStatus::Failed("optimizer did not converge".into())
                    } else {
                        RunStatus::Succeeded
                    },
                    objective: (!failed).then_some(0.03),
                    confidence_interval: (!failed)
                        .then(|| ConfidenceInterval::new(0.02, 0.04).unwrap()),
                    timing: timing(),
                    resources: ResourceCounts {
                        logical_qubits: (approach == "hybrid-qaoa").then_some(8),
                        gate_count: (approach == "hybrid-qaoa").then_some(120),
                        circuit_depth: (approach == "hybrid-qaoa").then_some(30),
                        objective_evaluations: 20,
                        samples_consumed: 1_000,
                    },
                });
            }
        }
    }
    ComparisonEvidence {
        contract,
        runs,
        conclusion: "Simulator evidence only; no claim of quantum advantage.".into(),
        claims_quantum_runtime_advantage: false,
    }
}

#[test]
fn comparison_contract_requires_controlled_and_unrestricted_baselines() {
    contract().validate().unwrap();

    let mut invalid = contract();
    invalid.controlled_baseline.role = ApproachRole::ClassicalUnrestricted;
    assert!(matches!(
        invalid.validate(),
        Err(FinanceError::ComparisonMismatch(_))
    ));
}

#[test]
fn controlled_baseline_must_match_candidate_data_and_tuning_budget() {
    for change in ["samples", "features", "tuning"] {
        let mut invalid = contract();
        if change == "samples" {
            invalid.controlled_baseline.sample_count += 1;
        } else if change == "features" {
            invalid.controlled_baseline.feature_count += 1;
        } else {
            invalid.controlled_baseline.tuning_trials += 1;
        }
        assert!(invalid.validate().is_err(), "change {change}");
    }

    let mut allowed = contract();
    allowed.unrestricted_baseline.sample_count *= 2;
    allowed.unrestricted_baseline.feature_count *= 2;
    allowed.validate().unwrap();
}

#[test]
fn comparison_contract_rejects_duplicate_seeds_and_names() {
    let mut duplicate_seed = contract();
    duplicate_seed.seeds = vec![7, 7];
    assert!(duplicate_seed.validate().is_err());

    let mut duplicate_name = contract();
    duplicate_name.controlled_baseline.name = duplicate_name.candidate.name.clone();
    assert!(duplicate_name.validate().is_err());
}

#[test]
fn evidence_requires_complete_grid_and_preserves_failures() {
    let complete = evidence();
    complete.validate().unwrap();
    assert!(
        complete
            .runs
            .iter()
            .any(|run| matches!(run.status, RunStatus::Failed(_)))
    );

    let mut missing = evidence();
    missing.runs.pop();
    assert!(missing.validate().is_err());

    let mut duplicate = evidence();
    duplicate.runs.push(duplicate.runs[0].clone());
    assert!(duplicate.validate().is_err());

    let mut shuffled = evidence();
    shuffled.runs.swap(0, 1);
    assert!(shuffled.validate().is_err());
}

#[test]
fn failed_runs_cannot_smuggle_objectives_and_successes_require_them() {
    let mut invalid_failure = evidence();
    let failed = invalid_failure
        .runs
        .iter_mut()
        .find(|run| matches!(run.status, RunStatus::Failed(_)))
        .unwrap();
    failed.objective = Some(0.0);
    assert!(invalid_failure.validate().is_err());

    let mut invalid_success = evidence();
    let succeeded = invalid_success
        .runs
        .iter_mut()
        .find(|run| matches!(run.status, RunStatus::Succeeded))
        .unwrap();
    succeeded.objective = None;
    assert!(invalid_success.validate().is_err());
}

#[test]
fn timing_components_are_reported_separately_and_bounded() {
    timing().validate().unwrap();
    assert!(
        TimingBreakdown {
            execution_ns: 101,
            ..timing()
        }
        .validate()
        .is_err()
    );
}

#[test]
fn confidence_interval_requires_ordered_finite_bounds() {
    assert!(ConfidenceInterval::new(-1.0, 1.0).is_ok());
    assert!(ConfidenceInterval::new(1.0, -1.0).is_err());
    assert!(ConfidenceInterval::new(f64::NAN, 1.0).is_err());
}

#[test]
fn evidence_json_round_trip_retains_resource_and_negative_results() {
    let expected = evidence();
    let json = serde_json::to_string_pretty(&expected).unwrap();
    let restored: ComparisonEvidence = serde_json::from_str(&json).unwrap();

    restored.validate().unwrap();
    assert_eq!(restored, expected);
    assert!(json.contains("optimizer did not converge"));
    assert!(json.contains("logical_qubits"));
    assert!(json.contains("no claim of quantum advantage"));
}

#[test]
fn evidence_deserialization_rejects_tampered_derived_fields() {
    let mut invalid_interval = serde_json::to_value(evidence()).unwrap();
    invalid_interval["runs"][0]["confidence_interval"]["lower"] = serde_json::json!(2.0);
    invalid_interval["runs"][0]["confidence_interval"]["upper"] = serde_json::json!(1.0);
    assert!(serde_json::from_value::<ComparisonEvidence>(invalid_interval).is_err());

    let mut shuffled = serde_json::to_value(evidence()).unwrap();
    shuffled["runs"].as_array_mut().unwrap().swap(0, 1);
    assert!(serde_json::from_value::<ComparisonEvidence>(shuffled).is_err());
}

#[test]
fn simulator_timing_cannot_be_labeled_quantum_runtime_advantage() {
    let mut invalid = evidence();
    invalid.claims_quantum_runtime_advantage = true;
    assert!(invalid.validate().is_err());

    let mut hardware = evidence();
    hardware.contract.candidate.execution_target = ExecutionTarget::QuantumHardware;
    hardware.claims_quantum_runtime_advantage = true;
    hardware.validate().unwrap();
}
