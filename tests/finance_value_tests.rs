use eigenon::finance::FinanceError;
use eigenon::finance::distribution::{DiscreteDistribution, LossDistribution};
use eigenon::finance::matrix::{FinancialMatrix, MatrixKind};
use eigenon::finance::time::{TimeInterval, Timestamp, TransformationRecord};
use eigenon::finance::value::{
    Compounding, ConfidenceLevel, CurrencyCode, ExchangeRate, FinancialId, FinancialUnit, Horizon,
    MonetaryScale, Money, Probability, QuantileConvention, QuantileTail, Rate, RateBasis,
    ReturnConvention, ReturnValue,
};
use eigenon::finance::{MAX_FINANCE_JSON_BYTES, decode_json};
use std::collections::BTreeMap;

fn usd() -> CurrencyCode {
    CurrencyCode::new("USD").unwrap()
}

fn day() -> Horizon {
    Horizon::from_seconds(86_400).unwrap()
}

fn repair_record() -> TransformationRecord {
    let interval = TimeInterval::new(
        Timestamp::from_unix_seconds(10),
        Timestamp::from_unix_seconds(20),
    )
    .unwrap();
    TransformationRecord::new(
        "nearest_psd",
        interval,
        "sha256:input",
        BTreeMap::from([("method".to_string(), "higham".to_string())]),
        true,
    )
    .unwrap()
}

#[test]
fn identifiers_and_currencies_reject_ambiguous_values() {
    assert!(FinancialId::new("instrument-17").is_ok());
    assert!(FinancialId::new("   ").is_err());
    assert_eq!(usd().as_str(), "USD");
    assert!(CurrencyCode::new("usd").is_err());
    assert!(CurrencyCode::new("USDT").is_err());
}

