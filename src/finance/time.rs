//! Point-in-time availability, split boundaries, and dataset provenance.

use super::bounded::{BoundedMap, BoundedString, BoundedVec};
use super::error::{FinanceError, require_non_empty};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const MAX_PROVENANCE_TEXT_BYTES: usize = 65_536;
const MAX_PARAMETER_NAME_BYTES: usize = 256;
const MAX_PARAMETER_VALUE_BYTES: usize = 4_096;
const MAX_TRANSFORMATION_PARAMETERS: usize = 128;
const MAX_DATASET_FEATURES: usize = 100_000;
const MAX_DATASET_TRANSFORMATIONS: usize = 1_024;

/// A UTC Unix timestamp in whole seconds.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(transparent)]
pub struct Timestamp(i64);

impl Timestamp {
    /// Creates a UTC timestamp from Unix seconds.
    pub const fn from_unix_seconds(seconds: i64) -> Self {
        Self(seconds)
    }

    /// Returns Unix seconds.
    pub const fn as_unix_seconds(self) -> i64 {
        self.0
    }
}

/// A non-empty half-open UTC interval `[start, end)`.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(try_from = "TimeIntervalRaw")]
pub struct TimeInterval {
    start: Timestamp,
    end: Timestamp,
}

#[derive(Deserialize)]
struct TimeIntervalRaw {
    start: Timestamp,
    end: Timestamp,
}

impl TryFrom<TimeIntervalRaw> for TimeInterval {
    type Error = FinanceError;

    fn try_from(value: TimeIntervalRaw) -> Result<Self, Self::Error> {
        Self::new(value.start, value.end)
    }
}

impl TimeInterval {
    /// Creates a half-open interval with `start < end`.
    pub fn new(start: Timestamp, end: Timestamp) -> Result<Self, FinanceError> {
        if start >= end {
            Err(FinanceError::InvalidTimeOrder(
                "interval start must be before interval end",
            ))
        } else {
            Ok(Self { start, end })
        }
    }

    /// Returns the inclusive start.
    pub fn start(self) -> Timestamp {
        self.start
    }

    /// Returns the exclusive end.
    pub fn end(self) -> Timestamp {
        self.end
    }

    /// Returns whether two half-open intervals overlap.
    pub fn overlaps(self, other: Self) -> bool {
        self.start < other.end && other.start < self.end
    }

    /// Returns whether this interval contains the complete other interval.
    pub fn contains_interval(self, other: Self) -> bool {
        self.start <= other.start && other.end <= self.end
    }

    /// Returns whether `timestamp` belongs to this half-open interval.
    pub fn contains(self, timestamp: Timestamp) -> bool {
        self.start <= timestamp && timestamp < self.end
    }

    /// Revalidates a deserialized interval.
    pub fn validate(self) -> Result<(), FinanceError> {
        if self.start >= self.end {
            Err(FinanceError::InvalidTimeOrder(
                "interval start must be before interval end",
            ))
        } else {
            Ok(())
        }
    }
}

/// Chronological, non-overlapping model-development splits.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(try_from = "TemporalSplitRaw")]
pub struct TemporalSplit {
    /// Data allowed to fit transformations and model parameters.
    pub train: TimeInterval,
    /// Data allowed to select hyperparameters or stopping rules.
    pub validation: TimeInterval,
    /// Held-out data used only for evaluation.
    pub test: TimeInterval,
}

#[derive(Deserialize)]
struct TemporalSplitRaw {
    train: TimeInterval,
    validation: TimeInterval,
    test: TimeInterval,
}

impl TryFrom<TemporalSplitRaw> for TemporalSplit {
    type Error = FinanceError;

    fn try_from(value: TemporalSplitRaw) -> Result<Self, Self::Error> {
        Self::new(value.train, value.validation, value.test)
    }
}

/// Domain-event boundaries for one point-in-time financial observation.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(try_from = "FinancialTimelineRaw")]
pub struct FinancialTimeline {
    /// Historical observation window whose information may be used.
    pub observation: TimeInterval,
    /// Time at which a model or policy selects an action.
    pub decision_at: Timestamp,
    /// Time at which the action settles or takes effect.
    pub settlement_at: Timestamp,
    /// Optional contractual maturity.
    pub maturity_at: Option<Timestamp>,
    /// Optional interval over which the supervised label is observed.
    pub label_window: Option<TimeInterval>,
    /// Optional interval over which losses are accumulated.
    pub loss_window: Option<TimeInterval>,
}

