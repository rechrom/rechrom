//! A frame Document's ResourceFetcher (FrameFetchContext) and its resource
//! clients, one set per DocumentEngines, the main frame's as an iframe's: the
//! fetcher's creation at commit, the Document hooks it reports through
//! (style sheet receiver, lazy images, LayoutImage updates), the resource
//! pass that discovers and completes the Document's resources, and the
//! host the fetcher's owners report their invalidations to.
use super::local_frame::LocalFrame;
use super::*;

/// A finished preload consumes a resource turn but has no visual output.
/// Its load handler may independently change the document.
#[derive(Default)]
pub(super) struct ResourceCompletions {
    pub(super) completed: usize,
    pub(super) needs_visual_update: bool,
}

impl DocumentEngines {
    /// FrameFetchContext for the Document a commit created in
    /// `frame`, over the navigation's request context `fetcher`: the
    /// Document's security sources and the Page's responsive-image and
    /// preload media selection (MediaValues of the frame's view with the
    /// Page's media preferences, `LocalFrame::MediaValues`).
    pub(super) fn CreateFetcher(
        frame: &Rc<LocalFrame>,
        engines: &DocumentEngines,
        fetcher: Rc<dyn IResourceFetchEngine>,
    ) -> Rc<DocumentResourceFetcher> {
        let document = &engines.document;
        let environment = frame
            .Page()
            .map(|page| page.FrameEnvironment())
            .unwrap_or_else(|| {
                // A detached fetcher needs only the default media facts.
                std::sync::Arc::new(layout::values::FrameEnvironment::new(crate::FontComponents {
                    typefaces: None,
                    matching: None,
                    shaping: None,
                    raster: None,
                    outlines: None,
                }))
            });
        let bitmap_types = fetcher.Context().BitmapTypes();
        let resources = Rc::new(DocumentResourceFetcher::WithEngine(
            fetcher,
            document.Handle(),
            &environment,
        ));
        if engines.style.is_none() {
            return resources;
        }
        let media_frame = Rc::downgrade(frame);
        resources.SetResponsiveImageSelector(Rc::new(move |document, node, is_loaded| {
            let media = media_frame.upgrade()?.MediaValues()?;
            document_resources::responsive_image::SelectResponsiveImage(
                document,
                node,
                &style::media_queries::MediaValuesCached::new(&media),
                is_loaded,
                bitmap_types,
            )
        }));
        let media_frame = Rc::downgrade(frame);
        resources.SetPreloadImageSelector(Rc::new(move |input, is_loaded| {
            let media = media_frame.upgrade()?.MediaValues()?;
            document_resources::responsive_image::SelectResponsiveImageFromAttributes(
                input,
                &style::media_queries::MediaValuesCached::new(&media),
                is_loaded,
                bitmap_types,
            )
        }));
        let media_frame = Rc::downgrade(frame);
        resources.SetPreloadMediaMatcher(Rc::new(move |query| {
            let Some(media) = media_frame.upgrade().and_then(|frame| frame.MediaValues()) else {
                return false;
            };
            let values = style::media_queries::MediaValuesCached::new(&media);
            document_resources::responsive_image::ResponsiveMediaMatches(query, &values)
        }));
        resources
    }

