//! Fair-comparison contracts and evidence records for financial experiments.

use super::bounded::{BoundedString, BoundedVec};
use super::error::{FinanceError, require_finite, require_non_empty};
use super::value::FinancialUnit;
use super::value::Horizon;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Maximum number of independent seeds in one evidence contract.
pub const MAX_COMPARISON_SEEDS: usize = 10_000;
/// Maximum repeat count per approach/seed pair.
pub const MAX_COMPARISON_REPEATS: usize = 10_000;
/// Maximum complete run grid accepted by one evidence record.
pub const MAX_EVIDENCE_RUNS: usize = 100_000;

/// Role played by an approach in a comparison.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ApproachRole {
    /// Quantum circuit or algorithm.
    Quantum,
    /// Hybrid quantum-classical workflow.
    Hybrid,
    /// Classical baseline constrained to matching features and samples.
    ClassicalControlled,
    /// Strong classical baseline allowed its normal feature and resource set.
    ClassicalUnrestricted,
}

/// Execution environment whose timing is recorded for an approach.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionTarget {
    /// Conventional local or remote CPU execution.
    ClassicalCpu,
    /// Classical statevector simulation of a quantum circuit.
    StatevectorSimulator,
    /// Execution on quantum hardware.
    QuantumHardware,
}

/// Recorded data and tuning budget for one approach.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(try_from = "ApproachBudgetRaw")]
pub struct ApproachBudget {
    /// Stable approach name used by run evidence.
    pub name: String,
    /// Comparison role.
    pub role: ApproachRole,
    /// Environment that produces the recorded execution timing.
    pub execution_target: ExecutionTarget,
    /// Number of samples available to the approach.
    pub sample_count: usize,
    /// Number of input features available to the approach.
    pub feature_count: usize,
    /// Maximum number of tuning or search trials.
    pub tuning_trials: usize,
    /// Frozen stopping-rule description.
    pub stopping_rule: String,
}

#[derive(Deserialize)]
struct ApproachBudgetRaw {
    name: BoundedString<4_096>,
    role: ApproachRole,
    execution_target: ExecutionTarget,
    sample_count: usize,
    feature_count: usize,
    tuning_trials: usize,
    stopping_rule: BoundedString<65_536>,
}

impl TryFrom<ApproachBudgetRaw> for ApproachBudget {
    type Error = FinanceError;

    fn try_from(value: ApproachBudgetRaw) -> Result<Self, Self::Error> {
        let result = Self {
            name: value.name.into_string(),
            role: value.role,
            execution_target: value.execution_target,
            sample_count: value.sample_count,
            feature_count: value.feature_count,
            tuning_trials: value.tuning_trials,
            stopping_rule: value.stopping_rule.into_string(),
        };
        result.validate()?;
        Ok(result)
    }
}

impl ApproachBudget {
    /// Validates required names, resources, and stopping rule.
    pub fn validate(&self) -> Result<(), FinanceError> {
        require_non_empty(&self.name, "approach name")?;
        require_non_empty(&self.stopping_rule, "stopping rule")?;
        if self.sample_count == 0 {
            return Err(FinanceError::InvalidValue {
                field: "sample count",
                reason: "must be greater than zero",
            });
        }
        if self.feature_count == 0 {
            return Err(FinanceError::InvalidValue {
                field: "feature count",
                reason: "must be greater than zero",
            });
        }
        if self.tuning_trials == 0 {
            return Err(FinanceError::InvalidValue {
                field: "tuning trials",
                reason: "must be greater than zero",
            });
        }
        Ok(())
    }
}

/// Shared information, objective, constraints, units, and cost assumptions.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(try_from = "ComparisonIdentityRaw")]
pub struct ComparisonIdentity {
    /// Frozen problem-instance checksum or identifier.
    pub instance_id: String,
    /// Frozen information-set identifier.
    pub information_set_id: String,
    /// Original-domain objective identifier.
    pub objective_id: String,
    /// Constraint-set identifier.
    pub constraints_id: String,
    /// Transaction-cost or loss-cost model identifier.
    pub cost_model_id: String,
    /// Objective/output unit.
    pub unit: FinancialUnit,
    /// Objective/output horizon.
    pub horizon: Horizon,
}

