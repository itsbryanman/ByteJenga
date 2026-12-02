// ByteJenga playground UI (main thread). Rendering and interaction only;
// every byte decision is made by the WASM core inside the worker.
// Untrusted strings (metadata labels, reasons) are only ever set via
// textContent, never as HTML.

const $ = (id) => document.getElementById(id);
const worker = new Worker(new URL("./worker.js", import.meta.url), { type: "module" });

const S = {
  info: null,
  state: null,
  regions: [],
  top: [],
  origRgba: null,
  candRgba: null,
  showOriginal: false,
  running: false,
  done: false,
  events: [], // bounded timeline
  flashes: [], // {ranges, kind, t}
  selected: null, // original offset
  view: [0, 0],
  fileName: null,
  lastBytes: null,
  reduced: matchMedia("(prefers-reduced-motion: reduce)").matches,
};
const MAX_TIMELINE = 3000;
const MAX_LOG = 250;

const fmt = (n) => Number(n).toLocaleString("en-US");
const pct = (a, b) => (b ? ((a * 100) / b).toFixed(1) : "0.0");
function el(tag, props = {}, ...kids) {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(props)) {
    if (k === "class") e.className = v;
    else if (k === "text") e.textContent = v;
    else if (k.startsWith("on")) e.addEventListener(k.slice(2), v);
    else e.setAttribute(k, v);
  }
  for (const c of kids) if (c != null) e.append(c);
  return e;
}

// ---------- worker messages ----------
worker.onmessage = (ev) => {
  const m = ev.data;
  switch (m.type) {
    case "hello": {
      const sel = $("contract");
      sel.replaceChildren(...m.contracts.map((c) => el("option", { value: c.id, text: c.title })));
      S.contracts = m.contracts;
      updateContractDesc();
      $("version").textContent = m.version;
      break;
    }
    case "loaded":
      S.info = m.info;
      S.regions = m.info.regions;
      S.top = S.regions.filter((r) => !r.parent).sort((a, b) => a.offset - b.offset);
      S.origRgba = m.originalRgba;
      S.view = [0, m.info.original_size];
      S.events = [];
      S.flashes = [];
      S.selected = null;
      S.done = false;
      $("log").replaceChildren();
      applyState(m.state);
      setCandidate(m);
      $("drop").hidden = true;
      $("lab").hidden = false;
      renderAbout();
      renderInspector();
      resize();
      setRunning(false);
      setStatus(`Baseline verified: ${m.info.width}×${m.info.height}, ${m.info.depth}-bit canonical RGBA. Ready.`);
      break;
    case "load-error": {
      setRunning(false);
      const ins = m.inspection;
      const why = m.message.replace(/^Error:\s*/, "");
      alertBox(`This file can't be used under the selected contract: ${why}` +
        (ins && ins.chunks && ins.chunks.length ? ` (${ins.chunks.length} chunks scanned)` : ""));
      break;
    }
    case "events":
      for (const e of m.events) onEvent(e);
      applyState(m.state);
      setCandidate(m);
      if (m.done) {
        S.done = true;
        setRunning(false);
        const r = m.stop_reason;
        setStatus(r === "completed" ? "Search completed. Every accepted candidate was verified."
          : r === "attempt_budget" ? "Stopped: attempt budget reached. Best verified candidate kept; search incomplete."
          : r === "cancelled" ? "Cancelled. Best verified candidate kept."
          : r === "wall_time" ? "Stopped: time limit. Search incomplete." : "Stopped.");
      }
      break;
    case "paused":
      applyState(m.state);
      setStatus("Paused. The current candidate is verified.");
      break;
    case "manual": {
      const r = m.result;
      if (r.error) {
        setStatus(`Manual removal not possible: ${r.error}`);
      } else {
        onEvent(r.event);
        setStatus(r.event.accepted
          ? `Manual removal accepted: ${r.event.operation.label} (${r.event.oracle.reason}).`
          : `Manual removal rejected — ${r.event.oracle.stage}: ${r.event.oracle.reason}. Previous candidate kept.`);
      }
      applyState(m.state);
      setCandidate(m);
      S.done = false;
      break;
    }
    case "checkout":
      applyState(m.state);
      setCandidate(m);
      S.done = false;
      setStatus(`Moved to verified candidate #${m.state.head}. Start pulling to search from here (a new branch).`);
      break;
    case "hex":
      if (m.token === S.hexToken) renderHex(m);
      break;
    case "export":
      doExport(m);
      break;
    case "error":
      setRunning(false);
      setStatus(`Error: ${m.message}. The last verified candidate is unaffected.`);
      break;
  }
};
worker.onerror = (e) => {
  setRunning(false);
  setStatus(`The worker stopped unexpectedly (${e.message || "crash"}). Reload the file to start again; no unverified result was kept.`);
};
worker.postMessage({ type: "hello" });

