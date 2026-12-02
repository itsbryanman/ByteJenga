// ByteJenga Web Worker: owns the WASM Lab. All parsing, decoding and
// searching happens here, off the main thread. This file never performs
// network requests other than loading its own WASM module.

import init, { Lab, contracts, inspect, version } from "../pkg/bytejenga_wasm.js";

let lab = null;
let running = false;
let pace = 25; // attempts per second; 0 = unpaced
let ready = init();

const post = (m, transfer) => self.postMessage(m, transfer || []);

function rgbaMsg() {
  try {
    const px = lab.candidate_rgba();
    return { candidateRgba: px };
  } catch (e) {
    return { candidateError: String(e) };
  }
}

function snapshot(extra = {}) {
  return { state: JSON.parse(lab.state()), ...extra };
}

async function loop() {
  while (running && lab) {
    const t0 = performance.now();
    // Pacing executes real attempts at a readable rate; it never replays.
    const n = pace === 0 ? 400 : 1;
    const res = JSON.parse(lab.step(n, pace === 0 ? 40 : 1000));
    const accepted = res.events.some((e) => e.accepted);
    const msg = { type: "events", events: res.events, done: res.done, stop_reason: res.stop_reason, ...snapshot() };
    if (accepted) Object.assign(msg, rgbaMsg());
    post(msg);
    if (res.done) {
      running = false;
      break;
    }
    const wait = pace === 0 ? 0 : Math.max(0, 1000 / pace - (performance.now() - t0));
    await new Promise((r) => setTimeout(r, wait));
  }
}

self.onmessage = async (ev) => {
  const m = ev.data;
  await ready;
  try {
    switch (m.type) {
      case "hello":
        post({ type: "hello", contracts: JSON.parse(contracts()), version: version() });
        break;
      case "load": {
        running = false;
        if (lab) { lab.free(); lab = null; }
        const bytes = new Uint8Array(m.bytes);
        try {
          lab = new Lab(bytes, m.contract, m.mode, m.preset, m.maxAttempts ?? undefined);
        } catch (e) {
          post({ type: "load-error", message: String(e), inspection: JSON.parse(inspect(bytes)) });
          return;
        }
        post({ type: "loaded", info: JSON.parse(lab.info()), originalRgba: lab.original_rgba(), ...snapshot(), ...rgbaMsg() });
        break;
      }
      case "run":
        if (!lab || running) return;
        running = true;
        loop();
        break;
      case "pause":
        running = false;
        post({ type: "paused", ...snapshot() });
        break;
      case "pace":
        pace = m.pace;
        break;
      case "step": {
        if (!lab) return;
        running = false;
        const res = JSON.parse(lab.step(1, 1000));
        const msg = { type: "events", events: res.events, done: res.done, stop_reason: res.stop_reason, ...snapshot() };
        if (res.events.some((e) => e.accepted)) Object.assign(msg, rgbaMsg());
        post(msg);
        break;
      }
      case "cancel":
        running = false;
        if (lab) lab.cancel();
        post({ type: "events", events: [], done: true, stop_reason: "cancelled", ...snapshot() });
        break;
      case "manual": {
        running = false;
        const r = JSON.parse(lab.manual_remove(m.regionId));
        const msg = { type: "manual", result: r, ...snapshot() };
        if (r.event && r.event.accepted) Object.assign(msg, rgbaMsg());
        post(msg);
        break;
      }
      case "checkout":
        running = false;
        lab.checkout(m.node);
        post({ type: "checkout", ...snapshot(), ...rgbaMsg() });
        break;
      case "hex": {
        const bytes = lab.original_slice(m.start, m.len);
        post({ type: "hex", start: m.start, bytes, candOffset: lab.map_original(m.start), token: m.token });
        break;
      }
      case "export": {
        if (m.what === "png") {
          post({ type: "export", what: "png", bytes: lab.candidate_bytes() });
        } else {
          post({ type: "export", what: m.what, json: lab.report() });
        }
        break;
      }
    }
  } catch (e) {
    running = false;
    post({ type: "error", message: String(e && e.message ? e.message : e) });
  }
};