#[derive(Deserialize)]
struct ComparisonIdentityRaw {
    instance_id: BoundedString<4_096>,
    information_set_id: BoundedString<4_096>,
    objective_id: BoundedString<4_096>,
    constraints_id: BoundedString<4_096>,
    cost_model_id: BoundedString<4_096>,
    unit: FinancialUnit,
    horizon: Horizon,
}

impl TryFrom<ComparisonIdentityRaw> for ComparisonIdentity {
    type Error = FinanceError;

    fn try_from(value: ComparisonIdentityRaw) -> Result<Self, Self::Error> {
        let result = Self {
            instance_id: value.instance_id.into_string(),
            information_set_id: value.information_set_id.into_string(),
            objective_id: value.objective_id.into_string(),
            constraints_id: value.constraints_id.into_string(),
            cost_model_id: value.cost_model_id.into_string(),
            unit: value.unit,
            horizon: value.horizon,
        };
        result.validate()?;
        Ok(result)
    }
}

impl ComparisonIdentity {
    /// Validates the stable identifiers shared by all approaches.
    pub fn validate(&self) -> Result<(), FinanceError> {
        require_non_empty(&self.instance_id, "instance identifier")?;
        require_non_empty(&self.information_set_id, "information-set identifier")?;
        require_non_empty(&self.objective_id, "objective identifier")?;
        require_non_empty(&self.constraints_id, "constraints identifier")?;
        require_non_empty(&self.cost_model_id, "cost-model identifier")?;
        self.unit.validate()?;
        self.horizon.validate()
    }
}

/// Frozen design for a fair quantum/hybrid versus classical comparison.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(try_from = "ComparisonContractRaw")]
pub struct ComparisonContract {
    /// Shared study identity.
    pub identity: ComparisonIdentity,
    /// Quantum or hybrid approach under study.
    pub candidate: ApproachBudget,
    /// Classical baseline with matching sample and feature access.
    pub controlled_baseline: ApproachBudget,
    /// Strong classical baseline under its ordinary setup.
    pub unrestricted_baseline: ApproachBudget,
    /// Ordered, unique run seeds.
    pub seeds: Vec<u64>,
    /// Required independent repeats for each approach/seed pair.
    pub repeats: usize,
}

#[derive(Deserialize)]
struct ComparisonContractRaw {
    identity: ComparisonIdentity,
    candidate: ApproachBudget,
    controlled_baseline: ApproachBudget,
    unrestricted_baseline: ApproachBudget,
    seeds: BoundedVec<u64, MAX_COMPARISON_SEEDS>,
    repeats: usize,
}

impl TryFrom<ComparisonContractRaw> for ComparisonContract {
    type Error = FinanceError;

    fn try_from(value: ComparisonContractRaw) -> Result<Self, Self::Error> {
        let result = Self {
            identity: value.identity,
            candidate: value.candidate,
            controlled_baseline: value.controlled_baseline,
            unrestricted_baseline: value.unrestricted_baseline,
            seeds: value.seeds.into_vec(),
            repeats: value.repeats,
        };
        result.validate()?;
        Ok(result)
    }
}

