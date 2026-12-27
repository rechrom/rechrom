//! The WebAPI DOM host of one frame's Window (the doors Blink's Element,
//! Document and Window bindings call on their core objects), built once for
//! the main frame and every child frame over the frame's `FrameDocument`.
//! What differs between frames is passed in: the frame's place in the frame
//! tree, its layout size and environment, the Page's event clock and
//! where the frame's lifecycle invalidations go.
use super::local_frame::FrameTree;
use super::*;

/// Document::UpdateStyleAndLayoutForNode (core/dom/document.cc) through the
/// frame view the Page installed on the Document's lifecycle. Detached nodes
/// have no layout object and must not flush the document's lifecycle; returns
/// whether `id` is connected to the active Document.
fn UpdateStyleAndLayoutForNode(doc: &FrameDocument, id: u64) -> bool {
    let (connected, lifecycle) = {
        let owner = doc.document.borrow();
        let tree = owner.GetDocument();
        (
            tree.IsActive()
                && tree
                    .FindNodeById(id)
                    .is_some_and(|index| tree.IsConnectedToDocument(index)),
            tree.Lifecycle().clone(),
        )
    };
    // The update borrows the Document mutably: no Document borrow is held.
    if connected {
        lifecycle.UpdateStyleAndLayoutForNode(id);
    }
    connected
}

/// The browser side of IndexedDB for the process. Chromium's
/// StoragePartition owns one IndexedDBContextImpl
/// (content/browser/indexed_db) that every renderer of the profile reaches
/// over mojo; Rechrom's Pages share this one backend, keyed by storage key.
static INDEXED_DB: std::sync::OnceLock<std::sync::Arc<dyn webapi::indexed_db::IDBFactoryBackend>> =
    std::sync::OnceLock::new();

/// The embedding selects the profile's IndexedDB storage before its first
/// Page (StoragePartitionImpl::Initialize creating the IndexedDBContextImpl
/// over the partition path, content/browser/storage_partition_impl.cc):
/// `Some(directory)` keeps the databases in that directory
/// (`<profile>/IndexedDB`), None keeps them in memory (an off-the-record
/// or ephemeral profile). Returns false if a backend was already in use.
pub fn InitializeIndexedDB(directory: Option<std::path::PathBuf>) -> bool {
    let backend: std::sync::Arc<dyn webapi::indexed_db::IDBFactoryBackend> = match directory {
        Some(directory) => std::sync::Arc::new(webapi::indexed_db::IndexedDBContext::OnDisk(directory)),
        None => std::sync::Arc::new(webapi::indexed_db::IndexedDBContext::new()),
    };
    INDEXED_DB.set(backend).is_ok()
}

/// The process's backend; in memory unless the embedding chose a directory
/// (tests and `RenderHtml` never write to disk).
fn ProcessIndexedDB() -> std::sync::Arc<dyn webapi::indexed_db::IDBFactoryBackend> {
    INDEXED_DB
        .get_or_init(|| std::sync::Arc::new(webapi::indexed_db::IndexedDBContext::new()))
        .clone()
}

/// The profile's local storage for the process (LocalStorageImpl,
/// components/services/storage/dom_storage/local_storage_impl.cc, which the
/// StoragePartition's DOMStorageContextWrapper owns; Blink's
/// StorageController::GetInstance, storage_controller.cc:44-51, is the
/// renderer's one handle to it). Every Page's Windows share its one area
/// per storage key.
static LOCAL_STORAGE: std::sync::OnceLock<std::sync::Arc<webapi::dom_storage::LocalStorageImpl>> =
    std::sync::OnceLock::new();

/// The embedding selects the profile's local storage before its first Page
/// (StoragePartitionImpl::Initialize creating the DOMStorageContextWrapper
/// over the partition path): `Some(directory)` keeps the areas in that
/// directory (`<profile>/Local Storage`), None keeps them in memory (an
/// off-the-record or ephemeral profile). A directory that cannot be opened
/// falls back to memory. Returns false if local storage was already in use.
pub fn InitializeLocalStorage(directory: Option<std::path::PathBuf>) -> bool {
    let local_storage = match directory {
        Some(directory) => match webapi::dom_storage::LocalStorageImpl::OnDisk(&directory) {
            Ok(local_storage) => local_storage,
            Err(error) => {
                eprintln!(
                    "rechrom-local-storage-error\topen\t{}\t{error}",
                    directory.display()
                );
                webapi::dom_storage::LocalStorageImpl::new()
            }
        },
        None => webapi::dom_storage::LocalStorageImpl::new(),
    };
    LOCAL_STORAGE.set(local_storage).is_ok()
}

/// The process's local storage; in memory unless the embedding chose a
/// directory (tests and `RenderHtml` never write to disk).
fn ProcessLocalStorage() -> std::sync::Arc<webapi::dom_storage::LocalStorageImpl> {
    LOCAL_STORAGE
        .get_or_init(webapi::dom_storage::LocalStorageImpl::new)
        .clone()
}

