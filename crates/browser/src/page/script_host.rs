//! The WebAPI DOM host bundle and DOM-binding connection for the root window.
use super::*;

/// Resource connection, the WebAPI DOM host and DOM bindings.
impl PageState {
    pub(super) fn ConnectResources(self: &Rc<Self>, resources: Rc<DocumentResourceFetcher>) {
        // Commit into the parser's supplied arena. That arena owns its CSSOM
        // collection, just as Blink's Document owns its StyleEngine collection.
        let state = Rc::downgrade(self);
        resources.SetStyleSheetReceiver(Rc::new(move |document, sheet| {
            let effects = DocumentEngine::AppendStyleSheetTo(document, sheet);
            if let Some(state) = state.upgrade() {
                // A newly connected sheet can change both geometry and the set
                // of referenced @font-face/image resources. CSSOM owns rule
                // invalidation; Page owns lifecycle and resource discovery.
                // The parser lends this exact Document under its existing
                // mutable arena borrow; the Document scheduled its own
                // lifecycle, and merging the flags never re-borrows
                // PageState::document.
                state.ApplyInvalidation(effects.invalidation);
            }
        }));
        let lazy_state = Rc::downgrade(self);
        resources.SetHTMLImageLazyMonitoring(Rc::new(move |node, monitored| {
            let Some(state) = lazy_state.upgrade() else {
                return;
            };
            if monitored {
                state.lazy_image_nodes.borrow_mut().insert(node);
            } else {
                state.lazy_image_nodes.borrow_mut().remove(&node);
            }
        }));
        // Source: ImageLoader::UpdateLayoutObject and
        // LayoutImage::ImageChanged. ImageResourceContent completion updates
        // the resident LayoutImage which observes that exact content owner;
        // rebuilding DOM/style inputs alone cannot replace this notification
        // because LayoutImageResource intentionally preserves native object
        // identity across lifecycle updates.
        let image_layout_state = Rc::downgrade(self);
        resources.SetHTMLImageLoaderLayoutUpdate(Rc::new(move |node, update| {
            let Some(state) = image_layout_state.upgrade() else {
                return;
            };
            let Some(result) = state
                .main.layout
                .borrow_mut()
                .Resources()
                .UpdateHTMLImageResource(node, update)
            else {
                return;
            };
            if result.needs_layout {
                state.InvalidateLayoutOutput();
            } else {
                state.DocumentLifecycle().ScheduleVisualUpdate();
            }
            state.scroll_only.set(false);
            state.dirty.set(true);
        }));
        self.main.style
            .borrow()
            .Query()
            .CSSOMSource()
            .BindReferrerPolicy(resources.ReferrerPolicyReadHandle());
        self.connected_resources.SetResources(resources.clone());
        *self.resources.borrow_mut() = Some(resources);
    }
    pub(super) fn CreateWebApiDOMHost(self: &Rc<Self>) -> DOMBindingsHost {
        let state = self;
        let style = state.clone();
        let metric = state.clone();
        let inner_text = state.clone();
        let geometry = state.clone();
        let scroll = state.clone();
        let viewport_scroll = state.clone();
        let viewport_scroll_write = state.clone();
        let stylesheet = state.clone();
        let constructed_stylesheet = state.clone();
        let fonts = state.clone();
        let focus_domain = Rc::downgrade(state.local_frames.get().unwrap());
        let focus_frame = state.local_frames.get().unwrap().root;
        let host = DOMBindingsHost {
            document_editor_command: None,
            execute_document_editor_command: None,
            selection: None,
            text_control_selection: None,
            resolve_event_target: None,
            convert_window_view: Some(local_frame_window::WindowViewConverter(Rc::downgrade(
                state.local_frames.get().unwrap(),
            ))),
            project_window_view: Some(local_frame_window::WindowViewProjector(Rc::downgrade(
                state.local_frames.get().unwrap(),
            ))),
            read_layout_zoom: Some({
                let state = Rc::downgrade(state);
                Rc::new(move || {
                    state.upgrade().map_or(1., |state| {
                        state.constraints.borrow().layout_zoom_factor as f32
                    })
                })
            }),
            retain_drag_image: Some(Rc::new(drag_image::RetainImageResource)),
            read_document_focus: Some(Rc::new(move |identity| {
                focus_domain
                    .upgrade()?
                    .DocumentFocusState(focus_frame, identity)
            })),
            validate_form: None,
            read_frame: Some(local_frame_window::FrameReader(
                Rc::downgrade(state.local_frames.get().unwrap()),
                state.main.document.clone(),
            )),
            event_clock: Some(self.InteractionEventClock()),
            cssom_document: self.resources.borrow().as_ref().map(|resources| {
                (
                    self.main.style.borrow().Query().CSSOMSource(),
                    resources.ReferrerPolicyReadHandle(),
                )
            }),
            observer_targets: Some(Rc::new(local_frame_intersection::FrameObserverTargets {
                domain: Rc::downgrade(state.local_frames.get().unwrap()),
                frame: state.local_frames.get().unwrap().root,
            })),
            read_font_loading: Some(Box::new(move || {
                fonts
                    .resources
                    .borrow()
                    .as_ref()
                    .is_some_and(|resources| resources.HasPendingFonts())
            })),
            write_viewport_scroll: Some(Box::new(move |target_node_id, offset, behavior| {
                viewport_scroll_write.SetProgrammaticScrollOffset(
                    target_node_id,
                    offset,
                    behavior,
                    compositor_values::scroll_source_type::ScrollSourceType::kAbsoluteScroll,
                );
            })),
            write_scroll: Some(Box::new(move |element: dom::Element, offset| {
                scroll.ProgrammaticAnimations().CancelAll();
                scroll.SetScrollOffset(document::ScrollMutation {
                    target_node_id: element.Id(),
                    offset,
                    scroll_type: layout_style::style::scroll_enums::mojom::blink::ScrollType::kProgrammatic,
                });
            })),
            // The Web Animations API's door (`web_animations`): the
            // Document's AnimationEngine.
            animation: Some(state.WebAnimationHost()),
            update_style: Some(Box::new(move |node: dom::Node| {
                style.UpdateStyleAndLayoutTreeForNode(node);
            })),
            emit_style_sheet: Some(Box::new(move |sheet| {
                let base = stylesheet
                    .resources
                    .borrow()
                    .as_ref()
                    .expect("CSSOM before navigation")
                    .BaseURL();
                stylesheet.AddParsedStyleSheet(document_resources::CSSOMMutation {
                    style_sheet: sheet,
                    base_url: base,
                });
            })),
            invalidate_style: Some(Box::new(move || {
                constructed_stylesheet.InvalidateStylePreservingGeometry();
            })),
            read_viewport_scroll: Some(Box::new(move || {
                // Assembly only: Layout supplies its viewport range and the
                // LayoutView's PaintLayerScrollableArea its offset (the
                // offset's only owner); canonical Style supplies scroll policy.
                viewport_scroll.EnsureLayoutOutput();
                let _document_lease = LeaseLayoutDocument(&viewport_scroll.main.document);
                let layout = viewport_scroll.main.layout.borrow();
                let range = layout.Query().Output()?.Root().ScrollRange();
                let owner = viewport_scroll.main.document.borrow();
                let tree = owner.GetDocument();
                let root = tree
                    .Node(tree.Root())
                    .Children()
                    .iter()
                    .copied()
                    .find(|&index| tree.Node(index).IsHTMLElement("html"))?;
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
                    layout_zoom_factor: viewport_scroll.constraints.borrow().layout_zoom_factor,
                    smooth_behavior: native.GetScrollBehavior().value() == 2,
                    snap: !native.GetScrollSnapType().is_none,
                })
            })),
            read_metric: Some(Box::new(move |element: dom::Element, name: &str| {
                let id = element.Id();
                if !metric.EnsureLayoutOutputForNode(id) {
                    return None;
                }
                let query = layout::result::LayoutMetric::try_from(name).ok()?;
                let _document_lease = LeaseLayoutDocument(&metric.main.document);
                let layout = metric.main.layout.borrow();
                let output = layout.Query().Output()?;
                output.Node(id).map_or(Some(0.0), |node| node.Metric(query))
            })),
            // Element::innerText (element_inner_text.cc:502-513):
            // UpdateStyleAndLayoutForNode, then the collector.
            read_inner_text: Some(Box::new(move |element: dom::Element| {
                inner_text.EnsureLayoutOutputForNode(element.Id());
                let layout = inner_text.main.layout.borrow();
                let owner = inner_text.main.document.borrow();
                let _document_lease = layout::lifecycle::DocumentLease::new(owner.GetDocument());
                local_frame_window::ElementInnerTextFromLayout(
                    layout.Query().Output().as_ref(),
                    owner.GetDocument(),
                    element,
                )
            })),
            dispatch_synthetic: None,
            submit_form: None,
            read_geometry: Some(Box::new(move |element: dom::Element| {
                let id = element.Id();
                if !geometry.EnsureLayoutOutputForNode(id) {
                    return Vec::new();
                }
                let frame_layout_zoom = geometry.constraints.borrow().layout_zoom_factor as f32;
                let standardized_browser_zoom = geometry
                    .main.document
                    .borrow()
                    .GetDocument()
                    .StandardizedBrowserZoomEnabled();
                let _document_lease = LeaseLayoutDocument(&geometry.main.document);
                let rects = geometry
                    .main.layout
                    .borrow()
                    .Query().Output()
                    .and_then(|output| output.Node(id))
                    .map_or_else(Vec::new, |node| {
                        node.HTMLClientRectsForDocument(
                            frame_layout_zoom,
                            standardized_browser_zoom,
                        )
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
        };
        host
    }

    pub(super) fn ConnectDOMBindings(&self, bindings: &Rc<RefCell<DOMJavaScriptBindings>>) {
        *self.bindings.borrow_mut() = Rc::downgrade(bindings);
        self.blocking_wheel_targets.borrow_mut().take();
        self.blocking_wheel_invalidation_bindings.set(0);
        if let Some(domain) = self.local_frames.get() {
            let page = domain.page.Downgrade();
            // The callback clears the cache of the PageState it names; only
            // that PageState may retain targets for these bindings.
            let reaches_self = std::ptr::eq(page.as_ptr(), self);
            local_frame_scroll::InteractionScrollOwner::Root(page)
                .BindBlockingWheelInvalidation(&bindings.borrow());
            if reaches_self {
                self.blocking_wheel_invalidation_bindings
                    .set(Rc::as_ptr(bindings) as *const () as usize);
            }
        }
    }
}
