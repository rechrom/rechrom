<p align="center">
  <a href="https://rechrom.dev/"><img src="assets/readme/rechrom.svg" width="200" alt="Rechrom"></a>
</p>

<p align="center">
  <strong>Rebuilding Chromium. In Rust.</strong><br>
  Embed a browser in your app or use its HTML and CSS engine to lay out your UI.
</p>

<p align="center">
  <a href="apps/rechrom_desktop/Cargo.toml"><img alt="Rechrom version" src="https://img.shields.io/badge/dynamic/toml?url=https%3A%2F%2Fraw.githubusercontent.com%2Frechrom%2Frechrom%2Fmain%2Fapps%2Frechrom_desktop%2FCargo.toml&amp;query=%24.package.version&amp;label=version&amp;logo=github&amp;color=15919d"></a>
  <a href="rust-toolchain.toml"><img alt="Rust toolchain" src="https://img.shields.io/badge/dynamic/toml?url=https%3A%2F%2Fraw.githubusercontent.com%2Frechrom%2Frechrom%2Fmain%2Frust-toolchain.toml&amp;query=%24.toolchain.channel&amp;label=Rust&amp;logo=rust&amp;color=d26432"></a>
  <a href="https://rechrom-web.bluejackrabbit256.chatgpt.site/"><img alt="Live WebAssembly demo" src="https://img.shields.io/badge/WebAssembly-live_demo-654ff0?logo=webassembly&amp;logoColor=white"></a>
  <a href="https://rechrom.dev/"><img alt="Website" src="https://img.shields.io/badge/website-rechrom.dev-1478c4"></a>
</p>

<p align="center">
  <a href="https://rechrom-web.bluejackrabbit256.chatgpt.site/">
    <img src="assets/readme/rechrom-web-ios.png" width="856" alt="Rechrom Web displaying rechrom.dev with Google Search and Vite in background tabs, alongside the iOS tab switcher">
  </a>
</p>

<p align="center">
  <strong><a href="https://rechrom-web.bluejackrabbit256.chatgpt.site/">Try Rechrom Web</a></strong>
  &nbsp; · &nbsp;
  <a href="apps/rechrom_ios/README.md">iOS guide</a><br>
  Rechrom Web renders the tabs, address bar, and page on a single canvas.
</p>

## Size

| Browser | Package | Size |
| --- | --- | ---: |
| [Rechrom Web](https://rechrom-web.bluejackrabbit256.chatgpt.site/) | Wasm download | **8.4 MB** |
| [Rechrom native](https://rechrom.dev/#performance) | Core engine (estimate) | **~10 MB** |
| [Google Chrome](https://dl.google.com/linux/chrome/deb/dists/stable/main/binary-amd64/Packages) | Linux x64 installer | 152 MB |

## Desktop, mobile, WebAssembly, and Node.js

Rechrom renders its own controls. The address bar and the site you visit
are separate pages running on the same Rust engine. Native apps bundle
the engine and use the [platform](crates/platform) for input and display,
so they don’t need a system WebView.

- **[Windows, macOS, Linux](apps/rechrom_desktop)** — Run in a native window or headless.
- **[iOS](apps/rechrom_ios) and [Android](apps/rechrom_android)** — Both apps share a floating address bar and reuse tab frames for previews.
- **[Web (Wasm)](examples/browser-in-browser)** — Rechrom runs inside another browser using Web Workers and a canvas.
- **[Node.js](tools/browser_drivers.mjs)** — The driver launches headless Rechrom to read the DOM and capture screenshots.

## What you can build

- **AI agents.** [Embed Rechrom](crates/browser/README.md#embedding-an-independent-page) in your agent’s process. Read the DOM and layout results directly without controlling an external Chrome instance over CDP. Rechrom also supports [selected CDP commands](docs/running.md#headless-scraping) over HTTP.
- **A UI layout backend.** Use CSS Grid to arrange a game inventory or an embedded dashboard. [Read the layout](crates/browser/browser/tests/border_width_layout_invalidation.rs) and draw each item with your own renderer.
- **An embedded browser.** Add a [web page](crates/browser/README.md#embedding-an-independent-page) to a reader or build a full browser with [tabs and navigation](crates/browser/browser_app/src/views).
- **Server-side images.** Render HTML and CSS into [PNG images](docs/running.md#headless-scraping) for social cards, product previews, or charts to embed in a PDF.
- **Layout-aware scraping.** [Read text, links, and dimensions](docs/running.md#headless-scraping) after JavaScript runs. A Rust scraper can inspect the page’s layout in the same process.
- **Visual regression tests.** [Replay interactions](tools/site_journey.mjs), compare screenshots with a reference browser, and trace slow frames in the [Performance panel](crates/browser/devtools).

## Inside the engine

**Modular by design.** Rechrom rebuilds Chromium’s Blink, cc, Viz, and Skia
as [Rust crates](crates) with small, typed interfaces. Each stage owns its
state, so you can use the parts of the pipeline your app needs.

```mermaid
flowchart LR
    load(Loader) --> dom(DOM) --> css(Style) --> layout(LayoutNG)
    layout --> paint(Paint) --> cc(Compositor) --> display(Display)
    js(JavaScript) <--> dom
    classDef default fill:#f6f9fc,stroke:#adbecd,color:#112f4a
    classDef accent fill:#e5f7f6,stroke:#15919d,color:#0b5963
    class layout,js accent
    linkStyle default stroke:#8296aa,stroke-width:1.3px
```

**Layout is decoupled from painting.** Combine the DOM,
[StyleEngine](crates/style/style/src/document_style_engine/doors.rs), and
[LayoutEngine](crates/layout/layout/src/engine.rs) to get element bounds and
line breaks. Draw the result with your own renderer or let Rechrom paint it.

**Layout in Node.js** · *Proposed API (pseudocode)*

```js
import {
  LayoutEngine
} from "@rechrom/layout";

const engine = new LayoutEngine();
const ui = engine.layout({
  html: '<a>Home</a><a>Docs</a>',
  css: `
    body { display: flex; width: 320px }
    a { flex: 1 }
  `,
});

const docs = ui.rect("a:last-child");
console.log(docs.width); // 160
```

**Choose what ships.** Web builds can select [CSS modules](apps/rechrom_web/README.md#css-capability-registry)
and image decoders at compile time. QuickJS is the default JavaScript engine.
Hosts can [supply another runtime](crates/script/javascript/src/javascript_runtime.rs)
or disable scripting for static content.

[Explore the full pipeline](AGENTS.md#11-pipeline) · [Follow a frame through Viz](crates/browser/README.md#frame-production-and-presentation) · [Read the engineering logs](docs/logs)

## Project status

Rechrom is in early development. Potential integrations include Rust UI
components with Dioxus and direct Node.js bindings for layout. React and Vue
compatibility and rendering consistency across platforms still need testing.

**Building from source.** Direct Cargo builds currently require `RUSTC_BOOTSTRAP=1`
because [Rust Skia](crates/base/skia/lib.rs) uses unstable features on the
[pinned stable toolchain](rust-toolchain.toml). We plan to remove this requirement.

[Build guide](docs/running.md) · [Embedding guide](crates/platform) · [Project vision](https://rechrom.dev/#possibilities)
