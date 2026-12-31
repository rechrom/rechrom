#![allow(non_snake_case)]

//! Source script scheduling over the persistent parser arena.

use crate::classic_pending_script::{ClassicPendingScript, ClassicSource};
use crate::{dynamic_scripts::DynamicScriptTasks, script_execution::ParserScriptTasks};
use loader::document_loader::{DecodeText, DocumentParserDriver, ResolveUrl};
use document_resources::ResolveCSSStyleSheetURLs;
use loader::document_loader::{RequireResponse, ResourceLoader};
use dom::persistent_document::DOMNodeType;
use dom::{Document, DOM};
use html_parser::document_parser::DocumentParser;
use html_parser::html_parser::{HTMLParserStatus, ParserScript};
use html_parser::html_parser_host::ParserElementPhase;
use html_parser::{HTMLParserHost, ParserElementEvent};
use javascript::javascript_runtime::{
    JavaScriptException, JavaScriptModuleResolver, JavaScriptRealm, JavaScriptRuntime,
};
use loader::fetch::IResourceFetchEngine;
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::io;
use std::rc::Rc;
use std::time::Duration;
use loader::network::{RequestDestination, URLLoader, URLRequest};
use webapi::dom_bindings::{DOMJavaScriptBindings, EventListenerInvocation, EventPhase};

/// The document lifecycle events the scheduler dispatches, named by Blink's
/// event_type_names (core/events/event_type_names.json5):
/// Document::SetReadyState fires readystatechange, Document::FinishedParsing
/// fires Event::CreateBubble(DOMContentLoaded) (core/dom/document.cc) and
/// LocalDOMWindow::DispatchLoadEvent fires load
/// (core/frame/local_dom_window.cc).
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LifecycleEventType {
    kReadyStateChange,
    kDOMContentLoaded,
    kLoad,
}

impl LifecycleEventType {
    /// The event_type_names string the bindings' CreateLifecycleEvent takes.
    pub fn EventTypeName(self) -> &'static str {
        match self {
            LifecycleEventType::kReadyStateChange => "readystatechange",
            LifecycleEventType::kDOMContentLoaded => "DOMContentLoaded",
            LifecycleEventType::kLoad => "load",
        }
    }
}

pub trait ScriptLoadClient {
    // cpp: browser/browser.cc:1687-1691
    // Page invalidates caches after Pump,
    // before ready asynchronous scripts can observe the newly parsed nodes.
    fn DidPumpParser(&mut self) {}
    /// The parser has returned the same arena, and native lifecycle effects
    /// must dispatch before the next parser script in this exact runtime.
    fn DidPumpParserWithRuntime(
        &mut self,
        _runtime: &mut dyn JavaScriptRuntime,
        _realm: &JavaScriptRealm,
    ) {
        self.DidPumpParser();
    }
    fn DidReportScriptError(&mut self, _error: &JavaScriptException) {}
    fn DidFailResource(&mut self, _url: &str, _error: &str) {}
    // Diagnostic observers; no engine/runtime behavior is supplied by them.
    fn DidExecuteScript(&mut self, _script: ParserScript, _source_name: &str, _succeeded: bool) {}
    fn DidSkipScript(&mut self, _script: ParserScript, _script_type: &str) {}
    fn DidApplyStyleSheet(&mut self, _source_url: &str) {}
    fn DidDispatchLifecycleEvent(&mut self, _name: &str) {}
}

type RenderBlockingSheet =
    Rc<dom::render_blocking_resource_manager::StylesheetRenderBlockingRegistration>;
enum PendingStyle {
    Inline {
        node: u64,
        base: String,
        sheet: Option<cssom::CSSStyleSheet>,
        render_blocking: bool,
        registration: Option<RenderBlockingSheet>,
        metadata: StyleSheetOwnerMetadata,
    },
    External {
        url: String,
        resource: ResourceLoader,
        render_blocking: bool,
        registration: Option<RenderBlockingSheet>,
        metadata: StyleSheetOwnerMetadata,
    },
    Parsed {
        sheet: cssom::CSSStyleSheet,
        base: String,
        imports: document_resources::StyleSheetImportLoad,
        render_blocking: bool,
        registration: Option<RenderBlockingSheet>,
    },
}

impl PendingStyle {
    fn Registration(&self) -> Option<RenderBlockingSheet> {
        match self {
            Self::Inline { registration, .. }
            | Self::External { registration, .. }
            | Self::Parsed { registration, .. } => registration.clone(),
        }
    }
}

#[derive(Clone, Debug)]
struct StyleSheetOwnerMetadata {
    owner_node_id: u64,
    alternate: bool,
    title: String,
    media: String,
}

impl StyleSheetOwnerMetadata {
    fn Apply(self, sheet: &mut cssom::CSSStyleSheet) {
        sheet.SetLinkMetadata(
            self.owner_node_id,
            self.alternate,
            false,
            self.title,
            self.media,
        );
    }
}
struct ParserResources {
    style_sheet_allocators: cssom::StyleSheetAllocators,
    render_blocking_manager:
        Option<Rc<RefCell<dom::render_blocking_resource_manager::RenderBlockingResourceManager>>>,
    resources: Rc<dyn IResourceFetchEngine>,
    current_url: String,
    base_url: String,
    base_seen: bool,
    // Chromium's RenderBlockingResourceManager::AddPendingStylesheet stops
    // admitting ordinary parser-created sheets once Document::body() exists.
    // In-body sheets remain parser/script blocking, but do not delay first paint.
    body_seen: bool,
    rendering_has_begun: bool,
    /// cpp: third_party/blink/renderer/core/html/link_style.cc:283-308
    /// cpp: third_party/blink/renderer/core/css/style_element.cc:247-264
    /// Blink makes a sheet critical only when its parsed media query matches
    /// the frame's current media environment. Keep the evaluator supplied by
    /// the Page so loading and style resolution cannot disagree.
    render_blocking_media_matches: Rc<dyn Fn(&str) -> bool>,
    styles: VecDeque<PendingStyle>,
    // StyleSheetResource owns parsed StyleSheetContents in Blink. ResourceFetcher
    // already coalesces the bytes; retain the corresponding parsed projection
    // by that transfer identity so distinct <link> owners share contents while
    // keeping their owner/media metadata independent.
    parsed_styles: HashMap<u64, (cssom::css_style_sheet::CachedStyleSheet, String)>,
    page: Option<Rc<document_resources::DocumentResourceFetcher>>,
    dynamic: Option<std::rc::Weak<DynamicScriptTasks>>,
    modules: Rc<document_resources::ModuleResources>,
    supports_modules: bool,
    scripting: bool,
    preloads: document_resources::preload::Preloads,
    preload_csp_seen: bool,
    script_preloads: Vec<(ClassicPendingScript, String)>,
    // HTMLImageElement::InsertedInto schedules ImageLoader::UpdateFromElement.
    // The parser temporarily owns the Document arena, so retain only element
    // identities here and attach the authoritative loaders as soon as that
    // same arena is returned to DocumentResourceFetcher after the bounded parser turn.
    parser_image_loaders: Vec<u64>,
}

impl ParserResources {
    fn StartScriptPreload(&mut self, document: &Document, element: usize) {
        if !self.scripting || self.preload_csp_seen {
            return;
        }
        let Some((resource, url)) = document_resources::preload::StartParserScriptPreload(
            document,
            element,
            self.resources.as_ref(),
            &*self.render_blocking_media_matches,
        ) else {
            return;
        };
        if resource.Status() != loader::document_loader::ResourceLoadStatus::kLoading
            || self.script_preloads.iter().any(|(pending, _)| {
                pending.resource.Identity() == resource.Identity()
            })
        {
            return;
        }
        let encoding = document.EncodingName();
        self.script_preloads.push((ClassicPendingScript { resource, encoding }, url));
    }

    fn ParseStyleSheet(&self, css: &str, base: &str) -> cssom::CSSStyleSheet {
        style::mutation::ParseCSSWithBaseIn(css, base, &self.style_sheet_allocators)
    }

    fn RegisterRenderBlockingStylesheet(
        &self,
        node: u64,
        critical: bool,
    ) -> Option<RenderBlockingSheet> {
        if !critical {
            return None;
        }
        self.render_blocking_manager.as_ref().and_then(|manager| {
            dom::render_blocking_resource_manager::StylesheetRenderBlockingRegistration::Register(
                manager,
                dom::render_blocking_resource_manager::StylesheetOwner(node),
            )
        })
    }
}

fn ShouldBlockRendering(resources: &ParserResources, alternate: bool, media: &str) -> bool {
    !resources.body_seen
        && !resources.rendering_has_begun
        && !alternate
        && (resources.render_blocking_media_matches)(media)
}
struct ParserHost(Rc<RefCell<ParserResources>>);
impl HTMLParserHost for ParserHost {
    // cpp: browser/browser.cc:852-892
    fn HandleParserElement(&mut self, event: ParserElementEvent<'_>) {
        let node = event.element;
        let attr = |name| node.FindAttribute(name).map_or("", |a| a.value.as_str());
        let mut resources = self.0.borrow_mut();
        if event.phase == ParserElementPhase::kInserted {
            if node.IsHTMLElement("body") {
                resources.body_seen = true;
            }
            if node.IsHTMLElement("meta") {
                if attr("http-equiv").eq_ignore_ascii_case("content-security-policy") {
                    resources.preload_csp_seen = true;
                }
                if attr("name").eq_ignore_ascii_case("referrer") {
                    if let Some(policy) =
                        html_parser::preload_scanner::NormalizeMetaReferrer(attr("content"))
                            .and_then(loader::network::ReferrerPolicy::FromString)
                    {
                        resources.resources.Context().SetReferrerPolicy(policy);
                    }
                }
            }
            let link_style = node.IsHTMLElement("link").then(|| {
                html_parser::link_style::ClassifyStyleSheetLink(
                    attr("rel"),
                    attr("type"),
                    node.FindAttribute("disabled").is_some(),
                )
            });
            if link_style.is_some_and(|style| style.is_style_sheet && !style.disabled)
                && !attr("href").is_empty()
            {
                let disposition = link_style.expect("stylesheet disposition");
                let url =
                    ResolveUrl(&resources.base_url, attr("href")).expect("source URL resolution");
                let request = URLRequest {
                    url: url.clone(),
                    referrer: resources.current_url.clone(),
                    referrer_policy: loader::network::ReferrerPolicy::FromString(attr("referrerpolicy")),
                    destination: RequestDestination::kStyleSheet,
                    ..Default::default()
                };
                let resource = resources.resources.Start(request);
                let render_blocking =
                    ShouldBlockRendering(&resources, disposition.alternate, attr("media"));
                let registration =
                    resources.RegisterRenderBlockingStylesheet(node.Id(), render_blocking);
                let render_blocking = registration.is_some()
                    || (resources.render_blocking_manager.is_none() && render_blocking);
                browser_tracing::instant_with_text(
                    "loading",
                    "ParserStyleSheetQueued",
                    &url,
                    &[
                        ("owner_node", node.Id() as f64),
                        ("external", 1.),
                        ("render_blocking", render_blocking as u8 as f64),
                        ("alternate", disposition.alternate as u8 as f64),
                        ("pending_sheets", (resources.styles.len() + 1) as f64),
                    ],
                );
                resources.styles.push_back(PendingStyle::External {
                    registration: registration.clone(),
                    url,
                    resource,
                    render_blocking,
                    metadata: StyleSheetOwnerMetadata {
                        owner_node_id: node.Id(),
                        alternate: disposition.alternate,
                        title: attr("title").to_owned(),
                        media: attr("media").to_owned(),
                    },
                });
            }
            if node.IsHTMLElement("link")
                && attr("rel")
                    .split(|c: char| matches!(c, ' ' | '\t'..='\r'))
                    .any(|s| s.eq_ignore_ascii_case("modulepreload"))
                && !attr("href").is_empty()
            {
                let url =
                    ResolveUrl(&resources.base_url, attr("href")).expect("source URL resolution");
                resources
                    .modules
                    .StartModuleLoad(&url, &resources.current_url);
            }
        } else if node.IsStyleElement() {
            let base = resources.base_url.clone();
            let render_blocking = ShouldBlockRendering(&resources, false, attr("media"));
            let registration =
                resources.RegisterRenderBlockingStylesheet(node.Id(), render_blocking);
            let render_blocking = registration.is_some()
                || (resources.render_blocking_manager.is_none() && render_blocking);
            browser_tracing::instant(
                "loading",
                "ParserStyleSheetQueued",
                &[
                    ("owner_node", node.Id() as f64),
                    ("external", 0.),
                    ("render_blocking", render_blocking as u8 as f64),
                    ("pending_sheets", (resources.styles.len() + 1) as f64),
                ],
            );
            resources.styles.push_back(PendingStyle::Inline {
                registration: registration.clone(),
                node: node.Id(),
                base,
                sheet: None,
                render_blocking,
                metadata: StyleSheetOwnerMetadata {
                    owner_node_id: node.Id(),
                    alternate: false,
                    title: attr("title").to_owned(),
                    media: attr("media").to_owned(),
                },
            });
        }
    }

