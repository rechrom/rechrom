# Loader

The Loader stage turns a navigation request into a committed, parsed and
fully loaded document. It owns navigation commit, parser feeding, resource
identity and fetching, fetch policy and script loading. It never touches
Layout, Paint, tiles, Renderer or native windows.

This README describes the target design of the Loader refactor. See
[Status](#status) for the parts that are not done yet.

## Ownership

```text
 Page  (assembly root: owns engines, routes values, no algorithms)
  ├── LoaderEngine ×1 per frame        (main frame: Page · subframes: LocalFrame)
  │     ├── DocumentLoader             navigation, commit, holds the parser instance
  │     │     └── HTMLDocumentParser   code lives in document/html (also used by innerHTML)
  │     ├── ResourceFetcher            identity, cache, policy, priorities
  │     │     └── ResourceLoader ×N    one per request
  │     └── doc handle ─ ─ ─ ─ ┐       shared Rc, kept until the load finishes
  ├── DocumentEngine ◄─ ─ ─ ─ ─┘       current document (its DOM owner created by Loader at commit)
  │     └── Rc<RefCell<DOM>> → PersistentDocument
  └── ScriptHost  ─ ─ ─ injected into LoaderEngine ─ ─ ─►  (parser pipeline, run script)
        script_loading::LoaderScriptHost over the Page/Frame ScriptLoadingHost
```

## Data flow

```text
            LoaderMutation (values)                         LoaderEffect (values)
 Page ─────────────────────────────────►┌──────────────────┐──────────────────────────────► Page
   Navigate{request,budget}             │   LoaderEngine   │   Committed{DocumentEngine}  → swap current doc
   Stop                                 │                  │   StyleSheetsChanged         → Style
   RequestResource(ResourceRequest)     │  ApplyMutation() │   ImagesChanged              → Paint
   ResponseStarted/Data/Finished/Failed │  only entry      │   FontsChanged               → font_engine
   Pump{budget}                         │                  │   DOMContentLoaded/LoadFinished → events
                                        └───┬─────┬────┬───┘   NeedsPump                  → event_loop
                                            │     │    │       Failed(PageError)          → error boundary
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
       │ script DOM change: ApplyDOMMutation           │ LoaderMutation::RequestResource
       └──► DocumentEffects.resource ──► Page ─────────┘   (the only hop through Page:
            ResetImage, LoadDeferredImage,                   Page forwards, decides nothing)
            DiscoverConnectedSubtree, ...
```

`LoaderEngine` touches the document only through ① to ⑤. Requests caused by
script DOM changes reach the Loader as `DocumentEffects.resource` values, and
Page only forwards them: `DocumentEngine` must not call another engine
(AGENTS.md §1.6).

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

   script_loading/    (assembly tier) implements loader::ScriptHost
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

`document_loader` is a Loader engine package in `tools/crate_ladder`: it
names only Loader packages, `dom` (the parser target, boundary 1) and value
or platform roots (`navigation_history`, `fileapi`, `font_engine`). The
document-side resource clients that used to live in it are the assembly
crate `crates/document/document_resources`:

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
Loader package names them. `script_loading` holds them for the committed
document inside its `ParserServices` and stays in the assembly tier.

`loader` is a Loader engine package too: it names only Loader packages,
`dom` and value or base roots (`navigation_history`, `browser_tracing`).
Everything it used to name from other engines moved behind `ScriptHost`:

| Former dependency | Use in `loader` | Chromium | Where it is now |
|---|---|---|---|
| `script_loading` | owned `ScriptScheduler` / `ParserResourceDiscovery` directly, re-exported its modules | `HTMLDocumentParser` → `HTMLParserScriptRunner`, `Document::GetScriptRunner` | `script_loading::DocumentPipeline`, created by `ScriptHost::CreateDocumentPipeline`; Page names `script_loading` itself |
| `javascript` | `ScriptExecutorHandle` (`WithRuntimeAndRealm` around each parser step, `SetModuleCompilationWake`), `JavaScriptException` | `ScriptController`, `ClassicScript::RunScript` | `LoaderDocumentPipeline::ScriptExecutor`; the runtime calls live in `script_loading::LoaderScriptHost` |
| `webapi` | `DOMJavaScriptBindings` in `LoaderScriptServices` | `LocalDOMWindow` bindings | `script_loading::LoaderScriptServices` inside `ParserServices` |
| `document_resources` | `DocumentResourceFetcher` in `LoaderDocumentServices` | `LinkStyle`, `ImageLoader`, `FontFace` | `script_loading::ParserServices::resources` |
| `document` | `DocumentEngine` for the bound and the created Document | `DocumentLoader::InstallNewDocument` creates a `Document` | the shared `Rc<RefCell<DOM>>` owner (`NavigationDocument::document`, `LoaderMutation::BindDocument`, `CreateChildFrameDocument`) |

## Status

| Step | State |
|---|---|
| Loader packages collected under `crates/loader/` | done |
| Crate `open` renamed to `loader`; `Open*` types renamed to `Loader*` | done |
| Callback adapter replaced by effects plus one injected `ScriptHost` | done |
| `ResourceEngine` renamed to Chromium's `ResourceFetcher`; the document-side half is `DocumentResourceFetcher` | done |
| Loader creates the `DocumentEngine` itself at commit (main frame; `navigation_document.rs`) | done |
| `script_loading` package split out of `loader` | done |
| `loader` facade no longer depends on `interaction`, `style`, `html` or `cssom` | done |
| Subframe Documents are created by the Loader at commit (`CreateChildFrameDocument`) | done |
| `document_loader` drops `layout`, `style`, `style_parser`, `javascript`, `cssom`, `page_mutation`; resource clients move to `document/document_resources`; `document_loader` joins the Loader tier | done |
| `loader` leaves the assembly tier: script execution and the parser pipeline move behind `ScriptHost`, the Document crosses as its DOM owner; `loader` joins the Loader tier | done |
| `script_loading` stays in the assembly tier as the `ScriptHost` implementation (it compiles and runs scripts and parses style sheets) | done |

### How a turn runs today

`LoaderEngine::Advance(&mut dyn ScriptHost<Pipeline = P>)` returns effects.
Page and Frame hosts implement `script_loading::ScriptLoadingHost` (script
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
(`crates/browser/src/page/opening.rs`), for both hosts: `PageLoaderHost`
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

`script_loading` depends on `style`, `cssom`, `javascript` and `webapi`, and
that matches Chromium's data flow rather than reaching around a boundary:

- `style::ParseCSSWithBase` turns a finished sheet response into its CSSOM
  `CSSStyleSheet`, as `LinkStyle` / `StyleElement` call
  `StyleSheetContents::ParseString` in Chromium.
- The script schedule compiles and runs scripts in the Window's realm
  (`javascript`) and dispatches `readystatechange`, `DOMContentLoaded` and
  `load` through the DOM bindings (`webapi::dom_bindings`), as
  `ScriptRunner`, `HTMLParserScriptRunner` and `Document` do in Chromium.

That is why `script_loading` is the assembly-side `ScriptHost`
implementation rather than a Loader package: moving it into the Loader would
make the Loader name the script and style engines. `interaction` is only a
dev-dependency (the focus listener test builds a Blink focus Event).