    /// The Document's fetcher connects to the Document's owners: parsed
    /// sheets commit into the Document's own CSSOM collection (as Blink's
    /// Document owns its StyleEngine collection), LayoutImage updates reach
    /// this Document, and CSSOM and connected resource discovery share
    /// the fetcher's referrer policy. Every hook is
    /// bound to this Document: once its frame shows another Document, they
    /// do nothing.
    pub(super) fn ConnectResources(
        &self,
        frame: &Rc<LocalFrame>,
        resources: Rc<DocumentResourceFetcher>,
    ) {
        // FrameFetchContext::AddResourceTiming (frame_fetch_context.cc:
        // 503-517): the Document's finished subresource loads reach its
        // Window's Performance.
        resources.SetResourceTimingContext(Some(Rc::new(FrameResourceTimingContext {
            document: self.downgrade(),
        })));
        let Some(style) = &self.style else {
            *self.resources.borrow_mut() = Some(resources);
            return;
        };
        // LocalFontFaceSource (core/css/local_font_face_source.cc:43-109).
        // Resolve local() only when the source is used. A detached Document
        // must never ask the replacement Document's provider for a font.
        let owner = self.downgrade();
        resources.SetLocalFontResolver(Rc::new(move |name| {
            let Some(doc) = owner.upgrade() else {
                return Ok(None);
            };
            let Some(page) = doc.CurrentFrame().and_then(|frame| frame.Page()) else {
                return Ok(None);
            };
            let Some(engine) = doc.FontEngine() else {
                return Ok(None);
            };
            let query = font_engine::system::SystemFontQuery::MatchUniqueName {
                name: name.to_owned(),
            };
            engine.with_mut(|engine| loop {
                // Discovery and exact open can each need a host answer. Leave
                // unrelated style and layout requests in their own collector.
                let pending = engine.PrepareSystemQuery(query.clone());
                if pending.system_queries.is_empty() {
                    return Ok(engine.Query().ResolvedSystemMatch(&query));
                }
                engine
                    .CompletePendingQueries(pending, &mut **page.system_fonts.borrow_mut())
                    .map_err(std::io::Error::other)?;
            })
        }));
        let receiver = self.downgrade();
        resources.SetStyleSheetReceiver(Rc::new(move |document, sheet| {
            let Some(owner) = receiver.upgrade() else {
                return;
            };
            let effects = owner.document.AppendStyleSheetTo(document, sheet);
            // A newly connected sheet can change both geometry and the set of
            // referenced @font-face/image resources. CSSOM owns rule
            // invalidation; the frame owns lifecycle and resource discovery.
            // The parser lends this exact Document under its mutable arena
            // borrow; merging the flags never re-borrows it.
            if let Some(frame) = owner.CurrentFrame() {
                frame.ApplyInvalidation(effects.invalidation);
            }
        }));
        if self.layout.is_some() {
            self.ConnectLayoutImages(&resources);
            if let Some(page) = frame.Page() {
                // LazyImageHelper::StartMonitoring (lazy_image_helper.cc:22-36).
                let owner = self.downgrade();
                resources.BindLazyImageObserver(
                    page.effective_connection_type.get(),
                    Rc::new(move |node| {
                        let doc = owner.upgrade()?;
                        let frame = doc.CurrentFrame()?;
                        let document = &doc.document;
                        let dom = document.borrow();
                        frame.LocalFrameRoot()?.EnsureIntersectionTarget(
                            frame.state.Identity(), document, dom.GetDocument(), node,
                        ).ok()
                    }),
                );
            }
        }
        style
            .borrow()
            .Query()
            .CSSOMSource()
            .BindReferrerPolicy(resources.ReferrerPolicyReadHandle());
        self.ConnectedResources().SetResources(resources.clone());
        *self.resources.borrow_mut() = Some(resources);
    }

    pub(super) fn ConnectLayoutImages(&self, resources: &DocumentResourceFetcher) {
        // ImageLoader::UpdateLayoutObject and LayoutImage::ImageChanged:
        // ImageResourceContent completion updates the resident LayoutImage
        // which observes that exact content owner (LayoutImageResource keeps
        // its native object identity across lifecycle updates).
        let image_layout = self.downgrade();
        resources.SetHTMLImageLoaderLayoutUpdate(Rc::new(move |node, update| {
            let Some(doc) = image_layout.upgrade() else {
                return;
            };
            let Some(frame) = doc.CurrentFrame() else {
                return;
            };
            // ImageLoader runs outside LayoutEngine::Layout. LayoutVideo::
            // ImageChanged reads the live element to select poster or player
            // dimensions (core/layout/layout_video.cc:56-105).
            let result = {
                let _document_lease = LeaseLayoutDocument(&doc.document);
                let mut result = None;
                doc.Layout().borrow_mut().UpdateFrame(
                    layout::mutation::FrameUpdate::Image(node, update, &mut result),
                );
                result
            };
            let Some(result) = result else {
                return;
            };
            frame.ApplyInvalidation(foundation::LifecycleInvalidation {
                layout: result.needs_layout,
                paint: true,
                ..Default::default()
            });
            frame.ScheduleVisualUpdate();
        }));
    }

    /// The Document's resource client (ImageLoader / HTMLLinkElement event
    /// tasks and the fetcher's host).
    pub(super) fn ResourceClient(&self) -> FrameResourceClient {
        FrameResourceClient {
            host: FrameResourceHost {
                document: self.downgrade(),
            },
            document: self.downgrade(),
        }
    }