    fn HandlePreloadCandidate(&mut self, candidate: &html_parser::preload_scanner::PreloadCandidate) {
        let mut resources = self.0.borrow_mut();
        if resources.preload_csp_seen {
            return;
        }
        let engine = resources.resources.clone();
        let page = resources.page.clone();
        let current_url = resources.current_url.clone();
        let base_url = resources.base_url.clone();
        let base_seen = resources.base_seen;
        let scripting = resources.scripting;
        let modules = resources.supports_modules;
        resources.preloads.Start(
            candidate,
            engine.as_ref(),
            page.as_deref(),
            &current_url,
            &base_url,
            base_seen,
            scripting,
            modules,
        );
    }

    fn HandleParserElementInDocument(
        &mut self,
        document: &mut Document,
        element: usize,
        phase: ParserElementPhase,
    ) {
        self.0.borrow_mut().render_blocking_manager = document.GetRenderBlockingResourceManager();
        let font_resources = self.0.borrow().page.clone();
        if let Some(resources) = font_resources {
            resources.ProcessFontPreloadMutations(document);
        }
        // Source HTMLLinkElement/Element producer decisions run with the parser's
        // existing live arena, before the next token or script can execute.
        for request in document.TakeRenderBlockingDocumentMutations() {
            let matches = request
                .Media()
                .is_none_or(|media| (self.0.borrow().render_blocking_media_matches)(media));
            document.ApplyRenderBlockingDocumentMutation(request, matches);
        }
        // Template contents are inert. Meta/base do not affect the outer
        // document from a shadow TreeScope; connected shadow images/styles
        // retain their normal resource lifetime.
        if !document.IsConnectedToDocument(element) {
            return;
        }
        let node = document.Node(element);
        if (node.IsHTMLElement("meta") || node.IsHTMLElement("base"))
            && document.TreeScopeRoot(element) != document.Root()
        {
            return;
        }
        {
            let mut resources = self.0.borrow_mut();
            resources.base_seen = document.HasBaseElementHref();
            for change in document.TakeBaseURLChanges() {
                resources.base_url = change.value.AsStr().to_owned();
                if let Some(dynamic) = resources.dynamic.as_ref().and_then(|d| d.upgrade()) {
                    dynamic.SetBaseURL(resources.base_url.clone());
                }
                if let Some(page) = &resources.page {
                    page.SetBaseURL(change.value);
                }
            }
        }
        if phase == ParserElementPhase::kInserted && document.Node(element).IsHTMLElement("link") {
            self.0.borrow_mut().StartScriptPreload(document, element);
        }
        // Source snapshots the style text at children-finished, before later
        // scripts can mutate/remove it while preceding CSS is still pending.
        let sheet = if phase == ParserElementPhase::kChildrenFinished
            && document.Node(element).IsStyleElement()
        {
            let mut css = String::new();
            AppendText(document, element, &mut css);
            let base = self.0.borrow().base_url.clone();
            let mut trace = browser_tracing::span("loading", "ParseInlineStyleSheet");
            trace.set("owner_node", document.Node(element).Id() as f64);
            trace.set("bytes", css.len() as f64);
            let mut sheet = style::mutation::ParseCSSWithBaseIn(&css, &base, document.StyleSheetAllocators());
            sheet.owner_node_id = document.Node(element).Id();
            Some(sheet)
        } else {
            None
        };
        self.HandleParserElement(ParserElementEvent {
            element: document.Node(element),
            phase,
        });
        if phase == ParserElementPhase::kInserted && document.Node(element).IsHTMLElement("img") {
            let page = self.0.borrow().page.clone();
            if let Some(page) = page {
                let selection = page.SelectResponsiveImageInDocument(document, element);
                document.SetResponsiveImageSelection(element, selection);
                self.0
                    .borrow_mut()
                    .parser_image_loaders
                    .push(document.Node(element).Id());
            }
        }
        if let Some(sheet) = sheet {
            let mut resources = self.0.borrow_mut();
            let Some(PendingStyle::Inline { sheet: stored, .. }) = resources.styles.back_mut()
            else {
                unreachable!("children-finished style queues a stylesheet");
            };
            *stored = Some(sheet);
        }
    }
}

fn FlushParserImageLoaders(
    resources: &Rc<RefCell<ParserResources>>,
    document: &Rc<RefCell<DOM>>,
) -> io::Result<()> {
    let (page, nodes) = {
        let mut resources = resources.borrow_mut();
        (
            resources.page.clone(),
            std::mem::take(&mut resources.parser_image_loaders),
        )
    };
    let Some(page) = page else {
        return Ok(());
    };
    let nodes = {
        let owner = document.borrow();
        let document = owner.GetDocument();
        nodes
            .into_iter()
            .filter_map(|node| document.FindNodeById(node))
            .collect::<Vec<_>>()
    };
    for node in nodes {
        page.UpdateHTMLImageLoader(
            node,
            dom::persistent_document::ImageLoaderUpdate::Normal,
            false,
        )?;
    }
    Ok(())
}

/// Scoped arena handoff required by the existing JS parser-script adapters.
/// It lasts one turn, never the lifetime of a document load.
struct ParserArena {
    document: Rc<RefCell<DOM>>,
    owner: DOM,
}
impl ParserArena {
    fn Take(document: Rc<RefCell<DOM>>) -> Self {
        let mut arena = Self {
            document,
            owner: DOM::new(),
        };
        arena
            .document
            .borrow_mut()
            .SwapDocument(arena.owner.GetDocumentMut());
        arena
    }
}
impl Drop for ParserArena {
    fn drop(&mut self) {
        self.document
            .borrow_mut()
            .SwapDocument(self.owner.GetDocumentMut());
    }
}
/// StyleElement::CreateSheet / LinkStyle::NotifyFinished: the owner's sheet
/// exists (element.sheet) while its @import children load; it stays
/// pending for style until they finish
/// (DocumentResourceFetcher::AddLoadingStyleSheetToDocument).
fn CommitLoadingStyleSheet(
    page: &document_resources::DocumentResourceFetcher,
    document: &Rc<RefCell<DOM>>,
    parser: Option<&mut DocumentParser<'_, '_>>,
    sheet: &cssom::CSSStyleSheet,
    base: &str,
) -> io::Result<()> {
    let commit = |tree: &mut Document| page.AddLoadingStyleSheetToDocument(tree, sheet, base);
    match parser {
        Some(parser) => parser.WithDocument(commit),
        None => commit(document.borrow_mut().GetDocumentMut()),
    }
}

fn PollParserStyleSheets(
    resources: &Rc<RefCell<ParserResources>>,
    document: &Rc<RefCell<DOM>>,
    mut parser: Option<&mut DocumentParser<'_, '_>>,
    client: &mut dyn ScriptLoadClient,
) -> io::Result<bool> {
    for _ in 0..32 {
        let pending = resources.borrow_mut().styles.pop_front();
        let Some(pending) = pending else {
            return Ok(true);
        };
        let registration = pending.Registration();
        let (mut sheet, base, imports_complete, render_blocking) = match pending {
            PendingStyle::Parsed {
                sheet,
                base,
                mut imports,
                render_blocking,
                ..
            } => {
                let page = resources
                    .borrow()
                    .page
                    .clone()
                    .expect("parsed stylesheet imports require Page resources");
                let poll = page.PollStyleSheetImportLoad(&mut imports);
                for failure in poll.failures {
                    client.DidFailResource(&failure.url, &failure.error);
                }
                if !poll.complete {
                    resources
                        .borrow_mut()
                        .styles
                        .push_front(PendingStyle::Parsed {
                            registration: registration.clone(),
                            sheet,
                            base,
                            imports,
                            render_blocking,
                        });
                    return Ok(false);
                }
                (sheet, base, true, render_blocking)
            }
            PendingStyle::Inline {
                node,
                base,
                sheet,
                metadata,
                render_blocking,
                ..
            } => {
                let read = |d: &Document| {
                    let mut css = String::new();
                    let i = d.FindNodeById(node).expect("style node retained in arena");
                    AppendText(d, i, &mut css);
                    let mut sheet = style::mutation::ParseCSSWithBaseIn(&css, &base, d.StyleSheetAllocators());
                    sheet.owner_node_id = node;
                    sheet
                };
                let mut sheet = match sheet {
                    Some(sheet) => sheet,
                    None => match parser.as_deref_mut() {
                        Some(parser) => parser.WithDocument(|d| read(d)),
                        None => read(document.borrow().GetDocument()),
                    },
                };
                metadata.Apply(&mut sheet);
                (sheet, base, false, render_blocking)
            }
            PendingStyle::External {
                url,
                mut resource,
                render_blocking,
                metadata,
                ..
            } => {
                if !resource.Poll() {
                    browser_tracing::instant(
                        "loading",
                        "ParserStyleSheetWait",
                        &[
                            ("owner_node", metadata.owner_node_id as f64),
                            ("render_blocking", render_blocking as u8 as f64),
                            (
                                "pending_sheets",
                                (resources.borrow().styles.len() + 1) as f64,
                            ),
                        ],
                    );
                    resources
                        .borrow_mut()
                        .styles
                        .push_front(PendingStyle::External {
                            registration: registration.clone(),
                            url,
                            resource,
                            render_blocking,
                            metadata,
                        });
                    return Ok(false);
                }
                let owner_node = metadata.owner_node_id;
                let resource_identity = resource.Identity();
                browser_tracing::instant_with_text(
                    "loading",
                    "ParserStyleSheetResponse",
                    &url,
                    &[("owner_node", owner_node as f64)],
                );
                let cached = resources
                    .borrow()
                    .parsed_styles
                    .get(&resource_identity)
                    .and_then(|(cached, base)| cached.Restore().map(|sheet| (sheet, base.clone())));
                let loaded = if let Some((sheet, base)) = cached {
                    browser_tracing::instant_with_text(
                        "loading",
                        "ParserStyleSheetParseCacheHit",
                        &url,
                        &[("owner_node", owner_node as f64)],
                    );
                    Ok((sheet, base))
                } else {
                    RequireResponse(resource.TakeResult()).and_then(|response| {
                        let base = if response.final_url.is_empty() {
                            url.clone()
                        } else {
                            response.final_url.clone()
                        };
                        let mut trace = browser_tracing::span("loading", "ParseExternalStyleSheet");
                        trace.set("owner_node", owner_node as f64);
                        trace.set("bytes", response.body.len() as f64);
                        let css = DecodeText(&response)?;
                        let mut sheet = resources.borrow().ParseStyleSheet(&css, &base);
                        // cpp: core/loader/resource/css_style_sheet_resource.cc:227-263.
                        // The cache is document-local and keyed by the coalesced
                        // transfer. Do not share mutable in-flight @import clients.
                        ResolveCSSStyleSheetURLs(&mut sheet, &base)?;
                        if style::CSSStyleSheetImportRequests(&sheet).is_empty() {
                            resources.borrow_mut().parsed_styles.insert(
                                resource_identity, (sheet.CacheContents(), base.clone()),
                            );
                        }
                        Ok((sheet, base))
                    })
                };
                match loaded.map(|(mut sheet, base)| {
                    metadata.Apply(&mut sheet);
                    (sheet, base)
                }) {
                    Ok((sheet, base)) => (sheet, base, false, render_blocking),
                    Err(error) => {
                        browser_tracing::instant_with_text(
                            "loading",
                            "ParserStyleSheetFailed",
                            &url,
                            &[("owner_node", owner_node as f64)],
                        );
                        client.DidFailResource(&url, &error.to_string());
                        continue;
                    }
                }
            }
        };
        let owner_node = sheet.owner_node_id;
        let page = resources.borrow().page.clone();
        if !imports_complete {
            if let Some(page) = &page {
                let mut imports = page.StartStyleSheetImportLoad(&sheet, &base)?;
                let poll = page.PollStyleSheetImportLoad(&mut imports);
                for failure in poll.failures {
                    client.DidFailResource(&failure.url, &failure.error);
                }
                if !poll.complete {
                    CommitLoadingStyleSheet(page, document, parser.as_deref_mut(), &sheet, &base)?;
                    resources
                        .borrow_mut()
                        .styles
                        .push_front(PendingStyle::Parsed {
                            registration: registration.clone(),
                            sheet,
                            base,
                            imports,
                            render_blocking,
                        });
                    return Ok(false);
                }
            }
        }
        if page.is_none() {
            ResolveCSSStyleSheetURLs(&mut sheet, &base)?;
        }
        let apply = |d: &mut Document| {
            if let Some(page) = page {
                page.AddParsedStyleSheetToDocument(d, sheet, &base)?;
            } else {
                d.AppendStyleSheet(sheet);
            }
            Ok::<_, io::Error>(())
        };
        if let Some(parser) = parser.as_deref_mut() {
            parser.WithDocument(apply)?;
        } else {
            apply(document.borrow_mut().GetDocumentMut())?;
        }
        browser_tracing::instant_with_text(
            "loading",
            "ParserStyleSheetApplied",
            &base,
            &[
                ("owner_node", owner_node as f64),
                ("pending_sheets", resources.borrow().styles.len() as f64),
            ],
        );
        client.DidApplyStyleSheet(&base);
    }
    Ok(resources.borrow().styles.is_empty())
}

