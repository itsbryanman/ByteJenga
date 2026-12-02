// Native/WASM parity: run the same fixtures through the WASM Lab (to
// completion) and the native CLI, and require identical result hashes,
// sizes and attempt counts.
import { readFileSync, mkdtempSync, rmSync } from "node:fs";
import { execFileSync } from "node:child_process";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { initSync, Lab } from "../pkg/bytejenga_wasm.js";

const here = new URL(".", import.meta.url).pathname;
const repo = join(here, "../..");
initSync({ module: readFileSync(join(here, "../pkg/bytejenga_wasm_bg.wasm")) });
const cli = process.env.BYTEJENGA_BIN || join(repo, "target/release/bytejenga");

const fixtures = ["jenga-tower-metadata-heavy.png", "palette-trns.png", "gamma-chrm.png", "ordinary-plain.png", "rgb16.png"];
const runs = [];
for (const f of fixtures)
  for (const contract of ["png-rgba-exact", "png-rgba-exact-color"])
    for (const mode of ["structural", "pure"]) runs.push({ f, contract, mode, preset: "balanced" });

let failures = 0;
const dir = mkdtempSync(join(tmpdir(), "bj-parity-"));
try {
  runs.forEach((r, i) => {
    const bytes = readFileSync(join(repo, "fixtures", r.f));
    const lab = new Lab(bytes, r.contract, r.mode, r.preset, undefined);
    for (;;) { const s = JSON.parse(lab.step(10000, 1e9)); if (s.done) break; }
    const st = JSON.parse(lab.state());
    const rep = JSON.parse(lab.report());
    lab.free();
    const out = execFileSync(cli, ["minimize", join(repo, "fixtures", r.f), "--preserve", r.contract, "--mode", r.mode,
      "--preset", r.preset, "--output", join(dir, `o${i}.png`), "--json"], { encoding: "utf8" });
    const nat = JSON.parse(out);
    const ok = nat.result.sha256 === st.sha256 && nat.result.size === st.size &&
      nat.counters.attempts === st.totals.attempts && rep.verification.verified === true;
    console.log(`${ok ? "ok  " : "FAIL"} ${r.f} ${r.contract} ${r.mode}: wasm ${st.size} B (${st.totals.attempts} attempts) / native ${nat.result.size} B (${nat.counters.attempts} attempts)`);
    if (!ok) failures++;
  });
} finally {
  rmSync(dir, { recursive: true, force: true });
}
console.log(failures ? `${failures} parity failure(s)` : `parity: ${runs.length} runs identical`);
process.exit(failures ? 1 : 0);