function alertBox(text) {
  $("drop").hidden = false;
  $("lab").hidden = true;
  let box = $("drop").querySelector(".error");
  if (!box) {
    box = el("p", { class: "error", role: "alert" });
    $("drop").querySelector(".drop-inner").prepend(box);
  }
  box.textContent = text;
}

// ---------- loading ----------
function currentSetup() {
  return { contract: $("contract").value, mode: $("mode").value, preset: $("preset").value };
}
function loadBytes(bytes, name) {
  S.lastBytes = bytes;
  S.fileName = name;
  const err = $("drop").querySelector(".error");
  if (err) err.remove();
  setStatus("Validating baseline…");
  worker.postMessage({ type: "load", bytes: bytes.slice().buffer, ...currentSetup() });
}
async function loadSample(name) {
  const res = await fetch(`public/samples/${name}`);
  loadBytes(new Uint8Array(await res.arrayBuffer()), name);
}
async function loadFile(f) {
  if (!f) return;
  if (f.size > 8 * 1024 * 1024) {
    alertBox(`${f.name} is ${fmt(f.size)} bytes; the browser limit is 8 MiB. Use the CLI for larger files.`);
    return;
  }
  loadBytes(new Uint8Array(await f.arrayBuffer()), f.name);
}
document.querySelectorAll("[data-sample]").forEach((b) => b.addEventListener("click", () => loadSample(b.dataset.sample)));
$("file").addEventListener("change", (e) => loadFile(e.target.files[0]));
for (const t of ["dragover", "dragenter"]) document.addEventListener(t, (e) => { e.preventDefault(); document.body.classList.add("dragging"); });
for (const t of ["dragleave", "drop"]) document.addEventListener(t, (e) => { e.preventDefault(); document.body.classList.remove("dragging"); });
document.addEventListener("drop", (e) => loadFile(e.dataTransfer.files[0]));

function updateContractDesc() {
  const c = (S.contracts || []).find((x) => x.id === $("contract").value);
  $("contract-desc").textContent = c ? c.description : "";
}
for (const id of ["contract", "mode", "preset"]) {
  $(id).addEventListener("change", () => {
    updateContractDesc();
    if (S.lastBytes && !$("lab").hidden) {
      // Changing the contract or mode never reuses earlier acceptances.
      setStatus("Settings changed: starting a separate run from the original.");
      loadBytes(S.lastBytes, S.fileName);
    }
  });
}