/// HTMLMediaElement::Repaint / SetCcLayer and HTMLVideoElement's
/// UpdateLayoutObject for this Document's video elements: a presented
/// frame goes to the local root's VideoFrameSubmitter for the element (its
/// child Surface and cc::SurfaceLayer), and a layout change the DOM
/// recorded reaches the frame's lifecycle.
fn FrameVideoPresentation(doc: &Rc<FrameDocument>) -> webapi::PresentVideoFrame {
    let doc = Rc::downgrade(doc);
    Rc::new(move |presentation: webapi::VideoFramePresentation| {
        let Some(doc) = doc.upgrade() else {
            return;
        };
        let Some(frame) = doc.CurrentFrame() else {
            return;
        };
        let mut invalidation = if presentation.layout_changed {
            LifecycleInvalidation::LAYOUT | LifecycleInvalidation::PAINT
        } else {
            LifecycleInvalidation::NONE
        };
        if let Some(resource) = presentation.frame {
            if let Some(page) = frame.Page() {
                invalidation |= page.PresentVideoFrame(&doc, presentation.node, resource);
                // The child CompositorFrame rides with the next main frame
                // (the embedding submits a video Surface's frame with the
                // parent frame that embeds it), so a new frame requests one.
                invalidation |= LifecycleInvalidation::VISUAL_UPDATE;
            }
        }
        if invalidation != LifecycleInvalidation::NONE {
            frame.ApplyInvalidation(invalidation);
        }
    })
}