    /// ResourceFetcher::RequestResource (resource_fetcher.cc:1354-1378)
    /// can start work independently of a DocumentLoader, including after
    /// load and for images not connected to the DOM.
    pub(super) fn HasPendingResources(&self) -> bool {
        self.Resources().is_some_and(|resources| {
            // Page margins resolve after the frame's image discovery pass.
            // A newly referenced style image still needs a resource turn
            // even when no earlier request is in flight.
            (self.style.is_some()
                && self.layout.is_some()
                && self.discovered_style_image_revision.get()
                    != self.document.borrow().GetDocument().StyleImageReferenceRevision())
                || resources.HasPendingStyleSheets()
                || resources.HasPendingStylePreloads()
                || resources.HasPendingImages()
                || resources.HasPendingFonts()
                || resources.HasPendingRawResources()
                || resources.HasPendingSVGResourceDocuments()
        })
    }

    /// One resource pass of this Document: discover the sheets and images
    /// its mutations referenced, then deliver completions within
    /// `allowance` (render-blocking sheets drain past it when asked) and
    /// flush the Window tasks they queued. A rendering opportunity of the
    /// local root resolves its styles around the pass (ElementStyleResources
    /// requests a resolved style's images from that element's recalc).
    /// Report completion accounting separately from visual invalidation.
    pub(super) fn LoadResources(
        &self,
        allowance: usize,
        rendering_opportunity: bool,
        drain_render_blocking_styles: bool,
    ) -> io::Result<ResourceCompletions> {
        if self.style.is_none() {
            return Ok(ResourceCompletions::default());
        }
        let mut trace = browser_tracing::span("lifecycle", "Page.ResolveStylesAndLoadResources");
        trace.set(
            "drain_render_blocking_styles",
            drain_render_blocking_styles as u8 as f64,
        );
        let Some(resources) = self.Resources() else {
            return Ok(ResourceCompletions::default());
        };
        let frame = self.CurrentFrame();
        let page = frame.as_ref().and_then(|frame| frame.Page());
        // Network/parser task turns may complete resources, but they are not
        // a rendering opportunity: Blink batches parser mutations until the
        // next lifecycle update, and resolving the whole growing document
        // after every bounded parser pump would make streaming input
        // quadratic. The local root discovers at its rendering opportunity;
        // a child frame, whose lifecycle has no resource pass yet (R11),
        // discovers at its loader turn.
        let discover_now = rendering_opportunity
            || !frame.as_ref().is_some_and(|frame| frame.IsLocalRoot());
        let mut discovery = discover_now
            .then(|| self.resource_references_dirty.replace(Default::default()))
            .unwrap_or_default();
        let resolve_styles = || {
            if rendering_opportunity {
                if let (Some(page), Some(frame)) = (&page, &frame) {
                    // Document::UpdateStyleAndLayoutTree for this frame.
                    page.UpdateStyleAndLayoutTree(frame.state.Identity());
                }
            }
        };
        resolve_styles();
        // Which owner asked for discovery: the invalidations merged since
        // the last pass, or a resolved style naming new image sources.
        trace.set("dirty_flags_from_invalidations", discovery.0 as f64);
        if discover_now {
            let revision = self
                .document
                .borrow()
                .GetDocument()
                .StyleImageReferenceRevision();
            let style_images_changed = self.discovered_style_image_revision.get() != revision;
            trace.set("style_image_revision_changed", style_images_changed as u8 as f64);
            if self.discovered_style_image_revision.replace(revision) != revision {
                discovery.Insert(super::ResourceReferenceDirty(
                    super::ResourceReferenceDirty::IMAGES,
                ));
            }
        }
        trace.set("discover", !discovery.IsEmpty() as u8 as f64);
        trace.set("discovery_flags", discovery.0 as f64);
        if discovery.Contains(super::ResourceReferenceDirty::STYLE_SHEETS) {
            let _discovery = browser_tracing::span("lifecycle", "Page.DiscoverStyleSheets");
            if let Err(error) = resources.QueueReferencedStyleSheets() {
                self.MarkResourceReferencesDirty(discovery);
                return Err(error);
            }
        }
        if self.layout.is_some() && discovery.Contains(super::ResourceReferenceDirty::IMAGES) {
            let _discovery = browser_tracing::span("lifecycle", "Page.DiscoverImages");
            if let Err(error) = resources.QueueReferencedImages() {
                self.MarkResourceReferencesDirty(super::ResourceReferenceDirty(
                    super::ResourceReferenceDirty::IMAGES,
                ));
                return Err(error);
            }
        }
        // SVGUseElement::UpdateTargetReference requests a structurally
        // external use element's resource document from the style update
        // that built its instance plan (Document::UpdateUseShadowTreesIfNeeded).
        if self.layout.is_some() { resources.QueueSVGResourceDocuments(); }
        // Web font admission (FontFaceSetDocument / CSSFontSelector demand)
        // runs in PollPendingFontsWithBudget below on every pass. Raw
        // keepalive fetches share the completion turn without entering
        // image discovery, decoding, events or load-event accounting.
        let raw_resources = resources.PollPendingRawResources();
        trace.set("raw_resource_completions", raw_resources as f64);
        let mut client = self.ResourceClient();
        let style_allowance = if drain_render_blocking_styles {
            usize::MAX
        } else {
            allowance
        };
        let style_sheets = {
            let _trace = browser_tracing::span("lifecycle", "Page.PollStyleSheets");
            resources.PollPendingStyleSheetsWithBudget(&mut client, style_allowance)
        };
        // A render-blocking stylesheet drain consumes this task's ordinary
        // completion opportunity, but never borrows image/font budget from a
        // future task turn.
        let remaining_allowance = allowance.saturating_sub(style_sheets.min(allowance));
        let images = {
            let _trace = browser_tracing::span("lifecycle", "Page.PollImages");
            resources.PollPendingImagesWithBudget(&mut client, remaining_allowance)
        };
        let fonts = {
            let _trace = browser_tracing::span("lifecycle", "Page.PollFonts");
            resources
                .PollPendingFontsWithBudget(&mut client, remaining_allowance.saturating_sub(images))
        };
        // Link preloads use ordinary completion turns, never the extra
        // allowance reserved for render-blocking sheets.
        let preloads = resources.PollPendingStylePreloadsWithBudget(
            remaining_allowance.saturating_sub(images + fonts),
        );
        let style_preloads = preloads.len();
        for event in preloads {
            self.QueueLinkPreloadEvent(event);
        }
        trace.set("style_preload_completions", style_preloads as f64);
        let svg_documents = {
            let _trace = browser_tracing::span("lifecycle", "Page.PollSVGResourceDocuments");
            let responses = resources.PollPendingSVGResourceDocuments();
            let completed = responses.len();
            for (url, markup) in responses {
                let invalidation = self.document.DidLoadSVGResourceDocument(&url, markup);
                if let Some(frame) = self.CurrentFrame() {
                    frame.ApplyInvalidation(invalidation);
                }
            }
            completed
        };
        trace.set("svg_document_completions", svg_documents as f64);
        trace.set("image_completions", images as f64);
        trace.set("font_completions", fonts as f64);
        trace.set("stylesheet_completions", style_sheets as f64);
        drop(client);
        resolve_styles();
        if let Some(window) = self.Window() {
            let _trace = browser_tracing::span("lifecycle", "Page.FlushScriptTasks");
            window.FlushTasks();
        }
        let visual = style_sheets + images + fonts + svg_documents;
        Ok(ResourceCompletions {
            completed: visual + style_preloads,
            needs_visual_update: visual != 0,
        })
    }
}

