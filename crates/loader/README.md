# Loader

The Loader stage turns a navigation request into a committed, parsed and
fully loaded document. It owns navigation commit, parser feeding, resource
identity and fetching, fetch policy and script loading. It never touches
Layout, Paint, tiles, Renderer or native windows.

See [engine refactoring](../../docs/logs/architecture/engine-refactoring.md)
for the ownership and replacement checks used here.

## Assembly tree

The rows follow constructor ownership. Module means an identifiable source
owner, package means the caller can depend on the contract independently
of the default, and injection means a selected instance reaches execution.
✅ verified · 🟡 partial · ❌ coupled. See [evidence](#assembly-checks).

| Selected instance | Module | Package | Injection |
|---|:---:|:---:|:---:|
| `IPageLoaderEngine` | ✅ | ✅ | ✅ |
| `├─ IFrameAttachmentEngine` | ✅ | ✅ | ✅ |
| `│  └─ IFrameLoaderEngine` | ✅ | ✅ | ✅ |
| `│     └─ ILoaderEngine` | ✅ | ✅ | ✅ |
| `│        ├─ IDocumentLoaderEngine` | ✅ | ✅ | ✅ |
| `│        │  └─ IDocumentParserEngine` | ✅ | ✅ | ✅ |
| `│        │     ├─ IHTMLParserEngine` | ✅ | ✅ | ✅ |
| `│        │     └─ IXMLParserEngine` | ✅ | ✅ | ✅ |
| `│        └─ LoaderDocumentPipeline` | ✅ | ✅ | ✅ |
| `├─ IResourceFetchEngine` | ✅ | ✅ | ✅ |
| `├─ IDecodeEngine` | ✅ | ✅ | ✅ |
| `│  ├─ IBitmapDecodeEngine` | ✅ | ✅ | ✅ |
| `│  │  └─ ImageDecoder` | ✅ | ✅ | ✅ |
| `│  ├─ IDocumentImageEngine` | ✅ | ✅ | ✅ |
| `│  │  └─ DocumentImageDecoder` | ✅ | ✅ | ✅ |
| `│  └─ IWebFontEngine` | ✅ | ✅ | ✅ |
| `├─ URLLoader` | ✅ | ✅ | ✅ |
| `│  └─ file: URLLoader` | ✅ | ✅ | ✅ |
| `└─ XMLHttpRequestTransport` | ✅ | ✅ | ✅ |
| `WebSocketTransport` | ✅ | ✅ | ✅ |
| `IMarkupParserEngine` | ✅ | ✅ | ✅ |
| `├─ IHTMLFragmentParserEngine` | ✅ | ✅ | ✅ |
| `└─ IDOMParserEngine` | ✅ | ✅ | ✅ |
| `   ├─ IHTMLDocumentParserEngine` | ✅ | ✅ | ✅ |
| `   └─ IXMLParserEngine` | ✅ | ✅ | ✅ |

The markup subtree belongs to the [resident document](../browser/README.md#document-services).
The document mutation service supplies it independently of the frame
loader. The HTML fragment parser borrows the chosen context. DOMParser
creates a detached document in the same arena. `IMarkupParserEngine::Parse`
returns one `dom::Node`. DOM validates its identity before insertion or
publishing a detached document. The [Page tests](../browser/browser/src/page/layout_output_tests/document_assembly.rs)
exercise both instances across navigation. The detached parser accepts
an inert HTML implementation and an optional XML engine. Both use a
typed target in the calling arena. Navigation passes the frame root to
`IXMLParserEngine::CreateParser(document, target)`. A detached parser
has its own lifecycle and leaves the navigation parser installed.

The Page selects its URL loader. Script clients share a separate
`XMLHttpRequestTransport`. Its HTTP adapter binds the network context’s
[message service](#selecting-the-websocket-service) alongside HTTP.
A WebSocket does not go through the Page’s URL loader.

The [Page](../browser/browser/src/page/page_rendering.rs) accepts one boxed
`IPageLoaderEngine`, exported by the browser as `PageLoader`.
[BrowserLoader](page/src/browser.rs) retains the four constructor arguments.
Use `with_xhr` to supply the Window transport independently of the URL loader.
`Default` passes the ordinary engines to the same constructor and leaves
transport selection to the browser context. Pass `Some(transport)` to
replace the transport. The frame branch materializes when a LocalFrame has
its DOM and client. Its parser selection survives across frames. Each
commit creates its own parser state.

```rust
use html_parser::document_parser::{DocumentParserEngine, HTMLParserEngine, XMLParserEngine};
use loader::{BrowserLoader, FrameAttachmentEngine};
use loader::fetch::{ResourceFetcher, decode::{DecodeEngine, DecodeServices}};
use std::rc::Rc;

let loading = BrowserLoader::new(
    Box::new(FrameAttachmentEngine::new(Rc::new(DocumentParserEngine::new(
        Box::new(HTMLParserEngine),
        Box::new(XMLParserEngine),
    )))),
    Box::new(ResourceFetcher::default()),
    Box::new(DecodeEngine::new(DecodeServices::default())),
    None,
);
```

To supply a different loading loop, implement `IFrameAttachmentEngine`
and return a new frame from each attachment.

```rust
let document = loader::document_loader_with_parser(fetcher, parser.clone());
let loading = Box::new(loader::LoaderEngine::new(document, None));
let frame = loader::FrameLoader::new(loading, initial_dom, client);
```

## Package composition

The [assembly tree](#assembly-tree) follows installed instances. The table
below follows the Cargo dependencies that let a parent assemble them.
Each row describes what the package provides to its caller. The links
lead to the manifest and the code that uses the selected dependency.

| Package | What its caller gets | Selected direct dependencies | Where they are used |
|---|---|---|---|
| [`page`](page/Cargo.toml) | A page ready to attach frames and fetch resources | `frame`, `fetcher`, `decoder`, `xhr_contracts` | [BrowserLoader](page/src/browser.rs) and [page defaults](page/src/lib.rs) |
| [`frame`](frame/Cargo.toml) | One loader per attached frame | `load_loop`, `document_loader`, `document_parser` | [FrameAttachmentEngine::attach](frame/src/attachment.rs) |
| [`load_loop`](loading/load_loop/Cargo.toml) | Ordered document commits, script turns and resource updates | `document_state` provides `IDocumentLoaderEngine` | [LoaderEngine::new](loading/load_loop/src/engine.rs) |
| [`document_loader`](loading/document/document_loader/Cargo.toml) | A document built from a response stream | `parser_contracts` provides `IDocumentParserEngine` | [document_loader_with_parser](loading/document/document_loader/src/assembly.rs) |
| [`document_parser`](loading/document/parser/document_parser/Cargo.toml) | A parser selected by MIME type | `html`, `xml_parser` | [DocumentParserEngine::new](loading/document/parser/document_parser/src/lib.rs) |
| [`html_parser`](loading/document/parser/html_parser/Cargo.toml) | Context selection and checked fragment or document results | `html`, `dom_parser`, `parser_contracts`, `document_parser` | [MarkupParserEngine::new](loading/document/parser/html_parser/src/markup.rs) |
| [`dom_parser`](loading/document/parser/dom_parser/Cargo.toml) | Inert document construction and MIME selection | `html`, `xml_parser`, `parser_contracts` | [DOMParserEngine::new](loading/document/parser/dom_parser/src/lib.rs) |
| [`html`](loading/document/parser/html/Cargo.toml) | A DOM built incrementally from HTML | `tokenizer`, `html_scanner` | [HTMLDocumentParserState](loading/document/parser/html/src/document.rs) |
| [`tokenizer`](loading/document/parser/tokenizer/Cargo.toml) | The next token from a segmented input | `html_input`, `html_tokens` | [HTMLTokenizer](loading/document/parser/tokenizer/src/tokenizer.rs) |
| [`html_scanner`](loading/document/parser/html_scanner/Cargo.toml) | Speculative resource candidates from the parser's decoded segments | `parser_contracts`, `tokenizer` | [HTMLPreloadScanner](loading/document/parser/html_scanner/src/preload.rs) |
| [`loader`](loader/Cargo.toml) | Browser-facing document requests and font clients | `document_fetch` | [Fetch exports](loader/src/fetch.rs) and [reference resolution](loader/src/document_loader.rs) |
| [`document_fetch`](fetch/document_fetch/Cargo.toml) | Frame security settings and document-owned font loads | `url_loader`, `resources`, `decode_contracts` | [Fetch settings](fetch/document_fetch/src/context.rs) and [FontResource](fetch/document_fetch/src/font.rs) |
| [`resources`](fetch/resources/Cargo.toml) | A document fetch context with its own transfers and timing target | `resource_load` | [ResourceFetchContext](fetch/resources/src/context.rs) |
| [`decoder`](decode/decoder/Cargo.toml) | One Page decoder with independently selected image engines | `bitmap`, `document_images`, `decode_contracts` | [Default choices](decode/decoder/src/assembly.rs) and [request routing](decode/decoder/src/engine.rs) |
| [`bitmap`](decode/bitmap/Cargo.toml) | Deferred sources, frame jobs and explicit pixels | `decode_contracts`, `image_codec` | [BitmapDecodeEngine](decode/bitmap/src/lib.rs) |
| [`document_images`](decode/document_images/Cargo.toml) | Live image frames and scoped animation updates | `decode_contracts`, `image_resource` | [DocumentImageEngine](decode/document_images/src/lib.rs) and [snapshots](decode/document_images/src/snapshot.rs) |
| [`image_decoders`](image_decoders/Cargo.toml) | A selected bitmap provider | `image_codec`, optional `avif_decoder` | [Format dispatch](image_decoders/src/skia.rs) |
| [`transport`](network/transport/Cargo.toml) | Scheme dispatch and the network exports used by the Loader facade | `http_client`, `file_url`, `data_url`, `xhr` | [DefaultURLLoader](network/transport/src/dispatcher.rs) and [exports](network/transport/src/lib.rs) |
| [`xhr`](network/xhr/Cargo.toml) | HTTP events and filtered responses for script callers | `xhr_contracts`, `http_client`, `data_url`, `cors` | [HTTP adapter](network/xhr/src/http.rs) and [local response](network/xhr/src/data.rs) |
| [`http_client`](network/http_client/Cargo.toml) | Buffered and streaming requests on the selected backend | `http_exchange`, `cors`, `cookies`, `websocket`, plus `native_websocket` on native targets | [Host](network/http_client/src/host.rs), [pool](network/http_client/src/request.rs) and [socket binding](network/http_client/src/websocket.rs) |
| [`http_exchange`](network/http_exchange/Cargo.toml) | Policy-checked response head and original body transfer | `url_loader`, `cookies`, `cors`, `network_transport` | [Redirect loop](network/http_exchange/src/policy.rs) |
| [`cors`](network/cors/Cargo.toml) | Access checks and preflight reuse scoped to a network context | `url_loader` | [PreflightCache::Prepare](network/cors/src/preflight.rs) |
| [`native_websocket`](network/native_websocket/Cargo.toml) | A message service using the embedding’s pool provider and cookie store | `websocket`, `cookies`, `network_transport` | [NativeWebSockets::new](network/native_websocket/src/lib.rs) |

The frame selects the document loader. The loop calls it through its
interface. To verify this distinction, compare the direct dependencies
of the two packages.

```sh
cargo tree --locked -p frame --edges normal --depth 1
cargo tree --locked -p load_loop --edges normal --depth 1
```

## Engine modules

The paths start at crate roots. The public facades re-export the selected
types. `loader_three_doors` checks the directories and dependency edges.
`loader_assembly_matches_modules` checks the tree,
traits, implementations and constructors against Rust source. The [execution
checks](#assembly-checks) cover which installed instances receive calls.

| Interface | Trait module | Implementation module | Constructor or unit struct |
|---|---|---|---|
| `IPageLoaderEngine` | `page_contracts` | `page::browser` | `page::browser::BrowserLoader::new` |
| `IFrameAttachmentEngine` | `frame_contracts` | `frame::attachment` | `frame::attachment::FrameAttachmentEngine::new` |
| `IFrameLoaderEngine` | `frame_contracts` | `frame::loader` | `frame::loader::FrameLoader::new` |
| `ILoaderEngine` | `loader_contracts::assembly` | `load_loop::engine` | `load_loop::engine::LoaderEngine::new` |
| `IDocumentLoaderEngine` | `document_state::assembly` | `document_loader::assembly` | `document_loader::loader::DocumentLoader::WithParserEngine` |
| `IDocumentParserEngine` | `parser_contracts` | `document_parser` | `document_parser::DocumentParserEngine::new` |
| `IHTMLParserEngine` | `parser_contracts` | `html` | `html::HTMLParserEngine` |
| `IMarkupParserEngine` | `parser_contracts::markup` | `html_parser::markup` | `html_parser::markup::MarkupParserEngine::new` |
| `IHTMLFragmentParserEngine` | `parser_contracts::markup` | `html::fragment` | `html::fragment::HTMLFragmentParserEngine` |
| `IDOMParserEngine` | `parser_contracts::markup` | `dom_parser` | `dom_parser::DOMParserEngine::new` |
| `IHTMLDocumentParserEngine` | `parser_contracts::markup` | `html::document` | `html::document::HTMLDocumentParserEngine` |
| `IXMLParserEngine` | `parser_contracts` | `xml_parser` | `xml_parser::XMLParserEngine` |
| `LoaderDocumentPipeline` | `loader_contracts` | `script_runner::document_pipeline` | `script_runner::document_pipeline::ParserServices::CreateDocumentPipeline` |
| `IResourceFetchEngine` | `resources::assembly` | `fetcher::engine` | `fetcher::engine::ResourceFetcher::WithDecodeEngine` |
| `URLLoader` | `url_loader::loader` | `transport::dispatcher` | `transport::dispatcher::DefaultURLLoader::new` |
| `XMLHttpRequestTransport` | `xhr_contracts` | `xhr::http` | `xhr::http::HTTPXMLHttpRequestTransport::new` |
| `WebSocketTransport` | `websocket` | `native_websocket::connection` | `native_websocket::NativeWebSockets::new` |
| `IDecodeEngine` | `decode_contracts::engine` | `decoder::engine` | `decoder::engine::DecodeEngine::new` |
| `IBitmapDecodeEngine` | `decode_contracts::bitmap` | `bitmap` | `bitmap::BitmapDecodeEngine::new` |
| `IDocumentImageEngine` | `decode_contracts::documents` | `document_images` | `document_images::DocumentImageEngine::new` |
| `ImageDecoder` | `image_codec` | `image_decoders::skia` | `image_decoders::skia::SkiaImageDecoder` |
| `DocumentImageDecoder` | `image_resource` | `document_image::svg_image` | `document_image::svg_image::SVGImageDecoder::new` |
| `IWebFontEngine` | `web_font_base` | `web_font` | `web_font::WebFontEngine` |

## Packages

A page load follows network → fetch → DocumentLoader → parser → DOM.

The package directory matches the Cargo name. Start with `src/lib.rs` for
the public API, then follow the operation into a sibling file. For example,
[`frame`](frame/src/lib.rs) exports [FrameAttachmentEngine](frame/src/attachment.rs),
[FrameLoader](frame/src/loader.rs) and [navigation helpers](frame/src/navigation.rs).
[`frame_contracts`](frame_contracts/src/lib.rs) lets a caller supply a different
implementation without linking those defaults. The same separation applies
to [`page`](page/src/lib.rs) and [`page_contracts`](page_contracts/src/lib.rs).

| Package | Chromium | Holds |
|---|---|---|
| `loader` (facade) | core/loader | Page and frame exports, standalone defaults, client calls, topics `loader::fetch`, `loader::network` and `loader::document_loader` |
| [`page_contracts`](page_contracts/src/lib.rs) | Page and LocalFrame | IPageLoaderEngine, PageLoadServices and PageLoading |
| [`page`](page/src/browser.rs) | Page | BrowserLoader binds the initial fetcher, decoder and frame assembly |
| [`frame_contracts`](frame_contracts/src/lib.rs) | FrameLoader and LocalFrameClient | IFrameAttachmentEngine, IFrameLoaderEngine, frame queries, client callbacks and provisional owners |
| [`frame`](frame/src/loader.rs) | FrameLoader | FrameAttachmentEngine, FrameLoader and navigation requests |
| [`loading/loader_contracts`](loading/loader_contracts/src/assembly.rs) | core/loader | ILoaderEngine, FrameLoaderQueries, host commands and navigation inputs |
| [`loading/load_loop`](loading/load_loop/src/lib.rs) | core/loader | LoaderEngine orders navigation, commit, script turns, resource updates and completion |
| [`loading/document/document_state`](loading/document/document_state/src/lib.rs) | DocumentLoader and HistoryItem | IDocumentLoaderEngine, DocumentParserDriver, retained navigation, history, load timing, initial scroll and static commit policy |
| [`loading/document/document_loader`](loading/document/document_loader/src/loader.rs) | DocumentLoader and StaticDataNavigationBodyLoader | Main response, document policy, body stream, parser selection and feeding |
| [`loading/document/parser/parser_contracts`](loading/document/parser/parser_contracts/src/lib.rs) | ScriptableDocumentParser | Parser selection, host notifications, script execution scope and scanner results |
| [`loading/document/parser/html_parser`](loading/document/parser/html_parser/src/lib.rs) | Document | Fragment and standalone DOM entry points |
| [`loading/document/parser/dom_parser`](loading/document/parser/dom_parser/src/lib.rs) | DOMParser | Detached HTML, XML and SVG documents |
| [`loading/document/parser/document_parser`](loading/document/parser/document_parser/src/lib.rs) | Document::CreateParser | Dispatch to the selected HTML or XML parser |
| [`loading/document/parser/tokenizer`](loading/document/parser/tokenizer/src/lib.rs) | core/html/parser | Tokenizer state machine |
| [`loading/document/parser/html_input`](loading/document/parser/html_input/src/lib.rs) | SegmentedString, HTMLEntityParser | Source lines, input preprocessing and entity lookup |
| [`loading/document/parser/html_tokens`](loading/document/parser/html_tokens/src/lib.rs) | HTMLToken | Token and attribute storage, literal buffers and tags |
| [`loading/document/parser/html_scanner`](loading/document/parser/html_scanner/src/lib.rs) | HTMLMetaCharsetParser, HTMLPreloadScanner | Charset detection, diagnostic and preload scans |
| [`loading/document/parser/html`](loading/document/parser/html/src/lib.rs) | core/html/parser | HTMLDocumentParser, tree construction and responsive image selection |
| [`loading/document/parser/xml_parser`](loading/document/parser/xml_parser/src/lib.rs) | core/xml | XMLDocumentParser and SVG documents |
| [`fetch/resources`](fetch/resources/src/assembly.rs) | platform/loader/fetch | IResourceFetchEngine, document context, raw policy and text tracks |
| [`fetch/resource_load`](fetch/resource_load/src/lib.rs) | ResourceLoader | Shared handles, cancellation, membership, raw clients and timing |
| [`fetch/document_fetch`](fetch/document_fetch/src/lib.rs) | FrameFetchContext, FontResource | Document settings, URL and import map resolution, font observers |
| [`fetch/fetcher`](fetch/fetcher/src/engine.rs) | ResourceFetcher | Cache reuse, raw quota, cancellation and polling |
| [`decode/decode_contracts`](decode/decode_contracts/src/lib.rs) | platform/loader/fetch, platform/graphics | IDecodeEngine, DeferredImageDecoder, decode jobs, cancellation and completion wake |
| [`decode/decoder`](decode/decoder/src/lib.rs) | platform/graphics, video, fonts | Page routing and host service binding |
| [`decode/bitmap`](decode/bitmap/src/lib.rs) | BitmapImage | Header admission, frame production and regeneration policy |
| [`decode/document_images`](decode/document_images/src/lib.rs) | SVGImage and SVGImageChromeClient | Live document images, animation clocks and snapshots |
| [`network/url_loader`](network/url_loader/src/loader.rs) | services/network/public | URLLoader, request and response values, operation and stream contracts, fetch policy |
| [`network/transport`](network/transport/src/dispatcher.rs) | services/network, net | DefaultURLLoader for HTTP, file, data and memory |
| [`network/data_url`](network/data_url/src/lib.rs) | net/base/data_url | Bounded data URL decoding for static, URL loader and script clients |
| [`network/http_client`](network/http_client/src/lib.rs) | URLLoader, URLRequest | Host and pooled operations, individual retries and WebSocket service selection |
| [`network/http_exchange`](network/http_exchange/src/lib.rs) | URLRequestHttpJob | Shared admission, headers, cookies, preflights, redirects and tracing |
| [`network/file_url`](network/file_url/src/lib.rs) | FileURLLoader | Bounded buffered and streaming file reads |
| [`network/cors`](network/cors/src/lib.rs) | services/network/cors | Header rules, response access checks and preflight permissions |
| [`network/xhr_contracts`](network/xhr_contracts/src/lib.rs) | ThreadableLoaderClient | Script transport, stream and response contracts shared by Windows |
| [`network/xhr`](network/xhr/src/lib.rs) | FetchManager and XMLHttpRequest | HTTP and data URL adapters, observations and script-visible response filtering |
| [`network/websocket`](network/websocket/src/lib.rs) | WebSocketChannel | Open and drive one connection through the selected WebSocketTransport |
| [`network/native_websocket`](network/native_websocket/src/lib.rs) | services/network/WebSocket | Handshake, message framing and close on the network executor |
| [`network/cookies`](network/cookies/src/lib.rs) | net/cookies | Cookie validation, storage and access |
| [`network/filename`](network/filename/src/lib.rs) | net/base | Content-Disposition and suggested filenames |
| [`decode/image_codec`](decode/image_codec/src/lib.rs) | platform/image-decoders | ImageDecoder, metadata, pixel buffers and video frame validation |
| [`image_decoders`](image_decoders/src/lib.rs) | platform/image-decoders | Image providers, format selection and bitmap codecs |
| [`decode/avif_decoder`](decode/avif_decoder/src/lib.rs) | AVIFImageDecoder | Optional signature detection, still-image admission and RGB conversion |

Outside `crates/loader`, code names `loader`, `html_parser` (fragment and
SVG-document parsing) and `image_decoders`. The `loader_three_doors` check
in `tools/crate_ladder` covers nested packages and internal edges. The script
side of the parser is `script_runner` (core/script, in `crates/script/`);
the `<link>`/`<img>`/preload resource clients are `document_resources`
(in `crates/browser/`). The [font contract](../text/web_font_base/src/lib.rs) validates output
from every codec. Only the standalone decoder constructors select the
[default WOFF implementation](../text/web_font/src/lib.rs) inside Loader.
The value roots `image_resource` and
`navigation_history` live in `crates/base/`.

## Ownership

```text
PageRendering.loader: Box<dyn IPageLoaderEngine> = BrowserLoader
  transport() and bitmap_types() → choices for the browser network context
  take_xhr() → optional service moved into the scripted Page before start
  start(PageLoadServices) consumes the loader before the first frame
  ├─ BindServices → Rc<dyn IDecodeEngine> shared by the Page
  │  ├─ Box<dyn IBitmapDecodeEngine> → Page codec and raster factory
  │  └─ Box<dyn IDocumentImageEngine> → owner-thread images and timelines
  ├─ BindContext → Rc<dyn IResourceFetchEngine> for the initial document
  └─ Box<dyn IFrameAttachmentEngine> retained by PageState
     attach() per LocalFrame → Rc<dyn IFrameLoaderEngine> = FrameLoader
        ├── LocalFrameClient → supplies parser services at commit
        ├── provisional navigation, parent load delay, published owner handles
        └── Box<dyn ILoaderEngine> = LoaderEngine
              ├── Box<dyn IDocumentLoaderEngine> = DocumentLoader
              │     ├── response stream, navigation and scroll state
              │     ├── Rc<dyn IDocumentParserEngine> → one ScriptableDocumentParser
              │     │     ├── Box<dyn IHTMLParserEngine>
              │     │     └── optional Box<dyn IXMLParserEngine>
              │     └── lends DocumentParserDriver to the pipeline
              ├── Rc<dyn IResourceFetchEngine> shared with the document loader
              │     ├── requests, cache and loader membership
              │     └── ResourceFetchContext → URL, policy, timing and decoding
              ├── LoaderDocumentPipeline + ScriptHost → HTML, resources or scripts
              └── Rc<RefCell<DOM>> shared with the installed DocumentEngine
```

[FrameLoader::new](frame/src/loader.rs) takes a fresh
[loading engine](loading/loader_contracts/src/assembly.rs), the initial DOM and
the frame client. `FrameLoader::Init` uses this constructor with
`default_loader_engine(fetcher)`. The frame binds the initial DOM once.
Before publishing a child frame's loader, the browser sends its required
document policy through `InitializeLocalFrameDocument`. The selected
instance parses the initial empty document synchronously with no network
or script. Its own navigation state records the suppressed finish event
(Blink `frame_loader.cc:251–306`). The main frame starts with the
browser's initial about:blank DOM.

For a custom [document engine](loading/document/document_state/src/assembly.rs),
pass the instance to `loader_engine_with_document`. The default uses
`default_document_loader_engine(fetcher)`. The first fetch context comes
from the selected document engine, so the parent and the stream see the
same requests. Both engines survive navigation.

[Frame assembly](frame/src/attachment.rs) pairs the workflow
with the [default document loader](frame/src/attachment.rs).
An embedder can supply a document engine through the same
`loader_engine_with_document` constructor. The [navigation owner](loading/document/document_state/src/navigation.rs)
runs history transitions and supplies the live timing and scroll records
to both packages. Neither sibling can import the other. Run
`cargo tree --locked -p load_loop -e normal,dev` to check that the
default document implementation stays outside the workflow's dependencies.
Standalone parsing starts with `DocumentLoader::WithParserEngine`.
Use `loader::fetch::resource_fetch_engine_with_transport` to assemble its
initial resources from a URL loader.

`PrepareForDocumentNavigation` saves the current history item, retires
the old parser and script pipeline, and supplies a fresh fetch context to
`ReplaceForNavigation`. The default replaces all per-document state. The
parent binds policy, history and wake callbacks to the new load. A static
commit uses `ReplaceForStaticCommit` with the source navigation and body
(Blink `frame_loader.cc:1508–1544`). The frame refreshes its navigation, scroll and
lifecycle handles after Apply. A parser-blocking script can read those
handles while the engine is exclusively borrowed. Query lends a
`FrameLoaderQueries` view only while the engine is available.

The navigation owns one timing record and one initial scroll state.
During `InstallNewDocument` an embedding with a previous unload interval
calls `commit.owners.navigation.ApplyPreviousDocumentUnloadTiming` before
publishing the new Window (Blink `frame_loader.cc:1531–1544`). The browser
currently supplies no unload interval. Both fields stay unset in that case.

### Committing the result of a JavaScript URL

[LocalFrame](../browser/browser/src/page/javascript_url.rs) evaluates a
queued URL in the source Window and checks CSP. After the microtask
checkpoint it discards non-string results and results from retired
Documents. A navigation or form submission that began during execution
takes priority (Blink `script_controller.cc:270–301`).

`IFrameLoaderEngine::CommitJavaScriptURL` sends the source node, UTF-16
result and Window credentialless state through `LoaderMutation`. The
[document builder](loading/load_loop/src/document.rs) verifies the source
and prepares the new arena with its inherited origin, policies, token and
fallback base URL. The [loading engine](loading/load_loop/src/engine.rs)
then replaces the document loader and fetch context. The selected document loader consumes the static UTF-8
response without a transport operation. The old tree's authored base
element belongs to that tree alone (`document_loader.cc:739–844,3192`).

The frame handles the usual `CommitNavigation` effect. Its
`LoaderCommitReason` distinguishes a navigation, a supplied body and a
JavaScript URL. The client installs the new Window and initializes its
history with `ReplaceCurrentItem`. The browser's normal navigation
notification is skipped (`document_loader.cc:3401–3417`). The reply must
name the very same DOM and current Window. The pipeline synchronously
parses the body in this task and can wait for an external blocking script.
The [frame client](../browser/browser/src/page/local_frame_client.rs)
still announces the installed frame to the inspector. Replacing the main
document retires the old DOM node table. Replacing a child retains the
parent's nodes and replaces the child's execution context.

### Loading a local frame response

`FrameLoader` reads the owner's srcdoc attribute once, then releases the
parent DOM borrow before submitting `OpenAbout`. The selected document
loader admits the original navigation request and installs an empty or
UTF-8 HTML response (`document_loader.cc:2080–2102`,
`render_frame_impl.cc:3004–3008`). Its static data stream shares the
ordinary parser budget, stylesheet polling, image delivery and completion
path. The initial empty document still has its own synchronous setup.

`LoaderEngine::ShouldComplete` combines the host's resource report with
the live parser, task budget, dynamic scripts, load delays and pending
JavaScript URLs (`document.cc:4392–4398`). The frame cannot force a finish.
For example, a nested frame with a pending response keeps its srcdoc
parent and the outer document at `interactive` until the response arrives.

### Selecting the navigation parser

Pass the selected `Rc<dyn IDocumentParserEngine>` and resource engine to
`document_loader_with_parser`. Both ordinary and static replacement carry
the same parser engine into a fresh document loader. Standalone users can
use `DocumentLoader::WithParserEngine`. The default uses
[`DocumentParserEngine`](loading/document/parser/document_parser/src/lib.rs).

[Script turns](loading/document/parser/parser_contracts/src/script.rs) borrow a resident
parser and its original document directly. The parser validates the arena
and commits its encoding before the task. Its execution scope is released
on return or unwind. Only pumping needs the HTML host. A deferred task may
borrow the same document after EOF. Diagnostic read-ahead asks the
installed parser for a scanner and keeps the stream queue in DocumentLoader.

The parser assembly selects the document type before feeding any input
(Blink `document.cc:3653–3685`). SVG requires the selected XML capability.
The default uses `DocumentParserEngine::new` when XML is enabled and
`DocumentParserEngine::HTMLOnly` otherwise. Both take owned instances.
The selected instance survives document replacement and can reject a
creation. An unavailable XML parser fails before installation. The
same XML contract accepts a detached target in the caller's arena.
HTML receives its synchronization policy when the parser is created. Static
replacement forces synchronous parsing (`document_loader.cc:3519–3523`).
The resulting `ScriptableDocumentParser` owns encoding, buffered input and
resumption. The loader bounds input and task time, delivers speculative
requests and suspends scanning at policy boundaries. Only the HTML parser
provides a preload scanner (`html_document_parser.cc:1643–1683`).

### Selecting the URL loader

The Page passes one `Rc<RefCell<dyn URLLoader>>` into each fetch context.
The transport and decoder instances survive `ResourceFetchContext::ForDocument`.

At commit, `DocumentResourceFetcher` also binds a document-scoped
[BlobURLLoaderFactory](network/transport/src/blob_url_loader.rs) to
`LoadContext`. The factory borrows the current Window's `PublicURLManager`
through a weak reference and resolves a blob URL when its request starts.
The subresource still uses the fetcher's ordinary transfer, timing and
decode paths. Revocation evicts the URL from the document's resource
cache. Clients that already started keep their transfer. The next
document binds its own factory.

The Fetch packages, the loading loop and both document packages build
against `url_loader`. This package owns transfer values and the
buffered adapter for a host implementing only `Load`. A supplied streaming
loader can override `LoadStream`. The native keepalive operation is optional
and reports `Unsupported` when absent.

`transport` selects a scheme. The HTTP path calls `http_client`. Both its
host and pooled clients borrow the same network context for each redirect
chain through [RequestPolicy](network/http_exchange/src/lib.rs). Each
backend keeps its own operation and cancellation state. The data path
calls `data_url`, which the XHR adapter also uses.

For a supplied HTTP transport, [the host operation](network/http_client/src/host.rs)
appends directly from the transport's `WireBytes` slice to the buffered
response. Only a streaming data event requires an owned `Vec<u8>`.
The operation drains at most 1 MiB of available body data per buffered poll, following
`ResponseBodyLoader::OnStateChange`. It wakes the caller when that budget
is exhausted. A pending read still wakes through the transport. A streaming
client requests its own chunk size up to 64 KiB. Both paths enforce the
same cumulative response limit.

`DefaultURLLoader::new` selects [FileURLLoader](network/file_url/src/lib.rs)
with the configured response limit. An embedder can pass its own service
to `DefaultURLLoader::with_files(options, Box::new(files))`. The dispatcher keeps
one instance for both `Load` and `LoadStream`. The file service enforces
file access and its size limit. HTTP keepalive and registered memory URLs
stay with the dispatcher. The resource fetcher and the script contracts
can be built without either backend.

### Selecting the Window transport

```text
📁 network/
├── 📦 transport/        URL dispatch and the network exports
├── 📦 url_loader/       shared URL operations and HTTP request values
├── 📦 data_url/         local decoding shared by URL loads and XHR
├── 📦 xhr_contracts/    XMLHttpRequestTransport and Window sharing
├── 📦 xhr/              script response delivery
│   ├── src/lib.rs       exports
│   ├── src/http.rs      HTTP adapter and response filtering
│   └── src/data.rs      immediate data URL responses
├── 📦 file_url/         file reads and streams
├── 📦 http_client/      native and supplied HTTP operations
├── 📦 http_exchange/    admission, redirect policy and response metadata
└── 📦 cors/             shared access policy
    ├── src/lib.rs       header and access checks
    └── src/preflight.rs the context's permission cache
```

An embedder can install an already constructed script service. For example,
the following uses a supplied HTTP wire and the default URL dispatcher.

```rust
use loader::BrowserLoader;
use loader::fetch::xhr_transport::HTTPXMLHttpRequestTransport;
use loader::network::{DefaultURLLoaderOptions, NetworkTransport};

let options = DefaultURLLoaderOptions {
    backend: NetworkTransport::http(wire),
    ..Default::default()
};
let loading = BrowserLoader::default().with_xhr(Box::new(
    HTTPXMLHttpRequestTransport::new(&options, None)?,
));
```

[BrowserContext](../browser/browser/src/browser_context.rs) moves that box
into the script environment once. Each new Window shares the selected service
through [LocalDOMWindow](../script/script_runner/src/local_dom_window.rs).
A supplied service owns its own policy, cookies and reporting. With no
override the context creates its observed HTTP adapter. Scriptless Pages
create no Window adapter. [Workers](../browser/browser_app/src/web_modules.rs)
construct their transport on their own thread from the profile options.

The script contract uses the [same HTTP request value](network/url_loader/src/http.rs)
as the selected backend. `xhr_contracts` depends on neither `xhr` nor
`http_client`. The public `loader::fetch::xhr_transport` and
`loader::network::NetworkTransport` paths still reach the same implementations.

### Selecting the WebSocket service

```text
📁 network/
├── 📦 http_client/         binds the service for XHR and standalone callers
│   └── src/websocket.rs    private selection, public start and exports
├── 📦 websocket/           shared message API and channel
│   └── src/lib.rs          WebSocketTransport, WebSocketConnection, WebSocketChannel
└── 📦 native_websocket/    native implementation of WebSocketTransport
    ├── src/lib.rs          NativeWebSockets::new(provider, executor, options)
    └── src/connection.rs   private handshake, frames, wake and shutdown
```

[NetworkTransport::pooled](network/http_client/src/request.rs)
selects one pool provider for HTTP and native WebSockets.
[with_websocket](network/http_client/src/client.rs) replaces
only the message service. HTTP-only hosts report `Unsupported`.
[CreateObservedHTTPTransport](network/xhr/src/http.rs)
binds the selected service once per script transport. Only the native
constructor receives the network executor, user agent, language, timeout
and the live cookie store. The Wasm host supplies its own service.

Each `StartWebSocket` asks the bound service for one owned connection.
Dropping the native channel clears the wake callback and aborts that
connection’s task. The handshake and frame loop share a stream and close
state, so they stay private to the same package.

### Selecting the document fetcher

The [fetch contract](fetch/resources/src/assembly.rs) follows Blink
`resource_fetcher.cc:806–879,1354–1450,2343–2390,3172–3201`.
Use `page_resource_fetch_engine()` and `page_decode_engine(services)` to
obtain the default boxed instances independently. `BrowserLoader::start`
binds the initial fetcher to the transport, decoder and allocators in a
[ResourceFetchContext](fetch/resources/src/context.rs). A fetcher
that already owns a document returns `InvalidInput` before frame attachment.
The standalone `WithDecodeEngine` constructor takes a transport and decoder
up front. The selected engine
creates each successor through `ForDocument` for navigations and child frames.
The same instance starts the document stream, crosses the commit and
serves stylesheets, scripts, fonts, images, media and raw requests.
Standalone clients can use `resource_fetch_engine_with_transport`.

The loading loop and both document packages use only `resources`.
The facade and `page` select `fetcher` for default assembly. Both packages
share the original transfer through a [ResourceLoadHandle](fetch/resource_load/src/loader.rs).
A cache entry or a cancellation snapshot holds a transfer without adding a
client. Reuse creates a fresh client and can promote a link preload to a
blocking request. The final client can still cancel the transfer. An old
client can evict only its own transfer, even when the URL is retried.

The context retains the Page's image ID sequence, immutable platform
images, decoders and network service. Each Document starts with its own
policy, timing reporter, detach flag and decode wake slot. The
[default engine](fetch/fetcher/src/engine.rs) owns request deduplication
and the lists of in-flight loads. On shutdown the document calls
`StopFetching`, then `ClearFetchContext` on a cloned handle. The latter
marks the context detached before repeating cancellation, so a request
started during a cancellation callback cannot survive unintentionally.
A renderer-owned keepalive can retain its original fetcher until completion
or timeout. A new document's requests live in separate loader sets.

A fetch engine can use `ResourceFetchContext::PrepareRawRequest` to apply
the Document's raw admission policy, then keep its own `ResourceLoader`
and return a `RawResource::FromLoader` client of the same transfer. It
owns admission to its quota and in-flight sets. `StopForFetcher` retires
that entry through the engine's callback before it notifies clients. A
reentrant request therefore sees the released quota and stays outside
the current stop snapshot (Blink `resource_fetcher.cc:3172–3201`).
For text tracks, `TextTrackResource::Start` applies the track policy and
opens the stream. The engine keeps the resource and drives `Poll` until
terminal. The track client binds before it finishes a blocked request
(Blink `raw_resource.cc:80–87` and `resource_fetcher.cc:1144–1156`).

### Selecting the Page decoder

`BrowserLoader::start` binds [DecodeServices](decode/decode_contracts/src/assembly.rs)
once. Codecs passed to `DecodeEngine::new` have priority. The default network
transport uses the selected bitmap formats. The embedding supplies
a bitmap decoder, document image decoder,
font codec, video frame callback, rasterizer and executor according to its
capabilities. `default_decode_engine` constructs the default implementation.
An embedding can also pass an existing `Rc<dyn IDecodeEngine>` directly to
`ResourceFetchContext::new`.

Pass [DecodeParts](decode/decoder/src/assembly.rs) to the same constructor
to select either image engine independently. For example, a Page can install
a bitmap policy and leave the document codec open until startup.

```rust
use loader::fetch::decode::{
    BitmapDecodeEngine, DecodeEngine, DecodeParts, DecodeServices, IDecodeEngine,
};

let bitmap = BitmapDecodeEngine::new(None);
let mut decoder = DecodeEngine::new(DecodeParts {
    bitmap: Box::new(bitmap),
    ..DecodeParts::from(DecodeServices::default())
});
decoder.BindServices(DecodeServices::default());
assert!(decoder.Query().BitmapTypes().is_none());
```

The Page and Fetch call [IDecodeEngine](decode/decode_contracts/src/engine.rs)
through the same instance. [Inputs](decode/decode_contracts/src/input.rs)
borrow MIME and container data for dispatch. The caller keeps the typed
[output](decode/decode_contracts/src/output.rs) or polls the returned job.

| Call | Input | Result |
|---|---|---|
| `BindServices(services)` | `DecodeServices` before the first Document | Open service slots filled once |
| `Query()` | Shared borrow | [DecodeQueries](decode/decode_contracts/src/queries.rs) for capabilities, providers and live image state |
| `Update(DecodeUpdate::Image(mutation))` | `DecodeMutation` for one owned image's container or color scheme | Ordered `DecodeEffects` |
| `Update(DecodeUpdate::AdvanceTimelines { … })` | Frame time, sequence and the calling Document's membership check | Ordered `DecodeEffects` |
| `ReleaseDocumentImage(id)` | One owned image id | Infallible release, including on context drop |
| `BeginImageDecode(wake, request)` | `ImageDecodeRequest` | `ImageDecodeJob` |
| `DecodeImage(request)` | Same request for synchronous platform use | `DecodedImageResource` |
| `BeginVideoFrameDecode(wake, request)` | `VideoFrameDecodeRequest` | `VideoDecodeJob` |
| `CreateImageBitmap(image, size, pixels)` | Decoded resource, target size and allocator | Detached `ImmutableImageBitmap` |

Only a rendering opportunity advances live image timelines. An effect
reports a frame change, intrinsic size change or request for another frame.
Initial image completion stays on the request's result path.

`decoder.BeginImageDecode(...)` asks `documents.TryCreate(...)` once. A
creation error completes the request on the owner thread. Only unclaimed
input reaches `bitmap.Begin(...)`. Explicit downloads and synchronous
platform image requests use `bitmap.Decode(...)`. The fetch context asks
`decoder.Query().DeferredFromFrame(...)` whether a completed frame has a regenerable
source, then supplies storage. This replaces the old factory query.

[Standalone assembly](loader/src/fetch.rs) pairs the transport with the
standard font decoder and builds the same context. Both Fetch and the
default decoder use [DecodeJob](decode/decode_contracts/src/job.rs) for
submission, cancellation, failure and completion. Fetch can compile and
run its own tests without linking `decoder`. Check with
`cargo tree --locked -p fetcher -e normal,dev`.

The context allocates ids and lends a completion wake slot to each job.
SVG images stay on their owning document thread. The context checks
membership before mutation or release and restricts timeline advancement
to its own images (`image_resource_content.cc:414–420`,
`svg_image_chrome_client.cc:132–146`). For a complete static bitmap with header support,
`DecodeEngine::BeginImageDecode` returns a per-resource
[DeferredImageDecoder](decode/decode_contracts/src/deferred_image_decoder.rs).
The bitmap engine reads dimensions and supported sizes from the same
codec in the response task. With a raster factory this also works without
an executor. Built-in JPEG and static PNG support original-size output.
The Web JPEG provider can also advertise reduced sizes. When headers are
inconclusive, the engine uses a worker if both a factory and an executor
are available, or decodes locally. A codec without a factory stays local. At publication, the context supplies the pixel allocator and
`CreateGenerator` moves the encoded source and selected factory into a
shared raster producer (`deferred_image_decoder.cc:119–167,333–355`).
Codecs without a static header still produce frames through the ordinary
job. Confirmed still frames can use the same producer for regeneration.

`decoder.Query().FontServices()` selects the codec and task runner. The fetch
context submits the job and sends both downloaded data and binary
`FontFace` inputs through `web_font_base::DecodeWithEngine` for size checks,
decoding and sanitization (`font_resource.cc:81–109,197–226`). A detached context
rejects both inputs before invoking the codec.

## Data flow

```text
 FrameLoader                            ┌──────────────────┐     LoaderEffect
   Apply(LoaderMutation) ──────────────►│   LoaderEngine   │───► CommitNavigation
     Open, DocumentCommitted, Stop      │                  │     UpdateDocumentResources
     BeginTaskTurn, DownloadImage       │                  │     ImageDownloadStarted
   Update(LoaderUpdate) ───────────────►│                  │     LoadFinished, LoadFailed
     Advance, ParseSuppliedDocument     │                  │
   Query() ◄────────────────────────────│                  │
     FrameLoaderQueries                 └───┬─────┬────┬───┘
                                            │     │    │
          ┌─────────────────────────────────┘     │    └──────────────────┐
          │ ① create at commit                    │ ② feed bytes          │ ③ run parser-blocking
          ▼                                       ▼                       ▼    script synchronously
   ┌──────────────────┐   inserts nodes   ┌──────────────────┐     ┌────────────┐
   │  DocumentEngine  │◄──── in place ────│HTMLDocumentParser│────►│ ScriptHost │
   │ Rc<RefCell<DOM>> │                   └────────┬─────────┘     └────────────┘
   └───┬──────────▲───┘                            │ HTMLParserHost::HandleParserElementInDocument
       │          │                                │ (each inserted element, before next token)
       │          │ ④ apply finished               ▼
       │          │   sheets / images / fonts ┌─────────────────────────┐
       │          └───────────────────────────│ DocumentResourceFetcher │
       │          ⑤ read load-blocking state  │   └─► ResourceFetcher   │◄── url_loader ◄── http_transport
       │                                      └─────────────────────────┘
       │            (image events, delay count)        ▲
       │                                               │
       │ script DOM change                             │
       └──► DocumentEffects.resource ──► LocalFrame ───┘
            ResetImage, LoadDeferredImage, DiscoverConnectedSubtree, ...
```

The frame routes document resource effects to its resource clients
(`page/local_frame_window.rs`). They use the document's own request context.
The DocumentEngine never calls the Loader directly (AGENTS.md §1.6).

### Script requests

[ScriptFetchOptions](../browser/document_resources/src/script_fetch_options.rs)
captures the document policy, element nonce and parser disposition
(`script_loader.cc:671–730`). Before an external script reaches the
selected fetch engine, the document checks the effective directive and
fallbacks for each policy. A classic script must pass this check even
when another element already loaded the same URL. An unauthorized client
gets a failed resource and the ordinary script error event.

Modulepreload fetches a single record. A request for a module tree
retains the requesting options for its descendants, including work
that resumes after compilation (`module_tree_linker.cc:444–457`).
Dynamic import looks up the referring module's options by URL and falls
back to the document's options when no such module is known.
The speculative scanner consults the installed policy so that inherited
policies also stop speculative requests.

The [module map](../browser/document_resources/src/module_resources.rs)
publishes terminal errors for unfinished modules before cancelling their
requests. A [resource client](fetch/resource_load/src/loader.rs) can
withdraw while other clients read the same transfer. On explicit
cancellation the last client releases the operation and its blocking
membership. Cache entries and fetcher control handles do not count as
clients. A subsequent request skips the cancelled cache entry.

`webapi_fetch` owns the JavaScript objects, promises and XHR events.
At send time `loader::fetch::FetchClientSettings` captures the initiator
and its policy independently of the referrer. The script transport in
[`loader::fetch::xhr_transport`](network/xhr/src/lib.rs) passes that request through and filters the
response visible to script. [HTTP policy](network/http_exchange/src/policy.rs)
assigns Origin, applies credentials and sends any required OPTIONS request
through the same exchange. [CORS](network/cors/src/preflight.rs) checks the
preflight cache for this hop. A miss retains the method, header names and
cache key until the reply is checked. Only an approved result is stored.

A network context shares preflight permissions across its transports.
Entries are partitioned by the committed storage key and target URL.
A hit only skips OPTIONS. The actual response still has to pass CORS.

The creator's CSP governs the initial worker script and its static module
graph. The worker's own fetches, importScripts and dynamic imports use the
main script's response policy. Local workers inherit the creator's snapshot.

Run `node tools/fetch_regression.mjs target/iteration/rechrom` to check both
the wire requests and their JavaScript results against three local origins.
Pass a Chromium executable followed by `--chromium` for a reference run.

### Image downloads requested by the browser

For a tab icon, `DocumentResourceFetcher` prepares the request with the
originating frame's image policy. `FrameLoader` sends it through
`Apply(LoaderMutation::DownloadImage)`. The `ImageDownloadStarted` effect
returns an opaque client ID. The loader owns the request and decode job,
including when the document has already fired its load event.

Network and decode completions wake the usual task runner. The existing
`BeginTaskTurn` mutation advances the work. Reading
`Query().ImageDownloadResult(&id)` never advances it. A stop, failure or
document detach retires the frame's clients. The receiving UI document
registers its own bitmap identity through `Apply(RegisterEmbeddedImage)`
and reuses that slot on replacement.

Why the pieces sit where they do:

- **The `html_parser` facade exposes the HTML parser.** Chromium keeps it in
  `core/html/parser`, and fragment parsing (`innerHTML`, `DOMParser`) uses it
  without a Loader. The navigation's parser *instance* is created and fed by
  `DocumentLoader` (`document_loader.cc` `CommitNavigation` →
  `CommitData` → `parser_->AppendBytes`).
- **The Loader creates the committed Document at commit.** This follows
  Chromium's `DocumentLoader::CommitNavigation` → `InstallNewDocument`. The
  Document crosses as its shared `Rc<RefCell<DOM>>` owner (boundary 1); the frame
  passes that same owner to `IDocumentEngine::for_document`
  when it handles `LoaderEffect::CommitNavigation`.
- **The committed document selects its parser pipeline.** Its
  `LoaderParserServices` value is consumed once. The resulting
  `LoaderDocumentPipeline` implements `ScriptHost` so a blocking script
  runs synchronously inside a pump. A scriptless parser reports progress
  to its frame client. A script-enabled parser borrows the current client,
  executor and bindings of the installed Window. The loader controls
  parser order, completion and task budgets.

The Window connection is weak. Both normal and static commits check
that the parser services name the same current Window as the installation.
Reusing a global still replaces the Window record. The old record can
remain alive after retirement and cannot start another parser step
(Blink `document_loader.cc:3044–3045,3179–3192` and
`html_parser_script_runner.cc:146–158,249–269`).

## Document resource clients

The assembly crate `crates/browser/document_resources` owns the document-side
resource clients listed below.

| Client | Chromium | Why it is not in the Loader |
|---|---|---|
| `DocumentResourceFetcher` stylesheets | `LinkStyle` / `StyleElement` → `StyleSheetContents::ParseString` (core/html/link_style.cc) | parses the finished sheet with `style` / `style_parser` into `cssom` |
| `DocumentResourceFetcher` images | `ImageLoader` (core/loader/image_loader.cc) | admits `PaintImage`s into Layout's `ConstraintSpace` catalog and calls the image owners (`dom::image_resource`), reporting `LifecycleInvalidation` to its `DocumentResourceHost` |
| `DocumentResourceFetcher` web fonts | `FontFace` / `CSSFontFace` / `RemoteFontFaceSource` (core/css/font_face.cc) | compiles descriptors with `style_parser` and publishes faces into the `ConstraintSpace` font catalog |
| `ModuleResources` | `ModuleScriptLoader` / `ModuleMap` (core/loader/modulescript) | compiles module records with `javascript` |
| `ResolveCSSStyleSheetURLs` | stylesheet base URL rebasing | rewrites `cssom::CSSStyleSheet` declarations |

They drive the Loader's request side (`loader::fetch::IResourceFetchEngine`,
`document_loader::ResourceLoader`, `document_loader::font_resource`) and
hand finished resources to Page through `DocumentResourceFetcherClient`; no
Loader package names them. `script_runner` holds them for the committed
document inside its `ParserServices` and stays in the assembly tier.

`loader` is a Loader engine package too: it names only Loader packages,
`dom` and value or base roots (`navigation_history`, `browser_tracing`).
The parser services and pipeline keep these dependencies on the script side.

| Former dependency | Use in `loader` | Chromium | Where it is now |
|---|---|---|---|
| `script_runner` | owned `ScriptScheduler` / `ParserResourceDiscovery` directly, re-exported its modules | `HTMLDocumentParser` → `HTMLParserScriptRunner`, `Document::GetScriptRunner` | The private pipeline in `script_runner`, created by `LoaderParserServices::CreateDocumentPipeline` |
| `javascript` | `ScriptExecutorHandle` (`WithRuntimeAndRealm` around each parser step, `SetModuleCompilationWake`), `JavaScriptException` | `ScriptController`, `ClassicScript::RunScript` | `LoaderScriptExecutor` carries compilation wakes. The pipeline enters the selected Window’s realm. |
| `webapi` | `DOMJavaScriptBindings` in `LoaderScriptServices` | `LocalDOMWindow` bindings | `ParserClient::Window` obtains bindings from `ScriptLoadingHost` |
| `document_resources` | `DocumentResourceFetcher` in `LoaderDocumentServices` | `LinkStyle`, `ImageLoader`, `FontFace` | `script_runner::ParserServices::resources` |
| `document` | `DocumentEngine` for the bound and the created Document | `DocumentLoader::InstallNewDocument` creates a `Document` | the shared `Rc<RefCell<DOM>>` owner (`NavigationDocument::document`, `LoaderMutation::BindDocument`, `CreateChildFrameDocument`) |

## How a turn runs

The Page drives the main frame in steps. It begins a task turn, advances
a loading document, runs eligible script work and ends the turn even on
error. The child frame's `RunTaskTurn` also starts its provisional navigation.
Both paths finish a stop deferred by a reentrant script in `EndTaskTurn`.
After load, late resources can still progress on the frame's own tasks.

For module tasks, the loading engine checks script availability and budget.
It asks the installed pipeline to advance up to one step for an untimed turn
or 16 for a timed turn. A main Window lends only a `ModuleTaskClient` to
flush before the step and checkpoint microtasks after progress. A child
runs its pipeline directly. The pipeline uses its own scheduler and executor
(Blink `script_runner.cc:206–272` and `module_script_loader.cc:290–401`).

`FrameLoader::RouteEffects` releases the engine borrow before calling the
client. Both replies resume the same engine in the same task.

| Loader asks with | Host does | Host replies with |
|---|---|---|
| `CommitNavigation(LoaderCommitRequest)` | install Document/Window, publish URL, build `LoaderDocumentServices` (DOM owner plus `ParserServices`) | `DocumentCommitted(LoaderCommittedDocument)` |
| `UpdateDocumentResources { allowance, .. }` | deliver sheet, image and font completions | `DocumentResourcesUpdated(LoaderResourceReport)` |

On the next `Advance` after `DocumentCommitted`, the Loader consumes
the parser services, installs the resulting pipeline and begins parsing.
Creation connects dynamic-script hooks to the same Window. Each pump
and completion poll borrows its script client for that call, keeping
parser-blocking, deferred, async and module scripts and `DOMContentLoaded`
in Chromium's order.

`LoadFinished` and `LoadFailed` are notifications only. The Loader itself
runs the load event through `ScriptHost::DispatchLoadEvent` and marks the
document complete before it emits `LoadFinished`, and it reads
`LoadEventDelayCount` from the committed document directly.

All three pipelines borrow `&mut dyn DocumentParserDriver`. The script
runner feeds a bounded chunk, releases the DOM borrow for client effects,
then uses `RunParserTask` to resume the same parser. The default delegates
to `DocumentLoader::RunParserTask`, preserving the checks for pause, EOF and
diagnostic read-ahead. A script host has no document replacement operation
through this view.

The [standalone script scheduler](../script/script_runner/src/script_scheduler.rs)
has no frame. Its `ParseDocument` chooses `default_document_loader_engine`
and immediately enters `ParseDocumentWithLoader`. The frame pipeline calls
the latter directly with its own parser driver.

[The Page navigation test](../browser/browser/src/page/layout_output_tests.rs)
uses an [observed loading engine](../browser/browser/src/page/layout_output_tests/loader_assembly.rs)
and an [observed document engine](../browser/browser/src/page/layout_output_tests/loader_assembly/document.rs).
The latter rejects the first request. The test checks the failure on Page,
then retries, initializes a child, parses srcdoc, requests a stop during
Update and navigates again. It checks parser progress, owner identity,
fresh fetch contexts and release of both layers on each frame.
[Streaming Page tests](../browser/browser/src/streaming_page_tests.rs)
exercise blocking scripts and `document.write` in parser order.

### Dependencies kept on purpose

`script_runner` depends on `style`, `cssom`, `javascript` and `webapi`, and
that matches Chromium's data flow rather than reaching around a boundary:

- `style::ParseCSSWithBase` turns a finished sheet response into its CSSOM
  `CSSStyleSheet`, as `LinkStyle` / `StyleElement` call
  `StyleSheetContents::ParseString` in Chromium.
- The script schedule compiles and runs scripts in the Window's realm
  (`javascript`) and dispatches `readystatechange`, `DOMContentLoaded` and
  `load` through the DOM bindings (`webapi::dom_bindings`), as
  `ScriptRunner`, `HTMLParserScriptRunner` and `Document` do in Chromium.

The assembly-side `script_runner` implements `ScriptHost`. This keeps the
Loader independent of the script and style engines. `interaction` is only a
dev-dependency (the focus listener test builds a Blink focus Event).

## Assembly checks

The [Page test](../browser/browser/src/page/layout_output_tests.rs)
uses forwarding implementations so it can exercise real browsing behavior.
The size probes below supply each replacement as an opaque input instead.

| Owner and responsibility | State | Evidence or next check |
|---|---|---|
| BrowserLoader → frame attachment | 🟢 | `injected_engines_drive_updates_after_navigation` follows a supplied HTML parser through the ordinary attachment engine to each replacement DOM, followed by style, layout, paint and compositing. |
| BrowserLoader → fetch and decode | 🟢 | `page_rejects_an_already_bound_fetcher_before_any_request` checks failure and release. `navigation_reaches_child_frames` observes the selected bitmap codec before binding and on successor documents. |
| PageLoader → per-frame instance | 🟢 | `navigation_reaches_child_frames` compares each returned frame with the installed `Rc`, retries on the original main frame and observes both drops. |
| Commit → document pipeline | 🟢 | The [host wrapper](../browser/browser/src/page/layout_output_tests/loader_assembly/pipeline.rs) checks fetcher identity at commit. `navigation_reaches_child_frames` rejects one start before selection. `committed_pipeline_drives_scripts_after_navigation` checks script turns, the title set by each script and release on replacement and teardown. |
| Document loader → parser selection | 🟢 | The [selector](../browser/browser/src/page/layout_output_tests/loader_assembly/document.rs) rejects one MIME choice before the HTML leaf runs. The next navigation fails at the leaf, then a retry parses the new DOM. |
| BrowserLoader → Window transport | 🟢 | [Page test](../browser/browser/src/page/layout_output_tests.rs) `page_keeps_the_selected_xhr_across_windows` drives real XMLHttpRequest calls from two documents. The same service returns distinct responses and is released with the Page. |
| Script responses → HTTP and data URL clients | 🟢 | [Host tests](network/transport/tests/host.rs) cover cancellation, failed starts, stream delivery, redirect history, malformed escapes and bodyless HEAD responses. |
| Network context → WebSocket service | 🟢 | [Host override](network/transport/tests/host.rs) checks refusal, independent channels and HTTP redirect delivery. [Native loopback](network/transport/tests/url_loader.rs) checks a later cookie write, handshake headers, wake and failure delivery. |
| FrameLoader → loading engine | 🟢 | The [outer observer](../browser/browser/src/page/layout_output_tests/loader_assembly.rs) stops a borrowed engine and sees the next navigation. |
| Child initial document | 🟢 | The initial owner records the suppressed finish. The srcdoc observer receives the exact body, sees resource replies and records no transport or host-supplied parsing call. |
| Module request cancellation | 🟢 | `graph_failure_is_terminal_and_cancellation_releases_pending_operations` checks final release. `identical_get_subresources_share_one_transport_operation` checks the remaining clients. |
| External script admission | 🟢 | [Fetch regression](../../tools/fetch_regression.mjs) verifies blocked parser and dynamic requests after replacement at the HTTP server. This covers initial admission only. |
| Loading engine → document load and parsing | 🟢 | The [document observer](../browser/browser/src/page/layout_output_tests/loader_assembly/document.rs) rejects a request, then sees new fetch contexts and parser work on retry and later navigation. |
| Loading and document packages | 🟢 | `loader_three_doors` checks nested package paths, workspace membership, default selection and both sibling edges. [Assembly tests](loader/src/tests.rs) apply mutations through the selected instance and observe owner replacement and release after a rejected commit. |
| Document loader → navigation parser | 🟢 | [Parser observer](../browser/browser/src/page/layout_output_tests/loader_assembly/document.rs) records the child’s two arenas and rejects one main-frame parser before a successful retry. [Document tests](loader/src/loading_tests.rs) cover optional XML, script insertion and synchronous static replacement with no transport. |
| Module tasks in main and child frames | 🟢 | [Compilation wake tests](../browser/browser/tests/module_compile_wake.rs) drain eight roots on owner wakes. Streaming tests cover deferred sheets, dynamic imports and cancellation. The crate guard excludes concrete pipelines from the browser. |
| ScriptHost and script pipeline | 🟢 | [Script runner](../script/script_runner/src/document_pipeline.rs) builds and runs its pipeline without downcasting. The reused iframe and compilation wake tests cover the live path. `document_commit_rejects_a_foreign_or_retired_script_window` exercises both invalid identities before wake or parser setup. |
| Resource context and transport | 🟢 | The [fetch observer](../browser/browser/src/page/layout_output_tests/loader_assembly/fetch.rs) rejects a stream and follows two requests through external CSS, computed style and detach. Child frames retain the selected engine and share only the Page services. |
| Raw requests and text tracks | 🟢 | [Resource client tests](../browser/document_resources/src/loading_tests.rs) cover shared handle identity, streamed and blocked tracks, cancellation and a reentrant 64 KiB ping with a native keepalive test transport. |
| JavaScript URL replacement | 🟢 | [Frame regressions](../browser/browser/tests/iframe_lifecycle.rs) cover token and CSP inheritance, script writes, Unicode, WindowProxy identity, history, non-strings and a competing navigation. |
| HTML and XML packages | 🟢 | [Parser assembly](loading/document/parser/document_parser/src/lib.rs) selects the provided children by MIME. [Link maps](#isolated-html-and-xml-links) isolate the two implementations. |
| XML instance | 🟢 | [Document tests](loader/src/loading_tests.rs) reject SVG without XML and retry a rejected creation on the same selected instance with a new document. |
| Page decoder and document images | 🟢 | The [Page observer](../browser/browser/src/page/layout_output_tests/loader_assembly.rs) selects a codec once and sees its error in the child. [Assembly tests](loader/src/fetch_tests.rs) cover cross-document isolation, rejected fonts and detach. The [decoder tests](decode/decoder/src/tests.rs) cover late binding and video provider selection. The [Document poll test](../browser/document_resources/src/loading_tests.rs) publishes PNG dimensions without an executor and reads pixels through the factory. |
| Dispatcher → file URL loader | 🟢 | [Scheme tests](network/transport/tests/url_loader.rs) follow a rejected buffered read, a data URL and a rejected stream through one file service, then verify release. Default reads check byte limits and EOF. |
| URL loader contract and default | 🟢 | The [supplied loader test](network/url_loader/src/stream.rs) covers cancellation, wake delivery, bounded chunks and one EOF. [Default loader tests](network/transport/tests/url_loader.rs) use the same contracts across schemes. |
| Fetch contract and default | 🟢 | `loader_three_doors` keeps the default out of the document packages and loading engine. [Fetcher tests](fetch/fetcher/src/engine.rs) cover preload promotion, last-client withdrawal, retry and a reentrant POST during cancellation. |
| Fetch → independent decoder | 🟢 | [Fetch tests](fetch/fetcher/src/engine.rs) use a [separate decoder](fetch/fetcher/src/test_decoder.rs) for ids 1, 9 and 10 through cancellation and document replacement. Its last reference dies with the second fetcher. `loader_three_doors` rejects a direct dependency on the default decoder in either production or tests. |
| DOM, history, scroll, lifecycle and resource IDs | ⚪ | These are live owner aliases or identity values. Consumers must see the same state within a document. |

### Isolated file URL selection

The URL probe takes a loader or network options and an optional external
file service. All four links export the same create, advance, stop and
destroy calls. Advance starts and polls buffered and streaming operations
and can start a keepalive. The two revisions reuse the same dependencies
outside the network packages. The target is `wasm32-wasip1-threads` with
Rust 1.98.0, opt-level 1, 16 codegen units, LTO off, panic abort, tail calls
and compressed relocations. The optimized column uses Binaryen 134
`wasm-opt -Oz --strip-debug --strip-producers`. Brotli uses quality 11
on the optimized module. All values are bytes.

| URL configuration | Raw | Optimized | Brotli |
|---|---:|---:|---:|
| Default dispatcher at `95f75b74` | 497,523 | 443,201 | 167,713 |
| Default dispatcher with file service | 499,840 | 443,822 | 167,913 |
| Dispatcher with an external file service | 444,864 | 397,530 | 152,859 |
| External URL loader | 48,306 | 42,311 | 15,445 |

With defaults the refactor adds 2,317 raw bytes and 200 compressed bytes.
Supplying just the file service removes 15,054 compressed bytes from the
current link. Its map keeps the HTTP, memory and data dispatcher and drops
`file_url`, including `FileURLLoad` and `FileURLStream`. Supplying the
whole loader also drops `DefaultURLLoader`. External implementations are
excluded. Native tests verify execution. These figures measure an isolated
link and exclude the rest of the browser.

### Isolated frame links

The measurements below retain the package names used by the measured
revisions. See [Packages](#packages) for the current Cargo names.

Bytes per module on `wasm32-wasip1-threads`, Rust 1.98.0, opt-level 1,
16 codegen units, LTO off, panic abort and tail calls enabled. The linker
stripped symbols and compressed relocations. The last columns use Binaryen
134 `wasm-opt -Oz --strip-debug --strip-producers` and Brotli quality 11
on the optimized module. All rows reuse the same dependency artifacts
from `7077ce1a`, excluding the subsequent fetch cancellation change.

| Frame composition | Raw | Optimized | Brotli |
|---|---:|---:|---:|
| Original defaults, `28c50129` | 2,365,770 | 1,985,462 | 632,249 |
| Frame injection, defaults at `7077ce1a` | 2,363,848 | 1,984,197 | 632,850 |
| Both boundaries, defaults at `cc3c3701` | 2,367,798 | 1,988,405 | 634,344 |
| Default loading loop, external document engine | 1,063,575 | 904,793 | 315,831 |
| Frame base, external loading engine | 584,636 | 471,410 | 141,688 |

The probe exports `create`, `advance`, `stop` and `destroy` plus the WASI
thread entry. Creation takes the initial DOM, frame client, optional child
policy and either the fetcher or the selected engine. The original uses
the former separate initial-document path. The new defaults add 2,028 raw
bytes, 2,943 optimized bytes and 2,095 compressed bytes over the original.

The new link maps retain all 33 frame methods. With an external document
engine, all six loading-engine methods remain and the default
`DocumentLoader` and `HTMLDocumentParser` drop out. Supplying the entire
loading engine also removes the default `LoaderEngine`. The external rows
exclude the supplied code. Both defaults are required for the built-in
streaming path in this probe. Execution was checked through native Page
tests. A standalone Wasm execution and full browser size remain unmeasured.

### Isolated resource links

These probes use the same flags and exports as the frame probes. They
rebuild both `loader` and `loader_fetch` against one set of dependencies.
The first two take a concrete fetcher as input. The last takes an opaque
resource engine. The frame, loading loop and document parser stay built in.

| Resource composition | Raw | Optimized | Brotli |
|---|---:|---:|---:|
| Before resource injection, `9d8a5788` | 2,368,033 | 1,988,689 | 634,091 |
| Default resource engine, `61028eb7` | 2,409,670 | 2,020,481 | 642,136 |
| External resource engine, `61028eb7` | 2,328,387 | 1,959,115 | 625,888 |

The default now exposes its full virtual method table. The link adds
41,637 raw bytes, 31,792 optimized bytes and 8,045 compressed bytes over
this baseline. All three maps contain the 33 frame methods, the default
document loader and the HTML parser. The external row has no symbols
for the default `ResourceFetcher` and excludes the supplied engine.
These results precede the public raw and text-track handle changes.

### Fetch package links

These two frame links keep the default document loader, HTML and XML
parsers and all 34 frame methods. With an external fetch engine, the
map retains `loader_fetch_base` and drops `loader_fetch`, `ResourceFetcher`
and the default decoder. The external engine and its decoder are supplied
by the caller and their sizes are excluded.

| Fetch configuration | Raw | Optimized | Brotli |
|---|---:|---:|---:|
| Default | 2,451,470 | 2,053,253 | 651,156 |
| External fetch engine | 2,326,312 | 1,959,124 | 624,556 |

The default uses the same probe and dependencies as the previous
[HTML and XML default](#isolated-html-and-xml-links). Splitting Fetch
adds 468 raw bytes and removes 105 optimized and 279 compressed bytes.

### URL loader package links

The frame probe keeps the same fetch, decode and parser engines. The
first row supplies the URL transport at the frame boundary, as in the
previous default fetch probe. The second constructs `DefaultURLLoader`
with the standard options. These are isolated links. The default HTTP
backend in this Wasm configuration is offline.

| URL transport | Raw | Optimized | Brotli |
|---|---:|---:|---:|
| Supplied | 2,452,889 | 2,053,296 | 651,207 |
| Built-in dispatcher | 2,553,170 | 2,133,568 | 675,467 |

All 34 frame methods remain. The supplied link omits `DefaultURLLoader`,
`HTTPURLLoad`, `MemoryURLs` and `DecodeDataURL`. Some shared generic code
is still emitted from the network library. The size of the supplied
implementation is excluded. The supplied probe grows by 51 compressed
bytes over the preceding default fetch link.

### Frame and loading contract links

Both links retain all 34 frame methods. The first uses the same setup as
the supplied URL transport above. The second passes an opaque
`Box<dyn ILoaderEngine>` to `FrameLoader::new`. It excludes the supplied
implementation. Its map omits the default LoaderEngine, DocumentLoader,
HTML and XML parser states, ResourceFetcher and DecodeEngine. Shared
generic functions from the loading library can still occur in that map.

| Loading engine | Raw | Optimized | Brotli |
|---|---:|---:|---:|
| Default | 2,453,103 | 2,053,454 | 651,353 |
| External | 558,968 | 453,345 | 136,728 |

Splitting the contracts adds 146 compressed bytes to the default probe.

### Page loader links with instance injection

The same isolated link settings apply. These probes query bitmap types and
the transport, call `start`, handle errors, and attach, advance, stop and
release a frame. They keep the attachment engine and frame alive together.
An external implementation and its dependencies are excluded from each link.
The complete browser and the Page rendering graph remain unmeasured.

| Page loader | Raw | Optimized | Brotli |
|---|---:|---:|---:|
| Default BrowserLoader | 2,458,510 | 2,058,374 | 652,793 |
| BrowserLoader with external frame, fetch and decode engines | 207,468 | 163,059 | 45,011 |
| External IPageLoaderEngine | 204,967 | 161,097 | 44,165 |

The default link retains 34 frame methods. The middle link keeps BrowserLoader
and ResourceFetchContext, with no frame methods or concrete loading loop,
document loader, HTML or XML parser state, fetcher or decoder in its map.
The external Page loader link also drops BrowserLoader and ResourceFetchContext.
The following historical probes used the earlier Page startup protocol.

### Earlier Page assembly links before instance injection

This probe starts above the frame with decode services, an allocator,
a fallback URLLoader, the initial DOM and a client. It requests the
transport, decoder, first resource fetcher and frame from the same Page
engine. Both links retain the Page and frame until destruction.

| Page loader | Raw | Optimized | Brotli |
|---|---:|---:|---:|
| BrowserLoader | 2,454,730 | 2,054,183 | 651,740 |
| External | 64,275 | 57,461 | 21,424 |

The default retains all 34 FrameLoader methods. The external link
receives the entire Page implementation, including frame attachment.
Its map retains ResourceFetchContext and omits BrowserLoader, FrameLoader,
the loading loop, document and parser implementations, ResourceFetcher
and DecodeEngine. These sizes exclude the external implementation.

### Image and web font contracts

The Page probe above was repeated with the same inputs after separating
the bitmap interface from the bitmap codecs and the font checks from
WOFF decompression. The supplied services remain external in both cases.

| Page loader | Raw | Optimized | Brotli |
|---|---:|---:|---:|
| BrowserLoader | 2,454,522 | 2,054,256 | 651,084 |
| External | 64,275 | 57,461 | 21,424 |

The default shrank by 656 compressed bytes. The external link is unchanged
in size. The package check covers the dependencies of the protocols,
including tests. The standalone DecodeEngine can still choose WebFontEngine.

### Isolated script task and pipeline links

The same frame probe takes a concrete fetcher and a frame client. Each row
rebuilds the loading code at the indicated commit. The client and script
runner implementations are outside this probe. These measurements cover
the dispatch and ownership changes inside the loader.

| Frame composition | Raw | Optimized | Brotli |
|---|---:|---:|---:|
| Before module task changes, `8b87b3bb` | 2,410,701 | 2,021,513 | 642,105 |
| Pipeline-owned module tasks, `ebdaa95e` | 2,410,640 | 2,021,562 | 642,102 |
| Window-bound parser services, `88a11407` | 2,410,846 | 2,021,652 | 642,005 |

Together the two changes add 145 raw bytes and 139 optimized bytes. The
compressed frame module shrinks by 100 bytes. These links precede injection
of the navigation parser.

### Isolated navigation parser links

These links rebuild `html_parser` and `loader` with one resource library.
A separate baseline keeps the source paths and link inputs consistent
within this comparison. The external version receives an opaque
`IDocumentParserEngine` and keeps the default frame, loading loop,
document loader and resource fetcher.

| Navigation parser | Raw | Optimized | Brotli |
|---|---:|---:|---:|
| Before parser injection, `88a11407` | 2,410,974 | 2,021,780 | 642,263 |
| Default, `1cf6e688` | 2,413,502 | 2,023,433 | 642,328 |
| External, `1cf6e688` | 1,424,733 | 1,214,079 | 414,082 |

The default adds 2,528 raw bytes, 1,653 optimized bytes and 65 compressed
bytes. The external map retains all 33 frame methods and drops the default
`DocumentParserEngine` and `HTMLDocumentParser`. The supplied parser's
own bytes are excluded. This probe does not measure a browser that also
uses HTML fragments or detached SVG documents.

### Isolated HTML and XML links

These frame probes keep the same default loading loop, document loader,
resource fetcher and decoder. All three expose the same 34 frame methods.
The default selects both engines. `HTMLOnly` removes the XML reader and
`XMLDocumentParserState` from the link map. Supplying an opaque
`IDocumentParserEngine` also removes `HTMLDocumentParserState` and
`DiagnosticHTMLScanner`.

| Parser configuration | Raw | Optimized | Brotli |
|---|---:|---:|---:|
| HTML and XML | 2,451,002 | 2,053,358 | 651,435 |
| HTML only | 2,271,451 | 1,895,316 | 607,292 |
| External parser | 1,334,805 | 1,124,077 | 383,988 |

The external row excludes the supplied implementation. The measurements
cover isolated frame links. Other browser paths may retain both parsers.

### Isolated static commit links

Both probes use the same DOM library, frame client input and frame
constructor. The second retains the new frame method and the static
navigation clone. The embedding's JavaScript runtime stays outside both.

| Frame | Raw | Optimized | Brotli |
|---|---:|---:|---:|
| Before, `5d16307f` | 2,413,758 | 2,023,689 | 641,945 |
| With JavaScript URL commits, `96095296` | 2,435,538 | 2,042,192 | 646,867 |

The added method brings the frame table to 34 methods. The module adds
21,780 raw bytes, 18,503 optimized bytes and 4,922 compressed bytes.

### Isolated decoder links

The same frame constructor receives transport, DOM, client, policy and
a decoder. The default probes receive a configured concrete decoder.
External probes receive a trait object and exclude the supplied code.
None of these frames requests a font.

| Decoder | Raw | Optimized | Brotli |
|---|---:|---:|---:|
| Before injection, `96095296` | 2,436,775 | 2,043,223 | 647,420 |
| First default, `f6648d2f` | 2,616,893 | 2,190,177 | 690,141 |
| First external, `f6648d2f` | 2,410,777 | 2,021,136 | 641,302 |
| Default with validation in the context, `adad1973` | 2,449,957 | 2,051,269 | 650,984 |
| External with validation in the context, `adad1973` | 2,410,777 | 2,021,136 | 641,096 |

The first default method table retained the font sanitizer. Moving
admission and validation to the fetch context removes that dependency
when no font path is reachable and saves 39,157 compressed bytes. The
revised default costs 3,564 compressed bytes over the original baseline.
Both external maps contain all 34 frame methods and omit the concrete
`DecodeEngine`. The probes precede the stateful XML parser change.

### Isolated XML, local response and client ownership links

The five probes link the default decoder and the same 34 frame methods.
Only `html_parser`, `loader_fetch` and `loader` are rebuilt at each revision.
All five use the same lower libraries, including a `navigation_history`
that still declares the unused static commit marker.

| Frame | Raw | Optimized | Brotli |
|---|---:|---:|---:|
| Default decoder, `adad1973` | 2,450,405 | 2,051,717 | 650,799 |
| Selected XML parser, `21dd64cb` | 2,450,733 | 2,051,839 | 651,423 |
| Single navigation owner, `7e8797c1` | 2,450,521 | 2,051,788 | 651,013 |
| Local frame responses, `7f4a154a` | 2,448,374 | 2,050,710 | 651,184 |
| Resource client cancellation, `c94336ff` | 2,449,993 | 2,052,170 | 651,415 |

The optional XML parser adds 624 compressed bytes. Adopting the commit's
navigation state directly recovers 410 bytes in the same probe.
Bounded local response handling adds 171 compressed bytes. Distinguishing
clients from cache references adds another 231. The module map and script
scheduler live in the embedding and are outside this frame probe.

### Loading and decoder packages

The pre-split and default probes take the same transport, configured
decoder, DOM, frame client and optional initial policy. The external probe
accepts a document engine that already owns its fetch context. It calls
`loader_engine_with_document` and `FrameLoader::new`. All three export
create, advance, stop and destroy and retain the same 34 frame methods.
These are isolated Wasm links using the settings above.

| Composition | Raw bytes | Binaryen -Oz | Brotli 11 |
|---|---:|---:|---:|
| Before both package changes, `3d01569c` | 2,450,400 | 2,052,574 | 650,923 |
| Default loading and decoding packages | 2,453,427 | 2,053,570 | 651,366 |
| Externally supplied document engine | 1,015,519 | 867,264 | 303,851 |

The default probe grew by 443 compressed bytes. The external link keeps
`loader_engine` and `loader_document_base`. Its map omits the default
document loader, HTML parser state, resource fetcher and decoder. The
external engine supplies those responsibilities outside the probe, so
the difference cannot predict a product size saving.


### Isolated parser contract links

These use the same frame inputs and toolchain as the loading comparison.
Both keep the default document engine, resource fetcher, decoder and all
34 frame methods. Only the external row supplies its own parser engine.
Its map omits HTMLDocumentParserState, XMLDocumentParserState and
DiagnosticHTMLScanner. The external implementation is outside the sample.

| Composition | Raw bytes | Binaryen -Oz | Brotli 11 |
|---|---:|---:|---:|
| Default before parser separation, `8303dbe5` | 2,453,427 | 2,053,570 | 651,366 |
| Default with shared script turns | 2,452,296 | 2,053,425 | 651,647 |
| External document parser | 1,335,540 | 1,124,242 | 383,837 |
