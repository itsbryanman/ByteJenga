//! Oracle interface: decides whether a candidate satisfies a preservation
//! contract relative to a baseline prepared from the original.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Pass,
    Fail,
    /// Could not decide (decoder error class, limit hit, timeout...).
    /// Never treated as a pass.
    Indeterminate,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Verdict {
    pub status: Status,
    /// Pipeline stage that decided, e.g. `structure`, `decode`, `compare`.
    pub stage: String,
    /// Human-readable reason.
    pub reason: String,
    /// Canonical signature of the decoded candidate, when computed.
    pub signature: Option<String>,
}

impl Verdict {
    pub fn pass(signature: Option<String>) -> Self {
        Verdict {
            status: Status::Pass,
            stage: "compare".into(),
            reason: "contract satisfied".into(),
            signature,
        }
    }

    pub fn fail(stage: &str, reason: impl Into<String>) -> Self {
        Verdict {
            status: Status::Fail,
            stage: stage.into(),
            reason: reason.into(),
            signature: None,
        }
    }

    pub fn indeterminate(stage: &str, reason: impl Into<String>) -> Self {
        Verdict {
            status: Status::Indeterminate,
            stage: stage.into(),
            reason: reason.into(),
            signature: None,
        }
    }

    pub fn is_pass(&self) -> bool {
        self.status == Status::Pass
    }
}

/// A prepared oracle. Implementations hold the baseline derived from the
/// original and must be deterministic for a given candidate.
pub trait Oracle {
    /// Versioned contract id, e.g. `png-rgba-exact-v1`.
    fn contract_id(&self) -> &str;
    /// Decoder id with version, e.g. `png@0.18.1`.
    fn decoder_id(&self) -> &str;
    /// Adapter id with version.
    fn adapter_id(&self) -> &str;
    /// Everything that may influence a verdict besides candidate bytes
    /// (contract, versions, limits, baseline identity). Used for cache keys.
    fn config_key(&self) -> String;
    /// Judge a candidate.
    fn evaluate(&self, candidate: &[u8]) -> Verdict;
}