impl ComparisonContract {
    /// Validates baseline roles and matched controlled information access.
    pub fn validate(&self) -> Result<(), FinanceError> {
        self.identity.validate()?;
        self.candidate.validate()?;
        self.controlled_baseline.validate()?;
        self.unrestricted_baseline.validate()?;
        if !matches!(
            self.candidate.role,
            ApproachRole::Quantum | ApproachRole::Hybrid
        ) {
            return Err(FinanceError::ComparisonMismatch(
                "candidate must be quantum or hybrid",
            ));
        }
        if self.controlled_baseline.role != ApproachRole::ClassicalControlled {
            return Err(FinanceError::ComparisonMismatch(
                "controlled baseline has the wrong role",
            ));
        }
        if self.unrestricted_baseline.role != ApproachRole::ClassicalUnrestricted {
            return Err(FinanceError::ComparisonMismatch(
                "unrestricted baseline has the wrong role",
            ));
        }
        if self.candidate.sample_count != self.controlled_baseline.sample_count {
            return Err(FinanceError::ComparisonMismatch(
                "controlled baseline must use the candidate sample count",
            ));
        }
        if self.candidate.feature_count != self.controlled_baseline.feature_count {
            return Err(FinanceError::ComparisonMismatch(
                "controlled baseline must use the candidate feature count",
            ));
        }
        if self.candidate.tuning_trials != self.controlled_baseline.tuning_trials {
            return Err(FinanceError::ComparisonMismatch(
                "controlled baseline must use the candidate tuning-trial budget",
            ));
        }
        let names = [
            self.candidate.name.as_str(),
            self.controlled_baseline.name.as_str(),
            self.unrestricted_baseline.name.as_str(),
        ];
        if names.iter().collect::<BTreeSet<_>>().len() != names.len() {
            return Err(FinanceError::ComparisonMismatch(
                "approach names must be unique",
            ));
        }
        if self.seeds.is_empty() {
            return Err(FinanceError::ComparisonMismatch(
                "at least one seed is required",
            ));
        }
        if self.seeds.len() > MAX_COMPARISON_SEEDS {
            return Err(FinanceError::ComparisonMismatch(
                "seed count exceeds the evidence safety limit",
            ));
        }
        if self.seeds.iter().collect::<BTreeSet<_>>().len() != self.seeds.len() {
            return Err(FinanceError::ComparisonMismatch("seeds must be unique"));
        }
        if self.repeats == 0 {
            return Err(FinanceError::ComparisonMismatch(
                "repeat count must be greater than zero",
            ));
        }
        if self.repeats > MAX_COMPARISON_REPEATS {
            return Err(FinanceError::ComparisonMismatch(
                "repeat count exceeds the evidence safety limit",
            ));
        }
        let run_count = self
            .approach_names()
            .len()
            .checked_mul(self.seeds.len())
            .and_then(|count| count.checked_mul(self.repeats))
            .ok_or(FinanceError::ComparisonMismatch(
                "required evidence grid is too large",
            ))?;
        if run_count > MAX_EVIDENCE_RUNS {
            return Err(FinanceError::ComparisonMismatch(
                "required evidence grid exceeds the safety limit",
            ));
        }
        Ok(())
    }

    fn approach_names(&self) -> [&str; 3] {
        [
            &self.candidate.name,
            &self.controlled_baseline.name,
            &self.unrestricted_baseline.name,
        ]
    }
}

/// Explicit timing boundaries for one experiment run.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(try_from = "TimingBreakdownRaw")]
pub struct TimingBreakdown {
    /// Domain-to-encoding time.
    pub encoding_ns: u64,
    /// Algorithm time excluding encoding and reporting.
    pub algorithm_ns: u64,
    /// Simulator or hardware-provider execution time.
    pub execution_ns: u64,
    /// Complete user-visible run time.
    pub end_to_end_ns: u64,
}

#[derive(Deserialize)]
struct TimingBreakdownRaw {
    encoding_ns: u64,
    algorithm_ns: u64,
    execution_ns: u64,
    end_to_end_ns: u64,
}

impl TryFrom<TimingBreakdownRaw> for TimingBreakdown {
    type Error = FinanceError;

    fn try_from(value: TimingBreakdownRaw) -> Result<Self, Self::Error> {
        let result = Self {
            encoding_ns: value.encoding_ns,
            algorithm_ns: value.algorithm_ns,
            execution_ns: value.execution_ns,
            end_to_end_ns: value.end_to_end_ns,
        };
        result.validate()?;
        Ok(result)
    }
}

impl TimingBreakdown {
    /// Requires every component boundary to fit within end-to-end time.
    /// Components are not summed because some profilers may report nested spans.
    pub fn validate(&self) -> Result<(), FinanceError> {
        if self.encoding_ns > self.end_to_end_ns
            || self.algorithm_ns > self.end_to_end_ns
            || self.execution_ns > self.end_to_end_ns
        {
            Err(FinanceError::InvalidValue {
                field: "timing breakdown",
                reason: "each component must not exceed end-to-end time",
            })
        } else {
            Ok(())
        }
    }
}

