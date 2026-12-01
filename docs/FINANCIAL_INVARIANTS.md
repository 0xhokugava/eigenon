# Financial Experiment Invariants

Eigenon's `finance` module defines reusable contracts for financial research.
It does not implement investment, lending, fraud, pricing, or compliance
decisions. Its purpose is to make the meaning and evidence of a future domain
adapter explicit enough to reproduce, audit, and compare.

These contracts complement the generic experiment harness. The harness owns
seeded execution and raw result records; the finance module owns domain units,
time boundaries, leakage rules, numerical validity, accounting reconciliation,
and baseline fairness.

## Scope and safety boundary

The module works on in-memory values and committed or locally supplied data.
It performs no network access and has no live-data connector. A financial
experiment must record source, license, checksum, schema version, and fixture
identifier in `DataProvenance`. Production trading, credit, fraud, AML, or
regulatory decisions remain out of scope.

At an untrusted JSON boundary, use `finance::decode_json` or the type-specific
`from_json` helpers. They reject inputs above 16 MiB before parsing. Validated
deserialization additionally bounds matrices, distributions, dataset metadata,
and evidence grids while routing invariant-bearing values through their checked
constructors. Direct deserializer use is intended only when the caller already
enforces an equivalent total-byte limit.

Validation never silently:

* converts a currency or monetary scale;
* annualizes a rate or converts simple and logarithmic returns;
* clips a correlation;
* repairs a covariance matrix;
* renormalizes probability mass;
* moves an observation across a temporal boundary; or
* treats an encoded Hamiltonian energy as a financial objective.

If an upstream process performs a transformation or repair, it must supply a
`TransformationRecord` containing the fit interval, input checksum, parameters,
and repair flag.

## Values, units, and horizons

`CurrencyCode` requires three uppercase ASCII letters. `Money` always records
both currency and magnitude (`units`, `thousands`, or `millions`). Arithmetic
requires both fields to match. Cross-currency conversion requires a directional
`ExchangeRate` with base currency, quote currency, positive rate, and `as_of`
timestamp.

```rust
use eigenon::finance::time::Timestamp;
use eigenon::finance::value::{CurrencyCode, ExchangeRate, Money};

let usd = CurrencyCode::new("USD")?;
let eur = CurrencyCode::new("EUR")?;
let rate = ExchangeRate::new(
    usd.clone(),
    eur,
    0.9,
    Timestamp::from_unix_seconds(1_700_000_000),
)?;
let converted = rate.convert(&Money::new(100.0, usd)?)?;
assert_eq!(converted.amount(), 90.0);
# Ok::<(), eigenon::finance::FinanceError>(())
```

`ReturnValue` distinguishes simple and logarithmic returns. `Rate` records
periodic versus annualized basis, compounding, and the horizon to which the
number applies. `Probability` is in `[0, 1]`; `ConfidenceLevel` is in `(0, 1)`;
`QuantileConvention` additionally records lower- or upper-tail interpretation.

All `Horizon` values are positive whole seconds. A domain adapter should name
what each horizon means instead of relying only on its duration.
`FinancialTimeline` explicitly separates observation, decision, settlement,
maturity, label, and loss boundaries.

## Time and leakage

`TimeInterval` is half-open: `[start, end)`. Adjacent intervals do not overlap.
`TemporalSplit` requires chronological, non-overlapping train, validation, and
test intervals; gaps are allowed.

`DatasetContract::validate` rejects:

* a feature whose `available_at` is later than `decision_time`;
* a transformation not fitted entirely inside the training interval;
* incomplete data provenance;
* an unspecified universe/survivorship policy; or
* an unspecified missing-data, outlier, corporate-action, and currency policy.

Normalization, PCA, resampling, feature selection, thresholds, hyperparameters,
and data repairs should each be represented by a `TransformationRecord`. The
record says which exact interval fitted the step, rather than merely labelling
it "training data".

## Matrices and distributions

`FinancialMatrix` preserves the caller's identifier order and requires unique,
non-empty identifiers. Covariance and correlation matrices must be square,
finite, symmetric within an explicit tolerance, and positive semidefinite.
Covariance diagonals must be non-negative. Correlation diagonals must equal one
and all entries must lie in `[-1, 1]`, within tolerance.

The PSD check is a semidefinite Cholesky-style validation. It accepts singular
PSD matrices and rejects negative pivots. It does not repair input. Callers that
use an explicit nearest-PSD or shrinkage procedure attach its
`TransformationRecord` to the validated result.

The cubic PSD validator accepts at most 512 rows. All numeric tolerances are
finite and restricted to `[0, 1e-6]`, so an untrusted record cannot disable
matrix, probability, feasibility, or accounting checks with an arbitrarily
large tolerance.

`DiscreteDistribution` requires finite outcomes, finite non-negative mass, a
matching outcome/probability length, and total mass within `1 +/- tolerance`.
`LossDistribution` additionally requires non-negative outcomes. Both record
unit and horizon, and neither renormalizes automatically.

## Feasibility and accounting

`AllocationConstraints` checks:

* budget equality within tolerance;
* inclusive lower and upper bounds;
* shorting policy;
* maximum active-position cardinality; and
* maximum gross leverage.

Bounds and weights follow an explicit, unique instrument identifier order.

It returns a `FeasibilityReport` with each residual or violation separately.
This is suitable for validating a decoded quantum, hybrid, or classical
candidate in the original financial domain.

`reconcile_transition` evaluates holdings and cash together. Given before/after
holdings, prices, costs, and external cash flow, it computes:

```text
expected cash after
  = cash before
  - signed trade value
  - transaction costs
  + external flow
```

Gross turnover is reported separately from costs. `AccountingReport` exposes
the cash residual and can return a typed error through
`require_self_financing`. All monetary inputs must share currency and scale.
Before/after holdings and prices must also carry exactly the same ordered
instrument identifiers; equal-length reordered vectors are rejected.

`CandidateEvaluation` stores a recomputed original-domain objective and named
constraint residuals. It must not be populated from an encoded Ising/QUBO
energy without decoding and domain recomputation.

## Fair comparison and evidence

`ComparisonContract` centralizes the frozen instance, information set,
financial objective, constraints, cost model, unit, and horizon. Every study
must name:

1. the quantum or hybrid candidate;
2. a controlled classical baseline using the same sample and feature counts;
3. an unrestricted strong classical baseline under its ordinary setup;
4. tuning/search budgets and stopping rules; and
5. unique seeds and repeat count.

`ComparisonEvidence` requires the complete approach/seed/repeat grid. Failed
runs are records, not dropped observations. A successful run must have a finite
objective; a failed run must have a non-empty reason and no objective.
Runs must appear in deterministic approach, seed, then repeat order, and a
single record is capped at 100,000 runs.

Timings separate encoding, algorithm, execution, and end-to-end boundaries.
Resource evidence separately records logical qubits, gates, circuit depth,
objective evaluations, and samples or shots. Statevector simulator runtime by
itself is not evidence of quantum advantage; conclusions must state the actual
scope of the experiment.

## Validation tests

The finance tests include deterministic enumeration over binary allocations,
buy/sell self-financing transitions, boundary timestamps, singular PSD
matrices, invalid probability mass, repair provenance, full comparison grids,
and preserved failed runs:

```bash
cargo test --test finance_value_tests
cargo test --test finance_data_tests
cargo test --test finance_accounting_tests
cargo test --test finance_evidence_tests
```

No benchmark is added for these contracts: this change establishes correctness
and evidence semantics rather than a performance-sensitive algorithm. Future
domain algorithms should benchmark encoding, algorithm, execution, and
end-to-end time separately under the comparison contract.
