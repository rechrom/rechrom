#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
export RUSTC_BOOTSTRAP=1
target=wasm32-wasip1-threads
target_dir="${CARGO_TARGET_DIR:-$PWD/target}"
out="$target_dir/web"
mode=
intl=host
unset RECHROM_SKIA_RUNTIME_EFFECTS RECHROM_HOST_SCRIPT RECHROM_NO_SCRIPT RECHROM_MINIMAL_WEB_API RECHROM_FULL_WEB_API RECHROM_GUEST_WASM RECHROM_WEB_CRYPTO RECHROM_WEB_MEDIA RECHROM_WEB_IMAGES RECHROM_BUILTIN_AVIF RECHROM_CSS_CORE RECHROM_CSS_MODULES
# One selection for Window, worker IDL and the renderer. Keep module names
# in a stable order regardless of command line order.
modules=(performance-timeline stream-pipes legacy-form-encoding xml svg svg-dom dom-geometry image-data image-bitmap offscreen-canvas canvas-encoding canvas-2d html-media xpath url-pattern web-animations font-loading)
include=,
exclude=,
features=()
scroll_probe=
memory_ui=
unset RECHROM_WEB_DEVTOOLS
for flag in "$@"; do
  case "$flag" in
    --*)
      module=${flag#--}
      module=${module#no-}
      if [[ -n $module && $module != *" "* && " ${modules[*]} " == *" $module "* ]]; then
        if [[ $include$exclude == *",$module,"* ]]; then
          echo "Repeated module selection for $module" >&2
          exit 2
        fi
        if [[ $flag == --no-* ]]; then exclude+="$module,"; else include+="$module,"; fi
        continue
      fi ;;
  esac
  case "$flag" in
    --scroll-probe) scroll_probe=1; continue ;;
    --memory-ui) memory_ui=1; continue ;;
    --devtools-ui) export RECHROM_WEB_DEVTOOLS=1; continue ;;
    --host-script) export RECHROM_HOST_SCRIPT=1; continue ;;
    --no-script) export RECHROM_NO_SCRIPT=1; continue ;;
    --minimal-web-api) export RECHROM_MINIMAL_WEB_API=1; continue ;;
    --full-web-api) export RECHROM_FULL_WEB_API=1; continue ;;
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
    --runtime-effects|--no-runtime-effects)
      if [[ -z ${RECHROM_SKIA_RUNTIME_EFFECTS:-} ]]; then
        if [[ $flag == --runtime-effects ]]; then export RECHROM_SKIA_RUNTIME_EFFECTS=1; else export RECHROM_SKIA_RUNTIME_EFFECTS=0; fi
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
  echo "Usage: bash apps/rechrom_web/build.sh [--compact | --dedup | --with-names] [--scroll-probe] [--devtools-ui] [--memory-ui] [--no-intl | --full-intl] [--minimal-web-api | --full-web-api] [--font-loading | --no-font-loading] [--performance-timeline | --no-performance-timeline] [--stream-pipes | --no-stream-pipes] [--runtime-effects | --no-runtime-effects] [--legacy-form-encoding | --no-legacy-form-encoding] [--xml | --no-xml] [--svg | --no-svg] [--svg-dom | --no-svg-dom] [--dom-geometry | --no-dom-geometry] [--image-data | --no-image-data] [--image-bitmap | --no-image-bitmap] [--offscreen-canvas | --no-offscreen-canvas] [--canvas-encoding | --no-canvas-encoding] [--canvas-2d | --no-canvas-2d] [--xpath | --no-xpath] [--url-pattern | --no-url-pattern] [--web-animations | --no-web-animations] [--no-script | --host-script] [--guest-wasm | --no-guest-wasm] [--web-crypto | --no-web-crypto] [--html-media | --no-html-media] [--media | --no-media | --audio-only | --video-only] [--images | --no-images] [--builtin-avif] [--css-core | --css-modules=NAME,...]" >&2
  exit 2
done
if [[ -n ${RECHROM_FULL_WEB_API:-} && -n ${RECHROM_MINIMAL_WEB_API:-}${RECHROM_HOST_SCRIPT:-}${RECHROM_NO_SCRIPT:-} ]]; then
  echo "--full-web-api requires the standard QuickJS preset" >&2
  exit 2
fi
# SVG documents and image decoding are independent of script bindings.
if [[ $exclude == *,svg,* && ( $include == *,svg-dom,* || ,${RECHROM_CSS_MODULES:-}, == *,svg,* ) ]]; then
  echo "--no-svg conflicts with --svg-dom and the svg CSS module" >&2
  exit 2