#[derive(Deserialize)]
struct FinancialTimelineRaw {
    observation: TimeInterval,
    decision_at: Timestamp,
    settlement_at: Timestamp,
    maturity_at: Option<Timestamp>,
    label_window: Option<TimeInterval>,
    loss_window: Option<TimeInterval>,
}

impl TryFrom<FinancialTimelineRaw> for FinancialTimeline {
    type Error = FinanceError;

    fn try_from(value: FinancialTimelineRaw) -> Result<Self, Self::Error> {
        let result = Self {
            observation: value.observation,
            decision_at: value.decision_at,
            settlement_at: value.settlement_at,
            maturity_at: value.maturity_at,
            label_window: value.label_window,
            loss_window: value.loss_window,
        };
        result.validate()?;
        Ok(result)
    }
}

impl FinancialTimeline {
    /// Validates observation, decision, settlement, maturity, label, and loss
    /// boundaries without inferring any missing timestamps.
    pub fn validate(&self) -> Result<(), FinanceError> {
        self.observation.validate()?;
        if let Some(window) = self.label_window {
            window.validate()?;
        }
        if let Some(window) = self.loss_window {
            window.validate()?;
        }
        if self.observation.end() > self.decision_at {
            return Err(FinanceError::InvalidTimeOrder(
                "observation window must end no later than decision time",
            ));
        }
        if self.settlement_at < self.decision_at {
            return Err(FinanceError::InvalidTimeOrder(
                "settlement must not precede the decision",
            ));
        }
        if self
            .maturity_at
            .is_some_and(|maturity| maturity < self.settlement_at)
        {
            return Err(FinanceError::InvalidTimeOrder(
                "maturity must not precede settlement",
            ));
        }
        if self
            .label_window
            .is_some_and(|window| window.start() < self.decision_at)
        {
            return Err(FinanceError::InvalidTimeOrder(
                "label window must not begin before the decision",
            ));
        }
        if self
            .loss_window
            .is_some_and(|window| window.start() < self.decision_at)
        {
            return Err(FinanceError::InvalidTimeOrder(
                "loss window must not begin before the decision",
            ));
        }
        Ok(())
    }
}

impl TemporalSplit {
    /// Creates train, validation, and test intervals in chronological order.
    /// Gaps are allowed; overlap and reordering are rejected.
    pub fn new(
        train: TimeInterval,
        validation: TimeInterval,
        test: TimeInterval,
    ) -> Result<Self, FinanceError> {
        let value = Self {
            train,
            validation,
            test,
        };
        value.validate()?;
        Ok(value)
    }

    /// Revalidates deserialized split intervals and their chronology.
    pub fn validate(&self) -> Result<(), FinanceError> {
        self.train.validate()?;
        self.validation.validate()?;
        self.test.validate()?;
        if self.train.overlaps(self.validation) {
            return Err(FinanceError::OverlappingSplits {
                earlier: "train",
                later: "validation",
            });
        }
        if self.validation.overlaps(self.test) {
            return Err(FinanceError::OverlappingSplits {
                earlier: "validation",
                later: "test",
            });
        }
        if self.train.end() > self.validation.start() || self.validation.end() > self.test.start() {
            return Err(FinanceError::InvalidTimeOrder(
                "splits must be ordered train, validation, test",
            ));
        }
        Ok(())
    }
}

/// The point in time at which one feature becomes available to a decision.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(try_from = "FeatureAvailabilityRaw")]
pub struct FeatureAvailability {
    /// Stable feature name.
    pub name: String,
    /// Earliest timestamp at which the feature is observable.
    pub available_at: Timestamp,
}

#[derive(Deserialize)]
struct FeatureAvailabilityRaw {
    name: BoundedString<MAX_PARAMETER_VALUE_BYTES>,
    available_at: Timestamp,
}

impl TryFrom<FeatureAvailabilityRaw> for FeatureAvailability {
    type Error = FinanceError;

    fn try_from(value: FeatureAvailabilityRaw) -> Result<Self, Self::Error> {
        Self::new(value.name.into_string(), value.available_at)
    }
}

impl FeatureAvailability {
    /// Creates feature-availability metadata.
    pub fn new(name: impl Into<String>, available_at: Timestamp) -> Result<Self, FinanceError> {
        let name = name.into();
        require_non_empty(&name, "feature name")?;
        Ok(Self { name, available_at })
    }
}