// ---------- controls ----------
function setRunning(r) {
  S.running = r;
  $("start").textContent = r ? "Pause" : S.done ? "Search again" : "Start pulling";
  $("start").setAttribute("aria-pressed", String(r));
  $("step").disabled = r;
}
$("start").addEventListener("click", () => {
  if (S.running) {
    worker.postMessage({ type: "pause" });
    setRunning(false);
  } else {
    if (S.done) worker.postMessage({ type: "checkout", node: S.state.head }); // fresh search from head
    S.done = false;
    worker.postMessage({ type: "pace", pace: Number($("speed").value) });
    worker.postMessage({ type: "run" });
    setRunning(true);
    setStatus("Pulling… every accepted removal is decoded and compared before it counts.");
  }
});
$("step").addEventListener("click", () => {
  if (S.done) worker.postMessage({ type: "checkout", node: S.state.head });
  S.done = false;
  worker.postMessage({ type: "step" });
});
$("cancel").addEventListener("click", () => worker.postMessage({ type: "cancel" }));
$("undo").addEventListener("click", () => {
  const h = S.state && S.state.history.find((n) => n.id === S.state.head);
  if (h && h.parent != null) worker.postMessage({ type: "checkout", node: h.parent });
});
$("speed").addEventListener("change", () => {
  worker.postMessage({ type: "pace", pace: Number($("speed").value) });
  updatePaceNote();
});
$("reduced").checked = S.reduced;
$("reduced").addEventListener("change", (e) => { S.reduced = e.target.checked; });
$("new-file").addEventListener("click", () => {
  worker.postMessage({ type: "pause" });
  setRunning(false);
  $("lab").hidden = true;
  $("drop").hidden = false;
});
$("show-cand").addEventListener("click", () => setPreviewSource(false));
$("show-orig").addEventListener("click", () => setPreviewSource(true));
$("export-png").addEventListener("click", () => worker.postMessage({ type: "export", what: "png" }));
$("export-report").addEventListener("click", () => worker.postMessage({ type: "export", what: "report" }));
$("export-card").addEventListener("click", () => worker.postMessage({ type: "export", what: "card" }));
function updatePaceNote() {
  const v = Number($("speed").value);
  $("pace-note").textContent = v
    ? `Paced: real attempts are executed at ≈${v}/s so you can watch them. Nothing is pre-computed or replayed.`
    : "Unpaced: attempts run as fast as the worker can verify them; the display batches updates.";
}
updatePaceNote();

document.addEventListener("keydown", (e) => {
  if (e.target.closest("input, select, textarea") || $("lab").hidden) return;
  if (e.key === " " && e.target === document.body) { e.preventDefault(); $("start").click(); }
  else if (e.key === "s") $("step").click();
  else if (e.key === "u") $("undo").click();
});

// ---------- state ----------
function applyState(st) {
  S.state = st;
  renderNumbers();
  renderRegions();
  renderHistory();
  renderStrip();
  if (S.selected != null) renderInspector();
  draw();
}

function setCandidate(m) {
  if (m.candidateRgba) S.candRgba = m.candidateRgba;
  if (m.candidateError) {
    S.candRgba = null;
    $("preview-note").textContent = `Candidate preview could not be decoded: ${m.candidateError}`;
  }
  drawPreview();
}

function setPreviewSource(orig) {
  S.showOriginal = orig;
  $("show-orig").setAttribute("aria-pressed", String(orig));
  $("show-cand").setAttribute("aria-pressed", String(!orig));
  drawPreview();
}

function sameBuffer(a, b) {
  if (!a || !b || a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) if (a[i] !== b[i]) return false;
  return true;
}

function drawPreview() {
  if (!S.info) return;
  const c = $("preview");
  const { width: w, height: h } = S.info;
  const px = S.showOriginal ? S.origRgba : S.candRgba;
  c.width = w;
  c.height = h;
  const ctx = c.getContext("2d");
  if (px) ctx.putImageData(new ImageData(new Uint8ClampedArray(px), w, h), 0, 0);
  const same = sameBuffer(S.candRgba, S.origRgba);
  const depthNote = S.info.depth === 16 ? " (shown at 8 bits; compared at 16)" : "";
  $("preview-note").textContent = S.showOriginal
    ? `Showing the ORIGINAL's decoded pixels${depthNote}.`
    : `Decoded from the current candidate's own bytes${depthNote}. ` +
      (same ? "Preview buffer is byte-identical to the original's." : "Preview buffer DIFFERS from the original (allowed only by the decodable contract).");
}

function onEvent(e) {
  S.events.push({ a: e.accepted, s: e.oracle.status, id: e.attempt_id });
  if (S.events.length > MAX_TIMELINE) S.events.splice(0, S.events.length - MAX_TIMELINE);
  if (!S.reduced) S.flashes.push({ ranges: e.removed_original, kind: e.accepted ? "ok" : "bad", t: performance.now() });
  logEvent(e);
  scheduleDraw();
}

