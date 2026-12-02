//! Oracle-guided, resumable reduction engine.
//!
//! The engine is a state machine: each call to [`Engine::step`] constructs at
//! most one trial candidate and judges it. This lets a CLI loop, a browser Web
//! Worker, or a test drive the same search with pausing and cancellation
//! between steps, and guarantees identical move order everywhere.

use crate::candidate::{Candidate, Piece, Range};
use crate::hash::{sha256, sha256_tagged};
use crate::oracle::{Oracle, Status, Verdict};
use crate::transform::{
    newly_removed, regions_for_ranges, Mode, Repair, Transformer, Unit, UnitSpec,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::rc::Rc;

pub const EVENT_SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Preset {
    Quick,
    Balanced,
    /// Exhaustive *within its named strategies and budget*; never all subsets.
    Exhaustive,
}

impl Preset {
    pub fn parse(s: &str) -> Option<Preset> {
        match s {
            "quick" => Some(Preset::Quick),
            "balanced" => Some(Preset::Balanced),
            "exhaustive" => Some(Preset::Exhaustive),
            _ => None,
        }
    }
    pub fn as_str(&self) -> &'static str {
        match self {
            Preset::Quick => "quick",
            Preset::Balanced => "balanced",
            Preset::Exhaustive => "exhaustive",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SearchConfig {
    pub preset: Preset,
    /// Maximum judged trials (oracle evaluations + cache hits).
    pub max_attempts: u64,
    /// Maximum hierarchical passes over structural units.
    pub max_passes: u32,
    /// Contiguous-range reducer down to this granularity (pure mode only).
    pub range_min_granularity: Option<u64>,
    /// Optional wall-clock limit. Makes the explored prefix timing-dependent.
    pub max_wall_ms: Option<f64>,
    pub cache_capacity: usize,
    pub rejected_log_capacity: usize,
    /// Recorded for reproducibility. The current strategies are fully
    /// deterministic and do not consume randomness.
    pub seed: u64,
}

impl SearchConfig {
    pub fn preset(preset: Preset, mode: Mode) -> Self {
        let pure = mode == Mode::Pure;
        let (max_attempts, max_passes, gran) = match preset {
            Preset::Quick => (200, 4, None),
            Preset::Balanced => (2_000, 8, if pure { Some(64) } else { None }),
            Preset::Exhaustive => (20_000, 32, if pure { Some(1) } else { None }),
        };
        SearchConfig {
            preset,
            max_attempts,
            max_passes,
            range_min_granularity: gran,
            max_wall_ms: None,
            cache_capacity: 4096,
            rejected_log_capacity: 2000,
            seed: 0,
        }
    }

    /// Plain-language coverage statement for UIs and reports.
    pub fn describe(&self, mode: Mode) -> String {
        let mut s = format!(
            "Hierarchical group deletion over {} units (large groups first, split on failure), up to {} passes",
            if mode == Mode::Pure { "region" } else { "structure" },
            self.max_passes
        );
        if mode == Mode::Structural {
            s.push_str(", plus adapter rewrites with framing repair");
        }
        if let Some(g) = self.range_min_granularity {
            s.push_str(&format!(
                "; then contiguous byte-range deletion halving from n/2 down to {} byte{}",
                g,
                if g == 1 { "" } else { "s" }
            ));
        }
        s.push_str(&format!(". Budget: {} attempts", self.max_attempts));
        if let Some(w) = self.max_wall_ms {
            s.push_str(&format!(", {} ms wall time", w));
        }
        s.push('.');
        s
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StopReason {
    /// All configured strategies ran to completion.
    Completed,
    AttemptBudget,
    WallTime,
    Cancelled,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counters {
    /// Judged trials (oracle evaluations + cache hits).
    pub attempts: u64,
    pub oracle_evaluations: u64,
    pub cache_hits: u64,
    pub accepted: u64,
    pub rejected: u64,
    pub indeterminate: u64,
    /// Moves dropped without judging (inapplicable or not smaller).
    pub skipped: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OracleRecord {
    pub contract_id: String,
    pub status: Status,
    pub stage: String,
    pub reason: String,
    pub decoder_id: String,
    pub signature: Option<String>,
    pub duration_ms: f64,
    pub cached: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Operation {
    #[serde(rename = "type")]
    pub kind: String,
    pub units: Vec<UnitSpec>,
    pub region_ids: Vec<String>,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AttemptEvent {
    pub schema_version: u32,
    pub attempt_id: u64,
    pub strategy: String,
    pub pass: u32,
    pub parent_candidate: String,
    pub mode: Mode,
    pub operation: Operation,
    /// Original ranges this trial removes relative to its parent.
    pub removed_original: Vec<Range>,
    pub repairs: Vec<Repair>,
    pub parent_bytes: u64,
    pub candidate_bytes: u64,
    pub oracle: OracleRecord,
    pub accepted: bool,
    /// Set when accepted.
    pub candidate_sha256: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcceptedMove {
    pub attempt_id: u64,
    pub strategy: String,
    pub units: Vec<UnitSpec>,
    pub labels: Vec<String>,
    pub repairs: Vec<Repair>,
    pub size_before: u64,
    pub size_after: u64,
    pub candidate_sha256: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RegionStats {
    pub attempts: u64,
    pub passed: u64,
    pub failed: u64,
    pub indeterminate: u64,
    pub last_attempt_id: Option<u64>,
    pub last_status: Option<Status>,
    pub last_reason: Option<String>,
    pub last_group_size: usize,
}

/// Claims that are only made when their conditions were actually verified.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Claims {
    /// Every eligible single structural/region unit was tested against the
    /// final candidate and failed (no indeterminate results, no skips).
    pub single_unit_irreducible: bool,
    /// Every single-byte contiguous deletion was tested against the final
    /// candidate and failed (pure mode, granularity 1 only).
    pub single_byte_irreducible: bool,
}

/// Bounded verdict cache keyed by (oracle configuration, candidate hash).
#[derive(Default)]
pub struct Cache {
    map: HashMap<[u8; 32], Verdict>,
    capacity: usize,
}

impl Cache {
    pub fn new(capacity: usize) -> Self {
        Cache {
            map: HashMap::new(),
            capacity,
        }
    }

    pub fn key(config_key: &str, candidate_hash: &[u8; 32]) -> [u8; 32] {
        let mut buf = Vec::with_capacity(config_key.len() + 33);
        buf.extend_from_slice(config_key.as_bytes());
        buf.push(0);
        buf.extend_from_slice(candidate_hash);
        sha256(&buf)
    }

    pub fn get(&self, k: &[u8; 32]) -> Option<&Verdict> {
        self.map.get(k)
    }

    pub fn insert(&mut self, k: [u8; 32], v: Verdict) {
        if self.capacity == 0 {
            return;
        }
        if self.map.len() >= self.capacity {
            // Simple bounded policy: drop everything. Correctness never
            // depends on the cache, only speed.
            self.map.clear();
        }
        self.map.insert(k, v);
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

struct RegionPhase {
    pass: u32,
    stack: Vec<Vec<Unit>>,
    accepted: u32,
    indeterminate: u32,
    skipped_singletons: u32,
}

struct RangePhase {
    k: u64,
    min: u64,
    pos: u64,
    accepted_in_sweep: bool,
    indeterminate_in_sweep: bool,
    skipped_in_sweep: bool,
    sweeps: u32,
}

enum Phase {
    Init,
    Regions(RegionPhase),
    Ranges(RangePhase),
    Done,
}

pub enum StepResult {
    /// A trial was judged.
    Attempt(Box<AttemptEvent>),
    /// The engine has stopped; see [`Engine::stop_reason`].
    Done,
}

pub type Clock = Box<dyn Fn() -> f64>;

pub struct Engine {
    original: Rc<[u8]>,
    oracle: Rc<dyn Oracle>,
    transformer: Rc<dyn Transformer>,
    config: SearchConfig,
    start: Candidate,
    best: Candidate,
    best_bytes: Vec<u8>,
    best_hash: String,
    phase: Phase,
    counters: Counters,
    cache: Cache,
    accepted: Vec<AcceptedMove>,
    rejected_log: VecDeque<AttemptEvent>,
    region_stats: BTreeMap<String, RegionStats>,
    stop: Option<StopReason>,
    claims: Claims,
    clock: Clock,
    started_ms: f64,
    next_attempt_id: u64,
    passes_run: u32,
}

impl Engine {
    /// Create an engine starting from `start` (the original, or an earlier
    /// verified candidate when branching). `start` must already satisfy the
    /// oracle; callers establish this via baseline validation or history.
    pub fn new(
        original: Rc<[u8]>,
        oracle: Rc<dyn Oracle>,
        transformer: Rc<dyn Transformer>,
        config: SearchConfig,
        start: Candidate,
        clock: Clock,
    ) -> Self {
        let best_bytes = start.materialize(&original);
        let best_hash = sha256_tagged(&best_bytes);
        let started_ms = clock();
        let cache = Cache::new(config.cache_capacity);
        Engine {
            original,
            oracle,
            transformer,
            config,
            best: start.clone(),
            start,
            best_bytes,
            best_hash,
            phase: Phase::Init,
            counters: Counters::default(),
            cache,
            accepted: Vec::new(),
            rejected_log: VecDeque::new(),
            region_stats: BTreeMap::new(),
            stop: None,
            claims: Claims::default(),
            clock,
            started_ms,
            next_attempt_id: 1,
            passes_run: 0,
        }
    }

    pub fn config(&self) -> &SearchConfig {
        &self.config
    }
    pub fn best(&self) -> &Candidate {
        &self.best
    }
    pub fn best_bytes(&self) -> &[u8] {
        &self.best_bytes
    }
    pub fn best_hash(&self) -> &str {
        &self.best_hash
    }
    pub fn start(&self) -> &Candidate {
        &self.start
    }
    pub fn counters(&self) -> &Counters {
        &self.counters
    }
    pub fn accepted_moves(&self) -> &[AcceptedMove] {
        &self.accepted
    }
    pub fn rejected_log(&self) -> impl Iterator<Item = &AttemptEvent> {
        self.rejected_log.iter()
    }
    pub fn region_stats(&self) -> &BTreeMap<String, RegionStats> {
        &self.region_stats
    }
    pub fn stop_reason(&self) -> Option<StopReason> {
        self.stop
    }
    pub fn claims(&self) -> &Claims {
        &self.claims
    }
    pub fn passes_run(&self) -> u32 {
        self.passes_run
    }
    pub fn elapsed_ms(&self) -> f64 {
        (self.clock)() - self.started_ms
    }
    pub fn mode(&self) -> Mode {
        self.transformer.mode()
    }
    pub fn oracle(&self) -> &Rc<dyn Oracle> {
        &self.oracle
    }
    pub fn transformer(&self) -> &Rc<dyn Transformer> {
        &self.transformer
    }
    pub fn take_cache(&mut self) -> Cache {
        std::mem::take(&mut self.cache)
    }
    pub fn set_cache(&mut self, cache: Cache) {
        self.cache = cache;
    }

    /// Request cancellation. The best verified candidate remains available.
    pub fn cancel(&mut self) {
        if self.stop.is_none() {
            self.stop = Some(StopReason::Cancelled);
            self.phase = Phase::Done;
        }
    }

    pub fn is_done(&self) -> bool {
        self.stop.is_some()
    }

    /// Run until done or `should_stop` returns true (checked between steps).
    pub fn run<F: FnMut(&AttemptEvent) -> bool>(&mut self, mut on_event: F) {
        loop {
            match self.step() {
                StepResult::Done => break,
                StepResult::Attempt(ev) => {
                    if on_event(&ev) {
                        self.cancel();
                        break;
                    }
                }
            }
        }
    }

    /// Perform at most one judged trial.
    pub fn step(&mut self) -> StepResult {
        loop {
            if self.stop.is_some() {
                return StepResult::Done;
            }
            if self.counters.attempts >= self.config.max_attempts {
                self.finish(StopReason::AttemptBudget);
                continue;
            }
            if let Some(w) = self.config.max_wall_ms {
                if self.elapsed_ms() >= w {
                    self.finish(StopReason::WallTime);
                    continue;
                }
            }
            let phase = std::mem::replace(&mut self.phase, Phase::Done);
            match phase {
                Phase::Init => {
                    self.phase = self.new_region_pass(1);
                }
                Phase::Done => {
                    self.finish(StopReason::Completed);
                }
                Phase::Regions(mut st) => {
                    if let Some(group) = st.stack.pop() {
                        let label = format!("regions/pass-{}", st.pass);
                        let (ev, status) = self.try_units(&group, &label, st.pass);
                        match (ev, status) {
                            (None, _) => {
                                // Inapplicable or not smaller.
                                if group.len() > 1 {
                                    split_push(&mut st.stack, group);
                                } else {
                                    st.skipped_singletons += 1;
                                }
                                self.phase = Phase::Regions(st);
                            }
                            (Some(ev), status) => {
                                match status {
                                    Status::Pass => st.accepted += 1,
                                    Status::Fail | Status::Indeterminate => {
                                        if status == Status::Indeterminate && group.len() == 1 {
                                            st.indeterminate += 1;
                                        }
                                        if group.len() > 1 {
                                            split_push(&mut st.stack, group);
                                        }
                                    }
                                }
                                self.phase = Phase::Regions(st);
                                return StepResult::Attempt(Box::new(ev));
                            }
                        }
                    } else {
                        // End of pass.
                        self.passes_run += 1;
                        if st.accepted > 0 && st.pass < self.config.max_passes {
                            self.phase = self.new_region_pass(st.pass + 1);
                        } else {
                            if st.accepted == 0
                                && st.indeterminate == 0
                                && st.skipped_singletons == 0
                            {
                                self.claims.single_unit_irreducible = true;
                            }
                            self.phase = self.new_range_phase();
                        }
                    }
                }
                Phase::Ranges(mut st) => {
                    let len = self.best.len();
                    if st.pos >= len {
                        st.sweeps += 1;
                        if st.accepted_in_sweep {
                            // Something changed: sweep again at the same size.
                            st.accepted_in_sweep = false;
                            st.indeterminate_in_sweep = false;
                            st.skipped_in_sweep = false;
                            st.pos = 0;
                            // Region units may have become removable too.
                            self.claims.single_unit_irreducible = false;
                            self.phase = Phase::Ranges(st);
                        } else {
                            if st.k == 1 && !st.indeterminate_in_sweep && !st.skipped_in_sweep {
                                self.claims.single_byte_irreducible = true;
                            }
                            if st.k / 2 >= st.min.max(1) {
                                st.k /= 2;
                                st.pos = 0;
                                st.indeterminate_in_sweep = false;
                                st.skipped_in_sweep = false;
                                self.phase = Phase::Ranges(st);
                            } else {
                                self.phase = Phase::Done;
                            }
                        }
                        continue;
                    }
                    let end = (st.pos + st.k).min(len);
                    let pieces = self.best.slice(st.pos, end);
                    let mut ranges = Vec::new();
                    let mut has_generated = false;
                    for p in pieces {
                        match p {
                            Piece::Original { start, end } => ranges.push([start, end]),
                            Piece::Generated { .. } => has_generated = true,
                        }
                    }
                    if has_generated || ranges.is_empty() {
                        st.skipped_in_sweep = true;
                        st.pos += st.k;
                        self.phase = Phase::Ranges(st);
                        continue;
                    }
                    let region_ids = regions_for_ranges(self.transformer.regions(), &ranges);
                    let unit = Unit {
                        label: format!("bytes [{}..{}) of candidate", st.pos, end),
                        spec: UnitSpec::RemoveOriginal { ranges },
                        region_ids,
                    };
                    let label = format!("ranges/k-{}", st.k);
                    let (ev, status) =
                        self.try_units(std::slice::from_ref(&unit), &label, st.sweeps + 1);
                    match ev {
                        None => {
                            st.skipped_in_sweep = true;
                            st.pos += st.k;
                            self.phase = Phase::Ranges(st);
                        }
                        Some(ev) => {
                            match status {
                                Status::Pass => st.accepted_in_sweep = true,
                                Status::Fail => st.pos += st.k,
                                Status::Indeterminate => {
                                    st.indeterminate_in_sweep = true;
                                    st.pos += st.k;
                                }
                            }
                            self.phase = Phase::Ranges(st);
                            return StepResult::Attempt(Box::new(ev));
                        }
                    }
                }
            }
        }
    }

    fn finish(&mut self, reason: StopReason) {
        if self.stop.is_none() {
            self.stop = Some(reason);
        }
        if reason != StopReason::Completed {
            // Claims require a completed final sweep against the final candidate.
            self.claims = Claims::default();
        }
        self.phase = Phase::Done;
    }

    fn new_region_pass(&mut self, pass: u32) -> Phase {
        let units = self.transformer.units(&self.best);
        let stack = if units.is_empty() {
            vec![]
        } else {
            vec![units]
        };
        Phase::Regions(RegionPhase {
            pass,
            stack,
            accepted: 0,
            indeterminate: 0,
            skipped_singletons: 0,
        })
    }

    fn new_range_phase(&mut self) -> Phase {
        match (self.transformer.mode(), self.config.range_min_granularity) {
            (Mode::Pure, Some(min)) => {
                let len = self.best.len();
                let mut k = 1u64;
                while k * 2 <= len / 2 {
                    k *= 2;
                }
                if k < min.max(1) {
                    return Phase::Done;
                }
                Phase::Ranges(RangePhase {
                    k,
                    min: min.max(1),
                    pos: 0,
                    accepted_in_sweep: false,
                    indeterminate_in_sweep: false,
                    skipped_in_sweep: false,
                    sweeps: 0,
                })
            }
            _ => Phase::Done,
        }
    }

    /// Judge a candidate's bytes with cache.
    fn judge(&mut self, bytes: &[u8], raw_hash: &[u8; 32]) -> (Verdict, bool, f64) {
        let key = Cache::key(&self.oracle.config_key(), raw_hash);
        if let Some(v) = self.cache.get(&key) {
            self.counters.cache_hits += 1;
            return (v.clone(), true, 0.0);
        }
        let t0 = (self.clock)();
        let v = self.oracle.evaluate(bytes);
        let dt = (self.clock)() - t0;
        self.counters.oracle_evaluations += 1;
        self.cache.insert(key, v.clone());
        (v, false, dt)
    }

    /// Build, judge and possibly accept a trial from `units`.
    fn try_units(
        &mut self,
        units: &[Unit],
        strategy: &str,
        pass: u32,
    ) -> (Option<AttemptEvent>, Status) {
        let specs: Vec<UnitSpec> = units.iter().map(|u| u.spec.clone()).collect();
        let applied = match self.transformer.apply(&self.original, &self.best, &specs) {
            Ok(a) => a,
            Err(_) => {
                self.counters.skipped += 1;
                return (None, Status::Fail);
            }
        };
        if applied.candidate.len() >= self.best.len() {
            self.counters.skipped += 1;
            return (None, Status::Fail);
        }
        let bytes = applied.candidate.materialize(&self.original);
        let raw_hash = sha256(&bytes);
        let (verdict, cached, dt) = self.judge(&bytes, &raw_hash);
        self.counters.attempts += 1;
        let attempt_id = self.next_attempt_id;
        self.next_attempt_id += 1;

        let mut region_ids: Vec<String> = Vec::new();
        for u in units {
            for id in &u.region_ids {
                if !region_ids.contains(id) {
                    region_ids.push(id.clone());
                }
            }
        }
        let label = if units.len() == 1 {
            units[0].label.clone()
        } else {
            format!("{} units: {}", units.len(), summarize_labels(units))
        };
        let kind = match (self.transformer.mode(), &specs[0]) {
            (_, UnitSpec::RemoveOriginal { .. }) if strategy.starts_with("ranges") => {
                "delete_range"
            }
            (Mode::Pure, _) => "delete_regions",
            (Mode::Structural, _) => "structural",
        };
        let removed_original =
            newly_removed(self.original.len() as u64, &self.best, &applied.candidate);
        let status = verdict.status;
        let accepted = status == Status::Pass;
        let cand_hash = format!("sha256:{}", crate::hash::hex(&raw_hash));
        let ev = AttemptEvent {
            schema_version: EVENT_SCHEMA_VERSION,
            attempt_id,
            strategy: strategy.to_string(),
            pass,
            parent_candidate: self.best_hash.clone(),
            mode: self.transformer.mode(),
            operation: Operation {
                kind: kind.to_string(),
                units: specs.clone(),
                region_ids: region_ids.clone(),
                label,
            },
            removed_original,
            repairs: applied.repairs.clone(),
            parent_bytes: self.best.len(),
            candidate_bytes: applied.candidate.len(),
            oracle: OracleRecord {
                contract_id: self.oracle.contract_id().to_string(),
                status,
                stage: verdict.stage.clone(),
                reason: verdict.reason.clone(),
                decoder_id: self.oracle.decoder_id().to_string(),
                signature: verdict.signature.clone(),
                duration_ms: dt,
                cached,
            },
            accepted,
            candidate_sha256: accepted.then(|| cand_hash.clone()),
        };

        for id in &region_ids {
            let s = self.region_stats.entry(id.clone()).or_default();
            s.attempts += 1;
            match status {
                Status::Pass => s.passed += 1,
                Status::Fail => s.failed += 1,
                Status::Indeterminate => s.indeterminate += 1,
            }
            s.last_attempt_id = Some(attempt_id);
            s.last_status = Some(status);
            s.last_reason = Some(verdict.reason.clone());
            s.last_group_size = units.len();
        }

        match status {
            Status::Pass => {
                self.counters.accepted += 1;
                self.accepted.push(AcceptedMove {
                    attempt_id,
                    strategy: strategy.to_string(),
                    units: applied.applied.clone(),
                    labels: units.iter().map(|u| u.label.clone()).collect(),
                    repairs: applied.repairs,
                    size_before: self.best.len(),
                    size_after: applied.candidate.len(),
                    candidate_sha256: cand_hash.clone(),
                });
                self.best = applied.candidate;
                self.best_bytes = bytes;
                self.best_hash = cand_hash;
            }
            Status::Fail | Status::Indeterminate => {
                if status == Status::Fail {
                    self.counters.rejected += 1;
                } else {
                    self.counters.indeterminate += 1;
                }
                if self.config.rejected_log_capacity > 0 {
                    if self.rejected_log.len() >= self.config.rejected_log_capacity {
                        self.rejected_log.pop_front();
                    }
                    self.rejected_log.push_back(ev.clone());
                }
            }
        }
        (Some(ev), status)
    }
}

fn split_push(stack: &mut Vec<Vec<Unit>>, mut group: Vec<Unit>) {
    let mid = group.len() / 2;
    let second = group.split_off(mid);
    // Push second half first so the first half is tried next (stable order).
    stack.push(second);
    stack.push(group);
}

fn summarize_labels(units: &[Unit]) -> String {
    let mut s: Vec<&str> = units.iter().take(4).map(|u| u.label.as_str()).collect();
    if units.len() > 4 {
        s.push("…");
    }
    s.join(", ")
}

/// Apply a recorded move sequence from `start`, re-judging every step.
/// Returns the final candidate or a description of the first discrepancy.
pub fn replay_moves(
    original: &[u8],
    oracle: &dyn Oracle,
    transformer: &dyn Transformer,
    start: &Candidate,
    moves: &[AcceptedMove],
) -> Result<Candidate, String> {
    let mut cur = start.clone();
    for (i, m) in moves.iter().enumerate() {
        let applied = transformer
            .apply(original, &cur, &m.units)
            .map_err(|e| format!("move {}: cannot apply: {}", i + 1, e))?;
        if applied.applied != m.units {
            return Err(format!("move {}: not every recorded unit applies", i + 1));
        }
        if applied.candidate.len() >= cur.len() {
            return Err(format!("move {}: does not reduce size", i + 1));
        }
        let bytes = applied.candidate.materialize(original);
        let h = sha256_tagged(&bytes);
        if h != m.candidate_sha256 {
            return Err(format!(
                "move {}: produced {} but manifest records {}",
                i + 1,
                h,
                m.candidate_sha256
            ));
        }
        if applied.candidate.len() != m.size_after {
            return Err(format!("move {}: size mismatch", i + 1));
        }
        let v = oracle.evaluate(&bytes);
        if !v.is_pass() {
            return Err(format!(
                "move {}: oracle rejected replayed candidate: {}",
                i + 1,
                v.reason
            ));
        }
        cur = applied.candidate;
    }
    Ok(cur)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::region::{Region, RegionPolicy};
    use crate::transform::PureTransformer;
    use std::cell::Cell;

    /// Toy oracle: candidate passes iff it contains every "required" byte
    /// value in order (a subsequence oracle), with optional indeterminate
    /// trigger.
    struct SubseqOracle {
        required: Vec<u8>,
        calls: Cell<u64>,
    }
    impl Oracle for SubseqOracle {
        fn contract_id(&self) -> &str {
            "toy-subseq-v1"
        }
        fn decoder_id(&self) -> &str {
            "toy@0"
        }
        fn adapter_id(&self) -> &str {
            "toy@0"
        }
        fn config_key(&self) -> String {
            format!("toy:{:?}", self.required)
        }
        fn evaluate(&self, c: &[u8]) -> Verdict {
            self.calls.set(self.calls.get() + 1);
            if crate::candidate::is_byte_subsequence(c, &self.required) {
                Verdict::pass(None)
            } else {
                Verdict::fail("compare", "required byte missing")
            }
        }
    }

    fn regions(n: u64, size: u64) -> Vec<Region> {
        (0..n)
            .map(|i| Region {
                id: format!("r{}", i),
                offset: i * size,
                len: size,
                kind: "block".into(),
                label: format!("block {}", i),
                parent: None,
                policy: RegionPolicy::Tryable,
                policy_reason: String::new(),
                hints: vec![],
            })
            .collect()
    }

    fn engine(original: Vec<u8>, required: Vec<u8>, preset: Preset, block: u64) -> Engine {
        let n = original.len() as u64 / block;
        let orig: Rc<[u8]> = original.into();
        let oracle = Rc::new(SubseqOracle {
            required,
            calls: Cell::new(0),
        });
        let t = Rc::new(PureTransformer::new(regions(n, block), "toy@0"));
        let cfg = SearchConfig::preset(preset, Mode::Pure);
        Engine::new(
            orig.clone(),
            oracle,
            t,
            cfg,
            Candidate::original(orig.len() as u64),
            Box::new(|| 0.0),
        )
    }

    #[test]
    fn removes_unneeded_blocks_and_keeps_required() {
        // 8 blocks of 4 bytes; required bytes live in blocks 1 and 6.
        let mut o: Vec<u8> = (0..32).map(|i| 100 + i as u8).collect();
        o[5] = 1;
        o[26] = 2;
        let mut e = engine(o.clone(), vec![1, 2], Preset::Quick, 4);
        e.run(|_| false);
        assert_eq!(e.stop_reason(), Some(StopReason::Completed));
        assert_eq!(e.best().len(), 8);
        let b = e.best_bytes().to_vec();
        assert!(crate::candidate::is_byte_subsequence(&b, &[1, 2]));
        assert!(e.claims().single_unit_irreducible);
        // Sizes strictly decrease along accepted path.
        let mut last = 32;
        for m in e.accepted_moves() {
            assert_eq!(m.size_before, last);
            assert!(m.size_after < m.size_before);
            last = m.size_after;
        }
    }

    #[test]
    fn byte_level_reaches_required_core() {
        let mut o: Vec<u8> = (0..64).map(|i| 100 + i as u8).collect();
        o[10] = 1;
        o[40] = 2;
        let mut e = engine(o, vec![1, 2], Preset::Exhaustive, 8);
        e.run(|_| false);
        assert_eq!(e.best_bytes(), &[1, 2]);
        assert!(e.claims().single_byte_irreducible);
    }

    #[test]
    fn budget_stops_and_keeps_best() {
        let o: Vec<u8> = (0..64).map(|i| 100 + i as u8).collect();
        let mut e = engine(o, vec![100, 163], Preset::Quick, 4);
        e.config.max_attempts = 3;
        e.run(|_| false);
        assert_eq!(e.stop_reason(), Some(StopReason::AttemptBudget));
        assert_eq!(e.counters().attempts, 3);
        assert_eq!(e.claims(), &Claims::default());
        assert!(e.best().len() <= 64);
    }

    #[test]
    fn cancellation_is_immediate() {
        let o: Vec<u8> = (0..64).map(|i| 100 + i as u8).collect();
        let mut e = engine(o, vec![100], Preset::Quick, 4);
        let mut seen = 0;
        e.run(|_| {
            seen += 1;
            seen == 2
        });
        assert_eq!(e.stop_reason(), Some(StopReason::Cancelled));
        assert_eq!(e.counters().attempts, 2);
        assert!(matches!(e.step(), StepResult::Done));
    }

    #[test]
    fn deterministic_event_sequence() {
        let mut o: Vec<u8> = (0..48).map(|i| 100 + i as u8).collect();
        o[7] = 1;
        let run = || {
            let mut e = engine(o.clone(), vec![1], Preset::Balanced, 4);
            let mut ids = vec![];
            e.run(|ev| {
                ids.push((ev.operation.units.clone(), ev.accepted));
                false
            });
            (ids, e.best_hash().to_string())
        };
        assert_eq!(run(), run());
    }

    #[test]
    fn replay_reproduces_and_detects_tampering() {
        let mut o: Vec<u8> = (0..32).map(|i| 100 + i as u8).collect();
        o[5] = 1;
        let mut e = engine(o.clone(), vec![1], Preset::Quick, 4);
        e.run(|_| false);
        let moves = e.accepted_moves().to_vec();
        let oracle = SubseqOracle {
            required: vec![1],
            calls: Cell::new(0),
        };
        let t = PureTransformer::new(regions(8, 4), "toy@0");
        let c = replay_moves(&o, &oracle, &t, &Candidate::original(32), &moves).unwrap();
        assert_eq!(&c, e.best());
        let mut bad = moves.clone();
        bad[0].candidate_sha256 = "sha256:00".into();
        assert!(replay_moves(&o, &oracle, &t, &Candidate::original(32), &bad).is_err());
    }

    /// Reference check on tiny spaces: compare heuristic against all subsets.
    /// Characterizes, does not prove, behavior on real files.
    #[test]
    fn small_space_reference_enumeration() {
        // Oracle: pass iff number of retained 4-byte blocks with marker is
        // even (non-monotone predicate). Heuristic may miss the optimum.
        struct Parity;
        impl Oracle for Parity {
            fn contract_id(&self) -> &str {
                "parity"
            }
            fn decoder_id(&self) -> &str {
                "p"
            }
            fn adapter_id(&self) -> &str {
                "p"
            }
            fn config_key(&self) -> String {
                "parity".into()
            }
            fn evaluate(&self, c: &[u8]) -> Verdict {
                let n = c.iter().filter(|b| **b == 7).count();
                if n >= 2 && n % 2 == 0 {
                    Verdict::pass(None)
                } else {
                    Verdict::fail("compare", "odd")
                }
            }
        }
        let mut o = vec![0u8; 24];
        for b in [0usize, 4, 8, 12] {
            o[b] = 7;
        }
        let orig: Rc<[u8]> = o.clone().into();
        let t = Rc::new(PureTransformer::new(regions(6, 4), "toy@0"));
        let mut e = Engine::new(
            orig,
            Rc::new(Parity),
            t,
            SearchConfig::preset(Preset::Quick, Mode::Pure),
            Candidate::original(24),
            Box::new(|| 0.0),
        );
        e.run(|_| false);
        // Global optimum over block subsets: 2 marker blocks = 8 bytes.
        let mut best = 24;
        for mask in 0u32..64 {
            let kept: Vec<u8> = (0..6)
                .filter(|i| mask & (1 << i) != 0)
                .flat_map(|i| o[i * 4..i * 4 + 4].to_vec())
                .collect();
            if Parity.evaluate(&kept).is_pass() {
                best = best.min(kept.len());
            }
        }
        assert_eq!(best, 8);
        assert!(e.best().len() as usize >= best);
    }
}
