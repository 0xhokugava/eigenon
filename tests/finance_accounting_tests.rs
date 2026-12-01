use eigenon::finance::FinanceError;
use eigenon::finance::accounting::{
    AllocationConstraints, CandidateEvaluation, OrderedAllocation, PortfolioSnapshot,
    PositionPrices, reconcile_transition, require_accounting_currency,
};
use eigenon::finance::value::{CurrencyCode, FinancialId, Money};
use std::collections::BTreeMap;

fn usd() -> CurrencyCode {
    CurrencyCode::new("USD").unwrap()
}

fn ids(values: &[&str]) -> Vec<FinancialId> {
    values
        .iter()
        .map(|value| FinancialId::new(*value).unwrap())
        .collect()
}

fn constraints() -> AllocationConstraints {
    AllocationConstraints {
        instrument_ids: ids(&["asset-a", "asset-b", "asset-c"]),
        budget: 1.0,
        lower_bounds: vec![0.0, 0.0, 0.0],
        upper_bounds: vec![1.0, 1.0, 1.0],
        max_cardinality: Some(2),
        allow_short: false,
        max_leverage: Some(1.0),
        tolerance: 1e-12,
    }
}

fn allocation(constraints: &AllocationConstraints, weights: &[f64]) -> OrderedAllocation {
    OrderedAllocation::new(constraints.instrument_ids.clone(), weights.to_vec()).unwrap()
}

#[test]
fn allocation_report_separates_each_feasibility_invariant() {
    let contract = constraints();
    let valid = contract
        .evaluate(&allocation(&contract, &[0.6, 0.4, 0.0]))
        .unwrap();
    assert!(valid.feasible);
    assert_eq!(valid.cardinality, 2);
    assert!((valid.leverage - 1.0).abs() < 1e-12);

    let invalid = contract
        .evaluate(&allocation(&contract, &[0.6, 0.3, 0.2]))
        .unwrap();
    assert!(!invalid.feasible);
    assert!(invalid.budget_residual > 0.0);
    assert!(invalid.cardinality_violation);
    assert!(invalid.leverage_violation);
}

#[test]
fn allocation_aggregate_overflow_is_rejected() {
    let contract = AllocationConstraints {
        instrument_ids: ids(&["asset-a"]),
        budget: -f64::MAX,
        lower_bounds: vec![-f64::MAX],
        upper_bounds: vec![f64::MAX],
        max_cardinality: None,
        allow_short: true,
        max_leverage: None,
        tolerance: 0.0,
    };
    assert!(
        contract
            .evaluate(&allocation(&contract, &[f64::MAX]))
            .is_err()
    );
}

#[test]
fn allocation_tolerance_cannot_disable_constraints() {
    let mut invalid = constraints();
    invalid.tolerance = f64::MAX;
    assert!(
        invalid
            .evaluate(&allocation(&invalid, &[100.0, -50.0, 0.0]))
            .is_err()
    );
}

#[test]
fn shorting_policy_and_bounds_are_explicit() {
    let contract = constraints();
    let report = contract
        .evaluate(&allocation(&contract, &[-0.1, 0.6, 0.5]))
        .unwrap();
    assert!(!report.feasible);
    assert!(report.short_violation);
    assert_eq!(report.bound_violations, vec![0]);

    let short_enabled = AllocationConstraints {
        instrument_ids: ids(&["asset-a", "asset-b"]),
        lower_bounds: vec![-1.0, -1.0],
        upper_bounds: vec![2.0, 2.0],
        allow_short: true,
        max_cardinality: None,
        max_leverage: Some(1.5),
        ..constraints()
    };
    assert!(
        short_enabled
            .evaluate(&allocation(&short_enabled, &[-0.25, 1.25]))
            .unwrap()
            .feasible
    );
}

#[test]
fn allocation_rejects_reordered_instrument_identifiers() {
    let contract = constraints();
    let reordered =
        OrderedAllocation::new(ids(&["asset-b", "asset-a", "asset-c"]), vec![0.4, 0.6, 0.0])
            .unwrap();

    assert!(matches!(
        contract.evaluate(&reordered),
        Err(FinanceError::ComparisonMismatch(_))
    ));
}

