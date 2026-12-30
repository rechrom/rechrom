#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
export RUSTC_BOOTSTRAP=1
target=wasm32-wasip1-threads
target_dir="${CARGO_TARGET_DIR:-$PWD/target}"
out="$target_dir/web"
mode=
intl=host
unset RECHROM_SVG RECHROM_WEB_SVG_DOM RECHROM_HOST_SCRIPT RECHROM_NO_SCRIPT RECHROM_MINIMAL_WEB_API RECHROM_WEB_FONT_LOADING RECHROM_WEB_PERFORMANCE_TIMELINE RECHROM_WEB_STREAM_PIPES RECHROM_WEB_DOM_GEOMETRY RECHROM_WEB_CANVAS_2D RECHROM_WEB_XPATH RECHROM_WEB_URL_PATTERN RECHROM_WEB_ANIMATIONS RECHROM_GUEST_WASM RECHROM_WEB_CRYPTO RECHROM_WEB_MEDIA RECHROM_WEB_HTML_MEDIA RECHROM_WEB_IMAGES RECHROM_BUILTIN_AVIF RECHROM_CSS_CORE RECHROM_CSS_MODULES
features=()
scroll_probe=
for flag in "$@"; do
  case "$flag" in
    --scroll-probe) scroll_probe=1; continue ;;
    --host-script) export RECHROM_HOST_SCRIPT=1; continue ;;
    --no-script) export RECHROM_NO_SCRIPT=1; continue ;;
    --minimal-web-api) export RECHROM_MINIMAL_WEB_API=1; continue ;;
    --css-core|--css-modules=?*)
      if [[ -z ${RECHROM_CSS_CORE:-}${RECHROM_CSS_MODULES:-} ]]; then
        if [[ $flag == --css-core ]]; then
          export RECHROM_CSS_CORE=1
        else
          export RECHROM_CSS_MODULES="${flag#*=}"
        fi
        continue
      fi ;;
    --builtin-avif) export RECHROM_BUILTIN_AVIF=1; continue ;;
    --performance-timeline|--no-performance-timeline)
      if [[ -z ${RECHROM_WEB_PERFORMANCE_TIMELINE:-} ]]; then
        if [[ $flag == --performance-timeline ]]; then export RECHROM_WEB_PERFORMANCE_TIMELINE=1; else export RECHROM_WEB_PERFORMANCE_TIMELINE=0; fi
        continue
      fi ;;
    --stream-pipes|--no-stream-pipes)
      if [[ -z ${RECHROM_WEB_STREAM_PIPES:-} ]]; then
        if [[ $flag == --stream-pipes ]]; then export RECHROM_WEB_STREAM_PIPES=1; else export RECHROM_WEB_STREAM_PIPES=0; fi
        continue
      fi ;;
    --svg|--no-svg)
      if [[ -z ${RECHROM_SVG:-} ]]; then
        if [[ $flag == --svg ]]; then export RECHROM_SVG=1; else export RECHROM_SVG=0; fi
        continue
      fi ;;
    --svg-dom|--no-svg-dom)
      if [[ -z ${RECHROM_WEB_SVG_DOM:-} ]]; then
        if [[ $flag == --svg-dom ]]; then export RECHROM_WEB_SVG_DOM=1; else export RECHROM_WEB_SVG_DOM=0; fi
        continue
      fi ;;
    --dom-geometry|--no-dom-geometry)
      if [[ -z ${RECHROM_WEB_DOM_GEOMETRY:-} ]]; then
        if [[ $flag == --dom-geometry ]]; then export RECHROM_WEB_DOM_GEOMETRY=1; else export RECHROM_WEB_DOM_GEOMETRY=0; fi
        continue
      fi ;;
    --canvas-2d|--no-canvas-2d)
      if [[ -z ${RECHROM_WEB_CANVAS_2D:-} ]]; then
        if [[ $flag == --canvas-2d ]]; then export RECHROM_WEB_CANVAS_2D=1; else export RECHROM_WEB_CANVAS_2D=0; fi
        continue
      fi ;;
    --html-media|--no-html-media)
      if [[ -z ${RECHROM_WEB_HTML_MEDIA:-} ]]; then
        if [[ $flag == --html-media ]]; then export RECHROM_WEB_HTML_MEDIA=1; else export RECHROM_WEB_HTML_MEDIA=0; fi
        continue
      fi ;;
    --xpath|--no-xpath)
      if [[ -z ${RECHROM_WEB_XPATH:-} ]]; then
        if [[ $flag == --xpath ]]; then export RECHROM_WEB_XPATH=1; else export RECHROM_WEB_XPATH=0; fi
        continue
      fi ;;
    --url-pattern|--no-url-pattern)
      if [[ -z ${RECHROM_WEB_URL_PATTERN:-} ]]; then
        if [[ $flag == --url-pattern ]]; then export RECHROM_WEB_URL_PATTERN=1; else export RECHROM_WEB_URL_PATTERN=0; fi
        continue
      fi ;;
    --web-animations|--no-web-animations)
      if [[ -z ${RECHROM_WEB_ANIMATIONS:-} ]]; then
        if [[ $flag == --web-animations ]]; then export RECHROM_WEB_ANIMATIONS=1; else export RECHROM_WEB_ANIMATIONS=0; fi
        continue
      fi ;;
    --font-loading|--no-font-loading)
      if [[ -z ${RECHROM_WEB_FONT_LOADING:-} ]]; then
        if [[ $flag == --font-loading ]]; then export RECHROM_WEB_FONT_LOADING=1; else export RECHROM_WEB_FONT_LOADING=0; fi
        continue
      fi ;;
    --images|--no-images)
      if [[ -z ${RECHROM_WEB_IMAGES:-} ]]; then
        if [[ $flag == --images ]]; then export RECHROM_WEB_IMAGES=1; else export RECHROM_WEB_IMAGES=0; fi
        continue
      fi ;;
    --media|--no-media|--audio-only|--video-only)
      if [[ -z ${RECHROM_WEB_MEDIA:-} ]]; then
        case "$flag" in
          --media) export RECHROM_WEB_MEDIA=full ;;
          --no-media) export RECHROM_WEB_MEDIA=none ;;
          --audio-only) export RECHROM_WEB_MEDIA=audio ;;
          --video-only) export RECHROM_WEB_MEDIA=video ;;
        esac
        continue
      fi ;;
    --web-crypto|--no-web-crypto)
      if [[ -z ${RECHROM_WEB_CRYPTO:-} ]]; then
        if [[ $flag == --web-crypto ]]; then export RECHROM_WEB_CRYPTO=1; else export RECHROM_WEB_CRYPTO=0; fi
        continue
      fi ;;
    --guest-wasm|--no-guest-wasm)
      if [[ -z ${RECHROM_GUEST_WASM:-} ]]; then
        if [[ $flag == --guest-wasm ]]; then export RECHROM_GUEST_WASM=1; else export RECHROM_GUEST_WASM=0; fi
        continue
      fi ;;
    --no-intl|--full-intl)
      if [[ $intl == host ]]; then intl=$flag; continue; fi ;;
    --compact|--dedup|--with-names) if [[ -z $mode ]]; then mode=$flag; continue; fi ;;
  esac
  echo "Usage: bash apps/rechrom_web/build.sh [--compact | --dedup | --with-names] [--scroll-probe] [--no-intl | --full-intl] [--minimal-web-api] [--font-loading | --no-font-loading] [--performance-timeline | --no-performance-timeline] [--stream-pipes | --no-stream-pipes] [--svg | --no-svg] [--svg-dom | --no-svg-dom] [--dom-geometry | --no-dom-geometry] [--canvas-2d | --no-canvas-2d] [--xpath | --no-xpath] [--url-pattern | --no-url-pattern] [--web-animations | --no-web-animations] [--no-script | --host-script] [--guest-wasm | --no-guest-wasm] [--web-crypto | --no-web-crypto] [--html-media | --no-html-media] [--media | --no-media | --audio-only | --video-only] [--images | --no-images] [--builtin-avif] [--css-core | --css-modules=NAME,...]" >&2
  exit 2