/// A frame Document's resource host: its fetcher's owners already changed
/// in place (crates/browser/document_resources); the Document's frame
/// merges the invalidation, and the local root's compositor and paint
/// engine take the frames they own.
pub(super) struct FrameResourceHost {
    document: WeakDocument,
}

#[allow(non_snake_case)]
impl FrameResourceHost {
    pub(super) fn For(document: &DocumentEngines) -> Self {
        Self {
            document: document.downgrade(),
        }
    }
    fn Owners(&self) -> Option<(Rc<LocalFrame>, DocumentEngines)> {
        let document = self.document.upgrade()?;
        let frame = document.CurrentFrame()?;
        Some((frame, document))
    }
}

impl document_resources::DocumentResourceHost for FrameResourceHost {
    fn InvalidateLifecycle(&self, invalidation: foundation::LifecycleInvalidation) {
        if let Some((frame, _)) = self.Owners() {
            frame.ApplyInvalidation(invalidation);
        }
    }
    fn PresentVideoFrame(&self, node_id: u64, resource: image_resource::VideoFrameResource) {
        let Some((frame, document)) = self.Owners() else {
            return;
        };
        let Some(page) = frame.Page() else {
            return;
        };
        let invalidation = page.PresentVideoFrame(&document, node_id, resource);
        frame.ApplyInvalidation(invalidation);
    }
    fn DocumentImageFrameChanged(&self, image: Arc<image_resource::DocumentImageFrame>) {
        let Some((frame, _)) = self.Owners() else {
            return;
        };
        let Some(page) = frame.Page() else {
            return;
        };
        // LayoutObject::ImageChanged (layout_object.cc:4662-4674,
        // layout_image.cc:139-196) marks the observers' paint invalidation
        // synchronously; nothing is queued for a later lifecycle.
        let invalidation = page.ApplyPaintMutation(paint::PaintMutation::ImageChanged {
            image_id: image.resource_id,
            revision: image.revision,
            frame: image,
        });
        frame.ApplyInvalidation(invalidation);
    }
    fn DidFailResource(&self, url: &str, error: &str) {
        if let Some((frame, _)) = self.Owners() {
            frame.Client().WebClient().borrow_mut().DidFailResource(url, error);
        }
    }
}

