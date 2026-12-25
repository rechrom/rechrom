# Loader

The Loader stage turns a navigation request into a committed, parsed and
fully loaded document. It owns navigation commit, parser feeding, resource
identity and fetching, fetch policy and script loading. It never touches
Layout, Paint, tiles, Renderer or native windows.

This README describes the target design of the Loader refactor. See
[Status](#status) for the parts that are not done yet.

## Packages

One Chromium unit per package; a page load reads network → fetch →
DocumentLoader → parser → DOM.

| Package | Chromium | Holds |
|---|---|---|
| `loader` (facade) | core/loader | FrameLoader/DocumentLoader, navigation, commit, `LoaderEngine` (the one entry the Page calls for the load lifecycle), topics `loader::fetch` and `loader::network` |
| `html_parser` | core/html/parser, core/xml | HTMLDocumentParser, tokenizer, tree builder, preload scanner, fragment and SVG-document parsing |
| `loader_fetch` | platform/loader/fetch | ResourceFetcher, resources, decode jobs (bitmap, video, web font, SVG-image documents), XHR transport |
| `loader_network` | services/network, net | URLLoader (http, file, data, memory), HTTP transport, fetch security policy (mixed content, Local Network Access), MIME and content disposition |
| `image_decoders` | platform/image-decoders | codecs only |

Outside `crates/loader`, code names `loader`, `html_parser` (fragment and
SVG-document parsing) and `image_decoders`, never `loader_fetch` or
`loader_network` (`tools/crate_ladder`, `loader_three_doors`). The script
side of the parser is `script_runner` (core/script, in `crates/script/`);
the `<link>`/`<img>`/preload resource clients are `document_resources`
(in `crates/browser/`). The value roots `image_resource` and
`navigation_history` live in `crates/base/`.

## Ownership

```text
 Page  (assembly root: owns engines, routes values, no algorithms)
  ├── LoaderEngine ×1 per frame        (main frame: Page · subframes: LocalFrame)
  │     ├── DocumentLoader             navigation, commit, holds the parser instance
  │     │     └── HTMLDocumentParser   code lives in html_parser (also used by innerHTML)
  │     ├── ResourceFetcher            identity, cache, policy, priorities
  │     │     └── ResourceLoader ×N    one per request
  │     └── doc handle ─ ─ ─ ─ ┐       shared Rc, kept until the load finishes
  ├── DocumentEngine ◄─ ─ ─ ─ ─┘       current document (its DOM owner created by Loader at commit)
  │     └── Rc<RefCell<DOM>> → PersistentDocument
  └── ScriptHost  ─ ─ ─ injected into LoaderEngine ─ ─ ─►  (parser pipeline, run script)
        script_runner::LoaderScriptHost over the Page/Frame ScriptLoadingHost
```

## Data flow

```text
 FrameLoader                            ┌──────────────────┐     LoaderEffect
   Apply(LoaderMutation) ──────────────►│   LoaderEngine   │───► CommitNavigation
     Open, DocumentCommitted, Stop      │                  │     UpdateDocumentResources
     BeginTaskTurn, DownloadImage       │                  │     ImageDownloadStarted
   Update(ScriptHost, LoaderUpdate) ───►│                  │     LoadFinished, LoadFailed
     Advance, ParseSuppliedDocument     │                  │
   Query() ◄────────────────────────────│                  │
     LoaderQuery                        └───┬─────┬────┬───┘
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

`webapi_fetch` owns the JavaScript objects, promises and XHR events.
At send time `loader::fetch::FetchClientSettings` captures the initiator
and its policy independently of the referrer. The script transport in
`loader_fetch::xhr_transport` passes that request through and filters the
response visible to script. `loader_network` assigns Origin, applies
credentials, runs CORS preflight and checks access at each HTTP hop.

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

- **Parser code stays in `document/html`.** Chromium keeps it in
  `core/html/parser`, and fragment parsing (`innerHTML`, `DOMParser`) uses it
  without a Loader. The navigation's parser *instance* is created and fed by
  `DocumentLoader` (`document_loader.cc` `CommitNavigation` →
  `CommitData` → `parser_->AppendBytes`).
- **The Loader creates the committed Document at commit.** This follows
  Chromium's `DocumentLoader::CommitNavigation` → `InstallNewDocument`. The
  Document crosses as its shared `Rc<RefCell<DOM>>` owner (boundary 1); Page
  wraps that same owner in its `DocumentEngine` (`DocumentEngine::FromHandle`)
  when it handles `LoaderEffect::CommitNavigation`.
- **Scripts run through an injected `ScriptHost`.** A parser-blocking
  `<script>` must run synchronously in the middle of parsing
  (`HTMLParserScriptRunner`), so it cannot be a deferred effect. The host
  also creates the document's parser pipeline (`ScriptHost::
  CreateDocumentPipeline`): the script runner and the parser's resource host
  compile and run scripts and parse style sheets, which the Loader must not
  name. The Loader owns that pipeline as an opaque `LoaderDocumentPipeline`
  and decides when it begins, pumps, polls, spends task budget and completes.

## Packages

```text
 crates/loader/
   loader/            LoaderEngine · LoaderMutation · LoaderEffect      (Loader tier)
     │                ScriptHost · LoaderDocumentPipeline
     ├─► document_loader/   DocumentLoader · navigation state  core/loader/document_loader.cc
     │                      FontResource                       core/loader/resource/font_resource.cc
     ├─► resource/          ResourceFetcher · ResourceLoader   platform/loader/fetch/resource_fetcher.cc
     │     ├─► fetch_policy/   CSP · CORS · mixed content      core/frame/csp/, platform/loader/cors/
     │     ├─► url_loader/ ─► http_transport/                  services/network/
     │     ├─► xhr_transport/ · net_filename/
     │     └─► decode/                                         platform/image-decoders/ dispatch
     └─► dom (parser target, boundary 1)

   script_runner/    (assembly tier) implements loader::ScriptHost
     │                document_pipeline: DocumentPipeline · LoaderScriptHost · ScriptLoadingHost
     │                script_scheduler · dynamic_scripts   core/script/script_runner.cc,
     │                                                     html/parser/html_parser_script_runner.cc
     │                preload · HTMLParserHost impl        html/parser/html_preload_scanner.cc
     └─► loader · document_loader · resource · url_loader · html · dom · cssom · style
         javascript · webapi · document/document_resources

 stays outside crates/loader:         document/html · document · document/document_resources
                                      image_decoder · document_image
                                      image_resource (shared values) · web_font
```

`loader::document_loader` (DocumentLoader, a module of the `loader` facade)
names only Loader packages, `dom` (the parser target, boundary 1) and value
or platform roots (`navigation_history`, `fileapi`, `font_engine`). The
document-side resource clients that used to live in it are the assembly
crate `crates/browser/document_resources`:

| Client | Chromium | Why it is not in the Loader |
|---|---|---|
| `DocumentResourceFetcher` stylesheets | `LinkStyle` / `StyleElement` → `StyleSheetContents::ParseString` (core/html/link_style.cc) | parses the finished sheet with `style` / `style_parser` into `cssom` |
| `DocumentResourceFetcher` images | `ImageLoader` (core/loader/image_loader.cc) | admits `PaintImage`s into Layout's `ConstraintSpace` catalog and calls the image owners (`dom::image_resource`), reporting `LifecycleInvalidation` to its `DocumentResourceHost` |
| `DocumentResourceFetcher` web fonts | `FontFace` / `CSSFontFace` / `RemoteFontFaceSource` (core/css/font_face.cc) | compiles descriptors with `style_parser` and publishes faces into the `ConstraintSpace` font catalog |
| `ModuleResources` | `ModuleScriptLoader` / `ModuleMap` (core/loader/modulescript) | compiles module records with `javascript` |
| `ResolveCSSStyleSheetURLs` | stylesheet base URL rebasing | rewrites `cssom::CSSStyleSheet` declarations |

They drive the Loader's request side (`resource::ResourceFetcher`,
`document_loader::ResourceLoader`, `document_loader::font_resource`) and
hand finished resources to Page through `DocumentResourceFetcherClient`; no
Loader package names them. `script_runner` holds them for the committed
document inside its `ParserServices` and stays in the assembly tier.

`loader` is a Loader engine package too: it names only Loader packages,
`dom` and value or base roots (`navigation_history`, `browser_tracing`).
Everything it used to name from other engines moved behind `ScriptHost`:

| Former dependency | Use in `loader` | Chromium | Where it is now |
|---|---|---|---|
| `script_runner` | owned `ScriptScheduler` / `ParserResourceDiscovery` directly, re-exported its modules | `HTMLDocumentParser` → `HTMLParserScriptRunner`, `Document::GetScriptRunner` | `script_runner::DocumentPipeline`, created by `ScriptHost::CreateDocumentPipeline`; Page names `script_runner` itself |
| `javascript` | `ScriptExecutorHandle` (`WithRuntimeAndRealm` around each parser step, `SetModuleCompilationWake`), `JavaScriptException` | `ScriptController`, `ClassicScript::RunScript` | `LoaderDocumentPipeline::ScriptExecutor`; the runtime calls live in `script_runner::LoaderScriptHost` |
| `webapi` | `DOMJavaScriptBindings` in `LoaderScriptServices` | `LocalDOMWindow` bindings | `script_runner::LoaderScriptServices` inside `ParserServices` |
| `document_resources` | `DocumentResourceFetcher` in `LoaderDocumentServices` | `LinkStyle`, `ImageLoader`, `FontFace` | `script_runner::ParserServices::resources` |
| `document` | `DocumentEngine` for the bound and the created Document | `DocumentLoader::InstallNewDocument` creates a `Document` | the shared `Rc<RefCell<DOM>>` owner (`NavigationDocument::document`, `LoaderMutation::BindDocument`, `CreateChildFrameDocument`) |

## Status

| Step | State |
|---|---|
| Loader packages collected under `crates/loader/` | done |
| Crate `open` renamed to `loader`; `Open*` types renamed to `Loader*` | done |
| Callback adapter replaced by effects plus one injected `ScriptHost` | done |
| `ResourceEngine` renamed to Chromium's `ResourceFetcher`; the document-side half is `DocumentResourceFetcher` | done |
| Loader creates the `DocumentEngine` itself at commit (main frame; `navigation_document.rs`) | done |
| `script_runner` package split out of `loader` | done |
| `loader` facade no longer depends on `interaction`, `style`, `html_parser` or `cssom` | done |
| Subframe Documents are created by the Loader at commit (`CreateChildFrameDocument`) | done |
| `document_loader` drops `layout`, `style`, `style_parser`, `javascript`, `cssom`, `page_mutation`; resource clients move to `document/document_resources`; `document_loader` joins the Loader tier | done |
| `loader` leaves the assembly tier: script execution and the parser pipeline move behind `ScriptHost`, the Document crosses as its DOM owner; `loader` joins the Loader tier | done |
| `script_runner` stays in the assembly tier as the `ScriptHost` implementation (it compiles and runs scripts and parses style sheets) | done |

### How a turn runs today

`LoaderEngine::Advance(&mut dyn ScriptHost)` returns effects.
Page and Frame hosts implement `script_runner::ScriptLoadingHost` (script
client, dynamic-script hooks, load event) and pass it as
`LoaderScriptHost(&mut host)`. The engine suspends at the two points where
the host owns the work, and resumes on the next `Advance` after the host
replies in the same task:

| Loader asks with | Host does | Host replies with |
|---|---|---|
| `CommitNavigation(LoaderCommitRequest)` | install Document/Window, publish URL, build `LoaderDocumentServices` (DOM owner plus `ParserServices`) | `DocumentCommitted(LoaderCommittedDocument)` |
| `UpdateDocumentResources { allowance, .. }` | deliver sheet, image and font completions | `DocumentResourcesUpdated(LoaderResourceReport)` |

On the next `Advance` after `DocumentCommitted`, the Loader asks the host to
create the parser pipeline (`ScriptHost::CreateDocumentPipeline`, which also
installs the dynamic-script hooks) and then begins parsing. Each pump and
completion poll (`ScriptHost::PumpDocument`, `PollDocumentCompletion`) runs
inside the host's script client, so parser-blocking, deferred, async and
module scripts and `DOMContentLoaded` keep Chromium's order.

`LoadFinished` and `LoadFailed` are notifications only. The Loader itself
runs the load event through `ScriptHost::DispatchLoadEvent` and marks the
document complete before it emits `LoadFinished`, and it reads
`LoadEventDelayCount` from the committed document directly.

The browser routes these effects in one place, `RouteLoaderEffects`
(`crates/browser/browser/src/page/opening.rs`), for both hosts: `PageLoaderHost`
(main frame) and `FrameLoaderHost` (subframes).

For the main frame, Page binds its current Document's DOM owner with
`LoaderMutation::BindDocument` before each navigation. At commit the Loader
creates the next Document from it (origin, URL, inherited blob registry,
Window reuse decision) and hands it to Page in
`LoaderCommitRequest::document`; Page then wraps it in its `DocumentEngine`,
swaps its state and installs the selected Window.

Subframes follow the same order. A child `FrameDocumentLoader` starts with
only a request context (`DocumentResourceFetcher::ChildNavigationFetcher`,
no document URL yet, like the main frame's provisional loader). When the
Loader emits `CommitNavigation`, `FrameLoaderHost` creates the child
Document with `loader::CreateChildFrameDocument` for the committed URL, then
its resource clients over that request context, the frame runtime, and the
script executor its scripting state selects. The executor reaches the Loader
through `LoaderCommittedDocument::installation`.

Every Page rendering opportunity (`BeginMainFrame`) is also one for each
committed child loader, and a child's finished resources schedule a Page
render. The script schedule holds `DOMContentLoaded` and `load` until the
document's first rendering opportunity.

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

That is why `script_runner` is the assembly-side `ScriptHost`
implementation rather than a Loader package: moving it into the Loader would
make the Loader name the script and style engines. `interaction` is only a
dev-dependency (the focus listener test builds a Blink focus Event).