done
# The minimal API preset still renders SVG. Only --no-svg removes the
# rendering pipeline. An explicit --svg also selects the DOM by default.
if [[ ${RECHROM_SVG:-} == 0 ]]; then
  if [[ ${RECHROM_WEB_SVG_DOM:-} == 1 || ,${RECHROM_CSS_MODULES:-}, == *,svg,* ]]; then
    echo "--no-svg conflicts with --svg-dom and the svg CSS module" >&2
    exit 2
  fi
  export RECHROM_WEB_SVG_DOM=0
elif [[ -z ${RECHROM_WEB_SVG_DOM:-} && ${RECHROM_SVG:-} != 1 && -n ${RECHROM_MINIMAL_WEB_API:-}${RECHROM_NO_SCRIPT:-} ]]; then
  export RECHROM_WEB_SVG_DOM=0
fi
if [[ -z ${RECHROM_WEB_PERFORMANCE_TIMELINE:-} && -n ${RECHROM_MINIMAL_WEB_API:-}${RECHROM_NO_SCRIPT:-} ]]; then
  export RECHROM_WEB_PERFORMANCE_TIMELINE=0
fi
if [[ -z ${RECHROM_WEB_STREAM_PIPES:-} && -n ${RECHROM_MINIMAL_WEB_API:-}${RECHROM_NO_SCRIPT:-} ]]; then
  export RECHROM_WEB_STREAM_PIPES=0