/// A frame Document's resource client for the completions its layout
/// applies (FontFaceSetDocument's ready font responses): they report to the
/// frame's resource host, the main frame's as an iframe's, and dispatch no
/// DOM listener (no script runs inside layout).
pub(super) struct LayoutResourceClient {
    host: FrameResourceHost,
}

impl DocumentEngines {
    /// The Document's resource client inside its layout.
    pub(super) fn LayoutResourceClient(&self) -> LayoutResourceClient {
        LayoutResourceClient {
            host: FrameResourceHost::For(self),
        }
    }
}

impl DocumentResourceFetcherClient for LayoutResourceClient {
    fn HasJavaScript(&self) -> bool {
        false
    }
    fn Host(&self) -> &dyn DocumentResourceHost {
        &self.host
    }
    fn DispatchImageEvent(&mut self, _: u64, _: bool) {
        unreachable!("font completion cannot dispatch an image event");
    }
    fn DispatchStyleSheetEvent(&mut self, _: u64, _: String, _: bool) {
        unreachable!("font completion cannot dispatch a stylesheet event");
    }
}

/// A frame Document's FrameFetchContext for resource timing
/// (FrameFetchContext::AddResourceTiming, frame_fetch_context.cc:503-517):
/// `DOMWindowPerformance::performance(*document_->domWindow())->
/// AddResourceTiming(info, initiator_type)` on the Document's current
/// Window. A Document without a Window (or gone) reports nothing.
struct FrameResourceTimingContext {
    document: WeakDocument,
}

impl loader::fetch::ResourceTimingContext for FrameResourceTimingContext {
    fn AddResourceTiming(&self, info: loader::fetch::ResourceTimingInfo, initiator_type: &str) {
        let Some(window) = self.document.upgrade().and_then(|document| document.Window()) else {
            return;
        };
        window.web_api.AddResourceTiming(
            info.name,
            initiator_type,
            info.start_time,
            info.response_end,
            info.response_status,
            &info.content_type,
            info.encoded_body_size,
        );
    }
}

/// A frame Document's resource client: completions queue the Document's
/// element event tasks on its Window (ImageLoader / HTMLLinkElement post
/// their load and error events).
pub(super) struct FrameResourceClient {
    host: FrameResourceHost,
    document: WeakDocument,
}

impl DocumentResourceFetcherClient for FrameResourceClient {
    fn HasJavaScript(&self) -> bool {
        self.document
            .upgrade()
            .is_some_and(|document| document.Window().is_some())
    }
    fn Host(&self) -> &dyn DocumentResourceHost {
        &self.host
    }
    fn DispatchImageEvent(&mut self, id: u64, _: bool) {
        if let Some(document) = self.document.upgrade() {
            document.QueueImageEvent(id);
        }
    }
    fn DispatchStyleSheetEvent(&mut self, id: u64, signature: String, loaded: bool) {
        if let Some(document) = self.document.upgrade() {
            document.QueueStyleSheetEvent(id, signature, loaded);
        }
    }
}