/// The DOM bindings host of the Window whose Document is `doc`, the frame
/// `frame` of `domain`, in the Agent `agent` (whose Window registry converts
/// and projects WebIDL Window values, V8Window::ToWrappable / DOMWindow::
/// Wrap).
/// - `event_clock`: the Page's event time domain.
/// - `invalidate`: the frame's DocumentResourceHost::InvalidateLifecycle
///   (Document::ScheduleLayoutTreeUpdate / LocalFrameView::ScheduleAnimation
///   for phases the owner already marked).
pub(super) fn FrameWindowDOMHost(
    doc: Rc<FrameDocument>,
    agent: &Rc<script_runner::window_agent::WindowAgent>,
    domain: Weak<FrameTree>,
    frame: u64,
    event_clock: Rc<dyn interaction::events::EventClock>,
    media: &platform::MediaServices,
    invalidate: Rc<dyn Fn(LifecycleInvalidation)>,
    event_handler_registry: Option<Rc<interaction::events::EventHandlerRegistryTargets>>,
) -> DOMBindingsHost {
    let focus_domain = domain.clone();
    // The Window's bindings update the frame's EventHandlerRegistry (the
    // local root's, LocalFrame::GetEventHandlerRegistry) directly
    // (EventTarget::AddedEventListener / RemovedEventListener); its
    // rendering notifications for this Document's targets reach this
    // Document.
    if let Some(registry) = event_handler_registry.as_ref() {
        doc.BindEventHandlerRegistry(registry);
    }
    // The frame's programmatic scrolls go to its ScrollableAreas while
    // this Document is the frame's current one.
    let scroll = Rc::downgrade(&doc);
    DOMBindingsHost {
        event_handler_registry,
        convert_window_view: Some(agent.WindowViewConverter()),
        // The Document's AnimationEngine (Document::Timeline,
        // Element::animate): every frame's Window reaches its own.
        animation: Some(super::web_animations::CreateFrameAnimationHost(&doc)),
        // Window.indexedDB's backend: every frame's Window of every Page
        // shares the process's one (ProcessIndexedDB).
        indexed_db: Some(ProcessIndexedDB()),
        // Window.localStorage: every frame's Window of every Page shares the
        // profile's areas (ProcessLocalStorage).
        local_storage: Some(ProcessLocalStorage()),
        // Window.sessionStorage: the Page's namespace (StorageNamespace::
        // From(page), dom_window_storage.cc:134-136), shared by its frames
        // and kept across their navigations.
        session_storage: domain.upgrade().map(|tree| tree.session_storage.borrow().clone()),
        audio_output: Some(media.audio.clone()),
        video_decoders: Some(media.video.clone()),
        present_video_frame: Some(FrameVideoPresentation(&doc)),
        project_window_view: Some(agent.WindowViewProjector()),
        read_layout_zoom: Some({
            let doc = Rc::downgrade(&doc);
            Rc::new(move || doc.upgrade().map_or(1.0, |doc| FrameLayoutZoomFactor(&doc)) as f32)
        }),
        retain_drag_image: Some(Rc::new(drag_image::RetainImageResource)),
        read_document_focus: Some(Rc::new(move |identity| {
            focus_domain.upgrade()?.DocumentFocusState(frame, identity)
        })),
        read_page_visibility: Some({
            let domain = domain.clone();
            let document = Rc::downgrade(&doc.document);
            Rc::new(move || {
                let (Some(tree), Some(doc)) = (domain.upgrade(), document.upgrade()) else {
                    return false;
                };
                tree.IsVisible() && tree.Document(frame).is_some_and(|d| Rc::ptr_eq(&doc, &d))
            })
        }),
        read_frame: Some(local_frame_window::FrameReader(
            domain.clone(),
            frame,
            doc.document.clone(),
        )),
        write_frame_name: Some({
            let doc = Rc::downgrade(&doc);
            Rc::new(move |name| {
                let Some(doc) = doc.upgrade() else { return };
                let Some(frame) = doc.Frame() else { return };
                if frame.CurrentDocument().is_some_and(|current| Rc::ptr_eq(&current, &doc)) {
                    frame.SetName(name);
                }
            })
        }),
        // WindowProperties::AnonymousNamedGetter's FrameTree::ScopedChild:
        // the frame's child browsing contexts by name.
        read_named_child_frame: Some(local_frame_window::NamedChildFrameReader(
            domain.clone(),
            frame,
            doc.document.clone(),
        )),
        // DOMWindow::postMessage's incumbent Window, resolved over the
        // frame tree, and its value as this Window sees it.
        read_post_message_source: Some(local_frame_window::PostMessageSourceReader(
            domain.clone(),
            doc.document.clone(),
        )),
        // navigator.clipboard: the frame's SystemClipboard and clipboard
        // permission (LocalFrame::GetSystemClipboard, its
        // ContentSettingsClient).
        system_clipboard: Some(Rc::new(FrameSystemClipboard {
            document: Rc::downgrade(&doc),
        })),
        event_clock: Some(event_clock),
        cssom_document: doc.Resources().map(|resources| {
            (
                doc.style.borrow().Query().CSSOMSource(),
                resources.ReferrerPolicyReadHandle(),
            )
        }),
        observer_targets: Some(Rc::new(local_frame_intersection::FrameObserverTargets {
            domain: domain.clone(),
            frame,
        })),
        read_font_loading: Some({
            let doc = doc.clone();
            Box::new(move || {
                doc.Resources()
                    .is_some_and(|resources| resources.HasPendingFonts())
            })
        }),
        // FontFace / FontFaceSet: the Document's resource fetcher creates,
        // parses and loads faces and publishes the connected loaded ones to
        // the font engine's FontFaceCache.
        font_faces: Some(Rc::new(FrameFontFaceHost {
            document: Rc::downgrade(&doc),
        })),
        // HTMLCanvasElement::GetCanvasRenderingContext's "2d" factory over
        // this Document's canvas elements (CanvasRenderingContext2D::Factory).
        create_canvas_2d: Some({
            let doc = Rc::downgrade(&doc);
            Rc::new(move |canvas_node: u64| doc.upgrade()?.CreateCanvas2DContextFactory(canvas_node))
        }),
        // OffscreenCanvas::GetCanvasRenderingContext's "2d" factory for the
        // Window's OffscreenCanvases (OffscreenCanvasRenderingContext2D::
        // Factory), with the placeholder canvas's node id when it has one.
        create_offscreen_canvas_2d: Some({
            let doc = Rc::downgrade(&doc);
            Rc::new(move |placeholder: Option<u64>| {
                doc.upgrade()?.CreateOffscreenCanvas2DContextFactory(placeholder)
            })
        }),
        write_viewport_scroll: Some({
            let scroll = scroll.clone();
            Box::new(move |target_node_id, offset, behavior| {
                let Some(doc) = scroll.upgrade() else {
                    return;
                };
                doc.SetProgrammaticScrollOffset(
                    target_node_id,
                    offset,
                    behavior,
                    compositor_values::scroll_source_type::ScrollSourceType::kAbsoluteScroll,
                );
            })
        }),
        // Element::setScrollLeft/Top, ScrollLayoutBoxBy and ScrollLayoutBoxTo
        // (element.cc:2779,2837,2985-3091). Resolve auto against this scroller.
        write_scroll: Some(Box::new(move |element: dom::Element, request| {
            use compositor_values::scroll_source_type::ScrollSourceType;
            use layout_style::style::scroll_enums::mojom::blink::ScrollBehavior;
            let Some(doc) = scroll.upgrade() else {
                return;
            };
            // Element::setScrollLeft / setScrollTop / ScrollLayoutBoxTo /
            // ScrollLayoutBoxBy (element.cc:2750, 2807, 3000, 3032) scroll
            // GetLayoutBoxForScrolling()'s area: a text field's inner
            // editor (html_input_element.cc:2613-2617); no box, no scroll.
            let target = {
                let _document_lease = LeaseLayoutDocument(&doc.document);
                let layout = doc.layout.borrow();
                layout.Scroll().LayoutBoxForScrollingNode(element.Id())
            };
            let Some(target) = target else {
                return;
            };
            let mut behavior = ScrollBehaviorFor(request.behavior);
            if behavior == ScrollBehavior::kAuto {
                let owner = doc.document.borrow();
                let tree = owner.GetDocument();
                if let Some(style) = tree.FindNodeById(element.Id())
                    .and_then(|node| tree.ResolvedStyleFor(node))
                    .and_then(|resolved| resolved.ComputedStyle())
                {
                    behavior = style.GetScrollBehavior();
                }
            }
            doc.SetProgrammaticScrollOffset(
                target,
                request.offset,
                if behavior == ScrollBehavior::kSmooth {
                    ViewportScrollBehavior::Smooth
                } else {
                    ViewportScrollBehavior::Instant
                },
                if request.relative {
                    ScrollSourceType::kRelativeScroll
                } else {
                    ScrollSourceType::kAbsoluteScroll
                },
            );
        })),
        // Document::UpdateStyleAndLayoutTreeForElement (document.cc:2933-2954):
        // the Document's style update, then the element's ensured style when
        // it is outside the flat tree (Element::EnsureComputedStyle).
        update_style: Some({
            let doc = doc.clone();
            Box::new(move |node: dom::Node| {
                let lifecycle = doc.document.borrow().GetDocument().Lifecycle().clone();
                lifecycle.UpdateStyleAndLayoutTree();
                let mut document = doc.document.borrow_mut();
                let Some(element) = node.AsElement(document.GetDocument()) else {
                    return;
                };
                let mut heap_scope = foundation::LayoutHeapScope::new();
                match doc.style.borrow_mut().UpdateForElement(&mut document, element) {
                    Ok(_) => {}
                    // Element::EnsureComputedStyle returns no style outside an
                    // active document (element.cc: !InActiveDocument()), and
                    // Document::UpdateStyleAndLayoutTreeForElement returns
                    // early for an inactive one: script holding an element of
                    // a navigated-away Document reads an empty style.
                    Err(style::DocumentStyleError::DetachedDocument) => {}
                    Err(error) => panic!("computed style ensure failed: {error}"),
                }
                heap_scope.DeferCollection();
            })
        }),
        // CSSComputedStyleDeclaration of a custom property (after the
        // update_style door ran): the element's computed StyleVariables.
        read_custom_property: Some({
            let doc = doc.clone();
            Box::new(move |element: dom::Element, name: &str| {
                let document = doc.document.borrow();
                let style = doc.style.borrow();
                let value = style.Query().ComputedCustomPropertyValue(
                    document.GetDocument(),
                    element.Id(),
                    name,
                );
                value
            })
        }),
        // CSSStyleSheet::insertRule / deleteRule on a document-owned sheet:
        // the frame's ResourceFetcher commits the sheet into its Document
        // (font faces and URLs resolved against the Document's base URL).
        emit_style_sheet: Some({
            let doc = doc.clone();
            let invalidate = invalidate.clone();
            Box::new(move |sheet| {
                let resources = doc.Resources().expect("CSSOM before navigation");
                let invalidation = resources
                    .AddParsedStyleSheet(sheet, &resources.BaseURL())
                    .unwrap_or_else(|e| std::panic::panic_any(e));
                invalidate(invalidation);
            })
        }),
        // StyleEngine::SetNeedsActiveStyleUpdate for a constructed sheet or
        // adoptedStyleSheets change: the Document schedules its own lifecycle.
        invalidate_style: Some({
            let doc = doc.clone();
            Box::new(move || {
                let lifecycle = doc.document.borrow().GetDocument().Lifecycle().clone();
                lifecycle.ScheduleVisualUpdate();
                // A sheet change reaches no image element: CSS images are
                // requested by each element's style resolution
                // (StyleImageReferenceRevision).
                invalidate(LifecycleInvalidation {
                    style: true,
                    active_style_sheets: true,
                    ..LifecycleInvalidation::NONE
                });
            })
        }),
        read_viewport_scroll: Some({
            let doc = doc.clone();
            Box::new(move || {
                // Assembly only: Layout supplies its viewport range and the
                // LayoutView's PaintLayerScrollableArea its offset (the
                // offset's only owner); canonical Style supplies scroll policy.
                let lifecycle = doc.document.borrow().GetDocument().Lifecycle().clone();
                lifecycle.UpdateStyleAndLayout();
                let _document_lease = LeaseLayoutDocument(&doc.document);
                let layout = doc.layout.borrow();
                let range = layout.Query().Output()?.Root().ScrollRange();
                let owner = doc.document.borrow();
                let tree = owner.GetDocument();
                let root = tree.DocumentElement()?;
                let native = tree
                    .ResolvedStyleFor(root)
                    .map(|resolved| unsafe { &*resolved.computed_style_owner.Get() })?;
                Some(ViewportScrollState {
                    target_node_id: tree.Node(root).Id(),
                    offset: layout
                        .Scroll()
                        .ScrollOffset(tree.Node(root).Id())
                        .unwrap_or_default(),
                    minimum: range.minimum,
                    maximum: range.maximum,
                    layout_zoom_factor: FrameLayoutZoomFactor(&doc),
                    smooth_behavior: native.GetScrollBehavior().value() == 2,
                    snap: !native.GetScrollSnapType().is_none,
                })
            })
        }),
        read_metric: Some({
            let doc = doc.clone();
            Box::new(move |element: dom::Element, name: &str| {
                let id = element.Id();
                if !UpdateStyleAndLayoutForNode(&doc, id) {
                    return None;
                }
                let query = layout::result::LayoutMetric::try_from(name).ok()?;
                let _document_lease = LeaseLayoutDocument(&doc.document);
                let layout = doc.layout.borrow();
                // Element::scrollLeft / scrollTop / setScrollLeft /
                // setScrollTop / ScrollLayoutBoxTo / ScrollLayoutBoxBy
                // (element.cc:2657, 2706, 2750, 2807, 3000, 3032) read the
                // offset and range of GetLayoutBoxForScrolling()'s area: a
                // text field's inner editor (html_input_element.cc:
                // 2613-2617); no box reads 0. scrollWidth / scrollHeight /
                // client* stay on GetLayoutBox() (element.cc:2842-2890).
                let id = match query {
                    layout::result::LayoutMetric::ScrollOffsetLeft
                    | layout::result::LayoutMetric::ScrollOffsetTop
                    | layout::result::LayoutMetric::MinimumScrollLeft
                    | layout::result::LayoutMetric::MaximumScrollLeft
                    | layout::result::LayoutMetric::MinimumScrollTop
                    | layout::result::LayoutMetric::MaximumScrollTop => {
                        match layout.Scroll().LayoutBoxForScrollingNode(id) {
                            Some(id) => id,
                            None => return Some(0.0),
                        }
                    }
                    _ => id,
                };
                let output = layout.Query().Output()?;
                output.Node(id).map_or(Some(0.0), |node| node.Metric(query))
            })
        }),
        // HTMLElement::unclosedOffsetParent (html_element.cc:4378-4387):
        // UpdateStyleAndLayoutForNode, then LayoutObject::OffsetParent(this)
        // over the element's resident LayoutObject; null without one.
        read_offset_parent: Some({
            let doc = doc.clone();
            Box::new(move |element: dom::Element| {
                let id = element.Id();
                if !UpdateStyleAndLayoutForNode(&doc, id) {
                    return None;
                }
                let _document_lease = LeaseLayoutDocument(&doc.document);
                let layout = doc.layout.borrow();
                let output = layout.Query().Output()?;
                let parent = output.Node(id).and_then(|node| node.OffsetParent());
                parent
            })
        }),
        // Element::innerText (element_inner_text.cc:502-513):
        // UpdateStyleAndLayoutForNode, then the collector.
        read_inner_text: Some({
            let doc = doc.clone();
            Box::new(move |element: dom::Element| {
                UpdateStyleAndLayoutForNode(&doc, element.Id());
                let layout = doc.layout.borrow();
                let owner = doc.document.borrow();
                let _document_lease = layout::lifecycle::DocumentLease::new(owner.GetDocument());
                local_frame_window::ElementInnerTextFromLayout(
                    layout.Query().Output().as_ref(),
                    owner.GetDocument(),
                    element,
                )
            })
        }),
        // Range::getClientRects / BoundingRect (range.cc:1681-1695,
        // 1807-1833): Document::UpdateStyleAndLayout(kJavaScript), then
        // GetBorderAndTextQuads over the sources the DOM area walked: an
        // element's LayoutObject::AbsoluteQuads, a Text node's
        // ComputeTextQuads, each adjusted by Document::
        // AdjustQuadsForScrollAndAbsoluteZoom, as bounding boxes.
        read_range_geometry: Some({
            let doc = doc.clone();
            Box::new(move |sources: &[webapi::dom_bindings::RangeQuadSource]| {
                let lifecycle = doc.document.borrow().GetDocument().Lifecycle().clone();
                lifecycle.UpdateStyleAndLayout();
                let standardized_browser_zoom = doc
                    .document
                    .borrow()
                    .GetDocument()
                    .StandardizedBrowserZoomEnabled();
                let _document_lease = LeaseLayoutDocument(&doc.document);
                let layout = doc.layout.borrow();
                let Some(output) = layout.Query().Output() else {
                    return Vec::new();
                };
                let mut rects = Vec::new();
                for source in sources {
                    let quads = match *source {
                        webapi::dom_bindings::RangeQuadSource::Element(id) => output
                            .Node(id)
                            .map(|node| node.RangeElementQuads(true, standardized_browser_zoom)),
                        webapi::dom_bindings::RangeQuadSource::Text { node_id, start, end } => output
                            .Node(node_id)
                            .map(|node| {
                                node.RangeTextQuads(start, end, true, standardized_browser_zoom)
                            }),
                    };
                    rects.extend(quads.into_iter().flatten().map(|quad| {
                        let bounds = quad.BoundingBox();
                        paint::artifact::PaintRect {
                            x: bounds.x() as f64,
                            y: bounds.y() as f64,
                            width: bounds.width() as f64,
                            height: bounds.height() as f64,
                        }
                    }));
                }
                rects
            })
        }),
        // Element::scrollIntoViewWithOptions / scrollIntoViewIfNeeded
        // (element.cc:2296-2385): Document::UpdateStyleAndLayoutForNode,
        // nothing without a LayoutObject or a Page, then
        // scroll_into_view_util::ScrollRectToVisible over the element's
        // resident LayoutObject; the moved scrollers reach the frame's
        // owners (scroll events, smooth requests, repaint).
        scroll_into_view: Some({
            let doc = doc.clone();
            Box::new(move |element: dom::Element, request: webapi::dom_bindings::ScrollIntoViewRequest| {
                let id = element.Id();
                if !UpdateStyleAndLayoutForNode(&doc, id) {
                    return;
                }
                let Some(frame) = doc.Frame() else {
                    return;
                };
                if frame.Page().is_none() {
                    return;
                }
                let result = doc
                    .layout
                    .borrow_mut()
                    .ScrollMut()
                    .NativeScrollSource(id)
                    .map(|mut source| match request {
                        webapi::dom_bindings::ScrollIntoViewRequest::Options {
                            block,
                            inline,
                            behavior,
                        } => source.ScrollIntoViewWithOptions(layout::values::ScrollIntoViewOptions {
                            block: ScrollLogicalPositionFor(block),
                            inline_position: ScrollLogicalPositionFor(inline),
                            behavior: ScrollBehaviorFor(behavior),
                        }),
                        webapi::dom_bindings::ScrollIntoViewRequest::IfNeeded {
                            center_if_needed,
                        } => source.ScrollIntoViewIfNeeded(center_if_needed),
                    });
                if let Some(result) = result {
                    frame.ApplyNativeScrollResult(&doc, result);
                }
            })
        }),
        // TreeScope::ElementFromPoint / ElementsFromPoint's hit test
        // (tree_scope.cc:220-261, 422-436): an inactive Document or a point
        // outside the layout viewport's visible content (excluding
        // scrollbars, PointInFrameContentIfVisible after
        // UpdateStyleAndLayout(kHitTest)) hits nothing; otherwise the
        // frame's Interaction hit-tests its LayoutView at the point scaled
        // by the frame's LayoutZoomFactor.
        hit_test_point: Some({
            let doc = doc.clone();
            Box::new(move |x: f64, y: f64, list_based: bool| {
                let lifecycle = {
                    let owner = doc.document.borrow();
                    let tree = owner.GetDocument();
                    if !tree.IsActive() {
                        return None;
                    }
                    tree.Lifecycle().clone()
                };
                let frame = doc.Frame()?;
                // The update borrows the Document mutably: no Document
                // borrow is held.
                lifecycle.UpdateStyleAndLayout();
                let zoom = FrameLayoutZoomFactor(&doc).max(f64::MIN_POSITIVE);
                let (width, height) = {
                    let _document_lease = LeaseLayoutDocument(&doc.document);
                    doc.layout.borrow().Scroll().LayoutViewportVisibleContentSize()?
                };
                // gfx::ScaleToRoundedRect(visible, 1 / zoom).Contains(
                // gfx::ToRoundedPoint(point)).
                let (visible_width, visible_height) =
                    ((width as f64 / zoom).round(), (height as f64 / zoom).round());
                let (px, py) = (x.round(), y.round());
                if !(px >= 0.0 && py >= 0.0 && px < visible_width && py < visible_height) {
                    return None;
                }
                let page = frame.Page()?;
                let binding = super::frame_view_host::FrameViewHost::Binding(&frame)?;
                page.interaction_engine
                    .HitTesting()
                    .NodesAtPoint(&binding, layout::values::Offset { x, y }, list_based)
                    .ok()
            })
        }),
        // Document::caretRangeFromPoint (document.cc): no LayoutView answers
        // null; HitTestInDocument checks PointInFrameContentIfVisible after
        // UpdateStyleAndLayout(kHitTest) and hit-tests the LayoutView at the
        // point scaled by the frame's LayoutZoomFactor; the frame's
        // Interaction answers HitTestResult::GetPosition, parent anchored.
        caret_position_point: Some({
            let doc = doc.clone();
            Box::new(move |x: f64, y: f64| {
                let lifecycle = {
                    let owner = doc.document.borrow();
                    let tree = owner.GetDocument();
                    if !tree.IsActive() {
                        return None;
                    }
                    tree.Lifecycle().clone()
                };
                let frame = doc.Frame()?;
                // The update borrows the Document mutably: no Document
                // borrow is held.
                lifecycle.UpdateStyleAndLayout();
                let zoom = FrameLayoutZoomFactor(&doc).max(f64::MIN_POSITIVE);
                let (width, height) = {
                    let _document_lease = LeaseLayoutDocument(&doc.document);
                    doc.layout.borrow().Scroll().LayoutViewportVisibleContentSize()?
                };
                let (visible_width, visible_height) =
                    ((width as f64 / zoom).round(), (height as f64 / zoom).round());
                let (px, py) = (x.round(), y.round());
                if !(px >= 0.0 && py >= 0.0 && px < visible_width && py < visible_height) {
                    return None;
                }
                let page = frame.Page()?;
                let binding = super::frame_view_host::FrameViewHost::Binding(&frame)?;
                page.interaction_engine
                    .HitTesting()
                    .CaretPositionAtPoint(&binding, layout::values::Offset { x, y })
                    .ok()
                    .flatten()
            })
        }),
        read_viewport_size: Some({
            let doc = doc.clone();
            Box::new(move || {
                // LocalDOMWindow::GetViewportSize (local_dom_window.cc:1733-1781).
                // Minimum page scale depends on content width. A resize listener
                // can query the frame before the normal layout pass runs.
                let frame = doc.Frame()?;
                let page = frame.Page()?;
                // Blink: local_dom_window.cc:1746-1749 GetViewportSize: only the
                // main frame's viewport depends on the page scale.
                if !frame.IsMainFrame() || page.visual_viewport.constraints.borrow().widget.is_none() {
                    return None;
                }
                let lifecycle = doc.document.borrow().GetDocument().Lifecycle().clone();
                lifecycle.UpdateStyleAndLayout();
                let size = page.MainFrameSize();
                let zoom = FrameLayoutZoomFactor(&doc);
                Some(((f64::from(size.width()) / zoom).round() as i32,
                      (f64::from(size.height()) / zoom).round() as i32))
            })
        }),
        read_visual_viewport: Some({
            let doc = doc.clone();
            Box::new(move || {
                let frame = doc.Frame()?;
                // Blink: DOMVisualViewport reads the Page's VisualViewport only
                // for the main frame (dom_visual_viewport.cc: a subframe's
                // visual viewport is its LocalFrameView).
                if !frame.IsMainFrame() {
                    return None;
                }
                let page = frame.Page()?;
                let size = page.VisibleViewportSize();
                let zoom = page.visual_viewport.zoom.borrow();
                let offset = zoom.VisualOffset();
                let layout_zoom = FrameLayoutZoomFactor(&doc);
                Some(webapi::dom_bindings::VisualViewportGeometry {
                    offset_left: f64::from(offset.x()) / layout_zoom,
                    offset_top: f64::from(offset.y()) / layout_zoom,
                    width: f64::from(size.width()) / layout_zoom,
                    height: f64::from(size.height()) / layout_zoom,
                    scale: f64::from(zoom.Scale()),
                })
            })
        }),
        read_geometry: Some(Box::new(move |element: dom::Element| {
            let id = element.Id();
            if !UpdateStyleAndLayoutForNode(&doc, id) {
                return Vec::new();
            }
            let frame_layout_zoom = FrameLayoutZoomFactor(&doc) as f32;
            let standardized_browser_zoom = doc
                .document
                .borrow()
                .GetDocument()
                .StandardizedBrowserZoomEnabled();
            let _document_lease = LeaseLayoutDocument(&doc.document);
            let rects = doc
                .layout
                .borrow()
                .Query()
                .Output()
                .and_then(|output| output.Node(id))
                .map_or_else(Vec::new, |node| {
                    node.HTMLClientRectsForDocument(frame_layout_zoom, standardized_browser_zoom)
                        .into_iter()
                        .map(|rect| paint::artifact::PaintRect {
                            x: rect.x,
                            y: rect.y,
                            width: rect.width,
                            height: rect.height,
                        })
                        .collect()
                });
            rects
        })),
        ..Default::default()
    }
}

