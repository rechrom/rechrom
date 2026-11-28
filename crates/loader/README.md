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
  ├── DocumentEngine ◄─ ─ ─ ─ ─┘       current document (created by Loader at commit)
  │     └── Rc<RefCell<DOM>> → PersistentDocument
  └── ScriptHost  ─ ─ ─ injected into LoaderEngine ─ ─ ─►  (Window/realm install, run script)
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
- **The Loader creates the `DocumentEngine` at commit.** This follows
  Chromium's `DocumentLoader::CommitNavigation` → `InstallNewDocument`. Page
  receives the new document in `LoaderEffect::Committed`.
- **Scripts run through an injected `ScriptHost`.** A parser-blocking
  `<script>` must run synchronously in the middle of parsing
  (`HTMLParserScriptRunner`), so it cannot be a deferred effect.

## Packages

```text
 crates/loader/
   loader/            LoaderEngine · LoaderMutation · LoaderEffect · ScriptHost
     │
     ├─► document_loader/   DocumentLoader                     core/loader/document_loader.cc
     ├─► resource/          ResourceFetcher · ResourceLoader   platform/loader/fetch/resource_fetcher.cc
     │                      (DocumentResourceFetcher, in document_loader/, holds the document-side clients)
     │     ├─► fetch_policy/   CSP · CORS · mixed content      core/frame/csp/, platform/loader/cors/
     │     ├─► url_loader/ ─► http_transport/                  services/network/
     │     ├─► xhr_transport/ · net_filename/
     │     └─► decode/                                         platform/image-decoders/ dispatch
     └─► script_loading/    script_scheduler · dynamic_scripts core/script/script_runner.cc
                            preload · HTMLParserHost impl       html/parser/html_preload_scanner.cc

 depends on, outside crates/loader:   document (DocumentEngine) ─► dom · cssom · document/html
 stays outside crates/loader:         document/html · document · image_decoder · document_image
                                      image_resource (shared values) · web_font
```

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

### How a turn runs today

`LoaderEngine::Advance(&mut dyn ScriptHost)` returns effects. It suspends at
the two points where the host owns the work, and resumes on the next
`Advance` after the host replies in the same task:

| Loader asks with | Host does | Host replies with |
|---|---|---|
| `CommitNavigation(LoaderCommitRequest)` | install Document/Window, publish URL, build `LoaderDocumentServices` | `DocumentCommitted(LoaderCommittedDocument)` |
| `UpdateDocumentResources { allowance, .. }` | deliver sheet, image and font completions | `DocumentResourcesUpdated(LoaderResourceReport)` |

`LoadFinished` and `LoadFailed` are notifications only. The Loader itself
runs the load event through `ScriptHost::DispatchLoadEvent` and marks the
document complete before it emits `LoadFinished`, and it reads
`LoadEventDelayCount` from the committed document directly.

The browser routes these effects in one place, `RouteLoaderEffects`
(`crates/browser/src/page/opening.rs`), for both hosts: `PageLoaderHost`
(main frame) and `FrameLoaderHost` (subframes).

For the main frame, Page binds its current Document with
`LoaderMutation::BindDocument` before each navigation. At commit the Loader
creates the next `DocumentEngine` from it (origin, URL, inherited blob
registry, Window reuse decision) and hands it to Page in
`LoaderCommitRequest::document`; Page then swaps its state and installs the
selected Window.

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

`script_loading` depends on `style` and `interaction`, and that matches
Chromium's data flow rather than reaching around a boundary:

- `style::ParseCSSWithBase` turns a finished sheet response into its CSSOM
  `CSSStyleSheet`, as `LinkStyle` / `StyleElement` call
  `StyleSheetContents::ParseString` in Chromium.
- The script schedule dispatches `readystatechange`, `DOMContentLoaded` and
  `load` with the shared `interaction::event` values, as `ScriptRunner` and
  `Document` use `core/dom/events`.

Removing either would need a second copy of the sheet or event model at the
boundary, which AGENTS.md §1.6 forbids. It would not change the dependency
graph either: `script_loading` needs `webapi` (the DOM bindings that run its
scripts) and `document_loader`, and both already depend on `style`; `webapi`
also depends on `interaction` (`cargo tree -p script_loading`).