fi
if [[ -z ${RECHROM_WEB_DOM_GEOMETRY:-} && -n ${RECHROM_MINIMAL_WEB_API:-}${RECHROM_NO_SCRIPT:-} ]]; then
  export RECHROM_WEB_DOM_GEOMETRY=0
fi
if [[ -z ${RECHROM_WEB_CANVAS_2D:-} && -n ${RECHROM_MINIMAL_WEB_API:-}${RECHROM_NO_SCRIPT:-} ]]; then
  export RECHROM_WEB_CANVAS_2D=0
fi
# HTML playback bindings and decoder services can be selected independently.
if [[ -z ${RECHROM_WEB_HTML_MEDIA:-} ]]; then
  case ${RECHROM_WEB_MEDIA:-} in
    none) export RECHROM_WEB_HTML_MEDIA=0 ;;
    audio|video|full) export RECHROM_WEB_HTML_MEDIA=1 ;;
    *)
      if [[ -n ${RECHROM_MINIMAL_WEB_API:-}${RECHROM_NO_SCRIPT:-} ]]; then
        export RECHROM_WEB_HTML_MEDIA=0
      fi ;;
  esac
fi
if [[ -z ${RECHROM_WEB_XPATH:-} && -n ${RECHROM_MINIMAL_WEB_API:-}${RECHROM_NO_SCRIPT:-} ]]; then
  export RECHROM_WEB_XPATH=0
fi
if [[ -z ${RECHROM_WEB_URL_PATTERN:-} && -n ${RECHROM_MINIMAL_WEB_API:-}${RECHROM_NO_SCRIPT:-} ]]; then
  export RECHROM_WEB_URL_PATTERN=0
fi
if [[ -z ${RECHROM_WEB_ANIMATIONS:-} && -n ${RECHROM_MINIMAL_WEB_API:-}${RECHROM_NO_SCRIPT:-} ]]; then
  export RECHROM_WEB_ANIMATIONS=0
fi
if [[ -z ${RECHROM_WEB_FONT_LOADING:-} && -n ${RECHROM_MINIMAL_WEB_API:-}${RECHROM_NO_SCRIPT:-} ]]; then
  export RECHROM_WEB_FONT_LOADING=0
fi
if [[ -n ${RECHROM_BUILTIN_AVIF:-} ]]; then
  if [[ ${RECHROM_WEB_IMAGES:-} == 0 ]]; then
    echo "--builtin-avif requires images" >&2
    exit 2
  fi
  export RECHROM_WEB_IMAGES=1