#[test]
fn binary_allocation_property_matches_budget_and_cardinality_definition() {
    let contract = AllocationConstraints {
        instrument_ids: ids(&["asset-a", "asset-b", "asset-c", "asset-d"]),
        budget: 2.0,
        lower_bounds: vec![0.0; 4],
        upper_bounds: vec![1.0; 4],
        max_cardinality: Some(2),
        allow_short: false,
        max_leverage: Some(2.0),
        tolerance: 0.0,
    };

    for mask in 0_u8..16 {
        let weights = (0..4)
            .map(|index| f64::from((mask >> index) & 1))
            .collect::<Vec<_>>();
        let selected = mask.count_ones() as usize;
        let report = contract.evaluate(&allocation(&contract, &weights)).unwrap();
        assert_eq!(report.feasible, selected == 2, "mask {mask:04b}");
        assert_eq!(report.cardinality, selected);
    }
}

#[test]
fn holdings_cash_transition_reconciles_costs_separately_from_turnover() {
    let order = ids(&["asset-a", "asset-b"]);
    let before = PortfolioSnapshot::new(
        order.clone(),
        vec![1.0, 2.0],
        Money::new(100.0, usd()).unwrap(),
    )
    .unwrap();
    let after = PortfolioSnapshot::new(
        order.clone(),
        vec![2.0, 1.0],
        Money::new(108.0, usd()).unwrap(),
    )
    .unwrap();
    let prices = PositionPrices::new(
        order,
        vec![
            Money::new(10.0, usd()).unwrap(),
            Money::new(20.0, usd()).unwrap(),
        ],
    )
    .unwrap();
    let report = reconcile_transition(
        &before,
        &after,
        &prices,
        Money::new(2.0, usd()).unwrap(),
        Money::new(0.0, usd()).unwrap(),
        1e-12,
    )
    .unwrap();

    assert!(report.self_financing);
    assert_eq!(report.gross_turnover.amount(), 30.0);
    assert_eq!(report.transaction_costs.amount(), 2.0);
    assert_eq!(report.cash_residual.amount(), 0.0);
}

#[test]
fn self_financing_property_holds_across_buy_and_sell_deltas() {
    let price = 7.5;
    let cost = 0.25;
    for delta in -10..=10 {
        let delta = f64::from(delta) / 2.0;
        let order = ids(&["asset-a"]);
        let before =
            PortfolioSnapshot::new(order.clone(), vec![10.0], Money::new(100.0, usd()).unwrap())
                .unwrap();
        let expected_cash = 100.0 - delta * price - cost;
        let after = PortfolioSnapshot::new(
            order.clone(),
            vec![10.0 + delta],
            Money::new(expected_cash, usd()).unwrap(),
        )
        .unwrap();
        let prices = PositionPrices::new(order, vec![Money::new(price, usd()).unwrap()]).unwrap();
        let report = reconcile_transition(
            &before,
            &after,
            &prices,
            Money::new(cost, usd()).unwrap(),
            Money::new(0.0, usd()).unwrap(),
            1e-12,
        )
        .unwrap();
        assert!(report.self_financing, "delta {delta}");
        assert!((report.gross_turnover.amount() - delta.abs() * price).abs() < 1e-12);
    }
}

#[test]
fn accounting_report_exposes_mismatch_instead_of_hiding_it() {
    let order = ids(&["asset-a"]);
    let before =
        PortfolioSnapshot::new(order.clone(), vec![0.0], Money::new(100.0, usd()).unwrap())
            .unwrap();
    let after =
        PortfolioSnapshot::new(order.clone(), vec![1.0], Money::new(95.0, usd()).unwrap()).unwrap();
    let prices = PositionPrices::new(order, vec![Money::new(10.0, usd()).unwrap()]).unwrap();
    let report = reconcile_transition(
        &before,
        &after,
        &prices,
        Money::new(0.0, usd()).unwrap(),
        Money::new(0.0, usd()).unwrap(),
        1e-12,
    )
    .unwrap();

    assert!(!report.self_financing);
    assert_eq!(report.cash_residual.amount(), 5.0);
    assert!(matches!(
        report.require_self_financing(1e-12),
        Err(FinanceError::AccountingMismatch { .. })
    ));
}