#[derive(Default)]
struct ScriptDescriptor {
    is_script: bool,
    is_html_script: bool,
    src: String,
    script_type: String,
    encoding: &'static str,
    asynchronous: bool,
    deferred: bool,
    blocking_render: bool,
    nomodule: bool,
    referrer_policy: Option<loader::network::ReferrerPolicy>,
    source: String,
}

pub struct ScriptScheduler {
    document: Rc<RefCell<DOM>>,
    bindings: Rc<RefCell<DOMJavaScriptBindings>>,
    tasks: ParserScriptTasks,
    resources: Rc<RefCell<ParserResources>>,
    script_resources: HashMap<u64, ClassicPendingScript>,
    render_blocking_scripts:
        HashMap<u64, Rc<dom::render_blocking_resource_manager::ScriptRenderBlockingRegistration>>,
    prepared_classic_sources: HashMap<u64, io::Result<ClassicSource>>,
    async_scripts: Vec<ParserScript>,
    deferred_scripts: Vec<ParserScript>,
    running_async: bool,
    // None preserves the explicit synchronous parser adapter. Page supplies a
    // shared script-work allowance for its nonblocking loading/task turn.
    remaining_script_tasks: Option<usize>,
    document_started: bool,
    synchronous_parser: bool,
    parsing_finished: bool,
    content_loaded: bool,
    started_scripts: crate::dynamic_scripts::StartedScripts,
    dynamic_scripts: Option<Rc<DynamicScriptTasks>>,
    pending_host_errors: Option<Rc<dyn Fn() -> Vec<JavaScriptException>>>,
}

impl ScriptScheduler {
    pub fn new(
        document: Rc<RefCell<DOM>>,
        bindings: Rc<RefCell<DOMJavaScriptBindings>>,
        loader: Rc<RefCell<dyn URLLoader>>,
        current_url: String,
    ) -> Self {
        let resources = loader::fetch::resource_fetch_engine_with_transport(loader, current_url);
        Self::WithResourceEngine(document, bindings, resources, None)
    }

    pub fn WithInteractionState(
        document: Rc<RefCell<DOM>>,
        bindings: Rc<RefCell<DOMJavaScriptBindings>>,
        loader: Rc<RefCell<dyn URLLoader>>,
        current_url: String,
        _state: Rc<RefCell<dom::UserInteractionState>>,
    ) -> Self {
        let resources = loader::fetch::resource_fetch_engine_with_transport(loader, current_url);
        Self::WithResourceEngine(document, bindings, resources, None)
    }

    pub fn WithResourceEngine(
        document: Rc<RefCell<DOM>>,
        bindings: Rc<RefCell<DOMJavaScriptBindings>>,
        resources: Rc<dyn IResourceFetchEngine>,
        pending_host_errors: Option<Rc<dyn Fn() -> Vec<JavaScriptException>>>,
    ) -> Self {
        let mut tasks = ParserScriptTasks::new(document.clone(), bindings.clone());
        if let Some(source) = pending_host_errors.clone() {
            tasks.SetPendingHostErrors(source);
        }
        let current_url = resources.Context().DocumentURL();
        let style_sheet_allocators = document.borrow().GetDocument().StyleSheetAllocators().clone();
        let modules = Rc::new(document_resources::ModuleResources::WithResourceEngine(
            resources.clone(),
        ));
        Self {
            tasks,
            document,
            bindings,
            resources: Rc::new(RefCell::new(ParserResources {
                style_sheet_allocators,
                render_blocking_manager: None,
                resources,
                base_url: current_url.clone(),
                current_url,
                base_seen: false,
                body_seen: false,
                rendering_has_begun: false,
                render_blocking_media_matches: Rc::new(|_| true),
                styles: VecDeque::new(),
                parsed_styles: HashMap::new(),
                page: None,
                dynamic: None,
                modules,
                supports_modules: false,
                scripting: true,
                preloads: Default::default(),
                preload_csp_seen: false,
                script_preloads: Vec::new(),
                parser_image_loaders: Vec::new(),
            })),
            script_resources: HashMap::new(),
            render_blocking_scripts: HashMap::new(),
            prepared_classic_sources: HashMap::new(),
            async_scripts: Vec::new(),
            deferred_scripts: Vec::new(),
            running_async: false,
            remaining_script_tasks: None,
            document_started: false,
            synchronous_parser: false,
            parsing_finished: false,
            content_loaded: false,
            started_scripts: Rc::new(RefCell::new(Default::default())),
            dynamic_scripts: None,
            pending_host_errors,
        }
    }

    /// Required before a script-enabled parser reaches document completion.
    /// The low-level parser adapter has no alternate listener-dispatch path.

    pub fn InstallResourceFetcher(
        &mut self,
        page: Rc<document_resources::DocumentResourceFetcher>,
    ) -> io::Result<()> {
        if self.document_started {
            return Err(io::Error::other(
                "page resources must be installed before parsing",
            ));
        }
        if !page.OwnsDocument(&self.document) {
            return Err(io::Error::other(
                "page resources must own the parser document",
            ));
        }
        page.SetBaseURL(self.document.borrow().GetDocument().BaseURL());
        // LinkLoader's modulepreload reaches the Document's main-world
        // Modulator (preload_helper.cc ModulePreloadIfNeeded).
        page.SetModulator(&self.resources.borrow().modules);
        self.resources.borrow_mut().page = Some(page);
        Ok(())
    }

    pub fn SetRenderBlockingMediaEvaluator(&self, evaluator: Rc<dyn Fn(&str) -> bool>) {
        self.resources.borrow_mut().render_blocking_media_matches = evaluator;
    }

    pub fn StartedScripts(&self) -> crate::dynamic_scripts::StartedScripts {
        self.started_scripts.clone()
    }
    pub fn BeginTaskTurn(&mut self, nonblocking: bool) {
        self.remaining_script_tasks = nonblocking.then_some(1);
    }
    pub fn HasTaskBudget(&self) -> bool {
        self.remaining_script_tasks
            .is_none_or(|remaining| remaining != 0)
    }
    pub fn ConsumeTaskBudget(&mut self) {
        if let Some(remaining) = &mut self.remaining_script_tasks {
            *remaining = remaining.saturating_sub(1);
        }
    }
    pub fn InstallDynamicScripts(&mut self, dynamic: &Rc<DynamicScriptTasks>) -> io::Result<()> {
        if self.document_started {
            return Err(io::Error::other(
                "dynamic scripts must be installed before parsing",
            ));
        }
        if !dynamic.OwnsDocument(&self.document)
            || !dynamic.SharesStartedScripts(&self.started_scripts)
        {
            return Err(io::Error::other(
                "dynamic and parser scripts must share the persistent document and started-script registry",
            ));
        }
        dynamic.SetBaseURL(self.resources.borrow().base_url.clone());
        dynamic.SetModuleResources(self.resources.borrow().modules.clone());
        if let Some(source) = &self.pending_host_errors {
            dynamic.SetPendingHostErrors(source.clone());
        }
        self.resources.borrow_mut().dynamic = Some(Rc::downgrade(dynamic));
        self.dynamic_scripts = Some(dynamic.clone());
        Ok(())
    }

