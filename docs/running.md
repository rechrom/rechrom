# Building and running Rechrom

Install [rustup](https://rustup.rs/) and run the commands from the repository root.
Rustup selects the [pinned stable toolchain](../rust-toolchain.toml).

The [Rust port of Skia](../crates/base/skia/lib.rs) still uses unstable features.
Set `RUSTC_BOOTSTRAP=1` for direct Cargo builds. The [iOS](../apps/rechrom_ios/ios/build-rust.sh),
[Android](../apps/rechrom_android/run.sh), and [Web](../apps/rechrom_web/build.sh)
build scripts already set it for you.

| Platform | Get started |
| --- | --- |
| [Desktop](../apps/rechrom_desktop) | [macOS, Linux, and Windows](#desktop) |
| [iOS](../apps/rechrom_ios) | [Run on an iOS 16+ simulator with Xcode](../apps/rechrom_ios/README.md#simulator) |
| [Android](../apps/rechrom_android) | [Install on an Android 11+ device or emulator](../apps/rechrom_android/README.md#build-install-and-launch) |
| [Web](../apps/rechrom_web) | [Build and serve the WebAssembly demo](../examples/browser-in-browser) |

After setting up your mobile toolchain, run `./apps/rechrom_ios/run.sh` for the
iOS simulator or `./apps/rechrom_android/run.sh` for Android.

## Desktop

On macOS, install Xcode Command Line Tools. On Linux, install the packages
below and use an X11 or Wayland session for a visible window.

<details>
<summary>Debian and Ubuntu packages</summary>

```sh
sudo apt-get install build-essential pkg-config \
  libfontconfig-dev libfreetype-dev libx11-dev libxkbcommon-dev libwayland-dev
```

</details>

```sh
export RUSTC_BOOTSTRAP=1
cargo run --locked --release -p rechrom_app -- https://rechrom.dev/
```

<details>
<summary>Windows build with PowerShell</summary>

Install Visual Studio 2022 Build Tools with the **Desktop development with C++**
workload, including MSVC and a Windows SDK.

```powershell
$env:RUSTC_BOOTSTRAP = "1"
cargo run --locked --release -p rechrom_app -- https://rechrom.dev/
```

</details>

<details>
<summary>macOS app bundle</summary>

```sh
apps/rechrom_desktop/package_macos.sh --release
open target/Rechrom.app
```

</details>

<details>
<summary>Build the engine as a Rust library</summary>

Run `cargo build --locked -p browser` to build the [integration crate](../crates/browser/browser).
The [platform guide](../crates/platform) covers host services, window controls, and output devices.

Rechrom uses [Rust Skia](../crates/base/skia) for software rendering, HarfRust for
text shaping, `read-fonts` for OpenType tables, and [ICU4X](../crates/base/icu)
for Unicode services. The [Roboto fallback font](../assets/fonts) is bundled.
These builds require no C++ Skia library, system HarfBuzz, or system ICU.

</details>

## Headless scraping

The desktop executable uses the same rendering pipeline without a window or
display server. With the [desktop build environment](#desktop) set up,
this starts a local DevTools endpoint for 60 seconds.

```sh
cargo run --locked --release -p rechrom_app -- --headless --url https://rechrom.dev/ \
  --width 1280 --height 720 --devtools-port 9223 --exit-after 60
```

F12 opens the local DevTools page without a listener. To enable remote CDP,
pass `--devtools-port` with a port number or 0 for a free loopback port.
Read the actual base URL from `devtools-url`. Discover WebSocket URLs through
`/json/list` and `/json/version`. Each socket gets a separate connection to the
[Rust CDP subset](../devtools). The desktop host serves no
HTML or HTTP command endpoint. The Python probes require `websockets>=14`.

<details>
<summary>Read the DOM, measure the heading, and save a PNG with Node.js 22+</summary>

After the desktop build, save this as `scrape.mjs` in the repository root and run
`node scrape.mjs`. The [driver](../tools/browser_drivers.mjs) launches its own headless process.

```js
import { writeFile } from "node:fs/promises";
import { RechromDriver, evaluateRetry } from "./tools/browser_drivers.mjs";

const exe = process.platform === "win32" ? "rechrom.exe" : "rechrom";
const browser = new RechromDriver(`target/release/${exe}`, 1280, 720, "target/scrape", "demo");
try {
  await browser.launch();
  await browser.navigate("https://rechrom.dev/");
  // Wait for the new document before reading layout or capturing the viewport.
  await evaluateRetry(browser, `(() => {
    if (document.readyState !== "complete" || !document.querySelector("footer a")) {
      throw new Error("Waiting for the Rechrom home page");
    }
    return true;
  })()`, 100);
  const heading = await browser.evaluate('document.querySelector("h1").textContent.trim()');
  const width = await browser.evaluate('document.querySelector("h1").getBoundingClientRect().width');
  const links = await browser.evaluate(
    'Array.from(document.querySelectorAll("a[href]"), a => a.href)'
  );
  console.log({ heading, width, links });
  await writeFile("target/scrape/page.png", await browser.screenshot());
} finally {
  await browser.close();
}
```

The PNG captures the current viewport. For a report, use a PDF library to
place the image on a page. The PDF will contain a raster image, so the text
in it will not be selectable. A Rust host can also [render to RGBA](../crates/browser/browser/src/paint_artifact_raster.rs)
with a transparent background.

</details>

<details>
<summary>Viewport, screenshots, and HTTPS</summary>

Width and height set the page viewport in CSS pixels at a default device-pixel ratio of 1.
Page screenshots exclude the toolbar. A completed frame can arrive before the
page finishes loading. Wait for the element you need before capturing it.

HTTPS verifies certificates and hostnames. A PEM file supplied through
`SSL_CERT_FILE` augments the public roots. Rechrom reports an error if the file
is unreadable, empty, or invalid.

</details>