/// V8ScrollLogicalPosition of a converted ScrollIntoViewOptions member.
fn ScrollLogicalPositionFor(value: &str) -> layout::values::ScrollLogicalPosition {
    use layout::values::ScrollLogicalPosition as Position;
    match value {
        "start" => Position::Start,
        "center" => Position::Center,
        "end" => Position::End,
        "nearest" => Position::Nearest,
        _ => Position::Auto,
    }
}

/// scroll_into_view_util::CreateScrollIntoViewParams's behavior
/// (scroll_into_view_util.cc:766-772): smooth and instant, else auto.
fn ScrollBehaviorFor(value: &str) -> layout_style::style::scroll_enums::mojom::blink::ScrollBehavior {
    use layout_style::style::scroll_enums::mojom::blink::ScrollBehavior;
    match value {
        "smooth" => ScrollBehavior::kSmooth,
        "instant" => ScrollBehavior::kInstant,
        _ => ScrollBehavior::kAuto,
    }
}

/// The async Clipboard API's view of one frame (`webapi::dom_bindings::
/// SystemClipboardHost`): LocalFrame::GetSystemClipboard is the frame's
/// WebLocalFrameClient clipboard (the host's for the main frame), and the
/// permission is the frame's ContentSettingsClient clipboard setting.
struct FrameSystemClipboard {
    document: Weak<FrameDocument>,
}