    pub fn ReportHostErrors(&self, client: &mut dyn ScriptLoadClient) {
        if let Some(source) = &self.pending_host_errors {
            for error in source() {
                client.DidReportScriptError(&error);
            }
        }
    }
    fn descriptor(
        &self,
        parser: Option<&mut DocumentParser<'_, '_>>,
        script: ParserScript,
    ) -> io::Result<ScriptDescriptor> {
        let read = |tree: &Document| {
            let node = tree
                .FindNodeById(script.node_id)
                .ok_or_else(|| io::Error::other("parser script node disappeared"))?;
            let element = tree.Node(node);
            let attribute = |name| {
                element
                    .FindAttribute(name)
                    .map_or_else(String::new, |a| a.value.clone())
            };
            let mut source = String::new();
            AppendText(tree, node, &mut source);
            let svg = element.IsElement("script", dom::persistent_document::DOMNamespace::kSVG);
            let svg_href = || {
                element
                    .FindAttribute("href")
                    .filter(|a| a.namespace_uri.is_empty())
                    .or_else(|| {
                        element.Attributes().iter().find(|a| {
                            a.local_name == "href"
                                && a.namespace_uri == "http://www.w3.org/1999/xlink"
                        })
                    })
                    .map_or_else(String::new, |a| a.value.clone())
            };
            Ok(ScriptDescriptor {
                is_script: element.IsHTMLElement("script") || svg,
                is_html_script: element.IsHTMLElement("script"),
                src: if svg { svg_href() } else { attribute("src") },
                script_type: attribute("type"),
                encoding: ClassicPendingScript::EncodingFor(tree, node),
                asynchronous: element.FindAttribute("async").is_some(),
                deferred: !svg && element.FindAttribute("defer").is_some(),
                blocking_render: !svg
                    && dom::render_blocking_resource_manager::HasRenderBlockingToken(&attribute(
                        "blocking",
                    )),
                nomodule: !svg && element.FindAttribute("nomodule").is_some(),
                referrer_policy: loader::network::ReferrerPolicy::FromString(&attribute(
                    "referrerpolicy",
                )),
                source,
            })
        };
        if let Some(parser) = parser {
            parser.WithDocument(|tree| read(tree))
        } else {
            read(self.document.borrow().GetDocument())
        }
    }
    // cpp: browser/browser.cc:1533-1551
    fn classic(descriptor: &ScriptDescriptor, runtime: &dyn JavaScriptRuntime) -> bool {
        let kind = descriptor
            .script_type
            .trim_matches(|c: char| matches!(c, ' ' | '\t'..='\r'))
            .to_ascii_lowercase();
        descriptor.is_script
            && matches!(
                kind.as_str(),
                "" | "text/javascript"
                    | "application/javascript"
                    | "text/ecmascript"
                    | "application/ecmascript"
            )
            && !(descriptor.nomodule && runtime.SupportsModules())
    }
    fn module(descriptor: &ScriptDescriptor, runtime: &dyn JavaScriptRuntime) -> bool {
        descriptor.is_script
            && runtime.SupportsModules()
            && descriptor
                .script_type
                .trim_matches(|c: char| matches!(c, ' ' | '\t'..='\r'))
                .eq_ignore_ascii_case("module")
    }
    // cpp: browser/browser.cc:1427-1439
    fn start_script(
        &mut self,
        script: ParserScript,
        descriptor: &ScriptDescriptor,
    ) -> io::Result<()> {
        let resources = self.resources.borrow();
        if resources.supports_modules
            && descriptor
                .script_type
                .trim_matches(|c: char| matches!(c, ' ' | '\t'..='\r'))
                .eq_ignore_ascii_case("module")
        {
            if descriptor.src.is_empty() {
                resources.modules.StartInlineScript(
                    script.node_id,
                    &descriptor.source,
                    &resources.current_url,
                    &resources.base_url,
                );
            } else {
                resources.modules.StartExternalScript(
                    script.node_id,
                    &ResolveUrl(&resources.base_url, &descriptor.src)?,
                    &resources.current_url,
                );
            }
            if descriptor.blocking_render
                && !self.render_blocking_scripts.contains_key(&script.node_id)
            {
                if let Some(manager) = &resources.render_blocking_manager {
                    if let Some(registration) = dom::render_blocking_resource_manager::ScriptRenderBlockingRegistration::Register(manager, dom::render_blocking_resource_manager::ScriptOwner(script.node_id), dom::render_blocking_resource_manager::ScriptRenderBlockingKind::Other) {
                        self.render_blocking_scripts.insert(script.node_id, registration);
                    }
                }
            }
            return Ok(());
        }
        if descriptor.src.is_empty()
            || self.script_resources.contains_key(&script.node_id)
            || self.prepared_classic_sources.contains_key(&script.node_id)
        {
            return Ok(());
        }
        let request = URLRequest {
            url: ResolveUrl(&resources.base_url, &descriptor.src)?,
            referrer: resources.current_url.clone(),
            referrer_policy: descriptor.referrer_policy,
            destination: RequestDestination::kScript,
            defer: if descriptor.asynchronous || descriptor.deferred {
                loader::network::RequestDefer::Lazy
            } else {
                loader::network::RequestDefer::None
            },
            ..Default::default()
        };
        browser_tracing::instant_with_text(
            "loading",
            "ParserScriptRequest",
            &request.url,
            &[
                ("script_node", script.node_id as f64),
                ("async", descriptor.asynchronous as u8 as f64),
                ("defer", descriptor.deferred as u8 as f64),
            ],
        );
        self.script_resources.insert(script.node_id, ClassicPendingScript {
            resource: resources.resources.Start(request),
            encoding: descriptor.encoding,
        });
        // HTMLScriptElement.cc445-454: parser-inserted classic scripts block
        // implicitly unless async/defer; explicit blocking=render also applies.
        if descriptor.is_html_script
            && (descriptor.blocking_render || (!descriptor.asynchronous && !descriptor.deferred))
        {
            if let Some(manager) = &resources.render_blocking_manager {
                if let Some(registration) = dom::render_blocking_resource_manager::ScriptRenderBlockingRegistration::Register(manager, dom::render_blocking_resource_manager::ScriptOwner(script.node_id), dom::render_blocking_resource_manager::ScriptRenderBlockingKind::ParserInsertedClassic) {
                    self.render_blocking_scripts.insert(script.node_id, registration);
                }
            }
        }
        Ok(())
    }
    // cpp: browser/browser.cc:1441-1451
    fn script_ready(&mut self, script: ParserScript, descriptor: &ScriptDescriptor) -> bool {
        let resources = self.resources.borrow();
        if resources.supports_modules
            && descriptor
                .script_type
                .trim_matches(|c: char| matches!(c, ' ' | '\t'..='\r'))
                .eq_ignore_ascii_case("module")
        {
            return resources.modules.ScriptReady(script.node_id);
        }
        self.script_resources
            .get_mut(&script.node_id)
            .is_none_or(|p| p.resource.Poll())
    }
    // cpp: ScriptStreamer / PendingScript::IsReady. Preparation may yield
    // while external classic source is compiled off the document owner. The
    // parser, async list and deferred list retain their existing ordering.
    fn prepared_script_ready(
        &mut self,
        script: ParserScript,
        descriptor: &ScriptDescriptor,
        runtime: &mut dyn JavaScriptRuntime,
        realm: &JavaScriptRealm,
    ) -> bool {
        if descriptor.src.is_empty() || !Self::classic(descriptor, runtime) {
            return self.script_ready(script, descriptor);
        }
        if !self.prepared_classic_sources.contains_key(&script.node_id) {
            if !self.script_ready(script, descriptor) {
                return false;
            }
            let source = self.script_source(script, descriptor);
            self.prepared_classic_sources.insert(script.node_id, source);
        }
        match self.prepared_classic_sources.get(&script.node_id).unwrap() {
            Ok((source, name)) => runtime.PrepareSharedClassicScript(realm, source, name),
            Err(_) => true, // run_script reports the existing resource failure.
        }
    }
    // cpp: browser/browser.cc:1453-1467
    fn run_async(
        &mut self,
        mut parser: Option<&mut DocumentParser<'_, '_>>,
        runtime: &mut dyn JavaScriptRuntime,
        realm: &JavaScriptRealm,
        client: &mut dyn ScriptLoadClient,
    ) -> io::Result<()> {
        if self.running_async {
            return Ok(());
        }
        self.running_async = true;
        let result = (|| {
            let mut index = 0;
            while index < self.async_scripts.len() && self.HasTaskBudget() {
                let script = self.async_scripts[index];
                let descriptor = self.descriptor(parser.as_deref_mut(), script)?;
                if !self.prepared_script_ready(script, &descriptor, runtime, realm) {
                    index += 1;
                    continue;
                }
                self.async_scripts.remove(index);
                self.run_script(
                    parser.as_deref_mut(),
                    script,
                    false,
                    false,
                    runtime,
                    realm,
                    client,
                )?;
            }
            Ok(())
        })();
        self.running_async = false;
        result
    }
    // cpp: browser/browser.cc:1469-1499
    fn script_source(
        &mut self,
        script: ParserScript,
        descriptor: &ScriptDescriptor,
    ) -> io::Result<ClassicSource> {
        if let Some(source) = self.prepared_classic_sources.remove(&script.node_id) {
            return source;
        }
        if descriptor.src.is_empty() {
            return Ok((
                descriptor.source.clone().into(),
                self.resources.borrow().current_url.clone(),
            ));
        }
        self.start_script(script, descriptor)?;
        if !self.script_ready(script, descriptor) {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "script is not ready",
            ));
        }
        let pending = self.script_resources.remove(&script.node_id).unwrap();
        pending.ConsumeSource(&self.started_scripts, || {
            ResolveUrl(&self.resources.borrow().base_url, &descriptor.src)
        })
    }
    // cpp: browser/browser.cc:1321-1354
    pub fn FinishStyleSheets(
        &mut self,
        mut parser: Option<&mut DocumentParser<'_, '_>>,
        runtime: &mut dyn JavaScriptRuntime,
        realm: &JavaScriptRealm,
        client: &mut dyn ScriptLoadClient,
    ) -> io::Result<()> {
        loop {
            let pending = self.resources.borrow_mut().styles.pop_front();
            let Some(pending) = pending else {
                break;
            };
            let _registration = pending.Registration();
            let loaded = match pending {
                PendingStyle::Parsed {
                    sheet,
                    base,
                    mut imports,
                    ..
                } => {
                    let page = self
                        .resources
                        .borrow()
                        .page
                        .clone()
                        .expect("parsed stylesheet imports require Page resources");
                    loop {
                        let poll = page.PollStyleSheetImportLoad(&mut imports);
                        for failure in poll.failures {
                            client.DidFailResource(&failure.url, &failure.error);
                        }
                        if poll.complete {
                            break;
                        }
                        self.run_async(parser.as_deref_mut(), runtime, realm, client)?;
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    Ok((sheet, base, true))
                }
                PendingStyle::Inline {
                    node,
                    base,
                    sheet,
                    metadata,
                    ..
                } => {
                    let read = |tree: &Document| {
                        let index = tree
                            .FindNodeById(node)
                            .expect("inline style node retained in arena");
                        let mut css = String::new();
                        AppendText(tree, index, &mut css);
                        let mut sheet = style::mutation::ParseCSSWithBaseIn(&css, &base, tree.StyleSheetAllocators());
                        sheet.owner_node_id = node;
                        sheet
                    };
                    let mut sheet = if let Some(sheet) = sheet {
                        sheet
                    } else if let Some(parser) = parser.as_deref_mut() {
                        parser.WithDocument(|tree| read(tree))
                    } else {
                        read(self.document.borrow().GetDocument())
                    };
                    metadata.Apply(&mut sheet);
                    Ok((sheet, base, false))
                }
                PendingStyle::External {
                    url,
                    mut resource,
                    metadata,
                    ..
                } => {
                    while !resource.Poll() {
                        self.run_async(parser.as_deref_mut(), runtime, realm, client)?;
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    match RequireResponse(resource.TakeResult()).and_then(|response| {
                        let base = if response.final_url.is_empty() {
                            url.clone()
                        } else {
                            response.final_url.clone()
                        };
                        let css = DecodeText(&response)?;
                        let mut sheet = self.resources.borrow().ParseStyleSheet(&css, &base);
                        metadata.Apply(&mut sheet);
                        Ok((sheet, base, false))
                    }) {
                        Ok(loaded) => Ok(loaded),
                        Err(error) => {
                            client.DidFailResource(&url, &error.to_string());
                            Err(error)
                        }
                    }
                }
            };
            if let Ok((mut sheet, base, imports_complete)) = loaded {
                let page = self.resources.borrow().page.clone();
                if !imports_complete {
                    if let Some(page) = &page {
                        let mut imports = page.StartStyleSheetImportLoad(&sheet, &base)?;
                        if !imports.IsComplete() {
                            CommitLoadingStyleSheet(
                                page,
                                &self.document,
                                parser.as_deref_mut(),
                                &sheet,
                                &base,
                            )?;
                        }
                        loop {
                            let poll = page.PollStyleSheetImportLoad(&mut imports);
                            for failure in poll.failures {
                                client.DidFailResource(&failure.url, &failure.error);
                            }
                            if poll.complete {
                                break;
                            }
                            self.run_async(parser.as_deref_mut(), runtime, realm, client)?;
                            std::thread::sleep(Duration::from_millis(1));
                        }
                    }
                }
                if page.is_none() {
                    ResolveCSSStyleSheetURLs(&mut sheet, &base)?;
                }
                let apply = |tree: &mut Document| {
                    if let Some(page) = page {
                        page.AddParsedStyleSheetToDocument(tree, sheet, &base)?;
                    } else {
                        tree.AppendStyleSheet(sheet);
                    }
                    Ok::<_, io::Error>(())
                };
                if let Some(parser) = parser.as_deref_mut() {
                    parser.WithDocument(apply)?;
                } else {
                    apply(self.document.borrow_mut().GetDocumentMut())?;
                }
                client.DidApplyStyleSheet(&base);
            }
        }
        Ok(())
    }
    // cpp: browser/browser.cc:1615-1643
    fn run_script(
        &mut self,
        mut parser: Option<&mut DocumentParser<'_, '_>>,
        script: ParserScript,
        wait_styles: bool,
        parser_blocking: bool,
        runtime: &mut dyn JavaScriptRuntime,
        realm: &JavaScriptRealm,
        client: &mut dyn ScriptLoadClient,
    ) -> io::Result<()> {
        if !(parser_blocking && self.synchronous_parser) {
            self.ConsumeTaskBudget();
        }
        self.started_scripts.borrow_mut().insert(script.node_id);
        let descriptor = self.descriptor(parser.as_deref_mut(), script)?;
        self.start_script(script, &descriptor)?;
        if wait_styles {
            self.FinishStyleSheets(parser.as_deref_mut(), runtime, realm, client)?;
        }
        // PendingScript::ExecuteScriptBlock removes the original render blocker
        // before any compilation/resource error or JavaScript execution.
        self.render_blocking_scripts.remove(&script.node_id);
        let descriptor = self.descriptor(parser.as_deref_mut(), script)?;
        let module_source = if Self::module(&descriptor, runtime) {
            // No resources borrow survives into the element's listeners.
            let module = self.resources.borrow().modules.ScriptModule(script.node_id);
            match module {
                Ok(module) => Some(module),
                Err(document_resources::ModuleLoadError::Compilation(error)) => {
                    client.DidReportScriptError(&error);
                    // A module script whose record holds a parse error is
                    // still a script: RunScript reports it and an external
                    // one fires load (pending_script.cc:336-338).
                    if !descriptor.src.is_empty() {
                        self.DispatchScriptElementEvent(
                            parser.as_deref_mut(),
                            script,
                            "load",
                            runtime,
                            realm,
                            client,
                        );
                    }
                    return Ok(());
                }
                Err(document_resources::ModuleLoadError::Resource { url, message }) => {
                    client.DidFailResource(&url, &message);
                    // PendingScript::ExecuteScriptBlockInternal
                    // (pending_script.cc:233-238): a null script fires error.
                    self.DispatchScriptElementEvent(
                        parser.as_deref_mut(),
                        script,
                        "error",
                        runtime,
                        realm,
                        client,
                    );
                    return Ok(());
                }
            }
        } else {
            None
        };
        let (source, source_name) = if let Some(module) = &module_source {
            (module.source.clone().into(), module.url.clone())
        } else {
            match self.script_source(script, &descriptor) {
                Ok(source) => source,
                Err(error) => {
                    self.script_resources.remove(&script.node_id);
                    let url = if descriptor.src.is_empty() {
                        self.resources.borrow().current_url.clone()
                    } else {
                        ResolveUrl(&self.resources.borrow().base_url, &descriptor.src)
                            .unwrap_or_else(|_| descriptor.src.clone())
                    };
                    client.DidFailResource(&url, &error.to_string());
                    // ClassicPendingScript::GetSource returns null for
                    // kErrorOccurred (classic_pending_script.cc:554-560), and
                    // PendingScript::ExecuteScriptBlockInternal
                    // (pending_script.cc:233-238) fires error, never load,
                    // without evaluating.
                    self.DispatchScriptElementEvent(
                        parser.as_deref_mut(),
                        script,
                        "error",
                        runtime,
                        realm,
                        client,
                    );
                    return Ok(());
                }
            }
        };
        // Re-read type after waits, as RunScript does before Evaluate.
        let current = self.descriptor(parser.as_deref_mut(), script)?;
        let module = Self::module(&current, runtime);
        if !Self::classic(&current, runtime) && !module {
            self.bindings.borrow_mut().SetCurrentScript(0);
            runtime.PerformMicrotaskCheckpoint();
            for error in runtime.TakePendingExceptions(realm) {
                client.DidReportScriptError(&error);
            }
            return Ok(());
        }
        if !self
            .started_scripts
            .borrow_mut()
            .ClaimExecution(script.node_id)
        {
            return Ok(());
        }
        let started = browser_tracing::profile_input()
            .then(std::time::Instant::now);
        // The realm's Modulator serves import() from classic scripts too.
        let modulator: Rc<dyn JavaScriptModuleResolver> = self.resources.borrow().modules.clone();
        runtime.EnsureModuleResolver(realm, modulator);
        let result = if module {
            let modules = self.resources.borrow().modules.clone();
            self.tasks.ExecuteModule(
                parser.as_deref_mut(),
                script,
                module_source.as_ref().unwrap().module.as_ref().unwrap(),
                &source_name,
                modules.ResolverForScript(script.node_id),
                !current.src.is_empty(),
                runtime,
                realm,
                &mut |error| client.DidReportScriptError(error),
            )
        } else if parser_blocking {
            self.tasks.ExecuteClassic(
                parser
                    .as_deref_mut()
                    .expect("blocking script requires parser"),
                script,
                Some(&source),
                &source_name,
                runtime,
                realm,
                &mut |error| client.DidReportScriptError(error),
            )
        } else {
            self.tasks.ExecuteNonBlocking(
                parser.as_deref_mut(),
                script,
                &source,
                &source_name,
                !current.src.is_empty(),
                runtime,
                realm,
                &mut |error| client.DidReportScriptError(error),
            )
        };
        if let Some(started) = started {
            eprintln!(
                "parser-script-profile id={} source={source_name:?} bytes={} module={module} ms={:.3} exception={:?}",
                script.node_id,
                source.len(),
                started.elapsed().as_secs_f64() * 1000.0,
                result
                    .exception
                    .as_ref()
                    .map(|exception| &exception.message)
            );
        }
        client.DidExecuteScript(script, &source_name, result.Succeeded());
        self.ReportHostErrors(client);
        // PendingScript::ExecuteScriptBlockInternal (pending_script.cc:
        // 336-338): a script from an external file fires load at its element
        // after it ran.
        if !current.src.is_empty() {
            self.DispatchScriptElementEvent(parser, script, "load", runtime, realm, client);
        }
        Ok(())
    }
    /// ScriptElementBase::DispatchErrorEvent / DispatchLoadEvent
    /// (HTMLScriptElement: DispatchEvent(*Event::Create(kError|kLoad)),
    /// html_script_element.cc:422-430), as
    /// PendingScript::ExecuteScriptBlockInternal (pending_script.cc:233-238,
    /// 336-338) fires them on a parser-inserted script: a simple, non-bubbling
    /// event dispatched along the element's EventPath (capture listeners on
    /// the Document and ancestors see it). While the parser owns the arena
    /// the Document is lent back to the DOM owner for the listeners, as
    /// script execution does.
    fn DispatchScriptElementEvent(
        &self,
        parser: Option<&mut DocumentParser<'_, '_>>,
        script: ParserScript,
        name: &str,
        runtime: &mut dyn JavaScriptRuntime,
        realm: &JavaScriptRealm,
        client: &mut dyn ScriptLoadClient,
    ) {
        let mut dispatch = || {
            let event = self.bindings.borrow().CreateLifecycleEvent(name);
            if let Some(event) = DOMJavaScriptBindings::DispatchNativeDOMEvent(
                &self.bindings,
                event,
                script.node_id,
                runtime,
                realm,
            ) {
                // A Window without a frame Interaction (the standalone
                // parser adapter) has no EventDispatcher: the listeners at
                // the element only.
                self.bindings.borrow().PrepareLifecycleEventInvocation(
                    &event,
                    EventPhase::kAtTarget,
                    false,
                );
                DOMJavaScriptBindings::DispatchEventListeners(
                    &self.bindings,
                    &EventListenerInvocation {
                        event: &event,
                        target_node_id: script.node_id,
                        current_target_node_id: script.node_id,
                        phase: EventPhase::kAtTarget,
                        capture_listeners: false,
                        focused_node_id: None,
                    },
                    runtime,
                    realm,
                    &mut |error| {
                        self.ReportHostErrors(client);
                        client.DidReportScriptError(error);
                    },
                );
                self.bindings.borrow().FinishLifecycleEvent(&event);
            }
            runtime.PerformMicrotaskCheckpoint();
            for error in runtime.TakePendingExceptions(realm) {
                client.DidReportScriptError(&error);
            }
            self.ReportHostErrors(client);
        };
        if let Some(parser) = parser {
            let document = self.document.clone();
            parser.WithDocument(|tree| DOM::WithDocument(&document, tree, dispatch));
        } else {
            dispatch();
        }
    }
    // cpp: browser/browser.cc:1501-1532
    pub fn DispatchLifecycleEvent(
        &mut self,
        kind: LifecycleEventType,
        runtime: &mut dyn JavaScriptRuntime,
        realm: &JavaScriptRealm,
        client: &mut dyn ScriptLoadClient,
    ) {
        let tree = self.document.borrow();
        let root = tree.GetDocument().Node(tree.GetDocument().Root()).Id();
        drop(tree);
        // Document lifecycle dispatch owns one Blink Event across every
        // listener phase. Open keeps the current parser runtime, while WebAPI
        // supplies the embedding clock used by the native Interaction owner.
        let event = self
            .bindings
            .borrow()
            .CreateLifecycleEvent(kind.EventTypeName());
        let bubbles = event.borrow().BaseEvent().bubbles();
        let mut propagation_stopped = false;
        let mut immediate_propagation_stopped = false;
        let mut dispatch = |current,
                            phase,
                            capture,
                            runtime: &mut dyn JavaScriptRuntime,
                            client: &mut dyn ScriptLoadClient| {
            self.bindings
                .borrow()
                .PrepareLifecycleEventInvocation(&event, phase, capture);
            let result = DOMJavaScriptBindings::DispatchEventListeners(
                &self.bindings,
                &EventListenerInvocation {
                    event: &event,
                    target_node_id: root,
                    current_target_node_id: current,
                    phase,
                    capture_listeners: capture,
                    focused_node_id: None,
                },
                runtime,
                realm,
                &mut |error| {
                    self.ReportHostErrors(client);
                    client.DidReportScriptError(error);
                },
            );
            self.ReportHostErrors(client);
            propagation_stopped |= result.stop_propagation;
            immediate_propagation_stopped |= result.stop_immediate_propagation;
            (propagation_stopped, immediate_propagation_stopped)
        };
        if kind == LifecycleEventType::kLoad {
            let (_, immediate) = dispatch(0, EventPhase::kAtTarget, true, runtime, client);
            if !immediate {
                dispatch(0, EventPhase::kAtTarget, false, runtime, client);
            }
        } else {
            let (mut stopped, _) = dispatch(0, EventPhase::kCapturing, true, runtime, client);
            if !stopped {
                let (after_capture, immediate) =
                    dispatch(root, EventPhase::kAtTarget, true, runtime, client);
                stopped = after_capture;
                if !immediate {
                    stopped = dispatch(root, EventPhase::kAtTarget, false, runtime, client).0;
                }
            }
            if bubbles && !stopped {
                dispatch(0, EventPhase::kBubbling, false, runtime, client);
            }
        }
        self.bindings.borrow().FinishLifecycleEvent(&event);
        runtime.PerformMicrotaskCheckpoint();
        for error in runtime.TakePendingExceptions(realm) {
            client.DidReportScriptError(&error);
        }
        self.ReportHostErrors(client);
        if kind == LifecycleEventType::kLoad {
            // Drop only speculative compiler ownership, never an adopted
            // PendingScript. The fetcher's ordinary response cache remains.
            self.resources.borrow_mut().script_preloads.clear();
            self.started_scripts.borrow_mut().preloads.clear();
            runtime.ClearUnusedClassicPreloads(realm);
        }
        client.DidDispatchLifecycleEvent(kind.EventTypeName());
    }
    pub fn BeginDocumentLoader(
        &mut self,
        loader: &mut dyn DocumentParserDriver,
        runtime: &dyn JavaScriptRuntime,
    ) -> io::Result<()> {
        if self.document_started {
            return Err(io::Error::other("document has already been built"));
        }
        self.synchronous_parser = loader.ForcesSynchronousParsing();
        self.resources.borrow_mut().supports_modules = runtime.SupportsModules();
        let mut host = ParserHost(self.resources.clone());
        loader.EnablePreloadScanning(true);
        loader.BeginParsing(self.document.borrow_mut().GetDocumentMut(), &mut host)?;
        self.document_started = true;
        Ok(())
    }
    /// The arena is returned to Page after every bounded loading turn, including
    /// script waits and unwinds. Script adapters may temporarily expose it to JS.
    pub fn PumpDocumentLoader(
        &mut self,
        loader: &mut dyn DocumentParserDriver,
        budget: loader::document_loader::DocumentLoadBudget,
        runtime: &mut dyn JavaScriptRuntime,
        realm: &JavaScriptRealm,
        client: &mut dyn ScriptLoadClient,
    ) -> io::Result<loader::document_loader::DocumentLoadProgress> {
        if self.remaining_script_tasks.is_none() {
            self.PumpModules(runtime, realm, 16);
        }
        self.resources.borrow_mut().preloads.Poll();
        self.PollScriptPreloads(runtime, realm);
        PollParserStyleSheets(&self.resources, &self.document, None, client)?;
        let mut arena = ParserArena::Take(self.document.clone());
        let mut host = ParserHost(self.resources.clone());
        let progress = loader.Pump(arena.owner.GetDocumentMut(), &mut host, budget)?;
        if progress.parser_made_progress {
            // The feed has released its exclusive parser borrow. Return this
            // same arena to the embedding for its synchronous DOM lifecycle
            // effects before any ready async or parser-blocking script runs.
            DOM::WithDocument(&self.document, arena.owner.GetDocumentMut(), || {
                FlushParserImageLoaders(&self.resources, &self.document)?;
                client.DidPumpParserWithRuntime(runtime, realm);
                Ok::<_, io::Error>(())
            })?;
        }
        loader.RunParserTask(arena.owner.GetDocumentMut(), &mut host, &mut |parser| {
            // Reserve executable parser scripts before async JS can mutate the
            // waiting element. Unsupported script types remain unstarted.
            if let Some(script)=progress.parser.script {
                let descriptor=self.descriptor(Some(parser),script)?;
                if Self::classic(&descriptor,runtime) || Self::module(&descriptor,runtime) {
                    self.started_scripts.borrow_mut().insert(script.node_id);
                }
            }
            // Force-synchronous tokenizer pumping is not a ScriptRunner task.
            // Ready async scripts stay on their independent task source.
            if !self.synchronous_parser { self.run_async(Some(parser), runtime, realm, client)?; }
            // An async script is a separate ScriptRunner task. Leave the
            // resident parser paused if this turn already ran that task.
            if !self.synchronous_parser && !self.HasTaskBudget() { return Ok::<_, io::Error>(()); }
            if progress.parser.status == HTMLParserStatus::kWaitingForScript {
                if let Some(script) = progress.parser.script {
                    let descriptor = self.descriptor(Some(parser), script)?;
                    let module = Self::module(&descriptor, runtime);
                    if descriptor.is_script && descriptor.script_type.trim_matches(|c: char| matches!(c, ' ' | '\t'..='\r')).eq_ignore_ascii_case("importmap") {
                        let resources = self.resources.borrow();
                        if let Err(message) = resources.modules.ProcessImportMap(&descriptor.source, &resources.base_url) {
                            client.DidReportScriptError(&JavaScriptException {
                                kind: javascript::javascript_runtime::JavaScriptExceptionKind::kSyntaxError,
                                message: message.into(), source_name: resources.current_url.clone(), ..Default::default()
                            });
                        }
                    } else if Self::classic(&descriptor, runtime) || module {
                        self.start_script(script, &descriptor)?;
                        if (module || !descriptor.src.is_empty()) && descriptor.asynchronous {
                            self.started_scripts.borrow_mut().insert(script.node_id);
                            self.async_scripts.push(script);
                        } else if module || (!descriptor.src.is_empty() && descriptor.deferred) {
                            self.started_scripts.borrow_mut().insert(script.node_id);
                            self.deferred_scripts.push(script);
                        } else {
                            let styles_ready = PollParserStyleSheets(&self.resources, &self.document, Some(parser), client)?;
                            // Preserve the existing short-circuit readiness policy.
                            let script_ready = styles_ready && self.prepared_script_ready(script, &descriptor, runtime, realm);
                            browser_tracing::instant_with_text("loading", "ParserScriptReadiness", &descriptor.src, &[
                                ("script_node", script.node_id as f64),
                                ("styles_ready", styles_ready as u8 as f64),
                                ("script_ready_checked", styles_ready as u8 as f64),
                                ("script_ready", script_ready as u8 as f64),
                                ("external", (!descriptor.src.is_empty()) as u8 as f64),
                                ("pending_sheets", self.resources.borrow().styles.len() as f64),
                            ]);
                            if !script_ready { return Ok::<_, io::Error>(()); }
                            self.run_script(Some(parser), script, false, true, runtime, realm, client)?;
                        }
                    } else { client.DidSkipScript(script, &descriptor.script_type); }
                }
                parser.ResumeAfterScript();
            }
            Ok::<_, io::Error>(())
        })?;
        drop(arena);
        PollParserStyleSheets(&self.resources, &self.document, None, client)?;
        Ok(progress)
    }
    // ScriptResource::ResponseBodyReceived (script_resource.cc:463-491).
    // Our worker accepts complete decoded sources. Start it at resource
    // completion, without creating a script element, blocker or execution task.
    fn PollScriptPreloads(&self, runtime: &mut dyn JavaScriptRuntime, realm: &JavaScriptRealm) {
        let ready = {
            let mut resources = self.resources.borrow_mut();
            resources.script_preloads.extract_if(.., |(pending, _)| pending.resource.Poll())
                .collect::<Vec<_>>()
        };
        for (pending, url) in ready {
            let key = (pending.resource.Identity(), pending.encoding);
            if let Ok((source, name)) = pending.TakeSource(|| Ok(url)) {
                runtime.PreloadClassicScript(realm, &source, &name);
                self.started_scripts.borrow_mut().preloads.insert(key, (source, name));
            }
        }
    }

    pub fn PumpModules(
        &self,
        runtime: &mut dyn JavaScriptRuntime,
        realm: &JavaScriptRealm,
        budget: usize,
    ) -> usize {
        let modules = self.resources.borrow().modules.clone();
        runtime.EnsureModuleResolver(realm, modules.clone());
        modules.Pump(runtime, realm, budget)
    }
    pub fn HasPendingDynamicScripts(&self) -> bool {
        self.resources
            .borrow()
            .dynamic
            .as_ref()
            .and_then(|d| d.upgrade())
            .is_some_and(|dynamic| dynamic.PendingLoads() != 0)
    }
    pub fn StopModuleLoading(&self) {
        self.resources.borrow().modules.StopLoading();
    }
    pub fn HasPendingStyleSheets(&self) -> bool {
        !self.resources.borrow().styles.is_empty()
    }
    pub fn HasPendingRenderBlockingStyleSheets(&self) -> bool {
        self.resources
            .borrow()
            .styles
            .iter()
            .any(|style| match style {
                PendingStyle::Inline {
                    render_blocking, ..
                }
                | PendingStyle::External {
                    render_blocking, ..
                }
                | PendingStyle::Parsed {
                    render_blocking, ..
                } => *render_blocking,
            })
    }
    pub fn DidBeginRendering(&self) {
        self.resources.borrow_mut().rendering_has_begun = true;
    }
    /// Page invokes this after the parser is done; it never waits on a deferred
    /// or asynchronous script. DOMContentLoaded precedes image/font completion.
    pub fn PollParsingCompletion(
        &mut self,
        runtime: &mut dyn JavaScriptRuntime,
        realm: &JavaScriptRealm,
        client: &mut dyn ScriptLoadClient,
    ) -> io::Result<bool> {
        self.PollScriptPreloads(runtime, realm);
        let parser_detached = self
            .document
            .borrow()
            .GetDocument()
            .GetDocumentParser()
            .is_none();
        if parser_detached {
            // HTMLParserScriptRunner::Detach discards parser-blocking/defer
            // work. The independent ScriptRunner's async scripts still run.
            self.deferred_scripts.clear();
            self.parsing_finished = true;
            self.content_loaded = true;
            self.run_async(None, runtime, realm, client)?;
            return Ok(self.async_scripts.is_empty() && !self.HasPendingStyleSheets());
        }
        if self.synchronous_parser && !self.content_loaded {
            return self.PollSynchronousParsingCompletion(runtime, realm, client);
        }
        if !self.HasTaskBudget() {
            return Ok(false);
        }
        if self.remaining_script_tasks.is_none() {
            self.PumpModules(runtime, realm, 16);
        }
        if !self.parsing_finished {
            self.parsing_finished = true;
            self.bindings
                .borrow_mut()
                .SetReadyState("interactive".into());
            self.DispatchLifecycleEvent(LifecycleEventType::kReadyStateChange, runtime, realm, client);
            if self.remaining_script_tasks.is_some() {
                self.ConsumeTaskBudget();
                self.resources.borrow().resources.Context().RequestWake();
                return Ok(false);
            }
        }
        self.run_async(None, runtime, realm, client)?;
        if !self.HasTaskBudget() {
            return Ok(false);
        }
        let had_pending_styles = self.HasPendingStyleSheets();
        if !PollParserStyleSheets(&self.resources, &self.document, None, client)? {
            return Ok(false);
        }
        if had_pending_styles {
            // A stylesheet completion is its own event-loop task in Blink.
            // End this turn after publishing the newly active sheets so Page
            // receives a rendering opportunity before the next deferred
            // script task. Running that script inline here can turn a slow
            // script into a blank first paint even though all render-blocking
            // CSS is ready.
            self.ConsumeTaskBudget();
            self.resources.borrow().resources.Context().RequestWake();
            return Ok(false);
        }
        // HTMLParserScriptRunner::ExecuteScriptsWaitingForParsing
        // (html_parser_script_runner.cc:425-515) waits for blocking sheets
        // and each deferred script in order. Parsing can finish before the
        // first paint, including when a hidden Page receives no BeginFrames.
        let mut remaining = 16;
        let mut ran_deferred = false;
        while !self.deferred_scripts.is_empty() && remaining > 0 && self.HasTaskBudget() {
            let script = self.deferred_scripts[0];
            let descriptor = self.descriptor(None, script)?;
            if !self.prepared_script_ready(script, &descriptor, runtime, realm) {
                return Ok(false);
            }
            self.deferred_scripts.remove(0);
            self.run_script(None, script, false, false, runtime, realm, client)?;
            ran_deferred = true;
            remaining -= 1;
        }
        if !self.deferred_scripts.is_empty() {
            if ran_deferred {
                self.resources.borrow().resources.Context().RequestWake();
            }
            return Ok(false);
        }
        if !self.HasTaskBudget() {
            // SeparateDeferModuleScriptTasks runs the final deferred/module
            // script in its own task, then lets the parser continue toward
            // DOMContentLoaded. Our one-script task allowance is consumed by
            // that final script, so queue the continuation just as we do while
            // more deferred scripts remain. Without this wake a coalesced
            // worker/network wake can drain at the last script and leave an
            // otherwise complete document permanently loading.
            if ran_deferred {
                self.resources.borrow().resources.Context().RequestWake();
            }
            return Ok(false);
        }
        if !self.content_loaded {
            self.ConsumeTaskBudget();
            self.FinishParsingAndDispatchDOMContentLoaded(runtime, realm, client);
            // HTMLParserScriptRunner's stable deferred-task mode returns to
            // the event loop; document load is checked on a later Page turn.
            if self.remaining_script_tasks.is_some() {
                self.resources.borrow().resources.Context().RequestWake();
                return Ok(false);
            }
        }
        Ok(self.async_scripts.is_empty() && !self.HasPendingStyleSheets())
    }
    /// DocumentLoader.cc3519-3523 / HTMLParserScriptRunner.cc456-526.
    /// A synchronous parser does not yield for the embedding's script budget
    /// or an unrelated ready async script. Deferred/module
    /// scripts retain their own source one-script-per-task feature branch.
    fn PollSynchronousParsingCompletion(
        &mut self,
        runtime: &mut dyn JavaScriptRuntime,
        realm: &JavaScriptRealm,
        client: &mut dyn ScriptLoadClient,
    ) -> io::Result<bool> {
        if self.remaining_script_tasks.is_none() {
            self.PumpModules(runtime, realm, 16);
        }
        if !self.parsing_finished {
            self.parsing_finished = true;
            self.bindings
                .borrow_mut()
                .SetReadyState("interactive".into());
            self.DispatchLifecycleEvent(LifecycleEventType::kReadyStateChange, runtime, realm, client);
        }
        if !PollParserStyleSheets(&self.resources, &self.document, None, client)? {
            return Ok(false);
        }
        while !self.deferred_scripts.is_empty() {
            let script = self.deferred_scripts[0];
            let descriptor = self.descriptor(None, script)?;
            if !self.prepared_script_ready(script, &descriptor, runtime, realm) {
                return Ok(false);
            }
            self.deferred_scripts.remove(0);
            self.run_script(None, script, false, false, runtime, realm, client)?;
            if foundation::RuntimeEnabledFeatures::SeparateDeferModuleScriptTasksEnabled()
                && !self.deferred_scripts.is_empty()
            {
                self.resources.borrow().resources.Context().RequestWake();
                return Ok(false);
            }
        }
        self.FinishParsingAndDispatchDOMContentLoaded(runtime, realm, client);
        if !self.async_scripts.is_empty() {
            self.resources.borrow().resources.Context().RequestWake();
        }
        Ok(self.async_scripts.is_empty() && !self.HasPendingStyleSheets())
    }
    /// Document::FinishedParsing cc8018-8063. Both synchronization policies
    /// use this one source dispatch/lifetime sequence.
    fn FinishParsingAndDispatchDOMContentLoaded(
        &mut self,
        runtime: &mut dyn JavaScriptRuntime,
        realm: &JavaScriptRealm,
        client: &mut dyn ScriptLoadClient,
    ) {
        self.content_loaded = true;
        let parser = self.document.borrow().GetDocument().GetDocumentParser();
        if let Some(parser) = parser.filter(|parser| !parser.IsDetached()) {
            // NotifyParserStopped invokes original parser clients. Do not
            // retain a DOM RefCell borrow across their synchronous reentry.
            parser.StopParsing();
        }
        self.document.borrow().GetDocument().SetParsingState(
            dom::document_parser_lifecycle::DocumentParsingState::InDOMContentLoaded,
        );
        self.DispatchLifecycleEvent(LifecycleEventType::kDOMContentLoaded, runtime, realm, client);
        if self.document.borrow().GetDocument().IsActive() {
            browser_tracing::timeline::mark("MarkDOMContent");
        }
        self.document
            .borrow()
            .GetDocument()
            .SetParsingState(dom::document_parser_lifecycle::DocumentParsingState::Finished);
    }
    // cpp: browser/browser.cc:1646-1681
    pub fn ParseDocument(
        &mut self,
        source: &str,
        input_chunk_size: usize,
        parser_token_budget: usize,
        runtime: &mut dyn JavaScriptRuntime,
        realm: &JavaScriptRealm,
        client: &mut dyn ScriptLoadClient,
    ) -> io::Result<()> {
        // Standalone parsing has no frame to supply a resident document.
        let mut loader =
            loader::default_document_loader_engine(self.resources.borrow().resources.clone());
        self.ParseDocumentWithLoader(
            &mut *loader,
            source,
            input_chunk_size,
            parser_token_budget,
            runtime,
            realm,
            client,
        )
    }
    pub fn ParseDocumentWithLoader(
        &mut self,
        document_loader: &mut dyn DocumentParserDriver,
        source: &str,
        input_chunk_size: usize,
        parser_token_budget: usize,
        runtime: &mut dyn JavaScriptRuntime,
        realm: &JavaScriptRealm,
        client: &mut dyn ScriptLoadClient,
    ) -> io::Result<()> {
        if parser_token_budget == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "parser budgets must be positive",
            ));
        }
        self.BeginDocumentLoader(document_loader, runtime)?;
        let budget = loader::document_loader::DocumentLoadBudget {
            body_bytes: input_chunk_size.max(1),
            parser_tokens: parser_token_budget,
        };
        let mut offset = 0;
        while offset < source.len() {
            let end = UTF8ChunkEnd(source, offset, input_chunk_size);
            document_loader.Append(&source[offset..end])?;
            offset = end;
            loop {
                let result =
                    self.PumpDocumentLoader(document_loader, budget, runtime, realm, client)?;
                if matches!(
                    result.parser.status,
                    HTMLParserStatus::kNeedMoreInput | HTMLParserStatus::kFinished
                ) {
                    break;
                }
                if result.parser.status == HTMLParserStatus::kWaitingForScript {
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
        }
        document_loader.FinishInput()?;
        while document_loader.Status() != loader::document_loader::DocumentLoaderStatus::kFinished {
            self.PumpDocumentLoader(document_loader, budget, runtime, realm, client)?;
        }
        while !self.PollParsingCompletion(runtime, realm, client)? {
            std::thread::sleep(Duration::from_millis(1));
        }

        Ok(())
    }
}