fi
if [[ -n ${RECHROM_HOST_SCRIPT:-} && -n ${RECHROM_NO_SCRIPT:-} ]]; then
  echo "--host-script and --no-script are mutually exclusive" >&2
  exit 2
fi
if [[ -n ${RECHROM_NO_SCRIPT:-}${RECHROM_HOST_SCRIPT:-} && ( ${RECHROM_GUEST_WASM:-} == 1 || ${RECHROM_WEB_CRYPTO:-} == 1 ) ]]; then
  echo "--guest-wasm and --web-crypto require the QuickJS backend" >&2
  exit 2
fi
case "$intl" in
  --no-intl) features=(--no-default-features) ;;
  --full-intl) features=(--no-default-features --features full_intl) ;;
esac
if [[ -n $scroll_probe ]]; then features+=(--features scroll_probe); fi
if [[ -z $mode || $mode == --dedup ]]; then
  wasm_opt=${WASM_OPT:-wasm-opt}
  if ! command -v "$wasm_opt" >/dev/null; then
    echo "Install Binaryen (wasm-opt), set WASM_OPT to its path, or use --compact to skip optimization." >&2
    exit 1
  fi
fi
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
link=(-C "linker=$PWD/apps/rechrom_web/link-wasm.sh"
      -C link-arg=-zstack-size=16777216 -C "link-arg=$reactor")
if [[ $mode != --with-names ]]; then
  # Keep the feature declarations so post-link tools recognize threads and tail calls.
  link+=(-C strip=symbols -C link-arg=--keep-section=target_features -C link-arg=--compress-relocations)
fi
# Match the native renderer's optimization level without increasing the
# default code size of the rest of the Web engine.
cargo rustc --config profile.release.package.skia.opt-level=3 \
  --config profile.release.package.renderer_skia.opt-level=3 \
  --config profile.release.package.renderer.opt-level=3 \
  --locked --release --target "$target" --target-dir "$target_dir" -p rechrom_web "${features[@]}" -- \
  "${link[@]}"
wasm="$target_dir/$target/release/rechrom_web.wasm"
if [[ -z $mode || $mode == --dedup ]]; then
  # Cache the two post-link modes independently of Cargo and of each other.
  if [[ $mode == --dedup ]]; then
    optimized="${wasm%.wasm}.dedup.wasm"
    flags=(--duplicate-function-elimination)
  else
    optimized="${wasm%.wasm}.oz.wasm"
    flags=(-Oz)
  fi
  flags+=(--strip-debug --strip-producers)
  hash=(sha256sum)
  if ! command -v sha256sum >/dev/null; then hash=(shasum -a 256); fi
  key=$({ "$wasm_opt" --version; printf '%s\n' "${flags[@]}"; cat "$wasm"; } | "${hash[@]}")
  if [[ ! -s $optimized || ! -f $optimized.key || $(<"$optimized.key") != "$key" ]]; then
    echo "Optimizing rechrom.wasm with wasm-opt ${flags[0]}" >&2
    tmp=$(mktemp "$optimized.XXXXXX")
    trap 'rm -f "$tmp"' EXIT
    "$wasm_opt" "$wasm" "${flags[@]}" -o "$tmp"
    mv "$tmp" "$optimized"
    printf '%s\n' "$key" > "$optimized.key"
  fi
  wasm="$optimized"
fi
mkdir -p "$out"
cp "$wasm" "$out/rechrom.wasm"
cp crates/platform/platform_web/canvas.js "$out/rechrom.js"
cp crates/platform/platform_web/{worker,wasi,text_input,fonts,images}.js apps/rechrom_web/{package.json,README.md} "$out/"
if [[ -n $scroll_probe ]]; then
  cat apps/rechrom_web/scroll_probe.js >> "$out/worker.js"
fi
if [[ -n ${RECHROM_HOST_SCRIPT:-} ]]; then
  cp crates/platform/platform_web/scriptruntime.js "$out/"
else
  rm -f "$out/scriptruntime.js"
fi
if [[ $intl == host ]]; then
  cp crates/platform/platform_web/intl.js "$out/"
else
  rm -f "$out/intl.js"
fi
echo "$out"