impl FrameSystemClipboard {
    fn Client(&self) -> Option<Rc<RefCell<dyn WebLocalFrameClient>>> {
        Some(self.document.upgrade()?.Frame()?.WebClient())
    }
}

impl webapi::dom_bindings::SystemClipboardHost for FrameSystemClipboard {
    /// ClipboardPromise::ValidatePreconditions (clipboard_promise.cc:
    /// 710-783): ContentSettingsClient::AllowReadFromClipboard /
    /// AllowWriteToClipboard grant it. Otherwise the permission service
    /// decides; Chrome's ClipboardPermissionContext grants a sanitized write
    /// made with a user gesture and has no prompt to grant anything else
    /// here, so those are denied.
    fn PermissionGranted(&self, write: bool, has_transient_user_activation: bool) -> bool {
        let Some(client) = self.Client() else {
            return false;
        };
        let policy = client.borrow().ClipboardAccessPolicy();
        if if write { policy.allow_write } else { policy.allow_read } {
            return true;
        }
        // The permission service for the frame Document's origin.
        let origin = url::Url::parse(&self.DocumentURL())
            .map(|url| url.origin().ascii_serialization())
            .unwrap_or_default();
        let granted = client
            .borrow()
            .ClipboardPermissionGranted(&origin, write, has_transient_user_activation);
        granted
    }
    /// SystemClipboard::ReadPlainText(kStandard).
    fn ReadPlainText(&self) -> Option<String> {
        let client = self.Client()?;
        let snapshot = client.borrow().ReadClipboard().ok()?;
        Some(snapshot.plain_text)
    }
    /// SystemClipboard::WritePlainText + CommitWrite.
    fn WritePlainText(&self, text: &str) -> bool {
        let Some(client) = self.Client() else {
            return false;
        };
        let snapshot = interaction::embedder::editing::PrimaryClipboardSnapshot {
            plain_text: text.to_owned(),
            ..Default::default()
        };
        let written = client.borrow().WriteClipboard(&snapshot).is_ok();
        written
    }
    /// SystemClipboard::WritePlainText / WriteHTML / WriteSvg, then
    /// CommitWrite: one snapshot replaces the clipboard's contents.
    fn WriteRepresentations(&self, representations: &webapi::dom_bindings::ClipboardRepresentations) -> bool {
        let Some(client) = self.Client() else {
            return false;
        };
        let snapshot = interaction::embedder::editing::PrimaryClipboardSnapshot {
            plain_text: representations.plain_text.clone().unwrap_or_default(),
            html: representations.html.as_ref().map(|(markup, url)| {
                interaction::embedder::editing::ClipboardHtml {
                    markup: markup.clone(),
                    source_url: url.clone(),
                    fragment_start: 0,
                    fragment_end: markup.encode_utf16().count() as u32,
                }
            }),
            svg: representations.svg.clone(),
            ..Default::default()
        };
        let written = client.borrow().WriteClipboard(&snapshot).is_ok();
        written
    }
    fn ReadRepresentations(&self) -> Option<webapi::dom_bindings::ClipboardReadRepresentations> {
        let client = self.Client()?;
        let snapshot = client.borrow().ReadClipboard().ok()?;
        Some(webapi::dom_bindings::ClipboardReadRepresentations {
            plain_text: snapshot.plain_text,
            html: snapshot.html.map(|html| {
                (
                    html.markup,
                    html.source_url,
                    html.fragment_start as usize,
                    html.fragment_end as usize,
                )
            }),
            svg: snapshot.svg,
        })
    }
    fn CreateStrictlyProcessedMarkup(&self, markup: &str, start: usize, end: usize, url: &str) -> Option<String> {
        let units: Vec<u16> = markup.encode_utf16().collect();
        let end = end.min(units.len());
        let start = start.min(end);
        interaction::clipboard::CreateStrictlyProcessedMarkupWithContext(
            &crate::markup_sanitization::BrowserMarkupSanitizationHost,
            &units,
            start,
            end,
            url,
            interaction::embedder::editing::ResolveUrls::All,
        )
        .ok()
        .flatten()
        .map(|units| String::from_utf16_lossy(&units))
    }
    fn DocumentURL(&self) -> String {
        self.document
            .upgrade()
            .map(|document| document.document.borrow().GetDocument().DocumentURL().to_owned())
            .unwrap_or_default()
    }
}

