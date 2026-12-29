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

Rechrom targets a **1:1 visual match with Chromium**.

| Browser | Package | Size |
| --- | --- | ---: |
| [Rechrom Web](https://rechrom-web.bluejackrabbit256.chatgpt.site/) | Wasm download | **8.4 MB** |
| [Rechrom native](https://rechrom.dev/#performance) | Core engine (estimate) | **~10 MB** |
| [Google Chrome](https://dl.google.com/linux/chrome/deb/dists/stable/main/binary-amd64/Packages) | Linux x64 installer | 152 MB |

## Desktop, mobile, WebAssembly, and headless

Rechrom renders its own controls. The address bar and the site you visit
are separate pages running on the same Rust engine. Native apps bundle
the engine, so they don’t need a system WebView.

- **[Windows, macOS, Linux](apps/rechrom_desktop)** — Open multiple tabs in a native window.
- **[iOS](apps/rechrom_ios) and [Android](apps/rechrom_android)** — Use a floating address bar and switch tabs with page previews.
- **[Web (Wasm)](examples/browser-in-browser)** — Run Rechrom inside another browser without installing anything.
- **[Headless](docs/running.md#headless-scraping)** — Render pages without a window or display server.
- **[Node.js](tools/browser_drivers.mjs)** — The driver launches headless Rechrom to read the DOM and capture screenshots.

## What you can build

- **AI agents.** Embed Rechrom in your agent’s process. Read the DOM and layout results directly without controlling an external Chrome instance over CDP. Rechrom also supports selected CDP commands over HTTP.
- **A UI layout backend.** Use CSS Grid to arrange a game inventory or an embedded dashboard. Read the layout and draw each item with your own renderer.
- **An embedded browser.** Add a web page to a reader or build a full browser with tabs and navigation.
- **Server-side images.** Render HTML and CSS into PNG images for social cards, product previews, or charts to embed in a PDF.
- **Layout-aware scraping.** Read text, links, and dimensions after JavaScript runs. A Rust scraper can inspect the page’s layout in the same process.
- **Visual regression tests.** Replay interactions, compare screenshots with a reference browser, and trace slow frames in the Performance panel.

## Inside the engine

**Modular by design.** Rechrom rebuilds Chromium’s Blink, cc, Viz, and Skia
as Rust crates with small, typed interfaces. Each stage owns its
state, so you can use the parts of the pipeline your app needs.

### Shared platform API

All four hosts share one Rust browser core. Desktop, mobile, and Web use
`browser_app::Application::new`. The Web API wraps this entry point in
`createBrowser({ canvas })` and runs Rechrom in Web Workers. Headless
uses `browser_app::run_headless` for offscreen rendering.

```text
Windows  macOS  Linux
   ├───────┴──────┘
   │   iOS   Android    Node.js
   │    └───┬───┘          ▼
Desktop   Mobile  Web  Headless
   └────────┴──┬───┴───────┘
┌──────────────┴──────────────┐
│    platform (adapter API)   │
├──────────────┬──────────────┤
│ Window       │ Display      │
│ Input events │ Text input   │
│ Fonts        │ Clipboard    │
│ HTTP         │ Timers       │
│ VSync        │ Frame output │
└──────────┬───┴───┬──────────┘
           │       ▲
     input │       │ frames
           ▼       │
   browser_app (browser core)
```

Each host implements `OutputDevice` for its own target. iOS presents frames
through Core Animation, Web draws to an HTML canvas, and Headless writes
to memory.

### Rendering pipeline

```text
      Loader
         │
    DOM / CSSOM ◄─► JavaScript
         │
    StyleEngine
         │  ComputedStyle
    LayoutEngine
         │  LayoutResult
      PrePaint
         │
    PaintEngine
         │  PaintArtifact
      Layerize
         │  CommitState
     Compositor
         │  CompositorFrame
         ▼
        Viz
         │  VizOutput
      Renderer
         │  OutputFrame
    OutputDevice
```

**Layout is decoupled from painting.** LayoutEngine uses Chromium’s LayoutNG
algorithms to compute element bounds and line breaks. You can read those
results directly, draw with your own renderer, or let Rechrom paint the page.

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

**Choose what ships.** Web builds can select CSS modules and image decoders
at compile time. QuickJS is the default JavaScript engine. Hosts can supply
another runtime or disable scripting for static content.

## Project status

Rechrom is in early development. Potential integrations include Rust UI
components with Dioxus and direct Node.js bindings for layout. React and Vue
compatibility and rendering consistency across platforms still need testing.

**Building from source.** Direct Cargo builds currently require `RUSTC_BOOTSTRAP=1`
because Rust Skia uses unstable features on the pinned stable toolchain.
We plan to remove this requirement.

[Build guide](docs/running.md) · [Embedding guide](crates/platform) · [Scraping](docs/running.md#headless-scraping) · [Architecture](AGENTS.md#11-pipeline) · [Engineering logs](docs/logs) · [Project vision](https://rechrom.dev/#possibilities)
