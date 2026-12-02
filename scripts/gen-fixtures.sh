#!/usr/bin/env sh
# Regenerate fixtures/ and web/public/samples/ from the deterministic generator.
set -eu
cd "$(dirname "$0")/.."
cargo build -q --release -p bytejenga-cli
tmp=$(mktemp -d)
./target/release/bytejenga demo --output-dir "$tmp/demo" >/dev/null
mkdir -p fixtures web/public/samples
for f in "$tmp"/demo/*.png "$tmp"/demo/FIXTURES.txt; do
  case "$f" in *.jenga.png) continue;; esac
  cp "$f" fixtures/
done
cp fixtures/jenga-tower-metadata-heavy.png fixtures/palette-trns.png fixtures/gamma-chrm.png \
   fixtures/ordinary-plain.png fixtures/rgb16.png web/public/samples/
rm -rf "$tmp"
echo "fixtures regenerated"