/// The FontFace services of one frame Document (`webapi::dom_bindings::
/// FontFaceHost`): its DocumentResourceFetcher owns the CSSFontFace sources
/// (RemoteFontFaceSource / BinaryDataFontFaceSource) and the publication of
/// loaded connected faces to the font engine's FontFaceCache; the frame's
/// resource host takes the lifecycle invalidation a FontFaceCache change
/// reports (CSSFontSelector::FontFaceInvalidated).
struct FrameFontFaceHost {
    document: Weak<FrameDocument>,
}

impl FrameFontFaceHost {
    fn Resources(&self) -> Option<(Rc<FrameDocument>, Rc<DocumentResourceFetcher>)> {
        let document = self.document.upgrade()?;
        let resources = document.Resources()?;
        Some((document, resources))
    }
}

impl webapi::dom_bindings::FontFaceHost for FrameFontFaceHost {
    fn Create(
        &self,
        family: &str,
        source: webapi::dom_bindings::FontFaceSourceInit,
        descriptors: &[(&str, &str)],
    ) -> Option<Rc<dom::font_loading::FontFace>> {
        let (_, resources) = self.Resources()?;
        let source = match source {
            webapi::dom_bindings::FontFaceSourceInit::CSS(text) => {
                document_resources::FontFaceSourceInput::CSS(foundation::String::from(text))
            }
            webapi::dom_bindings::FontFaceSourceInit::Binary(bytes) => {
                document_resources::FontFaceSourceInput::Binary(bytes)
            }
        };
        Some(resources.CreateFontFaceFromIDL(family, source, descriptors))
    }
    fn SetDescriptor(
        &self,
        face: &Rc<dom::font_loading::FontFace>,
        name: &str,
        value: &str,
    ) -> Result<(), dom::font_loading::FontFaceError> {
        let Some((_, resources)) = self.Resources() else {
            return Err(dom::font_loading::FontFaceError {
                name: "InvalidStateError",
                message: foundation::String::from("The document has no font resources."),
            });
        };
        resources.SetFontFaceDescriptor(face, name, &foundation::String::from(value))
    }
    fn Load(&self, face: &Rc<dom::font_loading::FontFace>) {
        if let Some((_, resources)) = self.Resources() {
            resources.ImperativeLoadFontFace(face);
        }
    }
    fn LoadFonts(
        &self,
        faces: Vec<Rc<dom::font_loading::FontFace>>,
        promise: Rc<dyn dom::font_loading::FontFaceArrayPromise>,
    ) {
        if let Some((_, resources)) = self.Resources() {
            resources.LoadFontFaceArray(faces, promise);
        }
    }
    fn FontFaceSetChanged(&self) {
        if let Some((document, resources)) = self.Resources() {
            resources.FontFaceSetMembershipChanged(&super::frame_resources::FrameResourceHost::For(
                &document,
            ));
        }
    }
}

/// LocalFrame::LayoutZoomFactor of `doc`'s frame: the Page's
/// FrameEnvironment zoom (1 for a Document that left its Page).
fn FrameLayoutZoomFactor(doc: &FrameDocument) -> f64 {
    doc.Frame()
        .and_then(|frame| frame.Page())
        .map_or(1.0, |page| page.FrameEnvironment().layout_zoom_factor)
}
