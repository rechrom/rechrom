# Rechrom

**Rebuilding Chromium. In Rust.**

Rechrom is a modular browser engine for browsers and apps. It rebuilds Chromium concepts piece by piece in Rust, with clear boundaries between DOM, layout, paint, tiling, rendering, and display.

[Website](https://rechrom.dev) · [GitHub](https://github.com/rechrom/rechrom)

> Rechrom is in active development. Version `0.0.1` establishes the engine architecture and a runnable desktop browser; web-platform coverage and public APIs are still evolving.

## Architecture

```text
DOM / CSSOM
    ↓ mutations
StyleEngine
    ↓ ComputedStyle
LayoutEngine
    ↓ layout result
PaintEngine
    ↓ PaintArtifact
Compositor
    ↓ CompositorFrame
Viz
    ↓ aggregate render pass
Renderer / Display
```

The repository is organized around importable engine crates. [`crates/browser`](crates/browser) is the main integration library. [`crates/browser/browser_app`](crates/browser/browser_app) owns the shared Rust browser views, desktop and mobile layouts, and window assembly. [`apps/rechrom_desktop`](apps/rechrom_desktop) supplies the desktop executable and native services. The [UIKit app](apps/rechrom_ios) and the [Android app](apps/rechrom_android) select the shared mobile layout. See [embedding a window or Page](crates/platform/README.md).

The current implementation includes:

- a persistent DOM-to-layout pipeline modeled on Chromium's LayoutNG;
- PaintArtifact, retained layer, tile, raster, and composition stages;
- backend-independent raster scheduling, Skia-backed rendering, and native window presentation;
- QuickJS-based JavaScript execution and browser APIs;
- an F12 Performance panel for input, frame scheduling, raster, composition, and presentation timing.

## Build

The project uses the Rust toolchain pinned in [`rust-toolchain.toml`](rust-toolchain.toml).
The translated Skia uses nightly language features on that stable toolchain, so
every build runs with `RUSTC_BOOTSTRAP=1` set in the environment
(`$env:RUSTC_BOOTSTRAP = "1"` in PowerShell).

```bash
export RUSTC_BOOTSTRAP=1
cargo build --release -p rechrom_app
cargo run --release -p rechrom_app -- https://rechrom.dev
```

### iOS

With rustup, Xcode and an iOS 16+ simulator on Apple Silicon, build and launch
the mobile browser from the repository root with

```bash
./apps/rechrom_ios/run.sh
```

See [Rechrom for iOS](apps/rechrom_ios/README.md) for device signing,
simulator selection and the UI test command.

### Android

With the [Android build tools](apps/rechrom_android/README.md) installed,
connect an Android 11+ device or start an emulator and run

```bash
./apps/rechrom_android/run.sh
```

### Linux prerequisites

Install the pinned Rust toolchain through rustup and the platform development
libraries. For Debian/Ubuntu:

```bash
sudo apt-get install build-essential pkg-config \
  libfontconfig-dev libfreetype-dev libx11-dev libxkbcommon-dev libwayland-dev
cargo build --locked -p rechrom_app
cargo run --locked -p rechrom_app -- --url https://rechrom.dev
```

A visible window needs an X11 or Wayland session; use `--headless` below on
servers without a display. Rust registry dependencies still need downloading
on the first build.

### Windows prerequisites

Install Visual Studio 2022 Build Tools with the "Desktop development with C++"
workload (MSVC and a Windows SDK) and the pinned Rust toolchain through rustup.
No other libraries are needed.

```powershell
cargo build --locked -p rechrom_app
cargo run --locked -p rechrom_app -- --url https://rechrom.dev
```

The translated foundation primitives are owned by `crates/layout/layoutng_foundation/base`;
`crates/layout/layoutng_foundation` preserves the higher-level foundation interfaces. The
Roboto fallback/test font is bundled in `assets/fonts` with its license.
All platforms use the internal Rust Skia software renderer. Text shaping uses
HarfRust, the HarfBuzz project's Rust port, with `read-fonts` for OpenType
tables and metrics. The ICU4C APIs Blink calls (bidi, break iteration,
properties, case mapping, collation search, IDNA, spoof checks and date/time
symbols) are provided by `crates/base/icu` on ICU4X, with the Unicode UTS #39
security data vendored in `crates/base/icu/data`. No build needs system
HarfBuzz or ICU, a sibling source checkout or a C++ Skia library. On macOS the
translated Rust scaler calls Apple's system CoreText/CoreGraphics APIs
directly; that platform FFI is not a C++ Skia bridge. macOS needs Xcode
command-line tools.

Raster work has one production route: compositor-selected work enters
`raster::RasterEngine`, whose current private backend replays it through
`skia`.
The browser, compositor, Viz and renderer do not select a Skia implementation
or exchange mutable canvases and pixel buffers. The previous Rust Skia crate,
C++ comparison bridge and their feature-selected replay paths have been
removed from the workspace.

For a displayless browser process using the same Page, Compositor, Viz and
Renderer pipeline:

```bash
cargo run -p rechrom_app -- --headless --url https://www.baidu.com/ \
  --width 1280 --height 713 --devtools-port 9223 --exit-after 60
```

Headless mode needs no window or display server. Width and height describe the
page's CSS viewport at device-pixel ratio 1; toolbar pixels are excluded from
page screenshots. The existing localhost DevTools endpoint accepts HTTP JSON
requests at `/api`, including `Page.captureScreenshot`; it is not the full CDP
WebSocket transport. A screenshot is available only after a completed frame,
and may precede completion of network loading.

HTTPS keeps certificate and hostname verification enabled. When the host sets
`SSL_CERT_FILE`, its PEM certificates augment the public root set. An unreadable,
empty or invalid configured file is reported as an error rather than ignored.

On macOS, create an application bundle with:

```bash
apps/rechrom_desktop/package_macos.sh --release
open "target/Rechrom.app"
```

To build only the reusable integration crate:

```bash
cargo build -p browser
```

## Repository layout

```text
apps/rechrom_desktop/  desktop executable (rechrom_app)
apps/rechrom_ios/      UIKit application, Rust entry point and Xcode scheme
apps/rechrom_android/  Android Activity, Rust entry point and APK build script
crates/browser/browser/         public engine integration crate
crates/browser/browser_app/     shared application, layouts, windows and tabs
crates/browser/document/    document ownership, HTML parsing, and navigation history
crates/dom/         DOM ownership and mutation routing
crates/script/webapi/      script-facing APIs, observers, and File API
crates/graphics/gpu/         WebGL and (future) WebGPU engines and GPU backends
crates/loader/      navigation, parsing feed, resources, fetch policy, network (see crates/loader/README.md)
crates/style/       style parsing, resolution, and ComputedStyle ownership
crates/layout/layoutng_*/  layout algorithms and fragment output
crates/paint/       pre-paint state and PaintArtifact generation
crates/compositor/  retained layers, tiling, raster scheduling, and CompositorFrame output
crates/graphics/raster/      RasterEngine, command vocabulary, and private backend
crates/base/skia/        source-aligned Rust Skia raster implementation
crates/viz/renderer/    composition contracts
crates/viz/renderer_skia/ software Viz renderer implementation
crates/browser/devtools/    local Performance protocol and UI
vendor/             patched and pinned third-party dependencies
```

The [engineering logs](docs/logs/README.md) collect technical findings,
supporting evidence and open questions by subsystem.

## Status

Rechrom `0.0.1` is an early development release. It is suitable for engine work, architecture experiments, and running the desktop application. It is not yet a general-purpose replacement for Chromium.
