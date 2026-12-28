#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
bash apps/rechrom_web/build.sh
target="${CARGO_TARGET_DIR:-$PWD/target}"
out="$target/examples/browser-in-browser"
mkdir -p "$out/rechrom"
cp "$target/web/"{rechrom.js,worker.js,wasi.js,rechrom.wasm} "$out/rechrom/"
cp examples/browser-in-browser/{index.html,main.js,style.css,welcome.html} "$out/"
echo "$out"
