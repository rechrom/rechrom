//! The WebAPI DOM host bundle and DOM-binding connection for the root window.
use super::*;

/// Resource connection, the WebAPI DOM host and DOM bindings.
impl PageState {
    pub(super) fn ConnectResources(self: &Rc<Self>, resources: Rc<DocumentResourceFetcher>) {
        // Commit into the parser's supplied arena. That arena owns its CSSOM
        // collection, just as Blink's Document owns its StyleEngine collection.
        let state = MainDocumentPage::new(self);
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
        let lazy_state = MainDocumentPage::new(self);
        resources.SetHTMLImageLazyMonitoring(Rc::new(move |node, monitored| {
            let Some(state) = lazy_state.upgrade() else {
                return;
            };
            if monitored {
                state.MainDocument().lazy_image_nodes.borrow_mut().insert(node);
            } else {
                state.MainDocument().lazy_image_nodes.borrow_mut().remove(&node);
            }
        }));
        // Source: ImageLoader::UpdateLayoutObject and
        // LayoutImage::ImageChanged. ImageResourceContent completion updates
        // the resident LayoutImage which observes that exact content owner;
        // rebuilding DOM/style inputs alone cannot replace this notification
        // because LayoutImageResource intentionally preserves native object
        // identity across lifecycle updates.
        let image_layout_state = MainDocumentPage::new(self);
        resources.SetHTMLImageLoaderLayoutUpdate(Rc::new(move |node, update| {
            let Some(state) = image_layout_state.upgrade() else {
                return;
            };
            let Some(result) = state
                .MainDocument().layout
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
            state.ScheduleVisualUpdate();
        }));
        self.MainDocument().style
            .borrow()
            .Query()
            .CSSOMSource()
            .BindReferrerPolicy(resources.ReferrerPolicyReadHandle());
        self.MainDocument().connected_resources.SetResources(resources.clone());
        *self.MainDocument().resources.borrow_mut() = Some(resources);
    }
    pub(super) fn CreateWebApiDOMHost(self: &Rc<Self>) -> DOMBindingsHost {
        let domain = self.FrameTree();
        let state = MainDocumentPage::new(self);
        DOMBindingsHost {
            // The Web Animations API's door (`web_animations`): the
            // Document's AnimationEngine.
            animation: Some(web_animations::WebAnimationHost(MainDocumentPage::new(self))),
            ..frame_dom_host::FrameWindowDOMHost(
                self.MainDocument(),
                Rc::downgrade(domain),
                domain.root,
                self.constraints.clone(),
                local_frame_scroll::InteractionScrollOwner::Main(self),
                self.InteractionEventClock(),
                // PageState::AddParsedStyleSheet's invalidation route.
                Rc::new(move |invalidation: LifecycleInvalidation| {
                    if let Some(state) = state.upgrade() {
                        state.EndAnimationPaintBatch();
                        state.ApplyInvalidation(invalidation);
                    }
                }),
            )
        }
    }

    /// LocalDOMWindow::Create for the main frame's current Document through
    /// script_runner's Window factory, over the main frame's DOM host and
    /// effect route, with the frame's environment (viewport, device scale
    /// and the Page's media preferences).
    pub(super) fn CreateMainWindow(
        self: &Rc<Self>,
        windows: &script_runner::local_dom_window::WindowScriptFactory,
    ) -> WebApiEngine {
        let web_api = windows.CreateWindow(
            &self.MainDocument().document,
            self.CreateWebApiDOMHost(),
            super::scripting::MainWindowEffects(
                MainDocumentPage::new(self),
                &self.MainDocument().document,
            ),
            self.MainWindowPerformanceTiming(),
        );
        let constraints = self.constraints.borrow();
        script_runner::local_dom_window::ApplyWindowEnvironment(
            &web_api,
            script_runner::local_dom_window::WindowEnvironment {
                width: constraints.available_size.width,
                height: constraints.available_size.height,
                // LocalFrame::DevicePixelRatio is the inspector override
                // (host DSF / layout zoom) multiplied by LayoutZoomFactor.
                // ConstraintSpace already stores their resolved product.
                scale: constraints.device_pixel_ratio,
                preferred_color_scheme: Some(self.preferred_color_scheme.get()),
                forced_colors: Some(self.forced_colors.get()),
                prefers_reduced_motion: Some(constraints.prefers_reduced_motion),
            },
        );
        drop(constraints);
        web_api
    }

    pub(super) fn ConnectDOMBindings(&self, bindings: &Rc<RefCell<DOMJavaScriptBindings>>) {
        // The main frame's Document connects its Window bindings as an
        // iframe's does (FrameDocument::ConnectDOMBindings).
        self.MainDocument()
            .ConnectDOMBindings(&self.FrameTree().main_frame, bindings);
    }
}
