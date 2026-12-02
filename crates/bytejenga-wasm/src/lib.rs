//! Browser bindings. A `Lab` runs inside a Web Worker; the worker calls
//! `step` in small slices so pause/cancel messages are handled between them.
//! All data exchange is JSON strings or byte arrays.

use bytejenga_core::engine::{Counters, Engine, SearchConfig, StepResult, StopReason};
use bytejenga_core::hash::sha256_tagged;
use bytejenga_core::history::History;
use bytejenga_core::oracle::Status;
use bytejenga_core::report::{build_report, mode_note, ReportInput};
use bytejenga_core::transform::{generated_in, Transformer};
use bytejenga_core::{AcceptedMove, Candidate, Mode, Oracle, Preset, Region};
use bytejenga_png::{Contract, Limits, PngOracle};
use serde::Serialize;
use serde_json::json;
use std::collections::BTreeMap;
use std::rc::Rc;
use wasm_bindgen::prelude::*;

fn now() -> f64 {
    js_sys::Date::now()
}

fn err(s: impl std::fmt::Display) -> JsValue {
    JsValue::from_str(&s.to_string())
}

#[derive(Default, Serialize, Clone)]
struct Stats {
    attempts: u64,
    passed: u64,
    failed: u64,
    indeterminate: u64,
    last_attempt_id: Option<u64>,
    last_status: Option<Status>,
    last_reason: Option<String>,
    last_label: Option<String>,
}

#[wasm_bindgen]
pub struct Lab {
    original: Rc<[u8]>,
    contract: Contract,
    mode: Mode,
    oracle: Rc<PngOracle>,
    transformer: Rc<dyn Transformer>,
    regions: Vec<Region>,
    config: SearchConfig,
    history: History,
    engine: Option<Engine>,
    totals: Counters,
    stats: BTreeMap<String, Stats>,
    next_attempt: u64,
    started: f64,
}

#[wasm_bindgen]
impl Lab {
    /// Validate the original and prepare a lab. Throws on baseline failure.
    #[wasm_bindgen(constructor)]
    pub fn new(
        bytes: &[u8],
        contract: &str,
        mode: &str,
        preset: &str,
        max_attempts: Option<f64>,
    ) -> Result<Lab, JsValue> {
        let contract = Contract::parse(contract).ok_or_else(|| err("unknown contract"))?;
        let mode = Mode::parse(mode).ok_or_else(|| err("unknown mode"))?;
        let preset = Preset::parse(preset).ok_or_else(|| err("unknown preset"))?;
        let limits = Limits::browser();
        let p = bytejenga_png::prepare(bytes, contract, mode, limits).map_err(err)?;
        let mut config = SearchConfig::preset(preset, mode);
        if let Some(m) = max_attempts {
            if m >= 1.0 {
                config.max_attempts = m as u64;
            }
        }
        let original: Rc<[u8]> = bytes.to_vec().into();
        let root = Candidate::original(bytes.len() as u64);
        let history = History::new(root, sha256_tagged(bytes), 20_000);
        Ok(Lab {
            original,
            contract,
            mode,
            oracle: p.oracle,
            transformer: p.transformer,
            regions: p.regions,
            config,
            history,
            engine: None,
            totals: Counters::default(),
            stats: BTreeMap::new(),
            next_attempt: 1,
            started: now(),
        })
    }

    /// Static information: regions, contract, decoder, limits, strategy.
    pub fn info(&self) -> String {
        let b = self.oracle.baseline();
        json!({
            "original_size": self.original.len(),
            "original_sha256": self.oracle.original_sha(),
            "width": b.width, "height": b.height, "depth": b.depth,
            "baseline_signature": self.oracle.baseline_signature(),
            "contract": { "id": self.contract.id(), "title": self.contract.title(), "description": self.contract.description() },
            "decoder_id": self.oracle.decoder_id(),
            "adapter_id": self.oracle.adapter_id(),
            "transformer_id": self.transformer.transformer_id(),
            "mode": self.mode, "mode_note": mode_note(self.mode),
            "strategy": self.config.describe(self.mode),
            "config": self.config,
            "limits": self.oracle.limits(),
            "regions": self.regions,
            "limitations": bytejenga_png::limitations(self.contract),
        })
        .to_string()
    }