function logEvent(e) {
  const log = $("log");
  const status = e.accepted ? "accepted" : e.oracle.status === "indeterminate" ? "indeterminate" : "rejected";
  const saved = e.parent_bytes - e.candidate_bytes;
  const li = el("li", { class: status },
    el("span", { class: "badge", text: status === "accepted" ? "✓" : status === "rejected" ? "×" : "?" }),
    el("span", { class: "id", text: `#${e.attempt_id}` }),
    el("span", { class: "what", text: e.operation.label }),
    el("span", { class: "why", text: e.accepted ? `−${fmt(saved)} B · ${e.oracle.reason}` : `${e.oracle.stage}: ${e.oracle.reason}` }),
  );
  if (e.repairs && e.repairs.length) li.append(el("span", { class: "rep", text: `repairs: ${e.repairs.map((r) => r.rule).join(", ")}` }));
  log.prepend(li);
  while (log.children.length > MAX_LOG) log.lastChild.remove();
}

// ---------- numbers / about ----------
function renderNumbers() {
  const st = S.state;
  const t = st.totals;
  const n = $("numbers");
  const removedPct = pct(st.removed_original_bytes, st.original_size);
  const rows = [
    ["Original", `${fmt(st.original_size)} B`],
    ["Current candidate", `${fmt(st.size)} B`],
    ["Removed original", `${fmt(st.removed_original_bytes)} B (${removedPct}%)`],
    ["Generated repairs", `${fmt(st.generated_bytes)} B`],
    ["Net savings", `${pct(st.original_size - st.size, st.original_size)}%`],
    ["Result type", st.pure_subsequence ? "pure subsequence of original" : "structural, with repairs"],
    ["Attempts", `${fmt(t.attempts)} / ${fmt(st.budget)} budget`],
    ["Accepted · Rejected · Indet.", `${fmt(t.accepted)} · ${fmt(t.rejected)} · ${fmt(t.indeterminate)}`],
    ["Cache hits", fmt(t.cache_hits)],
    ["Elapsed", `${(st.elapsed_ms / 1000).toFixed(1)} s`],
  ];
  n.replaceChildren(...rows.flatMap(([k, v]) => [el("dt", { text: k }), el("dd", { text: v })]));
  if (st.claims && st.claims.single_unit_irreducible) {
    n.append(el("dt", { text: "Claim" }), el("dd", { text: "every single eligible unit was re-tested on this candidate and rejected" }));
  }
}

function setStatus(t) {
  $("status").textContent = t;
}

function renderAbout() {
  const i = S.info;
  const rows = [
    ["Contract", `${i.contract.id} — ${i.contract.title}`],
    ["Definition", i.contract.description],
    ["Decoder", i.decoder_id],
    ["Mode", i.mode_note],
    ["Strategy", i.strategy],
    ["Limits", `input ≤ ${fmt(i.limits.max_input_bytes)} B, ≤ ${fmt(i.limits.max_pixels)} px, canonical ≤ ${fmt(i.limits.max_canonical_bytes)} B`],
    ["Original", `${fmt(i.original_size)} B · ${i.original_sha256}`],
    ["Limitations", i.limitations.join(" ")],
  ];
  $("about").replaceChildren(...rows.flatMap(([k, v]) => [el("dt", { text: k }), el("dd", { text: v })]));
}

// ---------- regions ----------
function regionStatus(r) {
  const st = S.state;
  const removed = st.removed_ranges.some(([a, b]) => a <= r.offset && r.offset + r.len <= b);
  const partly = !removed && st.removed_ranges.some(([a, b]) => a < r.offset + r.len && r.offset < b);
  if (removed) return "removed";
  if (partly) return "partly removed";
  const s = st.region_stats[r.id];
  if (r.policy === "protected") return "protected";
  if (s && s.attempts) return "survived";
  return "untested";
}