fi
# Include required IDL types, and omit implicit dependents of disabled ones.
# Process leaves first so an explicit request propagates to every dependency.
for pair in canvas-encoding:offscreen-canvas offscreen-canvas:image-bitmap canvas-2d:image-data; do
  module=${pair%:*}
  dependency=${pair#*:}
  if [[ $include == *",$module,"* ]]; then
    if [[ $exclude == *",$dependency,"* ]]; then
      echo "--$module requires --$dependency" >&2
      exit 2
    fi
    include+="$dependency,"
  fi
done
if [[ $exclude == *,image-data,* ]]; then exclude+="canvas-2d,"; fi
if [[ $exclude == *,image-bitmap,* ]]; then exclude+="offscreen-canvas,"; fi
if [[ $exclude == *,offscreen-canvas,* ]]; then exclude+="canvas-encoding,"; fi
RECHROM_WEB_MODULES=
for module in "${modules[@]}"; do
  if [[ $exclude == *",$module,"* ]]; then continue; fi
  if [[ $include != *",$module,"* ]]; then
    case "$module" in
      xml)
        # The minimal preset keeps the document parser for SVG images.
        if [[ $exclude == *,svg,* && -n ${RECHROM_MINIMAL_WEB_API:-}${RECHROM_NO_SCRIPT:-} ]]; then continue; fi ;;
      svg) ;;
      svg-dom)
        if [[ $exclude == *,svg,* ]]; then continue; fi
        if [[ $include != *,svg,* && -n ${RECHROM_MINIMAL_WEB_API:-}${RECHROM_NO_SCRIPT:-} ]]; then continue; fi ;;
      html-media)
        case ${RECHROM_WEB_MEDIA:-} in
          none) continue ;;
          audio|video|full) ;;
          *) if [[ -n ${RECHROM_MINIMAL_WEB_API:-}${RECHROM_NO_SCRIPT:-} ]]; then continue; fi ;;
        esac ;;
      *) if [[ -n ${RECHROM_MINIMAL_WEB_API:-}${RECHROM_NO_SCRIPT:-} ]]; then continue; fi ;;
    esac
  fi
  RECHROM_WEB_MODULES+="${RECHROM_WEB_MODULES:+,}$module"
done
export RECHROM_WEB_MODULES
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
if [[ -n $memory_ui ]]; then
  if [[ -n ${RECHROM_NO_SCRIPT:-} ]]; then
    echo "--memory-ui requires scripting" >&2
    exit 2
  fi
  features+=(--features memory-panel)
fi
if [[ -n ${RECHROM_WEB_DEVTOOLS:-} ]]; then
  if [[ -n ${RECHROM_NO_SCRIPT:-} ]]; then
    echo "--devtools-ui requires scripting" >&2
    exit 2
  fi
  features+=(--features devtools)
fi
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
# SkRasterPipeline uses explicit tail calls.
export RUSTFLAGS="${RUSTFLAGS:-} -Ctarget-feature=+tail-call"
# Optimize across crates while keeping Web code generation parallel.
export CARGO_PROFILE_RELEASE_LTO="${CARGO_PROFILE_RELEASE_LTO:-thin}"
export CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
export CARGO_PROFILE_RELEASE_OPT_LEVEL="${CARGO_PROFILE_RELEASE_OPT_LEVEL:-s}"
link=(-C "linker=$PWD/apps/rechrom_web/link-wasm.sh"
      -C link-arg=-zstack-size=16777216 -C "link-arg=$reactor")
if [[ $mode != --with-names ]]; then
  # Keep the feature declarations so post-link tools recognize threads and tail calls.
  link+=(-C strip=symbols -C link-arg=--keep-section=target_features -C link-arg=--compress-relocations)
fi
# Match the native renderer's optimization level without increasing the
# default code size of the rest of the Web engine.
cargo rustc --config profile.release.package.skia.opt-level=3 \
  --config profile.release.package.video_sampling.opt-level=3 \
  --config profile.release.package.software_contracts.opt-level=3 \
  --config profile.release.package.picture_playback.opt-level=3 \
  --config profile.release.package.pass_filters.opt-level=3 \
  --config profile.release.package.software_renderer.opt-level=3 \
  --config profile.release.package.renderer.opt-level=3 \
  --config profile.release.package.render_contracts.opt-level=3 \
  --config profile.release.package.direct_renderer.opt-level=3 \
  --config profile.release.package.render_pass_planning.opt-level=3 \
  --config profile.release.package.quad_order.opt-level=3 \
  --config profile.release.package.occlusion.opt-level=3 \
  --locked --release --target "$target" --target-dir "$target_dir" -p rechrom_web "${features[@]}" -- \
  "${link[@]}"
wasm="$target_dir/$target/release/rechrom_web.wasm"
if [[ -z $mode || $mode == --dedup ]]; then
  # Cache the two post-link modes independently of Cargo and of each other.
  if [[ $mode == --dedup ]]; then
    optimized="${wasm%.wasm}.dedup.wasm"
    # Merging identical callees can make their callers identical too.
    flags=(--duplicate-function-elimination --converge)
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
if [[ -z ${RECHROM_WEB_DEVTOOLS:-} ]]; then
  rm -f "$out/devtools/backend.wasm" "$out/devtools/client.html"
fi
cp crates/platform/platform_web/canvas.js "$out/rechrom.js"
cp crates/platform/platform_web/{worker,wasi,memory,text_codec,text_input,fonts,images,audio,video}.js apps/rechrom_web/{package.json,README.md} "$out/"
if [[ -n ${RECHROM_WEB_DEVTOOLS:-} ]]; then
  bash devtools/backend/build-web.sh
  python3 apps/rechrom_web/package_devtools.py "$out"
  cat apps/rechrom_web/devtools.js >> "$out/worker.js"
fi
if [[ -n $memory_ui ]]; then
  python3 apps/rechrom_web/package_memory.py "$out"
else
  rm -f "$out/memory/client.html"
fi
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