/// A recorded data transformation, fit, threshold, or repair.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(try_from = "TransformationRecordRaw")]
pub struct TransformationRecord {
    /// Stable transformation name, for example `z_score` or `nearest_psd`.
    pub name: String,
    /// Exact data interval used to fit or calibrate it.
    pub fit_interval: TimeInterval,
    /// Checksum of the input used for the fit.
    pub input_checksum: String,
    /// Deterministically ordered parameters and implementation metadata.
    #[serde(default)]
    pub parameters: BTreeMap<String, String>,
    /// Whether this transformation repaired an invalid input.
    pub is_repair: bool,
}

#[derive(Deserialize)]
struct TransformationRecordRaw {
    name: BoundedString<MAX_PARAMETER_VALUE_BYTES>,
    fit_interval: TimeInterval,
    input_checksum: BoundedString<MAX_PARAMETER_VALUE_BYTES>,
    #[serde(default)]
    parameters: BoundedMap<
        BoundedString<MAX_PARAMETER_NAME_BYTES>,
        BoundedString<MAX_PARAMETER_VALUE_BYTES>,
        MAX_TRANSFORMATION_PARAMETERS,
    >,
    is_repair: bool,
}

impl TryFrom<TransformationRecordRaw> for TransformationRecord {
    type Error = FinanceError;

    fn try_from(value: TransformationRecordRaw) -> Result<Self, Self::Error> {
        let parameters = value
            .parameters
            .into_map()
            .into_iter()
            .map(|(key, value)| (key.into_string(), value.into_string()))
            .collect();
        Self::new(
            value.name.into_string(),
            value.fit_interval,
            value.input_checksum.into_string(),
            parameters,
            value.is_repair,
        )
    }
}

impl TransformationRecord {
    /// Creates an auditable transformation record.
    pub fn new(
        name: impl Into<String>,
        fit_interval: TimeInterval,
        input_checksum: impl Into<String>,
        parameters: BTreeMap<String, String>,
        is_repair: bool,
    ) -> Result<Self, FinanceError> {
        let name = name.into();
        let input_checksum = input_checksum.into();
        require_non_empty(&name, "transformation name")?;
        require_non_empty(&input_checksum, "transformation input checksum")?;
        if parameters
            .iter()
            .any(|(key, value)| key.trim().is_empty() || value.trim().is_empty())
        {
            return Err(FinanceError::InvalidValue {
                field: "transformation parameters",
                reason: "parameter names and values must not be empty",
            });
        }
        Ok(Self {
            name,
            fit_interval,
            input_checksum,
            parameters,
            is_repair,
        })
    }

    /// Revalidates deserialized fit metadata.
    pub fn validate(&self) -> Result<(), FinanceError> {
        require_non_empty(&self.name, "transformation name")?;
        self.fit_interval.validate()?;
        require_non_empty(&self.input_checksum, "transformation input checksum")?;
        if self
            .parameters
            .iter()
            .any(|(key, value)| key.trim().is_empty() || value.trim().is_empty())
        {
            Err(FinanceError::InvalidValue {
                field: "transformation parameters",
                reason: "parameter names and values must not be empty",
            })
        } else {
            Ok(())
        }
    }
}

/// Immutable provenance for a local dataset or committed fixture.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(try_from = "DataProvenanceRaw")]
pub struct DataProvenance {
    /// Human-readable source or generator.
    pub source: String,
    /// License or usage-policy identifier.
    pub license: String,
    /// Content checksum, including its algorithm prefix when applicable.
    pub checksum: String,
    /// Version of the source schema.
    pub schema_version: String,
    /// Stable fixture or dataset identifier.
    pub fixture_id: String,
}

#[derive(Deserialize)]
struct DataProvenanceRaw {
    source: BoundedString<MAX_PROVENANCE_TEXT_BYTES>,
    license: BoundedString<MAX_PROVENANCE_TEXT_BYTES>,
    checksum: BoundedString<MAX_PROVENANCE_TEXT_BYTES>,
    schema_version: BoundedString<MAX_PARAMETER_VALUE_BYTES>,
    fixture_id: BoundedString<MAX_PARAMETER_VALUE_BYTES>,
}

impl TryFrom<DataProvenanceRaw> for DataProvenance {
    type Error = FinanceError;

    fn try_from(value: DataProvenanceRaw) -> Result<Self, Self::Error> {
        Self::new(
            value.source.into_string(),
            value.license.into_string(),
            value.checksum.into_string(),
            value.schema_version.into_string(),
            value.fixture_id.into_string(),
        )
    }
}

