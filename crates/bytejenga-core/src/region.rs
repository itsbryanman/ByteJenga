//! Region model: stable, original-coordinate structure of the input.

use serde::{Deserialize, Serialize};

/// Whether the automatic search may try removing a region.
///
/// This is a *search hint*, never proof of necessity: the oracle is always the
/// final judge, and manual removals may target any region.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RegionPolicy {
    /// Eligible for automatic removal attempts.
    Tryable,
    /// Not tried automatically (format-required or protected by the contract).
    Protected,
    /// A sub-field shown for inspection only; not an independent removal unit.
    Field,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Region {
    /// Stable identity, e.g. `png-chunk-3-tEXt`.
    pub id: String,
    /// Original byte offset.
    pub offset: u64,
    /// Length in bytes.
    pub len: u64,
    /// Machine kind, e.g. `signature`, `chunk`, `chunk-length`.
    pub kind: String,
    /// Short label for display, e.g. `tEXt #2`.
    pub label: String,
    pub parent: Option<String>,
    pub policy: RegionPolicy,
    /// Human explanation for the policy.
    pub policy_reason: String,
    /// Adapter-provided hints (not proof), e.g. `ancillary`, `safe-to-copy`.
    pub hints: Vec<String>,
}

impl Region {
    pub fn end(&self) -> u64 {
        self.offset + self.len
    }

    pub fn range(&self) -> [u64; 2] {
        [self.offset, self.end()]
    }
}

/// IDs of top-level (parentless) regions overlapping original range `r`.
pub fn regions_overlapping(regions: &[Region], r: [u64; 2]) -> Vec<String> {
    regions
        .iter()
        .filter(|g| g.parent.is_none() && g.offset < r[1] && r[0] < g.end())
        .map(|g| g.id.clone())
        .collect()
}