function renderRegions() {
  const tb = $("regions").tBodies[0];
  const rows = S.top.map((r) => {
    const s = S.state.region_stats[r.id];
    const status = regionStatus(r);
    const tr = el("tr", { class: status.replace(" ", "-"), tabindex: "0", "data-off": String(r.offset) },
      el("td", { text: r.label }),
      el("td", { text: fmt(r.offset) }),
      el("td", { text: fmt(r.len) }),
      el("td", { text: status }),
      el("td", { text: s ? `${s.attempts} (${s.passed}✓ ${s.failed}×)` : "0" }));
    if (S.selected != null && S.selected >= r.offset && S.selected < r.offset + r.len) tr.classList.add("sel");
    const pick = () => { S.selected = r.offset; renderInspector(); draw(); renderRegions(); };
    tr.addEventListener("click", pick);
    tr.addEventListener("keydown", (e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); pick(); } });
    return tr;
  });
  tb.replaceChildren(...rows);
}

function regionAt(off) {
  let lo = 0, hi = S.top.length - 1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    const r = S.top[mid];
    if (off < r.offset) hi = mid - 1;
    else if (off >= r.offset + r.len) lo = mid + 1;
    else return r;
  }
  return null;
}

function renderInspector() {
  const box = $("inspector");
  if (S.selected == null || !S.state) return;
  const r = regionAt(S.selected);
  if (!r) { box.replaceChildren(el("p", { class: "muted", text: "No region here." })); return; }
  const s = S.state.region_stats[r.id];
  const fields = S.regions.filter((x) => x.parent === r.id);
  const status = regionStatus(r);
  const dl = el("dl", {});
  const add = (k, v) => dl.append(el("dt", { text: k }), el("dd", { text: v }));
  add("Region", r.label);
  add("Kind", `${r.kind}${r.hints.length ? " · " + r.hints.join(", ") : ""}`);
  add("Original range", `[${fmt(r.offset)}, ${fmt(r.offset + r.len)}) · ${fmt(r.len)} B`);
  add("Status", status);
  add("Search policy", `${r.policy}: ${r.policy_reason}`);
  add("Attempts touching it", s ? `${s.attempts} (passed ${s.passed}, failed ${s.failed}, indeterminate ${s.indeterminate})` : "none yet");
  if (s && s.last_reason) add("Last verdict", `#${s.last_attempt_id} ${s.last_status}: ${s.last_reason} — “${s.last_label}”`);
  const actions = el("div", { class: "actions" });
  const targets = [r, ...(S.info.mode === "pure" ? fields : [])];
  for (const t of targets) {
    actions.append(el("button", {
      type: "button",
      text: t === r ? `Try removing ${r.label}` : `Try removing ${t.label}`,
      onclick: () => worker.postMessage({ type: "manual", regionId: t.id }),
    }));
  }
  const hex = el("pre", { class: "hex", id: "hex", "aria-label": "Hex dump" });
  hex.textContent = "loading…";
  box.replaceChildren(dl, actions, el("h3", { text: "Bytes at selection (original offsets)" }), hex);
  S.hexToken = (S.hexToken || 0) + 1;
  const start = Math.max(r.offset, S.selected - (S.selected - r.offset) % 16);
  worker.postMessage({ type: "hex", start, len: Math.min(128, r.offset + r.len - start), token: S.hexToken });
}

function renderHex(m) {
  const pre = $("hex");
  if (!pre) return;
  const lines = [];
  const b = m.bytes;
  for (let i = 0; i < b.length; i += 16) {
    const row = Array.from(b.slice(i, i + 16));
    const hex = row.map((x) => x.toString(16).padStart(2, "0")).join(" ");
    const asc = row.map((x) => (x >= 32 && x < 127 ? String.fromCharCode(x) : "·")).join("");
    lines.push(`${String(m.start + i).padStart(8, " ")}  ${hex.padEnd(47, " ")}  ${asc}`);
  }
  const where = m.candOffset >= 0 ? `first byte is at candidate offset ${fmt(m.candOffset)}` : "first byte is removed from the candidate";
  pre.textContent = lines.join("\n") + `\n\n${where}`;
}