/// Quantum and classical resource counts reported separately from timing.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct ResourceCounts {
    /// Logical qubits, when applicable.
    pub logical_qubits: Option<usize>,
    /// Circuit gate count, when applicable.
    pub gate_count: Option<usize>,
    /// Circuit depth, when applicable.
    pub circuit_depth: Option<usize>,
    /// Objective evaluations.
    pub objective_evaluations: usize,
    /// Samples or shots consumed.
    pub samples_consumed: usize,
}

/// A finite confidence interval for a reported scalar metric.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(try_from = "ConfidenceIntervalRaw")]
pub struct ConfidenceInterval {
    /// Inclusive lower endpoint.
    pub lower: f64,
    /// Inclusive upper endpoint.
    pub upper: f64,
}

#[derive(Deserialize)]
struct ConfidenceIntervalRaw {
    lower: f64,
    upper: f64,
}

impl TryFrom<ConfidenceIntervalRaw> for ConfidenceInterval {
    type Error = FinanceError;

    fn try_from(value: ConfidenceIntervalRaw) -> Result<Self, Self::Error> {
        Self::new(value.lower, value.upper)
    }
}

impl ConfidenceInterval {
    /// Validates finite ordered endpoints.
    pub fn new(lower: f64, upper: f64) -> Result<Self, FinanceError> {
        require_finite(lower, "confidence interval lower bound")?;
        require_finite(upper, "confidence interval upper bound")?;
        if lower > upper {
            Err(FinanceError::InvalidValue {
                field: "confidence interval",
                reason: "lower bound must not exceed upper bound",
            })
        } else {
            Ok(Self { lower, upper })
        }
    }

    /// Revalidates deserialized endpoints.
    pub fn validate(self) -> Result<(), FinanceError> {
        Self::new(self.lower, self.upper).map(|_| ())
    }
}

/// Success or preserved failure from one run.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", tag = "status", content = "reason")]
#[serde(try_from = "RunStatusRaw")]
pub enum RunStatus {
    /// Run completed and its objective is available.
    Succeeded,
    /// Run failed; the reason remains part of aggregate evidence.
    Failed(String),
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case", tag = "status", content = "reason")]
enum RunStatusRaw {
    Succeeded,
    Failed(BoundedString<4_096>),
}

impl TryFrom<RunStatusRaw> for RunStatus {
    type Error = FinanceError;

    fn try_from(value: RunStatusRaw) -> Result<Self, Self::Error> {
        match value {
            RunStatusRaw::Succeeded => Ok(Self::Succeeded),
            RunStatusRaw::Failed(reason) => {
                let reason = reason.into_string();
                require_non_empty(&reason, "failure reason")?;
                Ok(Self::Failed(reason))
            }
        }
    }
}

/// Evidence for one approach, seed, and repeat.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(try_from = "RunEvidenceRaw")]
pub struct RunEvidence {
    /// Approach name from the contract.
    pub approach: String,
    /// Seed from the contract.
    pub seed: u64,
    /// Zero-based repeat index.
    pub repeat: usize,
    /// Success or explicit failure.
    pub status: RunStatus,
    /// Original-domain objective for successful runs.
    pub objective: Option<f64>,
    /// Optional confidence interval for the reported objective or aggregate.
    pub confidence_interval: Option<ConfidenceInterval>,
    /// Separate timing boundaries.
    pub timing: TimingBreakdown,
    /// Resource counts; statevector runtime alone is not an advantage claim.
    pub resources: ResourceCounts,
}

#[derive(Deserialize)]
struct RunEvidenceRaw {
    approach: BoundedString<256>,
    seed: u64,
    repeat: usize,
    status: RunStatus,
    objective: Option<f64>,
    confidence_interval: Option<ConfidenceInterval>,
    timing: TimingBreakdown,
    resources: ResourceCounts,
}

impl TryFrom<RunEvidenceRaw> for RunEvidence {
    type Error = FinanceError;