#[test]
fn accounting_rejects_currency_mismatch_and_negative_costs() {
    let order = ids(&["asset-a"]);
    let before =
        PortfolioSnapshot::new(order.clone(), vec![0.0], Money::new(100.0, usd()).unwrap())
            .unwrap();
    let after = PortfolioSnapshot::new(order.clone(), vec![0.0], Money::new(100.0, usd()).unwrap())
        .unwrap();
    let eur = CurrencyCode::new("EUR").unwrap();
    let eur_prices =
        PositionPrices::new(order.clone(), vec![Money::new(1.0, eur).unwrap()]).unwrap();

    assert!(matches!(
        reconcile_transition(
            &before,
            &after,
            &eur_prices,
            Money::new(0.0, usd()).unwrap(),
            Money::new(0.0, usd()).unwrap(),
            1e-12,
        ),
        Err(FinanceError::CurrencyMismatch { .. })
    ));
    let usd_prices = PositionPrices::new(order, vec![Money::new(1.0, usd()).unwrap()]).unwrap();
    assert!(
        reconcile_transition(
            &before,
            &after,
            &usd_prices,
            Money::new(-1.0, usd()).unwrap(),
            Money::new(0.0, usd()).unwrap(),
            1e-12,
        )
        .is_err()
    );
}

#[test]
fn accounting_rejects_reordered_instrument_identifiers() {
    let before = PortfolioSnapshot::new(
        ids(&["asset-a", "asset-b"]),
        vec![1.0, 2.0],
        Money::new(100.0, usd()).unwrap(),
    )
    .unwrap();
    let after = PortfolioSnapshot::new(
        ids(&["asset-a", "asset-b"]),
        vec![2.0, 1.0],
        Money::new(100.0, usd()).unwrap(),
    )
    .unwrap();
    let reordered_prices = PositionPrices::new(
        ids(&["asset-b", "asset-a"]),
        vec![
            Money::new(10.0, usd()).unwrap(),
            Money::new(20.0, usd()).unwrap(),
        ],
    )
    .unwrap();

    assert!(matches!(
        reconcile_transition(
            &before,
            &after,
            &reordered_prices,
            Money::new(0.0, usd()).unwrap(),
            Money::new(0.0, usd()).unwrap(),
            1e-12,
        ),
        Err(FinanceError::ComparisonMismatch(_))
    ));
}

#[test]
fn original_domain_candidate_evaluation_is_not_an_encoded_energy() {
    let feasible = CandidateEvaluation::new(
        "portfolio-7",
        0.031,
        BTreeMap::from([("budget".into(), 1e-14), ("cardinality".into(), 0.0)]),
        1e-12,
    )
    .unwrap();
    assert!(feasible.feasible);
    feasible.require_feasible().unwrap();

    let infeasible = CandidateEvaluation::new(
        "portfolio-8",
        0.04,
        BTreeMap::from([("budget".into(), 0.1)]),
        1e-12,
    )
    .unwrap();
    assert!(matches!(
        infeasible.require_feasible(),
        Err(FinanceError::InfeasibleCandidate)
    ));
}

#[test]
fn candidate_deserialization_cannot_forge_feasibility() {
    let valid = CandidateEvaluation::new(
        "portfolio-8",
        0.04,
        BTreeMap::from([("budget".into(), 0.1)]),
        1e-12,
    )
    .unwrap();
    let mut json = serde_json::to_value(valid).unwrap();
    json["feasible"] = serde_json::json!(true);

    assert!(serde_json::from_value::<CandidateEvaluation>(json).is_err());
}

#[test]
fn accounting_currency_helper_checks_complete_aggregate() {
    let values = [
        Money::new(1.0, usd()).unwrap(),
        Money::new(2.0, usd()).unwrap(),
    ];
    require_accounting_currency(&values, &usd()).unwrap();
    assert!(require_accounting_currency(&values, &CurrencyCode::new("EUR").unwrap()).is_err());
}
