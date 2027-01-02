# Rechrom for the web

This package embeds one Rechrom application in a canvas. The application
creates the desktop browser UI and loads a separate document into its active
tab. Rechrom handles DOM, JavaScript, layout, paint, compositing and input.
The outer browser supplies Fetch, Workers, timing and Canvas 2D presentation.

## Build

Install [Binaryen](https://github.com/WebAssembly/binaryen/releases) for
the default build (tested with version 130). On macOS, run
`brew install binaryen`. Put `wasm-opt` on `PATH` or set `WASM_OPT` to the
executable path. From the repository root with the pinned Rust toolchain, run

```sh
rustup target add wasm32-wasip1-threads
bash apps/rechrom_web/build.sh
```

The build writes `rechrom.js`, `audio.js`, `fonts.js`, `images.js`, `memory.js`, `text_codec.js`,
`text_input.js`, `video.js`, `worker.js`, `wasi.js` and `rechrom.wasm`
in `target/web/`. The default build also writes `intl.js`. Deploy the files
from the same build together.
To create a local npm tarball run `npm pack` from the output directory.

The Web build defaults to Rust `opt-level="s"`, ThinLTO and 16 codegen units.
It keeps `skia` and the [renderer packages](../../crates/renderer/README.md) at level 3 for the pixel loops.
Set `CARGO_PROFILE_RELEASE_OPT_LEVEL` or `CARGO_PROFILE_RELEASE_LTO` to
override the Web defaults for a build.

The default build strips function names, shortens relocated instructions
and runs `wasm-opt -Oz`. It caches the optimized module beside Cargo's
output and reuses it while the linked bytes, optimizer version and flags
stay the same.

For Brotli delivery, both build scripts also support `--dedup`. After the
compact link, Binaryen strips metadata and repeats duplicate function
elimination while the module shrinks. Merging identical callees can expose
another set of identical callers. This costs extra time on a cache miss.
The two modes have separate caches. Compare compressed sizes for the
features you ship, since a larger module can compress better than `-Oz`.

```sh
bash examples/browser-in-browser/build.sh --dedup --minimal-web-api --images
```

For faster iteration, all builds accept the following options
without requiring Binaryen. All modes package the module as `rechrom.wasm`.

- `--compact` keeps the compact link step and skips `wasm-opt`.
- `--with-names` keeps function names for stack traces and skips `wasm-opt`.

### Tracking Wasm function counts

Compare the same feature set and Binaryen version on both revisions.
Run this after each build, before the next build replaces the output.

```sh
wasm-opt target/web/rechrom.wasm -q --metrics | grep -F '[funcs]'
```

`[funcs]` counts defined function bodies and excludes imports. Check
`--compact` to see what reaches the linker output and the deployed build
to see what survives optimization. To trace a change back to Rust, use
`--with-names` and inspect `wasm-opt target/web/rechrom.wasm -q --print-function-map`.
The map also lists imports. WebKit retains per-function metadata while
the module is live. Measure RSS separately since function bodies and
their metadata vary in size.

## Independent Memory panel

Build with `--memory-ui` to expose `browser.openMemory()`, `browser.closeMemory()`
and the read-only `browser.memoryPanelOpen` flag. This requires scripting and
Python 3. Serve `memory/client.html` next to `rechrom.js`, preserving the bytes
for the integrity check. The host fetches it on first open, shares an in-flight
request and keeps the document source for reopening. An open resolves after
the first sample is sent. Closing during load cancels that request with
`AbortError`. Rebuild only the client with
`python3 apps/rechrom_web/package_memory.py target/web` and redeploy the
document and updated `rechrom.js` together.

Memory uses the trusted sidebar mount and the existing
[`memoryStats()`](#heap-statistics) ledger. No CDP session or inspector
backend is required. It stays open across tab switches and includes its own
Page. Opening a different hosted tool in the same slot ends its session.
Hosts can pass `onMemoryUsage(budget)` to `createBrowser`. A call to
`browser.requestMemoryUsage()` reads the existing live-block counter on
the UI worker. Requests coalesce while a reply is pending. Each full
panel snapshot updates the same readout without a second query.

The Web adapter counts live block sizes, including platform allocations
and rounding. The heap limit excludes the initial 64 MiB reserved for
static data and the main stack. Available space is an estimate, calculated
as the heap limit minus live blocks. It includes both room for growth and
the remainder of the existing pool. Metadata, fragmentation, untracked
allocations and host constraints can all reduce what is usable. Neither
resident RAM nor the largest allocatable block can be inferred here.

The client in `devtools/memory` accepts a platform-independent ledger.
A host can send the heap alone or include it under a capacity root with
`kind: "heap"`. The optional `budget` describes `usedBytes`, `limitBytes`,
`availableBytes` and optionally `growthBytes`, `estimated` and `pressure`.
Hosts without a known budget can omit it. The client shows unknown values
as dashes.

Each `Page` owner can supply a `title` in both the SDK ledger and the panel.
Tabs start with their site host or a local name, then publish the document
title as it changes. Browser controls, menus and tools have names from
creation. A single tab with the toolbar and Memory panel open normally
shows three Page owners. Filter by title or by allocator ID, e.g. `Page #69`.

The table switches between heap and capacity. Self is direct storage, Total includes children and Change
compares Total with one pinned baseline. Rows match by allocator ID within
the same instance. Duplicate titles and untitled owners show allocator IDs.
These IDs are independent of tab IDs and remain available in row tooltips.
Automatic refresh keeps at most 60 pairs of summary values and two snapshots.
Pause stops the panel timer. A separate host may continue requesting stats.

## On-demand DevTools

Both build scripts accept `--devtools-ui`. It requires scripting, Python 3
and a second Rust target for the standalone backend. The default build
omits the inspection bridge and both DevTools packages.

```sh
rustup target add wasm32-wasip1-threads wasm32-wasip1
bash apps/rechrom_web/build.sh --compact --devtools-ui
```

The browser links for `wasm32-wasip1-threads`. Its optional inspection
bridge exposes engine operations and probe data. The backend builds
separately for `wasm32-wasip1` with size optimization and LTO. It owns
the CDP sessions and agents. Each attachment gets a fresh instance with
private memory on its session worker. No shared function table, server
or browser relink is required.

Deploy `devtools/backend.wasm` and `devtools/client.html` in the generated
directory structure. Fetch checks both against hashes in `rechrom.js`.
Serve the HTML unchanged. To update the assets in an existing DevTools
build with the same engine contract, run these commands from the repo root.

```sh
bash devtools/backend/build-web.sh
python3 apps/rechrom_web/package_devtools.py "${CARGO_TARGET_DIR:-target}/web"
```

For builds with both panels, run `package_memory.py` again after
`package_devtools.py` to include the Memory loader in the new host.
Deploy the new assets with the regenerated `rechrom.js`. A change to the
private wire format requires rebuilding both WASM modules.

Open Developer tools from Rechrom's menu. F12 also works when the outer
browser forwards it. The first request downloads both files in parallel.
The panel runs inside Rechrom and attaches to the active tab over local CDP.
Switching tabs or toggling again during loading cancels opening. Closing
the panel drops the connection and subsequent opens reuse the loaded assets
for this browser. Failed loads report through `onError` and can be retried.

## Browser UI messages

`createBrowser` accepts an optional `onBrowserMessage(message, browser)`
handler. Reply to the trusted toolbar with `browser.sendBrowserMessage(message)`.
A message has a string `type` and a string `payload` that defaults to `""`.
The bridge is scoped to this browser. Tabs, frames and the mounted inspector
do not receive `window.browserHost`. CDP traffic uses its own channel.

With `--devtools-ui`, a host button can call
`browser.sendBrowserMessage({ type: 'devtools.toggle' })` even when the
canvas lacks focus. This runs the same command as F12 and the browser menu.
The SDK handles the resulting `devtools.open` by default. Providing a
handler takes over that responsibility. Send the original payload back
unchanged to identify the request. A host can disable its toggle during
`devtools.loading` until the client supplies its first frame or loading ends.

```js
const browser = await createBrowser({
  canvas,
  async onBrowserMessage({ type, payload }, browser) {
    if (type === 'devtools.loading') {
      document.querySelector('#devtools').disabled = payload === 'true';
      return;
    }
    if (type !== 'devtools.open') return;
    try {
      await browser.installDevTools();
    } catch (error) {
      browser.sendBrowserMessage({ type: 'devtools.error', payload });
      throw error;
    }
    browser.sendBrowserMessage({ type: 'devtools.ready', payload });
  },
});
```

Only builds with `--devtools-ui` provide `installDevTools()`. It verifies
the paired assets and registers the backend and trusted client. Concurrent
requests share one installation. The pending panel waits for a matching
reply. Repeated toggles during startup are ignored. Cancelled requests
cannot open a panel on a different tab. Once
installed, subsequent opens work locally.

## CSS capability registry

All Web presets include all CSS capabilities by default. To measure the
base with the same Web APIs and post-link settings, compare these builds.
Save the first `rechrom.wasm` before running the second command.

```sh
bash examples/browser-in-browser/build.sh --dedup --minimal-web-api --images
bash examples/browser-in-browser/build.sh --dedup --minimal-web-api --images --css-core
```

`--css-core` selects an empty registry at compile time. It keeps CSS
syntax, selectors, cascade, custom properties, script registrations,
CSSOM reads and the computed style data model. It omits the built-in properties,
their optional rules, stylesheet `@property` and UA resources. The browser UI
uses the same registry. Without CSS layout the toolbar can fail to reserve
a viewport, leaving navigation pending. Use this build for size measurements.

Use `--css-modules=NAME,...` to register just the listed capabilities
on top of the base. It is mutually exclusive with `--css-core`. The same
selection applies to the toolbar and every document in the build.
Shared values follow their consumers. For example, `images` retains
`inset()` for `object-view-box` even when `effects` and `motion` are absent.
HTML, SVG and MathML attributes contribute style only for registered
properties. Attribute selectors still match in the base.

```sh
bash examples/browser-in-browser/build.sh --dedup --minimal-web-api --images \
  --css-modules=ua-styles,display,box-model,positioning,alignment,flex,containment,scrolling,colors,backgrounds,borders,images,fonts,writing-modes,text,interaction,svg
```

| Area | Available module names |
| --- | --- |
| Layout | `display`, `box-model`, `positioning`, `alignment`, `flex`, `grid`, `containment`, `tables`, `columns`, `gap-decorations`, `fragmentation`, `scrolling`, `anchor-positioning` |
| Painting | `colors`, `backgrounds`, `borders`, `masks`, `images`, `effects`, `svg` |
| Motion | `transforms`, `motion`, `animations`, `view-transitions` |
| Typography and content | `fonts`, `writing-modes`, `text`, `text-decoration`, `lists`, `math` |
| Other properties | `interaction`, `descriptor-names` |
| Container queries | `container-queries` |
| Stylesheet registrations | `property-rules` |
| Custom functions and mixins | `css-functions`, `mixins` |
| Stylesheet rule editing | `cssom-editing` |
| Rich-text editing | `editing-style` |
| User-agent resources | `ua-styles`, `ua-media-controls` |

For an explicit module list, include `ua-styles` to load the normal Blink
default sheets and `ua-media-controls` to load the media sheets on demand.
These resources use the selected properties and do not enable any additional
property IDs. Include `property-rules` to parse and cascade `@property`.
Unregistered custom properties, `var()` and script registrations remain
available independently.

`container-queries` enables `@container` rules and `CSSContainerRule`.
Include `containment` as well to define named or size containers with
`container-name` and `container-type`. Container units such as `cqw` and
`cqh`, media queries and CSS `if(style(...))` work independently of
`container-queries`.

`cssom-editing` enables insertion and removal of individual rules, plus
changes to selectors, rule declarations, media lists and keyframes.
Without it, stylesheet rules are readable and their declarations reject
writes with `NoModificationAllowedError`. The base retains `element.style`,
`getComputedStyle()`, constructed sheets, `replace()` and `replaceSync()`.
Property support still follows the selected modules.

`css-functions` enables `@function` and calls to user-defined CSS functions.
`mixins` enables `@mixin`, `@apply`, `@contents` and `@result`. Both are enabled
by default. With an explicit module list, select either independently or
include both for a mixin that calls a custom function. Neither is required
for ordinary `var()` references or fallbacks.

`animations` enables CSS animations, transitions, `@keyframes` and
`@starting-style`. The Web Animations API is selected independently. With
`--web-animations`, `Element.animate()` and the document timeline can sample
registered properties even if CSS animations are omitted. `view-transitions`
and `motion` remain separate selections.

`editing-style` enables formatting commands, typing style preservation and
CSS annotations on clipboard markup. It uses the selected properties and
does not register any property IDs. Without it, text input, deletion and
structural editing remain available. Range serialization still walks the
DOM and omits inline styles. Clipboard markup still goes through sanitization.

Property modules select canonical IDs. For example, `display` owns the `display`
property including its keyword values, while `grid` owns the grid-specific
declarations. Layout algorithms retain their own registry. Aliases follow
the canonical property. For example, `alignment` keeps `grid-gap` as an
alias of `gap` even when `grid` is disabled.

The compiler builds the property name index from this selection. Full
builds use the generated hash table. Partial builds keep only registered
names and aliases. The base omits the index. The cascade and CSSOM use
compact property records, reverse names and a filtered list of computable
IDs. Rule descriptors retain their records even when the corresponding
declaration is disabled. The generated Blink IDs stay stable.

For example, removing `grid` also removes the Grid shorthand parser,
track values and CSSOM storage for used track sizes. The `gap-decorations`
module can still parse its own shorthands. Built-in stylesheets may still
contain Grid declarations, which follow the same registration rules as
author declarations.

`descriptor-names` covers built-in property IDs that represent descriptors.
The `fonts` module also owns stylesheet
`@font-face` and `@font-feature-values`. The `animations` module owns
`@keyframes`, `@-webkit-keyframes`, `@starting-style` and keyframe edits.
The parser skips a disabled rule as a unit and resumes at its next sibling.

The build uses the registry at parser and style dispatch sites, including
initial values, inheritance and computed style serialization. A shared
handler stays linked while any enabled module uses it. For example,
`borders` keeps the border image handler even when `masks` is off, but
`-webkit-mask-box-image` remains unavailable. Module size savings therefore
depend on which other modules are enabled.

`all` and `transition: all` expand only to registered properties. Disabling
`animations` also omits CSS animation and transition updates during style
recalculation. Script-driven animations keep their own sampling path.
To check `all` expansion in the running example, use
`python3 apps/rechrom_web/tests/css_modules.py URL` for the default build
or append `--reduced` for the example with 16 property modules and `ua-styles` above.

## Script runtime

All three Web presets use QuickJS by default.
For static content, omit the guest script runtime at the application entry point.

```sh
bash apps/rechrom_web/build.sh --no-script --minimal-web-api --no-intl
```

The outer JS host still starts Rechrom and presents frames. The address
bar, navigation controls and tabs work through the built-in Rust script.
The host can also call `browser.navigate(url)`. Guest JavaScript and
dedicated workers are disabled. The HTML parser handles `<noscript>`,
and the standalone regexp matcher still supports form validation.
Image and media service selection remains independent. For instance,
add `--images` to the command above to decode bitmap images.

```rust
use browser_app::{Options, QuickJsProvider};
use std::sync::Arc;

let static_app = Options::without_script(None);
let scripted_app = Options {
    script: Some(Arc::new(QuickJsProvider)),
    ..Options::without_script(None)
};
```

To supply another VM, implement `ScriptRuntimeProvider::create_runtime`.
The factory is shared across threads. Each VM stays on its own thread.
Construct a scriptless app directly to let the linker discard the VM.
Clearing a field after constructing the default preset may retain code.

### Experimental host JavaScript runtime

For **trusted local documents only**, build the example with the browser's
JavaScript engine. This requires a host with WebAssembly JS Promise
Integration (JSPI) and permission to compile JavaScript strings in Workers.

```sh
bash examples/browser-in-browser/build.sh --compact --host-script --minimal-web-api --no-intl
python3 examples/browser-in-browser/serve.py
```

Open <http://127.0.0.1:8080/> in Chromium. To check the adapter, run the
following in another terminal with Python Playwright installed. Omit
`--chromium` to use Playwright's installed Chromium.

```sh
python3 apps/rechrom_web/tests/host_script.py --chromium /path/to/chromium
```

The application injects `platform_web::WebScriptRuntimeProvider`. Each
document thread keeps JS values in its Worker. The optional
`scriptruntime.js` module exchanges handles with Rust and calls the same
WebIDL bindings used by QuickJS. Rechrom owns DOM, input, timers, layout
and pixels. At an outer microtask checkpoint, JSPI suspends the synchronous
WASI thread until the Worker has drained native jobs, including promises
and Rechrom's queued callbacks. Other builds omit the adapter and its
Wasm dispatch export.

**This is not a security boundary.** Guest code can reach Worker globals
and shares the host engine's intrinsics, including Intl and WebAssembly.
Use an isolated test origin without credentials. The adapter uses the core
Web feature set and leaves image and media selection independent. It cannot
be combined with `--no-script`, `--guest-wasm` or `--web-crypto`.

The adapter supports classic scripts. A per-Window chain of lexical scopes
lets later scripts read earlier bindings. Global declaration semantics
differ from a native realm. In particular, top-level `var` does not create
a Window property and strict mode can carry over. Modules, persistent
serialization and complete cross-frame realm behavior are unsupported.
Wrappers and registered callbacks can stay alive until their document or
realm is released. Use the default backend for general browsing.

## Web features

The standard Web build keeps the document APIs, host-backed images and
HTML audio and video playback. Guest pages get Canvas 2D, SVG, font
loading, DOM geometry, animations, Intl and secure random values.
The Web SDK runs on WebAssembly and Workers and uses host WebCodecs
and AudioContext regardless of the corresponding guest bindings.

Use `--full-web-api` with QuickJS to add guest DedicatedWorker, IndexedDB,
WebAssembly, SubtleCrypto, Web Audio, WebGL and WebGPU. This is also the
preset for `tests/http_response.py`, which exercises a guest Worker.

`bash apps/rechrom_web/build.sh --minimal-web-api` selects the core preset
in the Wasm entry point. It omits IndexedDB, WebGPU, WebGL, Web Audio,
DedicatedWorker, Performance Timeline, stream pipes, DOM Geometry, Canvas APIs,
SVG DOM bindings, XPath, URLPattern,
Web Animations, the CSS Font Loading API, guest WebAssembly, SubtleCrypto,
media playback and bitmap decoding. The core keeps DOM, fetch, MessageChannel,
BroadcastChannel, HTMLCanvasElement and secure random values. Rechrom itself still runs as Wasm and uses `worker.js` for its own
threads. Select `--no-intl` independently to omit the Intl provider.

The build script resolves XML parsing, SVG rendering and the optional Web API
families into one module list. The WebIDL generator and engine use that
list to determine what can be linked. Hosts can inject a smaller set per
profile through [WebApiModules](../../crates/script/webapi/README.md).
Changing a profile does not change the size of an existing binary.

The standard preset includes the Performance Timeline API on Window.
Use `--performance-timeline` to add it to the minimal preset or
`--no-performance-timeline` to omit it. With `--no-script` the module is
off by default. The module includes entry queries, User Timing marks and
measures, resource timing buffers, event counts and PerformanceObserver.
The core retains `performance.now()`, `timeOrigin`, `timing`, `navigation`
and `toJSON()`. Worker clocks and internal event timing remain independent.

The standard preset includes writable and transform streams. Use
`--stream-pipes` to add them to the minimal preset or `--no-stream-pipes`
to omit them. They are off by default with `--no-script`. The selection
covers `ReadableStream.pipeTo()` and `pipeThrough()`, writers, controllers,
text encoding and decoding streams, and compression and decompression
streams. Dedicated workers inherit the selection. Both presets keep
readable streams, BYOB readers, queuing strategies, Request and Response
bodies, `Blob.stream()`, `TextEncoder` and `TextDecoder`.

### DOM Geometry and Canvas

The standard preset enables these modules. The minimal and scriptless
presets omit them unless requested. Dedicated workers inherit the Window's
selection. Use the corresponding `--no-...` option to omit a module.

| Build option | Exposed functionality | Also selects |
|---|---|---|
| `--dom-geometry` | DOMMatrix, DOMPoint, their read-only variants, WebKitCSSMatrix and DOMQuad | |
| `--image-data` | ImageData and pixel cloning | |
| `--image-bitmap` | ImageBitmap, createImageBitmap, bitmaprenderer and bitmap transfer | |
| `--canvas-2d` | 2D drawing, Path2D, gradients, patterns and TextMetrics | `--image-data` |
| `--offscreen-canvas` | OffscreenCanvas, canvas transfer and transferToImageBitmap | `--image-bitmap` |
| `--canvas-encoding` | HTMLCanvasElement.toDataURL, toBlob and OffscreenCanvas.convertToBlob | `--offscreen-canvas` |

Canvas drawing still uses Rechrom's renderer. Only export requests use
`ImageProvider::create_encoder`. On Web, the encoder calls the host's
`OffscreenCanvas.convertToBlob` in the shared image codec Worker.
This keeps the Rust PNG, JPEG and WebP encoders out of the standard
Web binary. PNG is the fallback for unsupported MIME
types. The host must support worker 2D canvas and blob conversion, even
with `--no-images`. Only the calling Wasm thread waits while encoding.
`toBlob` takes its snapshot immediately and posts a Window task for the
encoding and callback. Native profiles keep the built-in encoder.

Select both `--canvas-2d` and `--offscreen-canvas` for the offscreen 2D
context. Removing a dependency also removes its implicit dependents.
Conflicting explicit selections fail before compilation.

HTMLCanvasElement retains its width, height and getContext method.
Unregistered contexts return null. DOMRect, CSS transforms, other context
factories, the image decoder and the host display canvas remain independent.

### Text codecs

Ship `text_codec.js` alongside `worker.js` in every preset. Each worker
uses the host's `TextDecoder` for non-UTF-8 input. The engine handles UTF-8
directly. For HTML and text resources, a UTF-8 or UTF-16 byte order mark
takes precedence over the response charset, even across network chunks.
When HTTP supplies no valid charset, HTML checks both `<meta charset>`
and `<meta http-equiv="Content-Type">` before falling back to UTF-8.
For example, a declaration of GB2312 selects GBK. External classic scripts
without a BOM or response charset use the script element's valid `charset`
or the document encoding. Transports should preserve the original bytes
and leave the charset absent when the server omits it.
The document exposes the selected encoding through `characterSet`,
`charset` and `inputEncoding`.

Form submission has a separate set of output encodings. The standard build
includes the legacy encoders. The minimal and script-free presets retain
UTF-8 and Windows-1252. Use `--legacy-form-encoding` to include the other
encoders or `--no-legacy-form-encoding` to omit them. The corresponding
`RECHROM_WEB_MODULES` entry is `legacy-form-encoding`.

Forms use the first supported label in `accept-charset`, then the document
encoding if supported, then UTF-8. For example, a form that requests GBK
on a GBK page submits UTF-8 in the minimal preset. This selection leaves
input decoding unchanged. The JavaScript `TextEncoder` always emits UTF-8.

### XML parsing

The default build registers the XML parser. The minimal and script-free
presets also keep it for SVG images unless you select `--no-svg`.
Use `--xml` to keep XML parsing without SVG rendering, or `--no-xml` to
keep just HTML parsing. A custom `RECHROM_WEB_MODULES` list includes the
parser by naming `xml`.

HTML parsing, inline SVG and MathML namespaces, XML serialization and
`DOMParser.parseFromString(..., "text/html")` work without the XML parser.
When XML is omitted, other DOMParser types raise `NotSupportedError`.
Standalone SVG navigation, SVG image decoding, external SVG use references
and writing SVG markup to the clipboard require the parser. Inline SVG
rendering still depends on the SVG module.

### SVG

The standard preset renders SVG and registers `web_modules::SVGDOM`.
Use these options to choose the scope independently of bitmap decoding.

| Build options | Inline SVG / SVG images | SVG DOM bindings |
| --- | --- | --- |
| Default or `--svg` | Yes | Yes |
| `--minimal-web-api` or `--no-svg-dom` | Yes | No |
| `--minimal-web-api --svg-dom` | Yes | Yes |
| `--no-xml` | Yes / No | Yes |
| `--no-svg` | No | No |

Without SVG DOM bindings, SVG nodes use the ordinary `Element` prototype.
Namespace-aware creation, selectors, attributes and serialization still work.
Use `--svg-dom` to restore specialized prototypes, animated properties and
path geometry methods. `--no-script` omits these bindings by default.

`--no-svg` also skips SVG layout, paint, document-image decoding, external
use references and SVG-specific CSS. Inline SVG subtrees stay in the DOM
without boxes. Typed SVG picture sources are skipped, so include a supported
fallback. SVG icons in the browser UI also disappear. The switch conflicts
with `--svg-dom` and an explicit `svg` in `--css-modules`. Enabling SVG
does not change the selected CSS registry or bitmap codecs.

### Skia runtime effects

All presets include runtime effects by default. Use `--no-runtime-effects`
to omit the SkSL runtime compiler and effect deserialization from the Web
binary. The switch is independent of SVG, Canvas 2D and the guest script VM.
For example, to measure the incremental savings on the small Web build, run
the same command with and without the last flag.

```sh
bash apps/rechrom_web/build.sh --dedup --minimal-web-api --images --css-core --no-svg --no-runtime-effects
```

Skia assembles its [effect registry](../../crates/base/skia/effect_registry.rs)
once at build time. The full preset provides the compiler, built-in effect
lookup, shader blur and deserialization callbacks. The raster preset leaves
these entries empty so the linker can discard their implementations.
All raster workers share the selection. It applies to the whole binary.

The smaller build keeps the CPU raster pipeline, SIMD, RGBA8888, BGRA8888
and A8 blur, ordinary drop shadows and luminance masks. A Canvas convolution
passes its input through. SVG filter graphs using convolution, morphology,
displacement, lighting or arithmetic compositing are skipped as a whole.
Other filters in the outer CSS chain still apply. Transformed decal edges
use image-space sampling, which can change edge pixels under scaling.
Use `--runtime-effects` for shader-based blur on other pixel formats,
adaptive HDR tone mapping and the full set of built-in effects.

### Other Web APIs

The standard preset includes XPath and URLPattern. Use `--no-xpath` or
`--no-url-pattern` to omit either one. Both are off by default with
`--minimal-web-api` or `--no-script`. Use `--xpath` or `--url-pattern`
to include them individually. XPath includes the Document methods and
the evaluator, expression and result interfaces. Dedicated workers inherit
URLPattern from their creating Window. DOM selectors, URL, URLSearchParams
and fetch remain available independently.

The standard preset installs the Web Animations API. Use `--web-animations`
to add it to the minimal preset or `--no-web-animations` to omit it. With
`--no-script` it is omitted by default. CSS `animations` controls stylesheet
animations and transitions independently. For example, `--minimal-web-api`
keeps CSS animations while `--css-core --web-animations` exposes script
timelines and effects for the properties available in that build.
`requestAnimationFrame` and scrolling do not depend on either selection.

The standard preset installs `FontFace`, `FontFaceSet` and `document.fonts`.
Use `--font-loading` to add them to the minimal preset, or `--no-font-loading`
to omit them from the standard preset. With `--no-script` the API is omitted
by default. The CSS `fonts` module independently controls font properties,
stylesheet font rules and their CSSOM interfaces. A script can still call
`document.fonts.check()` with a font shorthand when those properties are off.

When both consumers are disabled, Rechrom omits web font preloads,
downloading, decoding and registration. For example, use
`--minimal-web-api --css-core` or `--no-font-loading --css-modules=display,colors`.
System fonts, text shaping, canvas text and module script preloads remain
independent of that selection.

| Build flags | DedicatedWorker | Guest WebAssembly | SubtleCrypto |
| --- | --- | --- | --- |
| Default or `--minimal-web-api` | No | No | No |
| `--guest-wasm` | No | Yes | No |
| `--web-crypto` | No | No | Yes |
| `--full-web-api` | Yes | Yes | Yes |
| `--full-web-api --no-guest-wasm` | Yes | No | Yes |
| `--full-web-api --no-web-crypto` | Yes | Yes | No |

In Rust, `Options::with_features` takes the Intl selection and a Web feature
factory. Wasm, crypto, media and image providers start disabled.
For example, this enables
guest WebAssembly with only the core Web APIs.

```rust
use browser_app::{web_modules, Options, Wasm};

let options = Options {
    wasm: Some(Wasm::default()),
    ..Options::with_features(None, web_modules::minimal)
};
```

Use `Wasm::new(Arc::new(my_provider))` to supply another `WasmProvider`.
QuickJS supplies the JS bindings and connects imports automatically.
A provider creates one engine per realm on demand. Workers inherit the
same provider when the embedding selects `web_modules::dedicated_worker()`.
To drop unused code at link time, build from an explicit configuration
that never references the unwanted provider or full preset.

Set `crypto: Some(Arc::new(browser_app::DefaultCryptoProvider))` to
enable SubtleCrypto in secure contexts. Windows, child frames and workers
share the selected backend. With `crypto: None`, `crypto.getRandomValues`
and `crypto.randomUUID` retain their existing exposure and use system
entropy. Internal operations such as CSP hashing are independent.

### Image codecs

The standard and full builds use `platform_web::WebImageProvider` for
bitmap decoding and Canvas export. The two directions are independent.
`--images` adds decoding to the minimal preset. `--no-images` removes
decoding while preserving enabled exports. `--no-canvas-encoding` removes
export methods and their host imports while preserving enabled decoders.

The loader still checks file signatures, selects the ICO/CUR entry and
retains cursor hotspots. A shared codec Worker decodes JPEG, PNG, GIF,
WebP, BMP and AVIF using WebCodecs `ImageDecoder`. It returns the original
orientation, composited frames, frame durations and loop count. Only the
calling Wasm Worker waits via `Atomics.wait`. The codec Worker writes RGBA
pixels into shared Wasm memory and wakes the caller. No JSPI is required.

For complete JPEG and static PNG files with a supported header, the
response task publishes the natural dimensions and retains the encoded
bytes. The raster client asks the codec Worker for pixels when it needs
them. A JPEG header can advertise reduced sizes. A PNG header only
advertises the original size. Animated PNG files, PNG files with a
non-default orientation and images without a usable header stay on
the regular frame decode path. No extra cache or executor is required.

ICO/CUR and formats without WebCodecs support use `createImageBitmap`
and a 2D `OffscreenCanvas`. This path returns an oriented snapshot, so
animated files display their first frame. When WebCodecs lacks AVIF, the
provider tests a small AVIF bitmap before advertising it to HTTP and
typed picture sources. A host with neither AVIF path can use PNG fallback
sources. Direct unsupported image URLs fail through the normal loader.

Use `--builtin-avif` to select the built-in bitmap decoders in either
preset. Canvas export still uses the host. Video playback is separate.
With the browser-in-browser example served by `serve.py`, use
`python3 apps/rechrom_web/tests/host_images.py` in Chromium to verify
WebCodecs, Canvas snapshots, icon selection and picture fallback.

```rust
use browser_app::{web_modules, Options};
use std::sync::Arc;

let options = Options {
    images: Some(Arc::new(platform_web::WebImageProvider)),
    ..Options::with_features(None, web_modules::selected)
};
```

Share one `Arc<dyn ImageProvider>` via `Options.images`. Only the factory
crosses threads. A custom provider may implement either or both methods.
Each defaults to `None`.

- `create_decoder()` returns `Option<Rc<RefCell<dyn image_decoder::ImageDecoder>>>`.
  Existing providers should wrap their previous decoder in `Some(...)`.
  The decoder's `SupportedTypes` drives typed picture sources, preloads
  and the browser's preferred HTTP image formats.
- `create_encoder()` returns `Option<Rc<dyn ImageEncoder>>`. Its `encode`
  method borrows tightly packed `image_encoder::Rgba8View` pixels with
  an explicit alpha representation. It receives the normalized MIME
  type and quality, and returns the actual MIME type and encoded bytes.
  The native default provider implements both methods.

Without a decoder, encoded bitmap resources fail through ordinary image
errors and `createImageBitmap(blob)`, when enabled, rejects with
`InvalidStateError`. SVG documents can still render. Their embedded
bitmaps use the same provider. If the export methods are enabled without
an encoder, `toDataURL()` returns `data:,`, `toBlob()` calls back with
`null` and `convertToBlob()` rejects with `EncodingError`. Origin checks
still apply.

### Media

Select HTML playback bindings independently of Web Audio and the decoder
provider. Explicit decoder choices override the preset.

| Build flags | HTML playback API | Audio decoding | Video decoding |
| --- | --- | --- | --- |
| Default or `--media` | Yes | Yes | Yes |
| `--minimal-web-api` or `--no-media` | No | No | No |
| `--audio-only` | Yes | Yes | No |
| `--video-only` | Yes | No | Yes |
| `--no-media --html-media` | Yes | No | No |
| `--audio-only --no-html-media` | No | Yes | No |

Use `--html-media` or `--no-html-media` to override just the API column.
With no explicit media selection, `--no-script` also omits the bindings.
The optional API installs playback methods and state, text tracks, time
ranges, errors, video playback quality and video frame callbacks. Without it,
the DOM still creates audio and video elements, including `new Audio()`,
and reflects attributes such as `src`, `width`, `height` and `poster`.
Poster images use the normal image loader and require the appropriate
image provider. Use `--images` for bitmap posters in a minimal build.

When video decoding is enabled, the Web platform probes the host's
WebCodecs `VideoDecoder` in a Worker. Supported H.264, HEVC, VP8, VP9
and AV1 streams use that service. H.264 and HEVC use Annex B. The adapter
copies 8-bit I420 or NV12 pictures into the player's NV12 planes. The Web
build only advertises video codecs supported by the host. The host does
not receive a URL or a media element. Rechrom still handles loading,
demuxing, timing, seeking and rendering.

The audio Worker uses WebCodecs `AudioDecoder` for MP3, AAC, Opus, Vorbis
and FLAC when supported. PCM and ALAC remain in Wasm. Playback uses one
host `AudioContext` per browser. Host autoplay policy applies. When the
context is suspended, interact with the canvas to resume sound. Disposing
the browser closes its audio context.

The full preset also exposes Web Audio to guest scripts. Its
`decodeAudioData` uses the host's `OfflineAudioContext` for whole-file
decoding and resampling, with the engine's file reader for PCM and ALAC
if the host rejects the file.

Run `python3 apps/rechrom_web/tests/video.py` with Playwright, an H.264-capable
Chromium and FFmpeg with libx264 to check playback and seeking.
Run `python3 apps/rechrom_web/tests/audio.py` with the same setup to verify
AAC and ALAC output through a host analyser and cleanup. Pass
`--full-web-api` to both the build and the audio test to check guest
Web Audio resampling and decode errors too.

For custom profiles, register `browser_app::web_modules::HTMLMedia` in
`features.web_api` for the playback API and set `Options.media` for the
decoder provider. For example, `--minimal-web-api --video-only` selects
HTMLMedia with `platform_web::WebMediaProvider { audio: None }` and the
platform video service.
Video runs with a silent clock. An audio-only provider can play the audio
track of a video. Untyped sources can require a request to identify tracks.
Leave `media` unset and omit HTMLMedia to exclude both. Constructing a
full provider and clearing it later can keep its code reachable at link time.

With the API enabled and `media: None`, `canPlayType` returns the empty
string. The Web Audio graph remains independently selectable. Its
`decodeAudioData` rejects with `EncodingError` without an audio decoder.
AVIF images use the image decoder independently of AV1 playback.

### Linker regression checks

The reactor exports only its JS host API, WASI entry points and memory.
Keep `link-wasm.sh` in sync with the host when adding an entry point.
Exporting all dependency C symbols would retain the AV1 decoder even when
neither provider uses it.

To check linker removal of Worker, guest WebAssembly, crypto, media and images,
compare the three compact presets from the repository root.

```sh
bash apps/rechrom_web/build.sh --compact
cp target/web/rechrom.wasm target/standard.wasm
bash apps/rechrom_web/build.sh --compact --full-web-api
cp target/web/rechrom.wasm target/full.wasm
bash apps/rechrom_web/build.sh --compact --minimal-web-api
python3 apps/rechrom_web/tests/web_features.py target/full.wasm target/web/rechrom.wasm --standard target/standard.wasm
```

Build the full variants with `--full-web-api`. Pass additional compact builds via `--no-guest-wasm PATH`,
`--minimal-with-guest-wasm PATH`, `--no-web-crypto PATH` and
`--minimal-with-web-crypto PATH` to check each provider independently.
Use `--minimal-with-svg-dom PATH` and `--minimal-no-svg PATH` to check
the two SVG overrides on top of `--minimal-web-api`.
For media, pass `--no-media PATH` for a full build without playback, or
`--minimal-audio-only PATH` and `--minimal-video-only PATH` for the two
single-stream builds using `--minimal-web-api`. Supply `--no-images PATH`
and `--minimal-with-images PATH` for the two bitmap overrides. Pass
`--minimal-no-script PATH` for a core build with `--no-script` and
`--minimal-host-script PATH` for the core host VM build. Only the optional
`--builtin-avif` image provider should retain the software AV1 decoder.
Use `--minimal-builtin-avif PATH` to check that build.

## Internationalization

Choose one configuration when building the package or browser-in-browser example.

| Build option | Guest JavaScript | WebAssembly imports from `intl` |
| --- | --- | --- |
| Default | Host locale services when available | 12 |
| `--no-intl` | QuickJS built-ins only | 0 |
| `--full-intl` | Bundled ICU4X | 0 |

```sh
bash apps/rechrom_web/build.sh --no-intl
```

The no-Intl package works without `intl.js` or a host `Intl` object. Pages,
iframes and dedicated workers have no `globalThis.Intl`. Feature-detect it
before using ECMA-402. QuickJS still supplies basic `toLocaleString`,
`toLocaleDateString`, `toLocaleTimeString` and `localeCompare` methods.
The engine keeps Unicode editing boundaries, case folding for form type-ahead,
and local dates. The default build also selects these basic operations
when the outer browser lacks the required formatters. The hosted preset
requires `Intl.DateTimeFormat`, `Intl.Collator`, `Intl.RelativeTimeFormat`,
`Intl.ListFormat`, `Intl.NumberFormat`, `Intl.PluralRules` and both
`maximize()` and `minimize()` on `Intl.Locale.prototype`.

QuickJS owns `Date`, including parsing, arithmetic and conversion between
local time and UTC. Its OS time boundary uses one Web import in every mode.
`env.localtime_offset(epochSeconds)` returns the signed number of seconds
east of UTC. The packaged `wasi.js` obtains this value from the outer
worker's `Date` even if the host lacks `Intl`.

ECMA-402 uses UTC when the host cannot supply a time zone name. When a
formatter is installed, the engine resolves the requested zone, instant
and options. The date formatting provider takes these values and returns
localized parts. No guest JavaScript object crosses the boundary.

The default Web build injects `platform_web::intl()` at application creation.
The outer worker supplies eleven synchronous services via its own ECMA-402
intrinsics. The browser passes the same providers to each Page and dedicated
worker. No call has to wait for the UI thread. Rechrom still validates page
options, canonicalizes zone identifiers and handles UTC and fixed offsets.
For named zones, `IntlProvider::time_zone_offset` supplies seconds east of
UTC at the requested instant. The Web provider uses the host's time zone
rules, including daylight saving and historical offsets. If the host cannot
resolve a named zone even after alias lookup, formatting raises `RangeError`.

| Service | Web host |
| --- | --- |
| Word boundaries | `Intl.Segmenter` with a portable Unicode fallback |
| Collation and form type-ahead | `Intl.Collator` |
| Likely subtags | `maximize()` and `minimize()` on an `Intl.Locale` for the base name |
| Lists | `Intl.ListFormat` with `formatToParts()` |
| Numbers, currencies, percentages and compact notation | `Intl.NumberFormat` with `formatToParts()` |
| Cardinal and ordinal rules | `Intl.PluralRules` with `select()` and `resolvedOptions()` |
| Time zone offsets | Numeric day and clock fields from `Intl.DateTimeFormat.formatToParts` |
| Date and time fields | `Intl.DateTimeFormat` with the selected offset |
| Relative time | `Intl.RelativeTimeFormat` |
| Localized names | `Intl.DisplayNames` with the requested code or undefined fallback |
| Time zone names | `Intl.DateTimeFormat` with a GMT offset fallback |

Deploy the matching `intl.js` and `rechrom.wasm` together. QuickJS keeps
locale extensions, input validation and construction of guest objects.
The host receives the original list strings for context-sensitive patterns
and returns element indices and literals. This preserves embedded NULs.

The hosted number provider obtains currency precision from the host's
`Intl.NumberFormat.resolvedOptions()`. It uses the same formatter cache
for localized currency parts, including accounting signs. The standalone
ICU4X presets currently leave currency style unsupported.

Locale data and time zone rules can vary across hosts. To bundle ICU4X
and Jiff's IANA database, run
`bash apps/rechrom_web/build.sh --full-intl`. This also works with the
browser-in-browser script and either link mode. Native apps keep the full
preset. No additional locale downloads are needed.

Rust embedders can pass `Options::with_intl(None)` to omit all locale services
or replace individual providers. For example, this uses
bundled dictionary word segmentation and the host for the other services.

```rust
use browser_app::{intl::IcuWordBreakProvider, IntlProvider, Options};
use std::sync::Arc;

let options = Options::with_intl(IntlProvider {
    word_break: Arc::new(IcuWordBreakProvider),
    ..platform_web::intl()
});
```

Both `IntlProvider::full()` and `IntlProvider::minimal()` use
`intl::JiffTimeZoneOffsetProvider` for named zones. An embedder can replace
just that service by implementing `intl::TimeZoneOffsetProvider`.
Both presets supply ICU4X implementations of `locale`, `list`, `number` and
`plural_rules`. The minimal preset also keeps ICU4X date, relative time and
collation services, uses Unicode word boundaries without a dictionary or
neural model, and omits localized display and zone names.
Select the preset at construction. Constructing a full default and then
overwriting it can retain otherwise unused data in the linked binary.

## Deployment

For deployment, enable Brotli or gzip for `application/wasm` on the server.
Serve the compressed bytes at the original `.wasm` URL with the matching
`Content-Encoding` and `Vary: Accept-Encoding` headers. Keep the uncompressed
file for clients that do not accept compression.

## Embed

Give the canvas a CSS width and height. Serve the files over HTTPS or
localhost with the following response headers. Serve the binary as
`application/wasm`. The shared memory used by Rust threads requires
cross-origin isolation.

```http
Cross-Origin-Opener-Policy: same-origin
Cross-Origin-Embedder-Policy: require-corp
Cross-Origin-Resource-Policy: same-origin
```

```js
import { createBrowser } from './rechrom.js';

const browser = await createBrowser({
  canvas: document.querySelector('canvas'),
  url: new URL('./welcome.html', location.href).href,
  onTitle(title) { document.title = title; },
});
// When removing the canvas, optionally await browser.dispose().
```

The promise resolves when the UI worker starts. For a loading overlay,
pass `onFirstFrame()` to `createBrowser` and hide the overlay there. It runs
once, after the first frame matching the current canvas size is drawn.
Use `onError` to report startup or rendering failures.

`browser.dispose()` immediately detaches the canvas, stops input, cancels
requests and rejects pending or subsequent `memoryStats()` reads. Repeated
calls return the same promise. Await it before starting a replacement when
you need to avoid overlapping instances. It resolves to `true` once the UI
reactor has released the application and every WASI thread has returned.
On a fatal worker failure or a 30-second shutdown timeout the SDK requests
forced termination and resolves to `false`. Neither result measures resident
memory or guarantees that the host has reclaimed it.

See [browser-in-browser](../../examples/browser-in-browser) for a complete
example and local HTTP server.

### Per-browser User-Agent

By default the guest identifies itself with a `Rechrom/<version>` product
token and a matching Rechrom brand in User-Agent Client Hints. The default
keeps the Chromium compatibility tokens and uses the engine's reduced version.

To replace the entire User-Agent for one browser, pass `userAgent` at startup.

```js
const reader = await createBrowser({
  canvas: document.querySelector('canvas'),
  url: new URL('./welcome.html', location.href).href,
  userAgent: 'ExampleReader/1.0',
});
```

The override applies to the guest's `navigator.userAgent` and the requests
Rechrom prepares for the transport. It suppresses the default UA Client Hints.
Use nonempty printable ASCII without leading or trailing spaces. Rust hosts
can set `browser_app::Options::user_agent` to `Some(String)` for the same result.

The outer browser still controls the HTTP headers sent by its own Fetch
implementation. Use the guest's navigator for in-page presentation. A custom
transport receives the prepared headers before the outer browser handles
them. Never use a UA string as proof of identity.

To check guest values and transport headers in a local Web build, run
`python apps/rechrom_web/tests/user_agent.py target/web` with Python Playwright
and Chromium installed.

### Host fonts

By default, Rechrom uses the host browser's fonts for page content and
browser controls. The Web platform probes requested CSS families on demand
and measures glyphs in a worker-local `OffscreenCanvas`. Skia caches the
resulting alpha masks. There is no font enumeration, Local Font Access
permission request or extra font download for this backend. The host needs
fonts covering the scripts you want to display.

Canvas does not expose a system font's line gap. On hosts supporting CSS
`lh`, a worker asks the embedding document for the computed height of
`1lh` on a hidden, empty element. Only the requested font and language
cross that boundary. The worker caches up to 256 measurements and falls
back to the Canvas ascent and descent if measurement is unavailable.
File-backed fonts use the line gap from their OpenType tables.

Rust embedders can inject a `browser_app::FontProvider` through
`browser_app::Options::fonts`. With `None`, the platform selects its default,
`platform_web::WebFontProvider` or `platform_system::NativeFontProvider`.
The browser resolves one `FontServices` per context. Page and worker
system font queries retain separate sessions. Each Document owns its CSS
font rules and pending requests. Child frames share the platform provider
while keeping their selected faces separate.

For CSS `@font-face` and binary JS `FontFace` sources, the loader and
decoder supply validated OpenType bytes to `FontServices::create_from_data`.
The bundled emergency font uses the same factory. HarfRust shapes the
original tables, including ligatures and contextual substitutions. The
Web provider registers a worker-local binary `FontFace` with a private
character map so Canvas draws the selected glyph ID. When the worker
supports `FontFace.variationSettings`, the selected typeface carries its
design coordinates into each worker. Both measurement and drawing use
that instance, including after a worker-local cache eviction.
The host receives no URL. Skia caches alpha masks for ordinary glyphs
and premultiplied RGBA for supported color glyphs.

The WASI build omits Skia Fontations. A custom Web provider must attach
a raster typeface to both system and file-backed faces. With
`createBrowser({ canvas, fonts: false })` or without worker 2D canvas,
the Web provider draws bundled and downloaded outlines through Skia.
The same outline path handles fonts the host cannot register synchronously
and variable fonts on hosts without axis selection. It uses the selected
variation coordinates and has no hinting or color layers. Bitmap-only fonts
require host support. Native builds retain their platform rasterizers.

System family detection compares text measurements across CSS fallback
stacks. It can miss fonts with identical metrics and cannot verify unique
names in `src: local(...)`. For system fonts Canvas exposes individual
rendered characters without the underlying font tables. Contextual shaping,
ligatures, variation sequences and color emoji may differ from native text.

SVG patterns and clips use file-backed outlines when the complete text run
is available. For missing system glyphs, the Web outline provider uses the
worker's Canvas alpha masks and converts covered spans to glyph-local paths.
This preserves advances, including spaces, without embedding system fonts.
The sampled paths can show steps at high zoom. For a mixed run the fallback
uses system fonts for the entire run.

Run `python3 apps/rechrom_web/tests/svg_pattern_text.py URL` against the
standard static example to check repeated tiles and text placement.

Run `python3 apps/rechrom_web/tests/first_line.py URL` to check first-line
color and font changes, removing and restoring the rule, a blockified flex
child, and an ordinary inline that cannot establish a first line.

### Pointer input

The canvas forwards mouse and wheel input separately from touch contacts.
Mouse packets include canvas coordinates for hit testing, screen coordinates
for `movementX` and `movementY`, and the host event timestamp. Both immediate
button events and frame-aligned moves use that same clock. When updating
the SDK, keep `rechrom.js`, `worker.js` and `rechrom.wasm` from the same build.

Wheel input uses the compositor's elastic edges for the page and nested
scrollers, subject to the page's `overscroll-behavior`. The SDK forwards
`WheelEvent.momentum` when the host exposes it. DOM wheel events have no
explicit end phase, so 100 ms without a sample ends the gesture.

Rechrom recognizes gestures and dispatches compatibility mouse events for
taps. Each touch packet includes active contacts, their canvas coordinates,
contact radii, pressure and the host event timestamp. When the host exposes
`getCoalescedEvents()`, earlier samples for the moving contact travel in
the same packet. An empty or unavailable history gives a single sample.
Each packet carries the main thread's delivery time and the refresh rate
estimated from animation frames (initially 60 Hz).

Pointer cancellation or unexpected capture loss cancels the active touch
sequence. The SDK sets `touch-action: none` on the canvas until disposal
so the outer page does not take over scrolling. Pointer and hover media
queries and the maximum touch count come from the host browser at startup.

The canvas uses the desktop viewport policy, including on touch screens.
Each tab starts at scale 1 with the layout width of its content area.
A two-finger pinch changes the tab's visual viewport while preserving
that CSS width and the size of the browser controls. Mobile layout hints
in the guest's viewport meta tag do not change this policy.

### Text input

The default `createTextInput` provider attaches a transparent native editor
at the focused control's caret. The Page owns the text, selection and
composition. This works for the address bar and guest text fields. The
widget requests a soft keyboard after input dispatch, including on a
repeat tap that leaves the caret unchanged. The host uses the VirtualKeyboard
API where available and native focus elsewhere. The outer browser can
restrict keyboard display. Pass `textInput: null` for hardware key events only.

Where available, the provider uses `EditContext` to receive the IME's
selection and underline formats for each preedit clause. Password fields
always use a native password input. Without `EditContext`, the provider
reads the updated selection from a native textarea. Native controls do
not expose clause formats, so Blink's default composition underline applies.

To provide a different native client, pass a factory as `textInput` to
`createBrowser`. It receives one object per canvas with these properties.

- `canvas` and the lifetime `signal`. Remove native controls on abort.
- `compose(text, start, end, formats)`, `commit(text)` and `finish()` for IME edits.
  The optional selection and format ranges are relative to the preedit.
  `formats` is an optional array of objects with `rangeStart`, `rangeEnd`
  (exclusive), `underlineStyle` (`none`, `solid`, `dotted`, `dashed` or
  `wavy`) and `underlineThickness` (`none`, `thin` or `thick`).
- `select(start, end)` and `replace(start, end, text)` use absolute offsets.
  All offsets are UTF-16 code units. `enter()` delivers a Return key.

Return an object with `updateState(state)`, optional `elements` that share
canvas focus and keyboard dispatch, and optional `activate()` to honor a
keyboard request from the widget. The SDK calls it after applying the
editor update, including when the editor already has focus. State includes
`value`, `start`, `end`, `inputType`, `inputMode`,
`enterKeyHint`, `sequence` and a canvas-local `caret` rectangle. Passwords are
masked. A null state discards preedit and releases the previous editor.
On hosts that require native focus during a trusted gesture, the optional
`beginTouch()` callback can return a nonzero request ID for a primary press.
The routed widget hit-tests that contact. If it lands on an editable control
with automatic keyboard policy, `prepareTouch(request, target)` receives the
keyboard hints and whether the editor already has focus. This reply contains
no field value, selection or geometry. Ignore it after cancellation or a
new contact. The first matching `updateState` carries the same ID in
`state.request`. Only that update confirms the editing target. If the reply
misses both release and click, the widget still requests the keyboard after
dispatch, subject to the host's user activation policy.

Only install trusted providers since they receive field data and input.

Run `python3 apps/rechrom_web/tests/text_input.py` against the locally
served example with QuickJS enabled and a Chinese font installed on the
host. It verifies distinct Chinese glyphs and uses Playwright Chromium with
mouse and touch input at 2× scale and checks event types, multi-touch
cancellation, preedit selection, clause underlines and a committed edit
through guest paint.

After building the QuickJS browser-in-browser example, run
`python3 apps/rechrom_web/tests/search_input.py` to compare Enter and Escape
on a search input with Chromium. The test starts its own loopback page and
Node relay. It requires Python Playwright and uses the Chromium executable
from `CHROMIUM` if set. Pass `--results observations.json` to save both traces.

With `--scroll-probe`, run `python3 apps/rechrom_web/tests/touch_timing.py URL`
against the example to check the number and timing of samples admitted by
the engine during a two-finger gesture.

Run `python3 apps/rechrom_web/tests/output.py` against the same example
to measure large solid-color and moving gradient updates at 1× and 2×.
The probe counts at most one update per host animation frame and requires
a changed region covering at least 75% of the canvas. It reports delivery
rate and the 95th percentile interval between updates.

For a long page served by the Node relay example, run
`python3 apps/rechrom_web/tests/scroll.py http://127.0.0.1:8080/ --dpr 2`.
The test scrolls at 280 CSS pixels per second and reports the host callback
rate alongside large Canvas updates. Use `--trackpad` to replay the recorded
macOS gestures with their original timing. This recording includes pauses
and reversals. Use `--settle` to allow more time for the page to load.
Run on the intended display to measure its refresh cadence.

### Optional HTTP transport

Pass a per-browser `transport` object to `createBrowser` to handle single HTTP
exchanges. Leave it out for the anonymous same-origin GET adapter. The transport
is trusted with Rechrom's credentials. It must keep them separate from the
outer browser's credentials.

- `start({ method, url, headers, body, signal })` returns a promise of
  `{ status, statusText, headers, body }`. The optional `statusText` is the
  HTTP reason phrase as a byte string, empty when absent. The request body
  is a `Uint8Array`. The response
  body is a Fetch-compatible readable **byte** stream with a BYOB reader, or
  null. Supply bytes after HTTP content decoding, just like Fetch.
- Both header lists contain `[name, value]` byte-string pairs. Preserve
  repeated fields, especially `Set-Cookie`. Return all HTTP statuses including
  redirects. Reject the promise on a transport failure and honor the abort
  signal. Rechrom manages cookies, redirects, request policy and preflights.
- `close()` is optional and called on browser disposal. The embedder owns
  cleanup if startup fails before browser construction.

For a buffered resource, the Web adapter offers at most 512 KiB per BYOB
read. A stream can return a short view immediately. Only one read is
outstanding per response. When the reader confirms that the queue is
drained, the adapter can report completion with the final bytes. A short
read by itself never signals completion. The [response body test](tests/response_body.py)
loads a script across a short read and multiple full views.

The UI worker lends the transferred view to Fetch during the synchronous
`resource` call. Fetch checks for a live request before copying the bytes
directly into its own allocation. The worker drops the view on return,
including when the request has been cancelled. Deploy `worker.js` and
`rechrom.wasm` together.

The Rust entry point uses `NetworkTransport::http` with the injected adapter.
The [Node relay example](../../examples/browser-in-browser/README.md#node-relay)
implements the JS interface without adding a server dependency to this package.

### Optional WebSocket transport

HTTP and WebSocket are independent capabilities of a browser instance.
A Rust embedder can use `NetworkTransport::http(http).with_websocket(ws)`
where the providers are `Arc<dyn HTTPTransport>` and
`Arc<dyn WebSocketTransport>`. Omitting the override preserves the selected
backend's behavior. Native networking runs its own WebSocket handshake and
framing. The Web host provides complete messages. Web pages in both cases
use the same DOM WebSocket implementation.

With the Web SDK, pass `webSocketTransport` to `createBrowser` alongside
the usual HTTP `transport`. The socket adapter may also be used with the
default HTTP loader. Its `connect({ url, origin, protocols }, events)`
method returns a connection synchronously. The request contains the guest
page's serialized origin, the WebSocket URL and the requested subprotocols.

- The connection implements `send(stringOrUint8Array)`, `close(code, reason)`
  and `dispose()`. Code 1005 indicates that the peer should receive no
  status code. Disposal releases any pending connection and listeners.
- Call `events.open(protocol, extensions)` after a successful handshake,
  `events.message(textOrBytes)` once per complete message and
  `events.consumed(byteCount)` when queued output drains. Count UTF-8 bytes
  for text. Report a terminal result with `events.close(clean, code, reason)`
  or `events.error()`. The host bridge ignores events after disposal.
- An adapter controls network access. Restrict destinations, validate the
  initiating origin and keep the embedding browser's credentials isolated.
  A browser's built-in WebSocket chooses its own Origin and cookies. The
  [local example](../../examples/browser-in-browser/README.md#optional-websocket-relay)
  uses a dedicated loopback adapter and anonymous upstream sockets.

## Host boundary

Each instance shares one WebAssembly memory among its own workers. One worker
owns the application event loop. A thread created by the engine runs
`wasi_thread_start` in another worker with that memory. The outer UI thread
does not block on Rust. It schedules the next `requestAnimationFrame` from
each callback until disposal, keeping at most one clock pulse queued for
the UI worker. This keeps the display clock current even when the page is
idle. The engine still issues BeginFrames on demand. A host browser can
throttle or pause callbacks in background tabs.

The browser reactor wraps WASI `__wasi_clock_time_get` at link time.
Its `rechrom.now_ms` and `rechrom.realtime_ms` imports return `f64`
milliseconds. Wasm converts to nanoseconds and stores the result in its
own memory. Each worker adds its cached time origin to `performance.now()`
so deadlines and frame times share a timeline. The independent DevTools
reactor continues to use the Preview 1 import in `wasi.js`.

The executor starts pool threads as tasks arrive, up to each pool's
concurrency limit. It reuses started threads and creates a timer thread
only when a pool receives delayed work. The compositor runs separately.
Each Page keeps its own task queues and stays on its assigned Worker
for its lifetime.

Set `mainThreadPolicy` when calling `createBrowser` to choose how Pages
share Workers. The default `'shared'` runs all Pages on one renderer main
thread. A long synchronous script can delay other Pages on that thread,
including the browser controls. Use `'dedicated'` for one Worker per Page
or a positive integer for a pool that starts Workers on demand and assigns
them by Page owner ID. The experimental `--host-script` backend always uses `'dedicated'`.

For uncaught Worker failures, `onError` receives an Error whose message
includes the cause, Worker ID, phase, linear memory size and Worker count.
When available, the message also includes the Rust thread name and panic
location or allocation failure, plus up to 12 Wasm function indices
(innermost first). Match indices against the same build. Use
`error.stack` for the full trace. Resident memory can differ from the
addressable size shown here. A browser that terminates the
page may never run this callback. Run
`python3 apps/rechrom_web/tests/worker_error.py URL --engine webkit`
against the locally served example to test reporting with a real Wasm trap.
With a QuickJS `--full-web-api` build, run
`python3 apps/rechrom_web/tests/worker_shutdown.py target/web --engine webkit`
to check tab closure and SDK disposal during an infinite Worker loop.

The Web host imports 64 MiB for static data and the reactor stack. Before
spawning workers it asks the WASI allocator to reserve heap space and immediately
returns it for reuse. This reduces concurrent shared memory growth during
startup. Linear memory stays enlarged, but the application does not write
the reserved pages. The default `initialHeapMiB` of 672 covers the observed
roughly 635 MiB startup heap on a long repository page at 2× scale. Set
`initialHeapMiB: 0` in `createBrowser` to grow entirely on demand. The shared
memory limit remains 1 GiB.

### Discardable image memory

The Web host injects one discardable memory pool per browser through
`Options::discardable_memory`. By default it uses the Chromium service
limit (512 MiB when physical memory is unknown). Pass a positive integer
`discardableMemoryMiB` to `createBrowser` to set a smaller or larger limit
within the shared memory size. This limit reserves no heap up front. Active
draws can exceed it. Released pixels make heap space reusable inside WASM.

The pool owns the budget and the lock state. Its `allocate_locked_in`
operation receives a separate `MemoryAllocator` from the resource. This
keeps bytes on the Page's `ImagePixels` branch and uses its selected backend.
Web codecs and image scaling write into the destination before publication.
The pool's byte count describes the same storage already in the heap ledger.

Pass `discardableMemoryMiB: 0` to omit the pool. This matches the default
Rust `Options`. Concurrent users of a decode still share it. Its last task
or draw frees the cached pixels and the next request decodes again.

### Heap statistics

Call `memoryStats()` on the host handle returned by `createBrowser`. Each
browser has its own WebAssembly memory. A snapshot contains one ledger for
that memory. Only leaves carry `bytes`. A branch's `totalBytes` is the sum
of its leaves. To measure live heap blocks, start at the WASI branch.

```js
const sample = await browser.memoryStats();
if (sample.status === 'balanced') {
  const wasi = sample.ledger.children.find(c => c.name === 'WASI');
  const rust = wasi.children.find(c => c.name === 'Rust');
  const browserTree = rust.children.find(c => c.name === 'Browser');
  console.log(wasi.totalBytes, rust.totalBytes);
  console.table(browserTree.children);
}
```

```text
LinearMemory                  current addressable capacity
├── WASI                      usable sizes of observed live libc blocks
│   ├── Rust                  live Rust allocation requests
│   │   ├── Browser           injected owner tree
│   │   │   ├── CodeCache     shared across Pages in the profile
│   │   │   ├── WebIDL        profile's generated DOM bootstrap source
│   │   │   ├── WebIDLRegistry  shared interface and member lookup tables
│   │   │   ├── QuickJSCallFrames  shared bytecode call frame arenas
│   │   │   ├── LayoutHeap    shared GC pages, large objects and metadata
│   │   │   ├── UserAgentStyleSheets  shared default and media sheets
│   │   │   ├── AtomicStrings  shared intern table and string storage
│   │   │   ├── DecodedFonts   shared decoded web font data
│   │   │   ├── WindowRaster   window compositor raster buffers
│   │   │   ├── Canvas        software output
│   │   │   ├── Fetch         headers and response body buffers
│   │   │   └── Page …        one branch per active Page owner
│   │   │       ├── Self      direct Page allocations
│   │   │       ├── EventLoop    scheduling queues and indexes
│   │   │       ├── DOM
│   │   │       │   ├── Self          node arena, child lists and text index
│   │   │       │   ├── Attributes    attribute arrays and shared UTF-16 values
│   │   │       │   ├── SelectorCache selector filters and atom indexes
│   │   │       │   ├── MatchedProperties  matched style cache entries and weak keys
│   │   │       │   │   └── PresentationAttributes  hint keys and declaration storage
│   │   │       │   ├── StyleUpdates  layout, editing and paint work lists
│   │   │       │   ├── ResolvedStyle element and pseudo-element snapshots
│   │   │       │   ├── CharacterData shared text buffers
│   │   │       │   ├── HTMLParser    token and attribute storage
│   │   │       │   ├── Bindings      DOM wrapper tables, live collection indexes and trace queues
│   │   │       │   └── StyleSheets   ParsedRules, BlinkString and CSSOM
│   │   │       ├── Resources ResourceRequests, ResponseBody, ModuleSource, EncodedImages and ImagePixels
│   │   │       ├── Layout
│   │   │       │   ├── ObjectTree      managed records and attachment indexes
│   │   │       │   └── FragmentPaint   fragment sidecars, state and payloads
│   │   │       ├── Paint     shared display item buffers
│   │   │       │   └── PrePaint   client directory, walk buffers and property maps
│   │   │       ├── CompositorPaint   converted CPU operations and shared records
│   │   │       ├── QuickJS   VM allocations, HostFunctions, ModuleLoader
│   │   │       │   ├── HostGraph       wrapper indexes, release callbacks and traced references
│   │   │       │   └── SourceMetadata  diagnostic source and positions
│   │   │       ├── Worker    one branch per dedicated script worker
│   │   │       │   ├── QuickJSCallFrames
│   │   │       │   └── QuickJS
│   │   │       ├── ScriptCompiler  compilation and its SourceMetadata
│   │   │       └── …         raster and event timing
│   │   └── UnattributedRust  Rust requests outside the injected tree
│   └── OtherWASI             remaining usable bytes, including thread stacks and rounding
└── OutsideWASI               capacity outside those measured blocks
```

- A node with children and direct allocations has a `Self` leaf. Allocator
  IDs distinguish identically named nodes within a browser. Pages can also
  host browser controls. Shared buffers stay with their allocating owner.
- `Attributes` counts each exact UTF-16 value once, including when clones and
  pending change records share it. Separate UTF-8 projections and copies
  passed to Web IDL can still appear under `UnattributedRust`.
- `ParsedRules` includes CSS value objects, rule declaration handles and
  list storage allocated by the sheet parser. Style matching and editable
  copies preserve the declaration owner. A weak cache key can keep a
  handle allocation alive after the declaration payload is freed. Pooled keywords and small numbers stay outside the sheet totals.
- `AtomicStrings` is shared by all workers of one WASM memory. Its table
  can retain capacity after individual strings are dropped. DOM tag and
  attribute names borrow the UTF-16 units of these atoms. `DecodedFonts`
  follows the lifetime of the decoded data, including cached faces.
- A profile retains its generated WebIDL source. The Web host binds the
  shared WebIDL lookup tables before any realm accesses them. The renderer initializes
  its QuickJS call frame arena on first bytecode execution. Pages sharing
  that renderer reuse the same storage. A dedicated script worker owns its
  own `Worker / QuickJSCallFrames` branch under the creating Page. Closing
  the Page signals its workers to interrupt QuickJS execution. Their live
  allocations remain visible while the threads unwind. This is Rust heap backing for VM
  calls. The WASM execution stack and WASI worker stacks are separate.
- Both stylesheet branches account for the same kinds of storage. The
  renderer shares its user-agent sheets across Pages on its document
  sequence. Each Document owns the sheets it parses for the site.
  `EncodedImages` covers retained encoded data shared by image resources,
  decoding and painting. `ImagePixels` covers retained decoded buffers, including animation frames,
  converted software frames and the scaled image cache.
  Count the original allocation once even when a canvas or raster lease
  holds it. The host decoder's temporary JS storage lies outside this ledger.
- The Web host injects one enclosing Rust counter into each browser root.
  The browser computes the difference before serialization. The
  `UnattributedRust` leaf carries `source: 'host'` and appears once, outside
  the named Browser modules. For compatibility, `heap.otherBytes` exposes
  the same number. Older modules only expose totals, so the SDK computes
  their difference locally without that marker.
- WASI uses `malloc_usable_size` at malloc, calloc, realloc, aligned_alloc,
  posix_memalign and free. `OtherWASI` includes direct C allocations, WASI
  worker stacks and Rust allocator padding. `OutsideWASI` can include
  static data, the initial stack, unused space, allocator bookkeeping and
  allocations that bypass the observed symbols. It is not a free-space
  measurement. Neither linear capacity nor `limitBytes` measures resident RAM.
- `diagnostics.spawnedWorkers` excludes the UI reactor and JS image decoder.
  `diagnostics.skiaNetUsableBytes` is the signed net flow through Skia's CPU
  C entry points. Skia can release foreign buffers, so this counter stays
  outside the ledger. Rust collections used by Skia count under Rust.
- `balanced` means that the arithmetic checks passed. Workers keep running
  during a read. If the counters disagree, the SDK retries once and then
  returns `status: 'inconsistent'` with `ledger: null`. A module missing the
  required counters returns `status: 'unavailable'` with `ledger: null`.
  Concurrent callers share one request. Disposal rejects pending and
  subsequent calls with `AbortError`.

#### Compatibility

Direct access to `heap`, `instance`, `wasiHeap`, `linearBytes` and `platform`
remains available. These overlapping views are non-enumerable. JSON,
object spread and structured cloning now carry the ledger, status, limit
and diagnostics. Read legacy fields explicitly before exporting them.
A module with no statistics export reports `heap: null`.

`heap` contains the global Rust total. Its children mirror the top-level
children of `instance`, the injected tree. There, `liveBytes` includes
descendants and `directBytes` covers only the owner's own requests.
`heap.peakBytes` records the global high-water mark after startup.
A parent allocator's peak may miss short overlaps between samples.
Peaks from different owners cannot be added.

### Canvas output

Skia's native N32 format, software tiles, render passes and Canvas ImageData
use RGBA8888 on Web. The host copies full-width changes in one typed array
operation and copies narrower changes row by row, without channel conversion.
SkOpts selects an eight-pixel SIMD128 low-precision pipeline for supported
RGBA8888 programs, including nearest image sampling and source-over blending.
If any stage is missing, Skia compiles the entire program with the scalar
high-precision table. The separate row blitter keeps the existing Web
integer rounding for both its SIMD blocks and scalar tail. Solid fills
use SIMD stores or `memory.fill` for long runs of a single byte.
For an axis-aligned linear gradient with no destination input, the compiled
pipeline can repeat an identical span after a complete dither period.

The worker sends the frame's shared-memory offset, dimensions, swap ID and
clipped damage rectangles. The UI reads the leased pixels directly into one
reusable RGBA ImageData and calls putImageData with the dirty rectangles.
It returns the swap ID even if a resize made the frame obsolete. Until that
acknowledgement, Rust keeps the frame alive and read-only. Only successfully
consumed frames can seed incremental rendering. A new or invalidated surface
requests full damage. Canvas does not expose a physical presentation timestamp.
The host forwards the actual animation frame timestamps and estimates the
refresh interval from the median of up to five recent short intervals.

The shared network service admits requests by priority and applies request
policy on each hop. The default Web adapter sends one prepared request through Fetch.
It exposes the response headers first, reads the decoded body only when
requested, and aborts the transfer when the loader drops it. Fetch does not
expose redirect targets in manual mode. This adapter rejects redirects so
no hop can silently bypass the shared policy.

This experimental host is intended for trusted examples on a dedicated
origin. Its default provider accepts same-origin GET requests without
credentials or redirects. The Web package includes no proxy server. Raw
sockets, host files, system clipboard access, persistent profiles and native dialogs are
unavailable. The Web host needs a
browser with WASM threads, SIMD128, tail calls, module workers and Fetch byte streams
with BYOB readers.
