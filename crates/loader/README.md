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
       │          │   sheets / images / fonts ┌──────────────────┐
       │          └───────────────────────────│ ResourceFetcher  │◄── url_loader ◄── http_transport
       │          ⑤ read load-blocking state  └──────────────────┘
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
| `ResourceEngine` folded under `ResourceFetcher` / `ResourceLoader` | pending |
| `LoaderEngine` composes `DocumentLoader` + `ResourceFetcher` and creates `DocumentEngine` at commit | pending |
| `script_loading` package split out of `loader` | pending |
| `LoaderDocumentAdapter` / `PageLoaderAdapter` replaced by `ScriptHost` plus effects; `interaction` and `style` dependencies dropped | pending |

Until those steps land, `LoaderEngine` still reaches the document through the
`LoaderDocumentAdapter` callback trait implemented by Page
(`crates/browser/src/page/opening.rs`).
