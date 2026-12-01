//! Reusable validation contracts for reproducible financial experiments.
//!
//! This module deliberately contains no pricing, trading, lending, or fraud
//! decisions. It defines the units, temporal boundaries, data provenance,
//! numerical checks, accounting reconciliation, and comparison evidence that
//! domain adapters must make explicit before an experiment can be interpreted.

pub mod accounting;
mod bounded;
pub mod distribution;
pub mod error;
pub mod evidence;
pub mod matrix;
pub mod time;
pub mod value;

pub use error::FinanceError;

/// Maximum UTF-8 JSON input accepted by finance trust-boundary helpers.
pub const MAX_FINANCE_JSON_BYTES: usize = 16 * 1024 * 1024;

pub(crate) fn require_json_size(json: &str) -> Result<(), FinanceError> {
    if json.len() > MAX_FINANCE_JSON_BYTES {
        Err(FinanceError::InvalidValue {
            field: "finance JSON input",
            reason: "exceeds the 16 MiB trust-boundary limit",
        })
    } else {
        Ok(())
    }
}

/// Decodes any finance contract from an untrusted JSON boundary after applying
/// the total 16 MiB input limit. Individual finance types then enforce their
/// own validated deserialization and collection limits.
pub fn decode_json<T>(json: &str) -> Result<T, FinanceError>
where
    T: serde::de::DeserializeOwned,
{
    require_json_size(json)?;
    Ok(serde_json::from_str(json)?)
}
