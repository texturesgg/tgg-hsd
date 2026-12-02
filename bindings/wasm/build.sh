#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")"

cargo build --release --target wasm32-unknown-unknown --locked

WASM="target/wasm32-unknown-unknown/release/tgg_hsd_wasm.wasm"
rm -rf pkg
mkdir -p pkg/web pkg/bundler pkg/nodejs

wasm-bindgen --target web --out-dir pkg/web --out-name tgg_hsd "$WASM"
wasm-bindgen --target bundler --out-dir pkg/bundler --out-name tgg_hsd "$WASM"
wasm-bindgen --target nodejs --out-dir pkg/nodejs --out-name tgg_hsd "$WASM"

cp package.json README.md ../../LICENSE pkg/
