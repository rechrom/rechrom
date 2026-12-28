#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
export RUSTC_BOOTSTRAP=1
target=wasm32-wasip1-threads
target_dir="${CARGO_TARGET_DIR:-$PWD/target}"
out="$target_dir/web"
# Rust's cdylib target does not add the reactor startup object. Its _initialize
# prepares the initial thread before the first std::thread::spawn.
libdir=$(rustc --target "$target" --print target-libdir)
reactor="$libdir/self-contained/crt1-reactor.o"
if [[ ! -f "$reactor" ]]; then
  echo "Install the pinned Rust target with rustup target add $target" >&2
  exit 1
fi
# SkRasterPipeline uses explicit tail calls. Keep codegen units separate to
# avoid whole-engine fat LTO on the development machine.
export RUSTFLAGS="${RUSTFLAGS:-} -Ctarget-feature=+tail-call"
export CARGO_PROFILE_RELEASE_LTO=off
export CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
export CARGO_PROFILE_RELEASE_OPT_LEVEL="${CARGO_PROFILE_RELEASE_OPT_LEVEL:-1}"
cargo rustc --locked --release --target "$target" --target-dir "$target_dir" -p rechrom_web -- \
  -C link-arg=-zstack-size=16777216 -C "link-arg=$reactor" -C link-arg=--export=_initialize
mkdir -p "$out"
cp "$target_dir/$target/release/rechrom_web.wasm" "$out/rechrom.wasm"
cp crates/platform/platform_web/canvas.js "$out/rechrom.js"
cp crates/platform/platform_web/{worker,wasi}.js apps/rechrom_web/{package.json,README.md} "$out/"
echo "$out"