// ---------- history ----------
function renderHistory() {
  const ol = $("history");
  const st = S.state;
  const items = st.history.slice(-200).map((h) => {
    const li = el("li", { class: h.id === st.head ? "head" : "" },
      el("span", { class: "hid", text: `#${h.id}` }),
      el("span", { class: "hsz", text: `${fmt(h.size)} B` }),
      el("span", { class: "hl", text: `${h.source === "manual" ? "manual · " : ""}${h.label}${h.repairs ? " (+repair)" : ""}` }));
    if (h.id !== st.head) {
      li.append(el("button", { type: "button", text: "Go here", "aria-label": `Move to verified candidate ${h.id}`, onclick: () => worker.postMessage({ type: "checkout", node: h.id }) }));
    } else {
      li.append(el("span", { class: "here", text: "current" }));
    }
    return li;
  });
  ol.replaceChildren(...items);
}

// ---------- canvases ----------
const COLORS = {
  bg: "#0d0f12",
  kept: "#2bd4e0",
  keptDim: "#1b8f99",
  protected: "#3a6f8a",
  untested: "#f0a43a",
  removed: "#2a2f36",
  removedHatch: "#3c434d",
  bad: "#ff4d5e",
  ok: "#e9fbff",
  gen: "#a77bff",
  sel: "#ffffff",
};
let drawQueued = false;
function scheduleDraw() {
  if (drawQueued) return;
  drawQueued = true;
  requestAnimationFrame(() => { drawQueued = false; draw(); });
}

function geometry() {
  const c = $("map");
  const cell = 8, gap = 1;
  const cols = Math.max(8, Math.floor(c.clientWidth / (cell + gap)));
  const span = S.view[1] - S.view[0];
  const maxRows = Math.max(8, Math.floor(c.clientHeight / (cell + gap)));
  const bpc = Math.max(1, Math.ceil(span / (cols * maxRows)));
  const cells = Math.ceil(span / bpc);
  const rows = Math.ceil(cells / cols);
  return { cell, gap, cols, rows, bpc, cells };
}

function resize() {
  for (const id of ["map", "timeline", "strip"]) {
    const c = $(id);
    const dpr = window.devicePixelRatio || 1;
    c.width = Math.max(1, Math.floor(c.clientWidth * dpr));
    c.height = Math.max(1, Math.floor(c.clientHeight * dpr));
  }
  renderStrip();
  draw();
}
window.addEventListener("resize", resize);

function coverage(a, b, ranges) {
  // bytes of [a,b) covered by sorted ranges
  let n = 0;
  for (const [s, e] of ranges) {
    if (e <= a) continue;
    if (s >= b) break;
    n += Math.min(b, e) - Math.max(a, s);
  }
  return n;
}