    fn try_from(value: RunEvidenceRaw) -> Result<Self, Self::Error> {
        let result = Self {
            approach: value.approach.into_string(),
            seed: value.seed,
            repeat: value.repeat,
            status: value.status,
            objective: value.objective,
            confidence_interval: value.confidence_interval,
            timing: value.timing,
            resources: value.resources,
        };
        result.validate_local()?;
        Ok(result)
    }
}

impl RunEvidence {
    fn validate_local(&self) -> Result<(), FinanceError> {
        match (&self.status, self.objective) {
            (RunStatus::Succeeded, Some(objective)) => {
                require_finite(objective, "run objective")?;
            }
            (RunStatus::Succeeded, None) => {
                return Err(FinanceError::ComparisonMismatch(
                    "successful run must record an objective",
                ));
            }
            (RunStatus::Failed(reason), None) => {
                require_non_empty(reason, "failure reason")?;
                if self.confidence_interval.is_some() {
                    return Err(FinanceError::ComparisonMismatch(
                        "failed run must not record a confidence interval",
                    ));
                }
            }
            (RunStatus::Failed(_), Some(_)) => {
                return Err(FinanceError::ComparisonMismatch(
                    "failed run must not record an objective",
                ));
            }
        }
        if let Some(interval) = self.confidence_interval {
            interval.validate()?;
        }
        self.timing.validate()
    }
}

/// Complete evidence record; missing or duplicate runs are rejected.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(try_from = "ComparisonEvidenceRaw")]
pub struct ComparisonEvidence {
    /// Frozen comparison design.
    pub contract: ComparisonContract,
    /// Every success and failure in deterministic approach/seed/repeat order.
    pub runs: Vec<RunEvidence>,
    /// Interpretation statement that must distinguish evidence from advantage claims.
    pub conclusion: String,
    /// Whether this record claims a runtime advantage on quantum hardware.
    /// Simulator-only evidence must leave this `false`.
    pub claims_quantum_runtime_advantage: bool,
}

#[derive(Deserialize)]
struct ComparisonEvidenceRaw {
    contract: ComparisonContract,
    runs: BoundedVec<RunEvidence, MAX_EVIDENCE_RUNS>,
    conclusion: BoundedString<65_536>,
    claims_quantum_runtime_advantage: bool,
}

impl TryFrom<ComparisonEvidenceRaw> for ComparisonEvidence {
    type Error = FinanceError;

    fn try_from(value: ComparisonEvidenceRaw) -> Result<Self, Self::Error> {
        let result = Self {
            contract: value.contract,
            runs: value.runs.into_vec(),
            conclusion: value.conclusion.into_string(),
            claims_quantum_runtime_advantage: value.claims_quantum_runtime_advantage,
        };
        result.validate()?;
        Ok(result)
    }
}

impl ComparisonEvidence {
    /// Decodes evidence at an untrusted JSON boundary with total and run-grid caps.
    pub fn from_json(json: &str) -> Result<Self, FinanceError> {
        super::decode_json(json)
    }

    /// Validates the design and complete run grid.
    pub fn validate(&self) -> Result<(), FinanceError> {
        self.contract.validate()?;
        require_non_empty(&self.conclusion, "comparison conclusion")?;
        if self.claims_quantum_runtime_advantage
            && self.contract.candidate.execution_target != ExecutionTarget::QuantumHardware
        {
            return Err(FinanceError::ComparisonMismatch(
                "quantum runtime advantage requires quantum-hardware evidence",
            ));
        }
        let required = self
            .contract
            .approach_names()
            .len()
            .checked_mul(self.contract.seeds.len())
            .and_then(|count| count.checked_mul(self.contract.repeats))
            .ok_or(FinanceError::ComparisonMismatch(
                "required evidence grid is too large",
            ))?;
        if required > MAX_EVIDENCE_RUNS {
            return Err(FinanceError::ComparisonMismatch(
                "required evidence grid exceeds the safety limit",
            ));
        }
        if self.runs.len() != required {
            return Err(FinanceError::ComparisonMismatch(
                "evidence must include every approach/seed/repeat, including failures",
            ));
        }

        let mut index = 0;
        for approach in self.contract.approach_names() {
            for seed in &self.contract.seeds {
                for repeat in 0..self.contract.repeats {
                    let run = &self.runs[index];
                    run.validate_local()?;
                    if run.approach != approach || run.seed != *seed || run.repeat != repeat {
                        return Err(FinanceError::ComparisonMismatch(
                            "runs must follow approach, seed, and repeat contract order",
                        ));
                    }
                    index += 1;
                }
            }
        }
        Ok(())
    }
}
