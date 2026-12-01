use eigenon::finance::FinanceError;
use eigenon::finance::time::{
    DataProvenance, DatasetContract, FeatureAvailability, FinancialTimeline, TemporalSplit,
    TimeInterval, Timestamp, TransformationRecord,
};
use std::collections::BTreeMap;

fn timestamp(value: i64) -> Timestamp {
    Timestamp::from_unix_seconds(value)
}

fn interval(start: i64, end: i64) -> TimeInterval {
    TimeInterval::new(timestamp(start), timestamp(end)).unwrap()
}

fn split() -> TemporalSplit {
    TemporalSplit::new(interval(0, 100), interval(100, 150), interval(160, 220)).unwrap()
}

fn provenance() -> DataProvenance {
    DataProvenance::new(
        "committed synthetic fixture",
        "CC0-1.0",
        "sha256:0123456789",
        "1",
        "credit-fixture-v1",
    )
    .unwrap()
}

fn transformation(fit_interval: TimeInterval) -> TransformationRecord {
    TransformationRecord::new(
        "z_score",
        fit_interval,
        "sha256:training",
        BTreeMap::from([("ddof".into(), "0".into())]),
        false,
    )
    .unwrap()
}

fn contract() -> DatasetContract {
    DatasetContract {
        provenance: provenance(),
        split: split(),
        decision_time: timestamp(170),
        features: vec![
            FeatureAvailability::new("balance", timestamp(160)).unwrap(),
            FeatureAvailability::new("prior_default", timestamp(170)).unwrap(),
        ],
        transformations: vec![transformation(interval(0, 100))],
        universe_policy: "point-in-time eligible accounts, including closed accounts".into(),
        data_policy: "fixture has no missing values; USD; no corporate actions".into(),
    }
}

#[test]
fn time_intervals_are_half_open_and_adjacent_splits_do_not_overlap() {
    assert!(!interval(0, 10).overlaps(interval(10, 20)));
    assert!(interval(0, 11).overlaps(interval(10, 20)));
    assert!(TimeInterval::new(timestamp(10), timestamp(10)).is_err());
    assert!(split().train.contains_interval(interval(0, 100)));
}

#[test]
fn temporal_split_rejects_overlap_and_reordering() {
    assert!(matches!(
        TemporalSplit::new(interval(0, 101), interval(100, 150), interval(160, 200)),
        Err(FinanceError::OverlappingSplits { .. })
    ));
    assert!(matches!(
        TemporalSplit::new(interval(100, 120), interval(0, 50), interval(200, 220)),
        Err(FinanceError::InvalidTimeOrder(_))
    ));
}

#[test]
fn dataset_contract_allows_features_available_at_decision_boundary() {
    contract().validate().unwrap();
}

#[test]
fn dataset_contract_rejects_feature_available_after_decision() {
    let mut invalid = contract();
    invalid
        .features
        .push(FeatureAvailability::new("future_chargeback", timestamp(171)).unwrap());

    assert!(matches!(
        invalid.validate(),
        Err(FinanceError::FutureFeature(name)) if name == "future_chargeback"
    ));
}

#[test]
fn dataset_contract_rejects_preprocessing_fit_on_validation_or_test() {
    for leaked_interval in [interval(50, 101), interval(100, 150), interval(160, 200)] {
        let mut invalid = contract();
        invalid.transformations = vec![transformation(leaked_interval)];
        assert!(matches!(
            invalid.validate(),
            Err(FinanceError::PreprocessingLeakage(name)) if name == "z_score"
        ));
    }
}

#[test]
fn dataset_contract_revalidates_split_and_requires_held_out_decision_time() {
    let mut reordered = contract();
    reordered.split = TemporalSplit {
        train: interval(100, 150),
        validation: interval(0, 50),
        test: interval(160, 220),
    };
    assert!(reordered.validate().is_err());

    let mut early_decision = contract();
    early_decision.decision_time = timestamp(150);
    assert!(early_decision.validate().is_err());

    let json = serde_json::to_string(&early_decision).unwrap();
    assert!(DatasetContract::from_json(&json).is_err());
}

#[test]
fn temporal_types_reject_invalid_json_boundaries() {
    assert!(serde_json::from_str::<TimeInterval>(r#"{"start":10,"end":10}"#).is_err());
    assert!(
        serde_json::from_str::<TemporalSplit>(
            r#"{
            "train":{"start":100,"end":150},
            "validation":{"start":0,"end":50},
            "test":{"start":160,"end":220}
        }"#
        )
        .is_err()
    );
}

#[test]
fn dataset_contract_requires_provenance_and_handling_policies() {
    let mut invalid = contract();
    invalid.provenance.license.clear();
    assert!(invalid.validate().is_err());

    let mut invalid = contract();
    invalid.universe_policy.clear();
    assert!(invalid.validate().is_err());

    let mut invalid = contract();
    invalid.data_policy.clear();
    assert!(invalid.validate().is_err());
}

#[test]
fn dataset_contract_json_round_trip_preserves_fit_boundaries() {
    let expected = contract();
    let json = serde_json::to_string_pretty(&expected).unwrap();
    let restored: DatasetContract = serde_json::from_str(&json).unwrap();

    restored.validate().unwrap();
    assert_eq!(restored, expected);
    assert!(json.contains("fit_interval"));
    assert!(json.contains("decision_time"));
}

#[test]
fn financial_timeline_makes_every_domain_boundary_explicit() {
    let valid = FinancialTimeline {
        observation: interval(0, 100),
        decision_at: timestamp(100),
        settlement_at: timestamp(102),
        maturity_at: Some(timestamp(200)),
        label_window: Some(interval(110, 150)),
        loss_window: Some(interval(102, 200)),
    };
    valid.validate().unwrap();

    let mut invalid = valid.clone();
    invalid.observation = interval(0, 101);
    assert!(invalid.validate().is_err());

    let mut invalid = valid.clone();
    invalid.settlement_at = timestamp(99);
    assert!(invalid.validate().is_err());

    let mut invalid = valid.clone();
    invalid.maturity_at = Some(timestamp(101));
    assert!(invalid.validate().is_err());

    let mut invalid = valid;
    invalid.loss_window = Some(interval(99, 150));
    assert!(invalid.validate().is_err());
}
