#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-only
set -eu
cd "$(dirname "$0")"
out=dist
mkdir -p "$out"
cargo build --manifest-path Cargo.toml --target-dir target --release --target wasm32-unknown-unknown --locked
wasm-bindgen "target/wasm32-unknown-unknown/release/chuni_chart_web.wasm" \
    --out-dir "$out" --out-name chart --target web --no-typescript
cp static/* "$out/"
cp ../tests/fixtures/demo.c2s ../assets/FONT-LICENSE ../LICENSE ../NOTICE "$out/"
touch "$out/.nojekyll"