impl DataProvenance {
    /// Creates complete dataset provenance.
    pub fn new(
        source: impl Into<String>,
        license: impl Into<String>,
        checksum: impl Into<String>,
        schema_version: impl Into<String>,
        fixture_id: impl Into<String>,
    ) -> Result<Self, FinanceError> {
        let value = Self {
            source: source.into(),
            license: license.into(),
            checksum: checksum.into(),
            schema_version: schema_version.into(),
            fixture_id: fixture_id.into(),
        };
        value.validate()?;
        Ok(value)
    }

    /// Validates all required provenance fields.
    pub fn validate(&self) -> Result<(), FinanceError> {
        require_non_empty(&self.source, "data source")?;
        require_non_empty(&self.license, "data license")?;
        require_non_empty(&self.checksum, "data checksum")?;
        require_non_empty(&self.schema_version, "data schema version")?;
        require_non_empty(&self.fixture_id, "fixture identifier")
    }
}

/// Complete anti-leakage contract for one financial dataset use.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(try_from = "DatasetContractRaw")]
pub struct DatasetContract {
    /// Frozen input provenance.
    pub provenance: DataProvenance,
    /// Train, validation, and test boundaries.
    pub split: TemporalSplit,
    /// Time at which the modeled decision is made.
    pub decision_time: Timestamp,
    /// Availability time for every feature used by the decision.
    pub features: Vec<FeatureAvailability>,
    /// Every fitted preprocessing, selection, threshold, resampling, or repair step.
    pub transformations: Vec<TransformationRecord>,
    /// Description of universe selection and survivorship handling.
    pub universe_policy: String,
    /// Description of missing data, outliers, corporate actions, and currency handling.
    pub data_policy: String,
}

#[derive(Deserialize)]
struct DatasetContractRaw {
    provenance: DataProvenance,
    split: TemporalSplit,
    decision_time: Timestamp,
    features: BoundedVec<FeatureAvailability, MAX_DATASET_FEATURES>,
    transformations: BoundedVec<TransformationRecord, MAX_DATASET_TRANSFORMATIONS>,
    universe_policy: BoundedString<MAX_PROVENANCE_TEXT_BYTES>,
    data_policy: BoundedString<MAX_PROVENANCE_TEXT_BYTES>,
}

impl TryFrom<DatasetContractRaw> for DatasetContract {
    type Error = FinanceError;

    fn try_from(value: DatasetContractRaw) -> Result<Self, Self::Error> {
        let result = Self {
            provenance: value.provenance,
            split: value.split,
            decision_time: value.decision_time,
            features: value.features.into_vec(),
            transformations: value.transformations.into_vec(),
            universe_policy: value.universe_policy.into_string(),
            data_policy: value.data_policy.into_string(),
        };
        result.validate()?;
        Ok(result)
    }
}

impl DatasetContract {
    /// Decodes a contract at an untrusted JSON boundary with a total input cap.
    pub fn from_json(json: &str) -> Result<Self, FinanceError> {
        super::decode_json(json)
    }

    /// Validates provenance, point-in-time availability, and fit boundaries.
    pub fn validate(&self) -> Result<(), FinanceError> {
        self.provenance.validate()?;
        self.split.validate()?;
        require_non_empty(&self.universe_policy, "universe policy")?;
        require_non_empty(&self.data_policy, "data policy")?;
        if !self.split.test.contains(self.decision_time) {
            return Err(FinanceError::InvalidTimeOrder(
                "decision time must be inside the held-out test interval",
            ));
        }

        let mut feature_names = BTreeSet::new();
        for feature in &self.features {
            require_non_empty(&feature.name, "feature name")?;
            if !feature_names.insert(feature.name.as_str()) {
                return Err(FinanceError::DuplicateIdentifier(feature.name.clone()));
            }
            if feature.available_at > self.decision_time {
                return Err(FinanceError::FutureFeature(feature.name.clone()));
            }
        }

        let mut transformation_names = BTreeSet::new();
        for transformation in &self.transformations {
            transformation.validate()?;
            if !transformation_names.insert(transformation.name.as_str()) {
                return Err(FinanceError::DuplicateIdentifier(
                    transformation.name.clone(),
                ));
            }
            if !self
                .split
                .train
                .contains_interval(transformation.fit_interval)
            {
                return Err(FinanceError::PreprocessingLeakage(
                    transformation.name.clone(),
                ));
            }
        }
        Ok(())
    }
}
