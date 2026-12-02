//! ByteJenga core: format-agnostic, oracle-guided file reduction.
//!
//! The core knows nothing about PNG or any other format. Format adapters
//! provide regions, an [`oracle::Oracle`] and a [`transform::Transformer`];
//! the [`engine::Engine`] searches for smaller candidates that the oracle
//! accepts, recording exact byte provenance and a replayable history.

pub mod candidate;
pub mod engine;
pub mod hash;
pub mod history;
pub mod oracle;
pub mod region;
pub mod report;
pub mod transform;

pub use candidate::{Candidate, Piece, Range};
pub use engine::{
    AcceptedMove, AttemptEvent, Engine, Preset, SearchConfig, StepResult, StopReason,
};
pub use oracle::{Oracle, Status, Verdict};
pub use region::{Region, RegionPolicy};
pub use transform::{Mode, Transformer, Unit, UnitSpec};
