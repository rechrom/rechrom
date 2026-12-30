#!/usr/bin/env bash
# A standalone WASI reactor. No browser link, shared table or symbol map.
set -euo pipefail
cd "$(dirname "$0")/../.."
target=wasm32-wasip1
out=${CARGO_TARGET_DIR:-$PWD/target}
reactor="$(rustc --target "$target" --print target-libdir)/self-contained/crt1-reactor.o"
if [[ ! -f $reactor ]]; then
  echo "Install the backend target with rustup target add $target" >&2
  exit 1
fi
# Size-optimize the small plugin independently of the renderer's speed profile.
export CARGO_PROFILE_RELEASE_OPT_LEVEL=z CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1
export CARGO_PROFILE_RELEASE_LTO=fat
RUSTFLAGS="" cargo rustc --locked --release --target "$target" --target-dir "$out" \
  -p devtools_backend --lib --crate-type cdylib -- \
  -C link-arg="$reactor" -C link-arg=--export=_initialize -C link-arg=--export=run_session \
  -C link-arg=--compress-relocations -C strip=symbols
mkdir -p "$out/web/devtools"
cp "$out/$target/release/devtools_backend.wasm" "$out/web/devtools/backend.wasm"