function draw() {
  if (!S.state || $("lab").hidden) return;
  const c = $("map");
  const ctx = c.getContext("2d");
  const dpr = window.devicePixelRatio || 1;
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  ctx.fillStyle = COLORS.bg;
  ctx.fillRect(0, 0, c.clientWidth, c.clientHeight);
  const g = geometry();
  const removed = S.state.removed_ranges;
  const now = performance.now();
  S.flashes = S.flashes.filter((f) => now - f.t < 650);
  for (let i = 0; i < g.cells; i++) {
    const a = S.view[0] + i * g.bpc;
    const b = Math.min(S.view[1], a + g.bpc);
    const x = (i % g.cols) * (g.cell + g.gap);
    const y = Math.floor(i / g.cols) * (g.cell + g.gap);
    const rem = coverage(a, b, removed) / (b - a);
    const r = regionAt(a);
    if (rem >= 0.999) {
      ctx.fillStyle = COLORS.removed;
      ctx.fillRect(x, y, g.cell, g.cell);
      ctx.strokeStyle = COLORS.removedHatch;
      ctx.beginPath(); ctx.moveTo(x, y + g.cell); ctx.lineTo(x + g.cell, y); ctx.stroke();
    } else {
      const st = r && S.state.region_stats[r.id];
      ctx.fillStyle = !r ? COLORS.keptDim
        : r.policy === "protected" ? COLORS.protected
        : st && st.attempts ? (r.hints.includes("critical") ? COLORS.kept : COLORS.keptDim)
        : COLORS.untested;
      ctx.fillRect(x, y, g.cell, g.cell);
      if (r && r.policy === "protected") { ctx.fillStyle = COLORS.bg; ctx.fillRect(x + 3, y + 3, 2, 2); }
      if (rem > 0) { ctx.fillStyle = COLORS.removed; ctx.fillRect(x, y + g.cell * (1 - rem), g.cell, g.cell * rem); }
    }
    for (const f of S.flashes) {
      if (coverage(a, b, f.ranges) > 0) {
        const k = 1 - (now - f.t) / 650;
        ctx.globalAlpha = Math.max(0, k);
        ctx.fillStyle = f.kind === "bad" ? COLORS.bad : COLORS.ok;
        ctx.fillRect(x, y, g.cell, g.cell);
        if (f.kind === "bad") {
          ctx.strokeStyle = COLORS.bg;
          ctx.beginPath(); ctx.moveTo(x + 1, y + 1); ctx.lineTo(x + g.cell - 1, y + g.cell - 1);
          ctx.moveTo(x + g.cell - 1, y + 1); ctx.lineTo(x + 1, y + g.cell - 1); ctx.stroke();
        }
        ctx.globalAlpha = 1;
      }
    }
    if (S.selected != null && S.selected >= a && S.selected < b) {
      ctx.strokeStyle = COLORS.sel;
      ctx.lineWidth = 2;
      ctx.strokeRect(x - 1, y - 1, g.cell + 2, g.cell + 2);
      ctx.lineWidth = 1;
    }
  }
  $("zoom-label").textContent = `${fmt(g.bpc)} B/cell`;
  drawTimeline();
  if (S.flashes.length) scheduleDraw();
}

function cellAt(ev) {
  const c = $("map");
  const rect = c.getBoundingClientRect();
  const g = geometry();
  const col = Math.floor((ev.clientX - rect.left) / (g.cell + g.gap));
  const row = Math.floor((ev.clientY - rect.top) / (g.cell + g.gap));
  if (col < 0 || col >= g.cols || row < 0) return null;
  const i = row * g.cols + col;
  if (i >= g.cells) return null;
  return S.view[0] + i * g.bpc;
}

$("map").addEventListener("click", (ev) => {
  const off = cellAt(ev);
  if (off == null) return;
  S.selected = off;
  renderInspector();
  renderRegions();
  draw();
});
$("map").addEventListener("wheel", (ev) => {
  const off = cellAt(ev);
  if (off == null) return;
  ev.preventDefault();
  zoom(ev.deltaY < 0 ? 0.5 : 2, off);
}, { passive: false });
$("map").addEventListener("keydown", (ev) => {
  if (!S.state) return;
  const g = geometry();
  let off = S.selected ?? S.view[0];
  const step = { ArrowRight: g.bpc, ArrowLeft: -g.bpc, ArrowDown: g.bpc * g.cols, ArrowUp: -g.bpc * g.cols }[ev.key];
  if (step) {
    ev.preventDefault();
    off = Math.min(S.view[1] - 1, Math.max(S.view[0], off + step));
    S.selected = off;
    renderInspector();
    renderRegions();
    draw();
  } else if (ev.key === "+" || ev.key === "=") zoom(0.5, off);
  else if (ev.key === "-") zoom(2, off);
});

function zoom(f, center) {
  const total = S.state.original_size;
  const span = Math.min(total, Math.max(64, Math.round((S.view[1] - S.view[0]) * f)));
  let a = Math.max(0, Math.round(center - span / 2));
  a = Math.min(a, total - span);
  S.view = [a, a + span];
  draw();
}
$("zoom-in").addEventListener("click", () => zoom(0.5, S.selected ?? (S.view[0] + S.view[1]) / 2));
$("zoom-out").addEventListener("click", () => zoom(2, S.selected ?? (S.view[0] + S.view[1]) / 2));
$("zoom-reset").addEventListener("click", () => { S.view = [0, S.state.original_size]; draw(); });

