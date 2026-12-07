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
                state.main.Current().lazy_image_nodes.borrow_mut().insert(node);
            } else {
                state.main.Current().lazy_image_nodes.borrow_mut().remove(&node);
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
                .main.Current().layout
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
        self.main.Current().style
            .borrow()
            .Query()
            .CSSOMSource()
            .BindReferrerPolicy(resources.ReferrerPolicyReadHandle());
        self.main.Current().connected_resources.SetResources(resources.clone());
        *self.main.Current().resources.borrow_mut() = Some(resources);
    }
    pub(super) fn CreateWebApiDOMHost(self: &Rc<Self>) -> DOMBindingsHost {
        let domain = self.FrameTree();
        let state = MainDocumentPage::new(self);
        DOMBindingsHost {
            // The Web Animations API's door (`web_animations`): the
            // Document's AnimationEngine.
            animation: Some(web_animations::WebAnimationHost(MainDocumentPage::new(self))),
            ..frame_dom_host::FrameWindowDOMHost(
                self.main.Current(),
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

    pub(super) fn ConnectDOMBindings(&self, bindings: &Rc<RefCell<DOMJavaScriptBindings>>) {
        *self.main.Current().bindings.borrow_mut() = Rc::downgrade(bindings);
        self.main.Current().blocking_wheel_targets.borrow_mut().take();
        self.main.Current().blocking_wheel_invalidation_bindings.set(0);
        // The callback clears the cache of the main Document it was bound
        // for; only that Document may retain targets for these bindings.
        let page = self.FrameTree().page.Downgrade();
        let reaches_self = MainDocumentPage::FromWeak(&page)
            .upgrade()
            .is_some_and(|page| std::ptr::eq(Rc::as_ptr(&page), self));
        local_frame_scroll::InteractionScrollOwner::MainFromWeak(&page)
            .BindBlockingWheelInvalidation(&bindings.borrow());
        if reaches_self {
            self.main.Current().blocking_wheel_invalidation_bindings
                .set(Rc::as_ptr(bindings) as *const () as usize);
        }
    }
}
