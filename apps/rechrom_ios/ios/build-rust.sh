#!/bin/bash
# Xcode build phase. Cargo owns Rust dependency tracking for both SDKs.
set -euo pipefail
cd "$SRCROOT/../.."
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:/opt/homebrew/bin:$PATH"
case "$PLATFORM_NAME" in
  iphonesimulator) target=aarch64-apple-ios-sim ;;
  iphoneos) target=aarch64-apple-ios ;;
  *) echo "error: Unsupported platform $PLATFORM_NAME" >&2; exit 1 ;;
esac
if [[ " $ARCHS " != " arm64 " ]]; then
  echo "error: Rechrom requires arm64. Selected architectures: $ARCHS" >&2
  exit 1
fi
export RUSTC_BOOTSTRAP=1
profile="${RECHROM_PROFILE:-iteration}"
set --
if [[ "${RC_SCROLL_PROBE:-0}" == 1 ]]; then
  set -- --features scroll_probe
fi
cargo rustc "$@" --locked --profile "$profile" --target "$target" --target-dir "$PWD/target" \
  -p rechrom_ios --features global_heap_stats --lib --crate-type staticlib -j "${CARGO_BUILD_JOBS:-4}"
# Keep the library out of the application bundle. ld reads it from the
# configuration-specific build directory after this phase has completed.
library="$PWD/target/$target/$profile/librechrom_ios.a"
destination="$BUILT_PRODUCTS_DIR/librechrom_ios.a"
if [[ ! -e "$destination" || "$library" -nt "$destination" ]] || ! cmp -s "$library" "$destination"; then
  cp -f "$library" "$destination"
fi