    fn ensure_engine(&mut self) {
        if self.engine.is_none() {
            let start = self.history.head().candidate.clone();
            let mut e = Engine::new(
                self.original.clone(),
                self.oracle.clone(),
                self.transformer.clone(),
                self.config.clone(),
                start,
                Box::new(now),
            );
            if self.config.max_attempts > self.totals.attempts {
                // Budget is shared across branches of one lab.
                let mut c = self.config.clone();
                c.max_attempts = self.config.max_attempts - self.totals.attempts;
                e = Engine::new(
                    self.original.clone(),
                    self.oracle.clone(),
                    self.transformer.clone(),
                    c,
                    self.history.head().candidate.clone(),
                    Box::new(now),
                );
            } else {
                e.cancel();
            }
            self.engine = Some(e);
        }
    }

    fn record(&mut self, ev: &mut bytejenga_core::AttemptEvent) {
        // Lab-wide attempt numbering across branches.
        ev.attempt_id = self.next_attempt;
        self.next_attempt += 1;
        self.totals.attempts += 1;
        if ev.oracle.cached {
            self.totals.cache_hits += 1;
        } else {
            self.totals.oracle_evaluations += 1;
        }
        match ev.oracle.status {
            Status::Pass => self.totals.accepted += 1,
            Status::Fail => self.totals.rejected += 1,
            Status::Indeterminate => self.totals.indeterminate += 1,
        }
        for id in &ev.operation.region_ids {
            let s = self.stats.entry(id.clone()).or_default();
            s.attempts += 1;
            match ev.oracle.status {
                Status::Pass => s.passed += 1,
                Status::Fail => s.failed += 1,
                Status::Indeterminate => s.indeterminate += 1,
            }
            s.last_attempt_id = Some(ev.attempt_id);
            s.last_status = Some(ev.oracle.status);
            s.last_reason = Some(ev.oracle.reason.clone());
            s.last_label = Some(ev.operation.label.clone());
        }
    }

    /// Run up to `max_steps` judged trials or until `max_ms` elapses.
    /// Returns JSON `{events, done, stop_reason}`.
    pub fn step(&mut self, max_steps: u32, max_ms: f64) -> String {
        self.ensure_engine();
        let t0 = now();
        let mut events = Vec::new();
        let mut done = false;
        for _ in 0..max_steps {
            let e = self.engine.as_mut().unwrap();
            match e.step() {
                StepResult::Done => {
                    done = true;
                    break;
                }
                StepResult::Attempt(mut ev) => {
                    let accepted_move: Option<AcceptedMove> = if ev.accepted {
                        e.accepted_moves().last().cloned()
                    } else {
                        None
                    };
                    let cand = e.best().clone();
                    self.record(&mut ev);
                    if let Some(mut m) = accepted_move {
                        m.attempt_id = ev.attempt_id;
                        if self.history.push(cand, m, "auto").is_err() {
                            self.engine.as_mut().unwrap().cancel();
                        }
                    }
                    events.push(*ev);
                }
            }
            if now() - t0 >= max_ms {
                break;
            }
        }
        let stop = self.engine.as_ref().and_then(|e| e.stop_reason());
        json!({ "events": events, "done": done || stop.is_some(), "stop_reason": stop }).to_string()
    }

    /// Cancel the running search; the best verified candidate is kept.
    pub fn cancel(&mut self) {
        if let Some(e) = self.engine.as_mut() {
            e.cancel();
        }
    }

    /// Current state for rendering.
    pub fn state(&self) -> String {
        let head = self.history.head();
        let n = self.original.len() as u64;
        let mut pos = 0u64;
        let layout: Vec<serde_json::Value> = head
            .candidate
            .pieces()
            .iter()
            .map(|p| {
                let l = p.len();
                let v = match p {
                    bytejenga_core::Piece::Original { start, end } => {
                        json!({"kind":"original","cand":[pos,pos+l],"orig":[start,end]})
                    }
                    bytejenga_core::Piece::Generated { note, .. } => {
                        json!({"kind":"generated","cand":[pos,pos+l],"note":note})
                    }
                };
                pos += l;
                v
            })
            .collect();
        let stop = self.engine.as_ref().and_then(|e| e.stop_reason());
        let claims = match &self.engine {
            Some(e)
                if e.stop_reason() == Some(StopReason::Completed)
                    && e.best_hash() == head.sha256 =>
            {
                e.claims().clone()
            }
            _ => Default::default(),
        };
        json!({
            "head": head.id,
            "size": head.size,
            "sha256": head.sha256,
            "original_size": n,
            "removed_original_bytes": head.candidate.removed_original_bytes(n),
            "generated_bytes": head.candidate.generated_bytes(),
            "pure_subsequence": head.candidate.is_pure_subsequence(),
            "removed_ranges": head.candidate.removed_original_ranges(n),
            "layout": layout,
            "repairs": generated_in(&head.candidate).iter().map(|(o, b, note)| json!({"offset": o, "len": b.len(), "note": note})).collect::<Vec<_>>(),
            "totals": self.totals,
            "budget": self.config.max_attempts,
            "stop_reason": stop,
            "running_engine": self.engine.is_some(),
            "claims": claims,
            "region_stats": self.stats,
            "elapsed_ms": now() - self.started,
            "history": self.history.nodes().iter().map(|h| json!({
                "id": h.id, "parent": h.parent, "size": h.size, "source": h.source,
                "label": h.via.as_ref().map(|m| m.labels.join(", ")).unwrap_or_else(|| "original".into()),
                "attempt_id": h.via.as_ref().map(|m| m.attempt_id),
                "repairs": h.via.as_ref().map(|m| m.repairs.len()).unwrap_or(0),
            })).collect::<Vec<_>>(),
        })
        .to_string()
    }