function renderStrip() {
  if (!S.state) return;
  const c = $("strip");
  const ctx = c.getContext("2d");
  const dpr = window.devicePixelRatio || 1;
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  const w = c.clientWidth, h = c.clientHeight;
  ctx.fillStyle = COLORS.bg;
  ctx.fillRect(0, 0, w, h);
  const total = S.state.original_size;
  const scale = w / total;
  for (const p of S.state.layout) {
    const x = p.cand[0] * scale;
    const pw = Math.max(p.kind === "generated" ? 3 : 1, (p.cand[1] - p.cand[0]) * scale);
    ctx.fillStyle = p.kind === "generated" ? COLORS.gen : COLORS.keptDim;
    ctx.fillRect(x, 1, pw, h - 2);
  }
}

function drawTimeline() {
  const c = $("timeline");
  const ctx = c.getContext("2d");
  const dpr = window.devicePixelRatio || 1;
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  const w = c.clientWidth, h = c.clientHeight;
  ctx.fillStyle = COLORS.bg;
  ctx.fillRect(0, 0, w, h);
  ctx.strokeStyle = "#2a2f36";
  ctx.beginPath(); ctx.moveTo(0, h / 2); ctx.lineTo(w, h / 2); ctx.stroke();
  const ev = S.events;
  const n = Math.max(ev.length, 60);
  const dx = w / n;
  const r = Math.min(3, Math.max(1, dx / 2));
  // Rejections first, then accepted dots on top so they stay visible.
  ev.forEach((e, i) => {
    if (e.a) return;
    const x = i * dx + dx / 2;
    ctx.strokeStyle = e.s === "indeterminate" ? COLORS.untested : COLORS.bad;
    ctx.beginPath(); ctx.moveTo(x - r, h / 2 - r); ctx.lineTo(x + r, h / 2 + r);
    ctx.moveTo(x + r, h / 2 - r); ctx.lineTo(x - r, h / 2 + r); ctx.stroke();
  });
  ev.forEach((e, i) => {
    if (!e.a) return;
    const x = i * dx + dx / 2;
    ctx.fillStyle = COLORS.kept;
    ctx.strokeStyle = COLORS.bg;
    ctx.beginPath(); ctx.arc(x, h / 2, Math.max(4, Math.min(6, dx)), 0, Math.PI * 2); ctx.fill(); ctx.stroke();
  });

}

// ---------- export ----------
function download(name, blob) {
  const a = el("a", { href: URL.createObjectURL(blob), download: name });
  document.body.append(a);
  a.click();
  setTimeout(() => { URL.revokeObjectURL(a.href); a.remove(); }, 1000);
}
function baseName() {
  return (S.fileName || "candidate.png").replace(/\.png$/i, "").replace(/[^\w.-]+/g, "_").slice(0, 60);
}
function doExport(m) {
  if (m.what === "png") {
    download(`${baseName()}.jenga.png`, new Blob([m.bytes], { type: "image/png" }));
    return;
  }
  const r = JSON.parse(m.json);
  if (!r.verification.verified) {
    setStatus("Export refused: the current candidate failed independent re-verification.");
    return;
  }
  if (m.what === "report") {
    download(`${baseName()}.jenga.json`, new Blob([m.json], { type: "application/json" }));
  } else {
    // Share card: no file name, no hashes (hashes can identify known files).
    const card = {
      headline: `Removed ${fmt(r.input.size - r.result.size)} of ${fmt(r.input.size)} bytes (${r.result.net_savings_percent.toFixed(1)}% net), verified under ${r.contract.id}`,
      contract: r.contract.id,
      mode: r.mode,
      original_size: r.input.size,
      final_size: r.result.size,
      attempts: r.counters.attempts,
      verified: r.verification.verified,
      tool: `bytejenga ${r.tool.version}`,
    };
    download(`bytejenga-card.json`, new Blob([JSON.stringify(card, null, 2)], { type: "application/json" }));
    setStatus("Share card downloaded (no file name or hashes included).");
  }
}