#[test]
fn serde_cannot_bypass_validated_scalar_constructors() {
    assert!(serde_json::from_str::<CurrencyCode>("\"usd\"").is_err());
    assert!(serde_json::from_str::<Horizon>("0").is_err());
    assert!(serde_json::from_str::<Probability>("1.5").is_err());
    assert!(serde_json::from_str::<ConfidenceLevel>("1.0").is_err());
    assert!(
        serde_json::from_str::<Compounding>(r#"{"kind":"discrete","periods_per_year":0}"#).is_err()
    );
}

#[test]
fn untrusted_json_decoder_applies_a_total_input_limit() {
    let oversized = format!("\"{}\"", "x".repeat(MAX_FINANCE_JSON_BYTES));
    assert!(decode_json::<String>(&oversized).is_err());
}

#[test]
fn money_arithmetic_never_converts_currency_implicitly() {
    let dollars = Money::new(10.0, usd()).unwrap();
    let euros = Money::new(8.0, CurrencyCode::new("EUR").unwrap()).unwrap();

    let error = dollars.checked_add(&euros).unwrap_err();
    assert!(matches!(error, FinanceError::CurrencyMismatch { .. }));
    assert_eq!(
        dollars
            .checked_sub(&Money::new(3.0, usd()).unwrap())
            .unwrap()
            .amount(),
        7.0
    );
    let thousands = Money::with_scale(1.0, usd(), MonetaryScale::Thousands).unwrap();
    assert!(matches!(
        dollars.checked_add(&thousands),
        Err(FinanceError::ScaleMismatch { .. })
    ));
}

#[test]
fn exchange_rate_has_explicit_direction_and_observation_time() {
    let as_of = Timestamp::from_unix_seconds(1_700_000_000);
    let rate = ExchangeRate::new(usd(), CurrencyCode::new("EUR").unwrap(), 0.9, as_of).unwrap();

    let converted = rate.convert(&Money::new(100.0, usd()).unwrap()).unwrap();
    assert_eq!(converted.currency().as_str(), "EUR");
    assert!((converted.amount() - 90.0).abs() < 1e-12);
    assert_eq!(rate.as_of(), as_of);
    assert!(
        rate.convert(&Money::new(100.0, CurrencyCode::new("EUR").unwrap()).unwrap())
            .is_err()
    );
}

#[test]
fn return_rate_probability_and_confidence_conventions_are_validated() {
    assert!(ReturnValue::new(-1.0, ReturnConvention::Simple, day()).is_ok());
    assert!(ReturnValue::new(-1.01, ReturnConvention::Simple, day()).is_err());
    assert!(ReturnValue::new(-10.0, ReturnConvention::Logarithmic, day()).is_ok());

    assert!(
        Rate::new(
            0.05,
            RateBasis::Annualized,
            Compounding::Discrete(12),
            day()
        )
        .is_ok()
    );
    assert!(Rate::new(0.05, RateBasis::Periodic, Compounding::Discrete(0), day()).is_err());
    assert_eq!(Probability::new(1.0).unwrap().get(), 1.0);
    assert!(Probability::new(-f64::EPSILON).is_err());
    assert!(ConfidenceLevel::new(0.95).is_ok());
    assert!(ConfidenceLevel::new(1.0).is_err());
    let quantile = QuantileConvention {
        level: ConfidenceLevel::new(0.99).unwrap(),
        tail: QuantileTail::Upper,
    };
    assert_eq!(quantile.tail, QuantileTail::Upper);
}

#[test]
fn covariance_requires_ordered_unique_ids_symmetry_and_psd() {
    let covariance = FinancialMatrix::covariance(
        vec!["asset-b".into(), "asset-a".into()],
        vec![vec![1.0, 0.25], vec![0.25, 2.0]],
        1e-12,
        None,
    )
    .unwrap();
    assert_eq!(covariance.identifiers(), &["asset-b", "asset-a"]);
    assert_eq!(covariance.kind(), MatrixKind::Covariance);

    assert!(
        FinancialMatrix::covariance(
            vec!["a".into(), "a".into()],
            vec![vec![1.0, 0.0], vec![0.0, 1.0]],
            1e-12,
            None,
        )
        .is_err()
    );
    assert!(
        FinancialMatrix::covariance(
            vec!["a".into(), "b".into()],
            vec![vec![1.0, 0.1], vec![0.2, 1.0]],
            1e-12,
            None,
        )
        .is_err()
    );
    assert!(matches!(
        FinancialMatrix::covariance(
            vec!["a".into(), "b".into()],
            vec![vec![1.0, 2.0], vec![2.0, 1.0]],
            1e-12,
            None,
        ),
        Err(FinanceError::MatrixNotPositiveSemidefinite { .. })
    ));
}

#[test]
fn semidefinite_singular_matrix_is_accepted_without_repair() {
    let matrix = FinancialMatrix::covariance(
        vec!["a".into(), "b".into()],
        vec![vec![1.0, 1.0], vec![1.0, 1.0]],
        1e-12,
        None,
    )
    .unwrap();

    assert!(matrix.repair().is_none());
}

#[test]
fn psd_validation_handles_badly_scaled_pivots_and_nonfinite_intermediates() {
    let scaled = FinancialMatrix::covariance(
        vec!["a".into(), "b".into()],
        vec![vec![1e-12, 1e-6], vec![1e-6, 1.0]],
        1e-12,
        None,
    )
    .unwrap();
    assert_eq!(scaled.values()[0][0], 1e-12);

    let minimum_positive = f64::from_bits(1);
    assert!(
        FinancialMatrix::covariance(
            vec!["a".into(), "b".into(), "c".into()],
            vec![
                vec![minimum_positive, 0.0, f64::MAX],
                vec![0.0, 1.0, 0.0],
                vec![f64::MAX, 0.0, 1.0],
            ],
            0.0,
            None,
        )
        .is_err()
    );
}

#[test]
fn correlation_checks_diagonal_range_and_psd() {
    assert!(
        FinancialMatrix::correlation(
            vec!["a".into(), "b".into()],
            vec![vec![1.0, -0.5], vec![-0.5, 1.0]],
            1e-12,
            None,
        )
        .is_ok()
    );
    assert!(
        FinancialMatrix::correlation(
            vec!["a".into(), "b".into()],
            vec![vec![0.99, 0.0], vec![0.0, 1.0]],
            1e-12,
            None,
        )
        .is_err()
    );
    assert!(
        FinancialMatrix::correlation(
            vec!["a".into(), "b".into()],
            vec![vec![1.0, 1.01], vec![1.01, 1.0]],
            1e-12,
            None,
        )
        .is_err()
    );
}

#[test]
fn repaired_matrix_preserves_auditable_provenance_in_json() {
    let matrix = FinancialMatrix::covariance(
        vec!["a".into()],
        vec![vec![1.0]],
        1e-12,
        Some(repair_record()),
    )
    .unwrap();
    let json = serde_json::to_string(&matrix).unwrap();
    let restored: FinancialMatrix = serde_json::from_str(&json).unwrap();

    restored.validate().unwrap();
    assert_eq!(restored, matrix);
    assert!(json.contains("nearest_psd"));
    assert!(json.contains("\"is_repair\":true"));
}

#[test]
fn matrix_deserialization_revalidates_invariants() {
    let matrix =
        FinancialMatrix::covariance(vec!["a".into()], vec![vec![1.0]], 1e-12, None).unwrap();
    let mut json = serde_json::to_value(matrix).unwrap();
    json["values"][0][0] = serde_json::json!(-1.0);

    assert!(serde_json::from_value::<FinancialMatrix>(json).is_err());
}

#[test]
fn distribution_rejects_nonfinite_negative_or_unnormalized_mass() {
    let unit = FinancialUnit::currency(usd(), MonetaryScale::Units);
    assert!(
        DiscreteDistribution::new(
            vec![0.0, 10.0],
            vec![0.25, 0.75],
            unit.clone(),
            day(),
            1e-12,
            None,
        )
        .is_ok()
    );
    assert!(
        DiscreteDistribution::new(
            vec![0.0, 10.0],
            vec![0.25, 0.70],
            unit.clone(),
            day(),
            1e-12,
            None,
        )
        .is_err()
    );
    assert!(
        DiscreteDistribution::new(vec![0.0, 10.0], vec![-0.1, 1.1], unit, day(), 1e-12, None,)
            .is_err()
    );
    assert!(
        DiscreteDistribution::new(
            vec![0.0],
            vec![0.0],
            FinancialUnit::Fraction,
            day(),
            f64::MAX,
            None,
        )
        .is_err()
    );
}

#[test]
fn loss_distribution_rejects_negative_support_and_records_horizon() {
    assert!(
        LossDistribution::new(
            vec![-1.0, 2.0],
            vec![0.5, 0.5],
            FinancialUnit::currency(usd(), MonetaryScale::Units),
            day(),
            1e-12,
            None,
        )
        .is_err()
    );

    let losses = LossDistribution::new(
        vec![0.0, 2.0],
        vec![0.5, 0.5],
        FinancialUnit::currency(usd(), MonetaryScale::Units),
        day(),
        1e-12,
        Some(repair_record()),
    )
    .unwrap();
    assert_eq!(losses.distribution().horizon(), day());
    assert!(losses.distribution().transformation().is_some());
}

#[test]
fn distribution_deserialization_does_not_renormalize_invalid_mass() {
    let valid = DiscreteDistribution::new(
        vec![0.0, 1.0],
        vec![0.5, 0.5],
        FinancialUnit::Fraction,
        day(),
        1e-12,
        None,
    )
    .unwrap();
    let mut json = serde_json::to_value(valid).unwrap();
    json["probabilities"][1] = serde_json::json!(0.4);

    assert!(serde_json::from_value::<DiscreteDistribution>(json).is_err());
}