    /// Bytes of the current verified candidate.
    pub fn candidate_bytes(&self) -> Vec<u8> {
        self.history.head().candidate.materialize(&self.original)
    }

    /// 8-bit RGBA decoded from the *current candidate's bytes* for preview.
    pub fn candidate_rgba(&self) -> Result<Vec<u8>, JsValue> {
        let b = self.candidate_bytes();
        self.oracle
            .decode_for_preview(&b)
            .map(|r| r.to_rgba8())
            .map_err(err)
    }

    /// 8-bit RGBA of the original's baseline raster.
    pub fn original_rgba(&self) -> Vec<u8> {
        self.oracle.baseline().to_rgba8()
    }

    /// Original bytes `[start, start+len)` for the hex inspector (bounded).
    pub fn original_slice(&self, start: f64, len: f64) -> Vec<u8> {
        let s = (start.max(0.0) as usize).min(self.original.len());
        let e = (s + (len.max(0.0) as usize).min(4096)).min(self.original.len());
        self.original[s..e].to_vec()
    }

    /// Candidate offset of an original byte in the current head, or -1.
    pub fn map_original(&self, off: f64) -> f64 {
        self.history
            .head()
            .candidate
            .original_to_candidate(off as u64)
            .map(|v| v as f64)
            .unwrap_or(-1.0)
    }

    /// Try a user-selected removal. Accepted -> new history node.
    /// Either way the search engine is reset to start from the head.
    pub fn manual_remove(&mut self, region_id: &str) -> String {
        if self.totals.attempts >= self.config.max_attempts.saturating_add(10_000) {
            return json!({"error": "attempt limit reached"}).to_string();
        }
        let head = self.history.head().candidate.clone();
        let unit = match self.transformer.unit_for_region(&head, region_id) {
            Ok(u) => u,
            Err(e) => return json!({"error": e}).to_string(),
        };
        let applied =
            match self
                .transformer
                .apply(&self.original, &head, std::slice::from_ref(&unit.spec))
            {
                Ok(a) => a,
                Err(e) => return json!({"error": e}).to_string(),
            };
        if applied.candidate.len() >= head.len() {
            return json!({"error": "removal would not make the file smaller"}).to_string();
        }
        let bytes = applied.candidate.materialize(&self.original);
        let t0 = now();
        let v = self.oracle.evaluate(&bytes);
        let dt = now() - t0;
        let hash = sha256_tagged(&bytes);
        let mut ev = bytejenga_core::AttemptEvent {
            schema_version: bytejenga_core::engine::EVENT_SCHEMA_VERSION,
            attempt_id: 0,
            strategy: "manual".into(),
            pass: 0,
            parent_candidate: self.history.head().sha256.clone(),
            mode: self.mode,
            operation: bytejenga_core::engine::Operation {
                kind: "manual".into(),
                units: vec![unit.spec.clone()],
                region_ids: unit.region_ids.clone(),
                label: unit.label.clone(),
            },
            removed_original: bytejenga_core::transform::newly_removed(
                self.original.len() as u64,
                &head,
                &applied.candidate,
            ),
            repairs: applied.repairs.clone(),
            parent_bytes: head.len(),
            candidate_bytes: applied.candidate.len(),
            oracle: bytejenga_core::engine::OracleRecord {
                contract_id: self.oracle.contract_id().into(),
                status: v.status,
                stage: v.stage.clone(),
                reason: v.reason.clone(),
                decoder_id: self.oracle.decoder_id().into(),
                signature: v.signature.clone(),
                duration_ms: dt,
                cached: false,
            },
            accepted: v.is_pass(),
            candidate_sha256: v.is_pass().then(|| hash.clone()),
        };
        self.record(&mut ev);
        if v.is_pass() {
            let m = AcceptedMove {
                attempt_id: ev.attempt_id,
                strategy: "manual".into(),
                units: applied.applied,
                labels: vec![unit.label],
                repairs: applied.repairs,
                size_before: head.len(),
                size_after: applied.candidate.len(),
                candidate_sha256: hash,
            };
            if let Err(e) = self.history.push(applied.candidate, m, "manual") {
                return json!({"error": e}).to_string();
            }
            self.engine = None;
        }
        json!({ "event": ev }).to_string()
    }

