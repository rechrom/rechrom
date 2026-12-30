#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
bash apps/rechrom_web/build.sh "$@"
target="${CARGO_TARGET_DIR:-$PWD/target}"
out="$target/examples/browser-in-browser"
mkdir -p "$out/rechrom"
cp "$target/web/"{rechrom.js,worker.js,wasi.js,memory.js,text_codec.js,text_input.js,fonts.js,images.js,audio.js,video.js,rechrom.wasm} "$out/rechrom/"
if [[ -f $target/web/devtools/backend.wasm ]]; then
  mkdir -p "$out/rechrom/devtools"
  cp "$target/web/devtools/"{backend.wasm,client.html} "$out/rechrom/devtools/"
else
  rm -f "$out/rechrom/devtools/backend.wasm" "$out/rechrom/devtools/client.html"
fi
if [[ -f $target/web/scriptruntime.js ]]; then
  cp "$target/web/scriptruntime.js" "$out/rechrom/"
else
  rm -f "$out/rechrom/scriptruntime.js"
fi
if [[ -f $target/web/intl.js ]]; then
  cp "$target/web/intl.js" "$out/rechrom/"
else
  rm -f "$out/rechrom/intl.js"
fi
cp examples/browser-in-browser/{index.html,main.js,proxy.mjs,style.css,welcome.html} "$out/"
echo "$out"