pub(super) fn SuppliedBudget(
    chunk_size: usize,
    token_budget: usize,
) -> io::Result<loader::document_loader::DocumentLoadBudget> {
    if token_budget == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "parser budgets must be positive",
        ));
    }
    if chunk_size == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "input chunk size must be positive",
        ));
    }
    Ok(loader::document_loader::DocumentLoadBudget {
        body_bytes: chunk_size,
        parser_tokens: token_budget,
    })
}

/// Keep the same UTF-8 chunk boundaries and EOF protocol for both scriptless hosts.
pub(super) fn PumpSuppliedHTML(
    document_loader: &mut dyn DocumentParserDriver,
    source: &str,
    budget: loader::document_loader::DocumentLoadBudget,
    pump: &mut dyn FnMut(
        &mut dyn DocumentParserDriver,
        loader::document_loader::DocumentLoadBudget,
    ) -> io::Result<loader::document_loader::DocumentLoadProgress>,
) -> io::Result<()> {
    let mut offset = 0;
    while offset < source.len() {
        let end = UTF8ChunkEnd(source, offset, budget.body_bytes);
        document_loader.Append(&source[offset..end])?;
        offset = end;
        loop {
            let result = pump(document_loader, budget)?;
            if matches!(
                result.parser.status,
                HTMLParserStatus::kNeedMoreInput | HTMLParserStatus::kFinished
            ) {
                break;
            }
        }
    }
    document_loader.FinishInput()?;
    while document_loader.Status() != loader::document_loader::DocumentLoaderStatus::kFinished {
        pump(document_loader, budget)?;
    }

    Ok(())
}