    /// Move to an earlier verified candidate (undo / branch point). The next
    /// `step` starts a new search from there.
    pub fn checkout(&mut self, node: u32) -> Result<(), JsValue> {
        self.history.checkout(node as usize).map_err(err)?;
        self.engine = None;
        Ok(())
    }

    /// Discard the finished engine so the next `step` searches again from
    /// the head (e.g. after a manual move).
    pub fn reset_search(&mut self) {
        self.engine = None;
    }

    /// Full experiment report / replay manifest for the current head.
    pub fn report(&self) -> String {
        let head = self.history.head();
        let (stop, passes, claims) = match &self.engine {
            Some(e) if e.best_hash() == head.sha256 => {
                (e.stop_reason(), e.passes_run(), e.claims().clone())
            }
            _ => (None, 0, Default::default()),
        };
        let r = build_report(ReportInput {
            original: &self.original,
            input_name: None,
            oracle: self.oracle.as_ref(),
            contract_description: self.contract.description().into(),
            transformer: self.transformer.as_ref(),
            config: self.config.clone(),
            stop_reason: stop,
            passes_run: passes,
            elapsed_ms: now() - self.started,
            counters: self.totals.clone(),
            claims,
            moves: self.history.path_moves(head.id),
            final_candidate: head.candidate.clone(),
            limitations: bytejenga_png::limitations(self.contract),
        });
        serde_json::to_string_pretty(&r).unwrap_or_default()
    }
}

/// Contract list for the UI.
#[wasm_bindgen]
pub fn contracts() -> String {
    serde_json::to_string(
        &Contract::all()
            .iter()
            .map(|c| json!({"id": c.id(), "title": c.title(), "description": c.description()}))
            .collect::<Vec<_>>(),
    )
    .unwrap()
}

/// Read-only inspection (no Lab needed), used for invalid inputs.
#[wasm_bindgen]
pub fn inspect(bytes: &[u8]) -> String {
    serde_json::to_string(&bytejenga_png::inspect(bytes, &Limits::browser())).unwrap_or_default()
}

/// Replay a manifest against an original; returns JSON `{ok, sha256, size, error}`.
#[wasm_bindgen]
pub fn replay(original: &[u8], manifest: &str) -> String {
    let r = match bytejenga_core::report::parse_report(manifest) {
        Ok(r) => r,
        Err(e) => return json!({"ok": false, "error": e}).to_string(),
    };
    if sha256_tagged(original) != r.input.sha256 {
        return json!({"ok": false, "error": "original does not match manifest"}).to_string();
    }
    let Some(contract) = Contract::parse(&r.contract.id) else {
        return json!({"ok": false, "error": "unknown contract"}).to_string();
    };
    let p = match bytejenga_png::prepare(original, contract, r.mode, Limits::browser()) {
        Ok(p) => p,
        Err(e) => return json!({"ok": false, "error": e.to_string()}).to_string(),
    };
    let start = Candidate::original(original.len() as u64);
    match bytejenga_core::engine::replay_moves(
        original,
        p.oracle.as_ref(),
        p.transformer.as_ref(),
        &start,
        &r.accepted_moves,
    ) {
        Ok(c) => {
            let b = c.materialize(original);
            let h = sha256_tagged(&b);
            json!({"ok": h == r.result.sha256, "sha256": h, "size": b.len()}).to_string()
        }
        Err(e) => json!({"ok": false, "error": e}).to_string(),
    }
}

/// Bytes of a built-in fixture by name (for parity tests).
#[wasm_bindgen]
pub fn fixture(name: &str) -> Vec<u8> {
    bytejenga_png::fixtures::all()
        .into_iter()
        .find(|f| f.name == name)
        .map(|f| f.bytes)
        .unwrap_or_default()
}

#[wasm_bindgen]
pub fn version() -> String {
    format!(
        "bytejenga {} / {}",
        env!("CARGO_PKG_VERSION"),
        bytejenga_png::DECODER_ID
    )
}

// Keep Oracle trait in scope for decoder_id().
#[allow(dead_code)]
fn _assert_oracle(o: &PngOracle) -> &dyn Oracle {
    o
}
