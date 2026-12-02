#!/usr/bin/env sh
# Build the static playground into a directory (default: dist/).
set -eu
cd "$(dirname "$0")/.."
out="${1:-dist}"
(cd crates/bytejenga-wasm && wasm-pack build --release --target web --out-dir ../../web/pkg --no-typescript)
rm -rf "$out"
mkdir -p "$out/pkg" "$out/src" "$out/public/samples"
cp web/index.html "$out/"
cp web/src/app.js web/src/worker.js web/src/style.css "$out/src/"
cp web/pkg/bytejenga_wasm.js web/pkg/bytejenga_wasm_bg.wasm "$out/pkg/"
cp web/public/favicon.svg "$out/public/"
cp web/public/samples/*.png "$out/public/samples/"
touch "$out/.nojekyll"
echo "static playground built in $out/"