/// HTML resource discovery and stylesheet application when script execution
/// is disabled. Parsing itself stays in the resident DocumentLoader.
// cpp: browser/browser.cc:852-892,1533-1580,1646-1727
pub struct ParserResourceDiscovery {
    document: Rc<RefCell<DOM>>,
    resources: Rc<RefCell<ParserResources>>,
    import_map: HashMap<Vec<u8>, Vec<u8>>,
}
impl ParserResourceDiscovery {
    pub fn new(
        document: Rc<RefCell<DOM>>,
        loader: Rc<RefCell<dyn URLLoader>>,
        page: Rc<document_resources::DocumentResourceFetcher>,
    ) -> Self {
        let resources = loader::fetch::resource_fetch_engine_with_transport(loader, String::new());
        Self::WithResourceEngine(document, resources, page)
    }

    pub fn WithResourceEngine(
        document: Rc<RefCell<DOM>>,
        resources: Rc<dyn IResourceFetchEngine>,
        page: Rc<document_resources::DocumentResourceFetcher>,
    ) -> Self {
        let modules = Rc::new(document_resources::ModuleResources::WithResourceEngine(
            resources.clone(),
        ));
        let current_url = resources.Context().DocumentURL();
        let style_sheet_allocators = document.borrow().GetDocument().StyleSheetAllocators().clone();
        Self {
            document,
            resources: Rc::new(RefCell::new(ParserResources {
                style_sheet_allocators,
                render_blocking_manager: None,
                resources,
                current_url: current_url.clone(),
                base_url: current_url,
                base_seen: false,
                body_seen: false,
                rendering_has_begun: false,
                render_blocking_media_matches: Rc::new(|_| true),
                styles: VecDeque::new(),
                parsed_styles: HashMap::new(),
                page: Some(page),
                dynamic: None,
                modules,
                supports_modules: false,
                scripting: false,
                preloads: Default::default(),
                preload_csp_seen: false,
                script_preloads: Vec::new(),
                parser_image_loaders: Vec::new(),
            })),
            import_map: HashMap::new(),
        }
    }
    pub fn SetDocumentURL(&self, url: String) {
        let mut resources = self.resources.borrow_mut();
        resources.resources.Context().SetDocumentURL(url.clone());
        resources.current_url = url.clone();
        resources.base_url = url;
    }
    pub fn SetRenderBlockingMediaEvaluator(&self, evaluator: Rc<dyn Fn(&str) -> bool>) {
        self.resources.borrow_mut().render_blocking_media_matches = evaluator;
    }
    pub fn BeginDocumentLoader(&mut self, loader: &mut dyn DocumentParserDriver) -> io::Result<()> {
        let mut host = ParserHost(self.resources.clone());
        loader.EnablePreloadScanning(false);
        loader.BeginParsing(self.document.borrow_mut().GetDocumentMut(), &mut host)
    }
    pub fn PumpDocumentLoader(
        &mut self,
        loader: &mut dyn DocumentParserDriver,
        budget: loader::document_loader::DocumentLoadBudget,
        client: &mut dyn ScriptLoadClient,
    ) -> io::Result<loader::document_loader::DocumentLoadProgress> {
        self.resources.borrow_mut().preloads.Poll();
        PollParserStyleSheets(&self.resources, &self.document, None, client)?;
        let document = self.document.clone();
        let mut owner = document.borrow_mut();
        let mut host = ParserHost(self.resources.clone());
        let progress = loader.Pump(owner.GetDocumentMut(), &mut host, budget)?;
        // The embedding's parser effects may synchronously reborrow this
        // Document, including allocation-driven InputType initialization.
        drop(owner);
        if progress.parser_made_progress {
            FlushParserImageLoaders(&self.resources, &self.document)?;
            client.DidPumpParser();
        }
        if progress.parser.status == HTMLParserStatus::kWaitingForScript {
            let mut owner = document.borrow_mut();
            loader.RunParserTask(owner.GetDocumentMut(), &mut host, &mut |parser| {
                self.HandleParserScript(parser, progress.parser.script, client);
                parser.ResumeAfterScript();
                Ok(())
            })?;
        }
        PollParserStyleSheets(&self.resources, &self.document, None, client)?;
        Ok(progress)
    }
    pub fn HasPendingStyleSheets(&self) -> bool {
        !self.resources.borrow().styles.is_empty()
    }
    pub fn HasPendingRenderBlockingStyleSheets(&self) -> bool {
        self.resources
            .borrow()
            .styles
            .iter()
            .any(|style| match style {
                PendingStyle::Inline {
                    render_blocking, ..
                }
                | PendingStyle::External {
                    render_blocking, ..
                }
                | PendingStyle::Parsed {
                    render_blocking, ..
                } => *render_blocking,
            })
    }
    pub fn DidBeginRendering(&self) {
        self.resources.borrow_mut().rendering_has_begun = true;
    }
    pub fn PollStyleSheets(&mut self, client: &mut dyn ScriptLoadClient) -> io::Result<bool> {
        PollParserStyleSheets(&self.resources, &self.document, None, client)
    }
    fn HandleParserScript(
        &mut self,
        parser: &mut DocumentParser<'_, '_>,
        script: Option<ParserScript>,
        client: &mut dyn ScriptLoadClient,
    ) {
        if let Some(script) = script {
            let source = parser.WithDocument(|d| {
                let i = d.FindNodeById(script.node_id)?;
                let n = d.Node(i);
                let kind = n.FindAttribute("type").map_or("", |a| a.value.as_str());
                if !n.IsHTMLElement("script")
                    || !kind
                        .trim_matches(|c: char| matches!(c, ' ' | '\t'..='\r'))
                        .eq_ignore_ascii_case("importmap")
                {
                    return None;
                }
                let mut source = String::new();
                AppendText(d, i, &mut source);
                Some(source)
            });
            if let Some(source) = source {
                match loader::document_loader::ParseImportMap(source.as_bytes()) {
                    Ok(entries) => {
                        let resources = self.resources.borrow();
                        for (key, target) in entries {
                            if !target.is_empty() {
                                self.import_map.insert(
                                    key,
                                    loader::document_loader::ResolveModuleReference(
                                        resources.base_url.as_bytes(),
                                        &target,
                                    ),
                                );
                            }
                        }
                    }
                    Err(message) => client.DidReportScriptError(&JavaScriptException {
                        kind: javascript::javascript_runtime::JavaScriptExceptionKind::kSyntaxError,
                        message: message.into(),
                        source_name: self.resources.borrow().current_url.clone(),
                        ..Default::default()
                    }),
                }
            }
        }
    }
    pub fn ParseDocument(
        &mut self,
        document_loader: &mut dyn DocumentParserDriver,
        source: &str,
        chunk_size: usize,
        token_budget: usize,
        client: &mut dyn ScriptLoadClient,
    ) -> io::Result<()> {
        let budget = SuppliedBudget(chunk_size, token_budget)?;
        self.BeginDocumentLoader(document_loader)?;
        PumpSuppliedHTML(document_loader, source, budget, &mut |loader, budget| {
            self.PumpDocumentLoader(loader, budget, client)
        })
    }
    // cpp: browser/browser.cc:1321-1354
    pub fn FinishStyleSheets(&mut self, client: &mut dyn ScriptLoadClient) -> io::Result<()> {
        loop {
            let pending = self.resources.borrow_mut().styles.pop_front();
            let Some(pending) = pending else {
                return Ok(());
            };
            let _registration = pending.Registration();
            let (sheet, base, imports_complete) = match pending {
                PendingStyle::Parsed {
                    sheet,
                    base,
                    mut imports,
                    ..
                } => {
                    let page = self
                        .resources
                        .borrow()
                        .page
                        .clone()
                        .expect("parsed stylesheet imports require Page resources");
                    loop {
                        let poll = page.PollStyleSheetImportLoad(&mut imports);
                        for failure in poll.failures {
                            client.DidFailResource(&failure.url, &failure.error);
                        }
                        if poll.complete {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    (sheet, base, true)
                }
                PendingStyle::Inline {
                    node,
                    base,
                    sheet,
                    metadata,
                    ..
                } => {
                    let mut sheet = sheet.unwrap_or_else(|| {
                        let owner = self.document.borrow();
                        let d = owner.GetDocument();
                        let i = d.FindNodeById(node).expect("style remains in arena");
                        let mut css = String::new();
                        AppendText(d, i, &mut css);
                        let mut sheet = style::mutation::ParseCSSWithBaseIn(&css, &base, d.StyleSheetAllocators());
                        sheet.owner_node_id = node;
                        sheet
                    });
                    metadata.Apply(&mut sheet);
                    (sheet, base, false)
                }
                PendingStyle::External {
                    url,
                    mut resource,
                    metadata,
                    ..
                } => {
                    while !resource.Poll() {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    let loaded = RequireResponse(resource.TakeResult()).and_then(|r| {
                        let base = if r.final_url.is_empty() {
                            url.clone()
                        } else {
                            r.final_url.clone()
                        };
                        let css = DecodeText(&r)?;
                        let mut sheet = self.resources.borrow().ParseStyleSheet(&css, &base);
                        metadata.Apply(&mut sheet);
                        Ok((sheet, base))
                    });
                    match loaded {
                        Ok((sheet, base)) => (sheet, base, false),
                        Err(error) => {
                            client.DidFailResource(&url, &error.to_string());
                            continue;
                        }
                    }
                }
            };
            let page = self
                .resources
                .borrow()
                .page
                .clone()
                .expect("no-runtime page resources");
            if !imports_complete {
                let mut imports = page.StartStyleSheetImportLoad(&sheet, &base)?;
                loop {
                    let poll = page.PollStyleSheetImportLoad(&mut imports);
                    for failure in poll.failures {
                        client.DidFailResource(&failure.url, &failure.error);
                    }
                    if poll.complete {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
            page.AddParsedStyleSheet(sheet, &base)?;
            client.DidApplyStyleSheet(&base);
        }
    }
}

// cpp: browser/browser.cc:240-251
fn UTF8ChunkEnd(source: &str, begin: usize, target_size: usize) -> usize {
    let mut end = source.len().min(begin.saturating_add(target_size));
    if end == source.len() {
        return end;
    }
    while end > begin && !source.is_char_boundary(end) {
        end -= 1;
    }
    if end != begin {
        return end;
    }
    end = begin + 1;
    while end < source.len() && !source.is_char_boundary(end) {
        end += 1;
    }
    end
}
// cpp: browser/browser.cc:179-184
fn AppendText(tree: &Document, index: usize, output: &mut String) {
    let node = tree.Node(index);
    if node.Type() == DOMNodeType::kText {
        output.push_str(node.Data());
    }
    for &child in node.Children() {
        AppendText(tree, child, output);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dom_mutation::ApplyDOMTreeMutation;
    use javascript::quickjs_javascript_runtime::QuickJsJavaScriptRuntime;
    use loader::network::{URLLoadOperation, URLResponse};

    struct DelayedResponse {
        polls: usize,
        result: Option<URLResponse>,
    }
    impl URLLoadOperation for DelayedResponse {
        fn Poll(&mut self) -> io::Result<Option<URLResponse>> {
            if self.polls > 0 {
                self.polls -= 1;
                return Ok(None);
            }
            Ok(self.result.take())
        }
    }
    struct MockLoader(Rc<RefCell<Vec<URLRequest>>>);
    impl URLLoader for MockLoader {
        fn Load(&mut self, request: &URLRequest) -> io::Result<Box<dyn URLLoadOperation>> {
            self.0.borrow_mut().push(request.clone());
            let (polls, source, final_url, mime) = if request.url.ends_with("style.css") {
                (
                    2,
                    ".a{background-image:url('../image.png')}",
                    "https://cdn.test/styles/main.css",
                    "text/css",
                )
            } else if request.url.ends_with("async.js") {
                (
                    1,
                    "log.push('async'); if(!document.currentScript)throw Error('async currentScript'); document.write('<b id=bad>bad</b>');if(document.getElementById('bad'))throw Error('write succeeded')",
                    "https://cdn.test/async-final.js",
                    "text/javascript",
                )
            } else if request.url.ends_with("blocking.js") {
                (
                    3,
                    "log.push('blocking');if(document.getElementById('later'))throw Error('parsed beyond blocking script');document.getElementById('written').className='from-external';",
                    "https://cdn.test/blocking-final.js",
                    "text/javascript",
                )
            } else if request.url.ends_with("defer.js") {
                (
                    0,
                    "if(document.readyState!=='interactive'||!document.getElementById('later'))throw Error('defer boundary');log.push('defer');",
                    "https://cdn.test/defer-final.js",
                    "text/javascript",
                )
            } else {
                return Err(io::Error::other("resource load failure"));
            };
            Ok(Box::new(DelayedResponse {
                polls,
                result: Some(URLResponse {
                    final_url: final_url.into(),
                    mime_type: mime.into(),
                    body: source.as_bytes().to_vec(),
                    status_code: 200,
                    ..Default::default()
                }),
            }))
        }
    }
    #[derive(Default)]
    struct Client {
        errors: Vec<JavaScriptException>,
        failed: Vec<(String, String)>,
        executed: Vec<String>,
        styles: Vec<String>,
        skipped: usize,
    }
    impl ScriptLoadClient for Client {
        fn DidReportScriptError(&mut self, e: &JavaScriptException) {
            self.errors.push(e.clone());
        }
        fn DidFailResource(&mut self, url: &str, error: &str) {
            self.failed.push((url.into(), error.into()));
        }
        fn DidExecuteScript(&mut self, _: ParserScript, url: &str, _: bool) {
            self.executed.push(url.into());
        }
        fn DidApplyStyleSheet(&mut self, url: &str) {
            self.styles.push(url.into());
        }
        fn DidSkipScript(&mut self, _: ParserScript, _: &str) {
            self.skipped += 1;
        }
    }

    #[test]
    fn render_blocking_stylesheet_uses_the_document_media_environment() {
        let document = Rc::new(RefCell::new(DOM::new()));
        let bindings = Rc::new(RefCell::new(DOMJavaScriptBindings::new(
            document.clone(),
            Box::new(|_| {}),
        )));
        let mut scheduler = ScriptScheduler::new(
            document,
            bindings,
            Rc::new(RefCell::new(MockLoader(Rc::new(RefCell::new(Vec::new()))))),
            "https://test.test/".into(),
        );
        scheduler.SetRenderBlockingMediaEvaluator(Rc::new(|media| media != "print"));

        let resources = scheduler.resources.borrow();
        assert!(ShouldBlockRendering(&resources, false, "screen"));
        assert!(!ShouldBlockRendering(&resources, false, "print"));
        assert!(!ShouldBlockRendering(&resources, true, "screen"));
        drop(resources);

        scheduler.DidBeginRendering();
        assert!(!ShouldBlockRendering(
            &scheduler.resources.borrow(),
            false,
            "screen"
        ));
    }

    #[test]
    fn external_classic_order_base_styles_and_failure_recovery() {
        // A frame commits its URL on the Document before parsing. The base
        // element resolves against that URL, separately from the referrer.
        let url = "https://page.test/original/page.html";
        let mut owner = DOM::new();
        owner.GetDocumentMut().SetDocumentURL(url.into());
        let document = Rc::new(RefCell::new(owner));
        let emit_document = document.clone();
        let bindings = Rc::new(RefCell::new(DOMJavaScriptBindings::new(
            document.clone(),
            Box::new(move |mutation| {
                ApplyDOMTreeMutation(&mut emit_document.borrow_mut(), mutation);
            }),
        )));
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(bindings.clone());
        assert!(runtime
            .Evaluate(&realm, webapi::DOMBootstrapSource(), "dom-webidl")
            .Succeeded());
        let requests = Rc::new(RefCell::new(Vec::new()));
        let loader = Rc::new(RefCell::new(MockLoader(requests.clone())));
        let mut scheduler = ScriptScheduler::new(
            document.clone(),
            bindings,
            loader,
            url.into(),
        );
        // The script's checkpoint runs before PopCurrentScript
        // (v8_script_runner.cc:497-509, pending_script.cc:299-316).
        let source = r#"<html><head><base href='/assets/'><link rel=stylesheet href=style.css><style>p{color:red}</style>
          <script>var log=['inline'];const inlineScript=document.currentScript;
          document.write('<i id=written>你好</i>');Promise.resolve().then(()=>{
            if(!inlineScript || document.currentScript!==inlineScript)throw Error('microtask currentScript');
            log.push('microtask')
          })</script>
          <script async src=async.js></script><script src=blocking.js>throw Error('inline fallback')</script>
          <script defer src=defer.js></script><script src=missing.js></script><script type=application/json>{bad json}</script>
          </head><body><div id=later></div><script defer>log.push('inline-defer');throw Error('intentional script exception')</script><script>log.push('after-error')</script></body></html>"#;
        let mut client = Client::default();
        scheduler
            .ParseDocument(source, usize::MAX, 64, &mut runtime, &realm, &mut client)
            .unwrap();
        assert_eq!(client.errors.len(), 1, "{:?}", client.errors);
        assert!(client.errors[0]
            .message
            .contains("intentional script exception"));
        assert_eq!(client.failed.len(), 1);
        assert_eq!(client.failed[0].0, "https://page.test/assets/missing.js");
        assert!(requests.borrow().iter().any(|request| request.url == client.failed[0].0));
        assert_eq!(
            client.styles,
            vec![
                "https://cdn.test/styles/main.css",
                "https://page.test/assets/"
            ]
        );
        assert_eq!(client.skipped, 1);
        assert_eq!(
            requests.borrow()[0].url,
            "https://page.test/assets/style.css"
        );
        for request in requests.borrow().iter() {
            assert_eq!(request.referrer, url);
        }
        assert!(client
            .executed
            .contains(&"https://cdn.test/blocking-final.js".into()));
        let result=runtime.Evaluate(&realm,"if(document.currentScript!==null)throw Error('currentScript after execution'); if(JSON.stringify(log)!==JSON.stringify(['inline','microtask','async','blocking','inline-defer','after-error','defer']))throw Error(JSON.stringify(log)); if(document.getElementById('written').className!=='from-external'||document.getElementById('written').textContent!=='你好')throw Error('written DOM');true","verify.js");
        assert!(result.Succeeded(), "{:?}", result.exception);
        let owner = document.borrow();
        let sheets = owner.GetDocument().StyleSheets(None);
        assert_eq!(sheets.len(), 2);
        assert_eq!(
            sheets[0].rules[0].declarations[0].value,
            "url(\"https://cdn.test/image.png\")"
        );
        drop(owner);
        assert!(scheduler
            .ParseDocument("", 1, 1, &mut runtime, &realm, &mut client)
            .is_err());
    }
    #[test]
    fn chunks_keep_utf8_and_parser_script_insertion() {
        for chunk in [0, 1, 2, 3, 7] {
            let document = Rc::new(RefCell::new(DOM::new()));
            let emit_document = document.clone();
            let bindings = Rc::new(RefCell::new(DOMJavaScriptBindings::new(
                document.clone(),
                Box::new(move |mutation| {
                    ApplyDOMTreeMutation(&mut emit_document.borrow_mut(), mutation)
                }),
            )));
            let mut runtime = QuickJsJavaScriptRuntime::new();
            let realm = runtime.CreateRealm(bindings.clone());
            assert!(runtime
                .Evaluate(&realm, webapi::DOMBootstrapSource(), "dom-webidl")
                .Succeeded());
            let mut scheduler = ScriptScheduler::new(
                document,
                bindings,
                Rc::new(RefCell::new(MockLoader(Rc::new(RefCell::new(Vec::new()))))),
                "https://page.test/".into(),
            );
            let mut client = Client::default();
            scheduler.ParseDocument("<p id=text>你好😀</p><script>document.write('<b id=written>世界😀</b>')</script><script>if(document.getElementById('text').textContent!=='你好😀'||document.getElementById('written').textContent!=='世界😀')throw Error('UTF8 split')</script>",chunk,1,&mut runtime,&realm,&mut client).unwrap();
            assert!(
                client.errors.is_empty(),
                "chunk={chunk}: {:?}",
                client.errors
            );
            assert_eq!(client.executed.len(), 2);
        }
    }

    #[test]
    fn lifecycle_capture_target_bubble_checkpoint_and_load_legacy_target() {
        let document = Rc::new(RefCell::new(DOM::new()));
        let changed = document.clone();
        let bindings = Rc::new(RefCell::new(DOMJavaScriptBindings::new(
            document.clone(),
            Box::new(move |m| ApplyDOMTreeMutation(&mut changed.borrow_mut(), m)),
        )));
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(bindings.clone());
        assert!(runtime
            .Evaluate(&realm, webapi::DOMBootstrapSource(), "dom-webidl")
            .Succeeded());
        let loader = Rc::new(RefCell::new(MockLoader(Rc::new(RefCell::new(Vec::new())))));
        let mut scheduler =
            ScriptScheduler::new(document, bindings, loader, "https://test.test/page".into());
        let source = r#"<html><head><script>
            var log=[],seen;
            function check(v,s){if(!v)throw Error(s)}
            window.addEventListener('readystatechange',function(e){log.push('state-window-capture');check(e.target===document && e.currentTarget===window && e.eventPhase===1,'state capture')},true);
            document.addEventListener('readystatechange',function(e){log.push('interactive');check(document.readyState==='interactive' && e.eventPhase===2 && !e.bubbles && !e.cancelable,'interactive');});
            window.addEventListener('readystatechange',()=>log.push('unreachable-state-bubble'));
            window.addEventListener('DOMContentLoaded',function(e){log.push('window-capture');seen=e;check(this===window && e.currentTarget===window && e.target===document && e.eventPhase===1 && e.bubbles && !e.composed && e.isTrusted,'capture')},true);
            document.addEventListener('DOMContentLoaded',function(e){log.push('document-capture');check(seen===e && e.eventPhase===2,'identity');document.body.setAttribute('data-ready','yes');Promise.resolve().then(()=>log.push('microtask'))},true);
            document.addEventListener('DOMContentLoaded',function(e){log.push('document-bubble');check(document.body.getAttribute('data-ready')==='yes','mutation');throw Error('listener error')});
            window.addEventListener('DOMContentLoaded',function(e){log.push('window-bubble');check(seen===e && e.eventPhase===3,'bubble')});
            window.addEventListener('load',function(e){log.push('load-capture');check(this===window && e.target===document && e.currentTarget===window && e.eventPhase===2 && !e.bubbles,'load legacy target')},true);
            window.onload=function(e){log.push('load-handler');check(e.target===document,'load handler')};
            document.addEventListener('load',()=>log.push('unreachable-document-load'));
        </script></head><body>text</body></html>"#;
        let mut client = Client::default();
        scheduler
            .ParseDocument(source, 17, 5, &mut runtime, &realm, &mut client)
            .unwrap();
        assert_eq!(client.errors.len(), 1, "{:?}", client.errors);
        assert!(client.errors[0].message.contains("listener error"));
        let result=runtime.Evaluate(&realm,"check(JSON.stringify(log)===JSON.stringify(['state-window-capture','interactive','window-capture','document-capture','document-bubble','window-bubble','microtask']),'parse lifecycle order');check(seen.currentTarget===null && seen.eventPhase===0,'end of dispatch')","verify");
        assert!(result.Succeeded(), "{:?}", result.exception);
        scheduler.DispatchLifecycleEvent(LifecycleEventType::kLoad, &mut runtime, &realm, &mut client);
        let result = runtime.Evaluate(
            &realm,
            "check(log.slice(-2).join(',')==='load-capture,load-handler','load routing')",
            "verify",
        );
        assert!(result.Succeeded(), "{:?}", result.exception);
    }
}
