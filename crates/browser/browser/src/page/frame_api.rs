//! The frame-facing API (Blink LocalFrame / Page): what frame code asks
//! of its frame, its tree and its Page. Frame code reaches the Page through
//! these methods, not through PageState fields.
use super::local_frame::LocalFrame;
use super::local_frame_client::LocalFrameClientImpl;
use super::*;

#[allow(non_snake_case)]
impl LocalFrame {
    /// Frame::IsMainFrame (frame.h: `!Tree().Parent()`). Every child
    /// LocalFrame is created for its owner element (LocalFrame::CreateChild); the
    /// main frame alone has none.
    pub(crate) fn IsMainFrame(&self) -> bool {
        self.ParentId().is_none()
    }

    /// The parent identity is available even while the tree is detaching.
    /// For the root, the raw parent slot has no associated frame.
    pub(crate) fn ParentId(&self) -> Option<u64> {
        self.state.Owner().map(|_| self.parent)
    }
    /// LocalFrame::IsLocalRoot. Rechrom's Page is the one local root: the
    /// frame without a parent owns the widget, the PaintController and the
    /// cc main half; every child frame renders through it.
    pub(crate) fn IsLocalRoot(&self) -> bool {
        self.state.Owner().is_none()
    }
    /// LocalFrame::LocalFrameRoot: the nearest ancestor-or-self local root
    /// (the main frame for every frame of Rechrom's Page).
    pub(crate) fn LocalFrameRoot(&self) -> Option<Rc<LocalFrame>> {
        Some(self.Page()?.MainFrame().clone())
    }

    pub(super) fn FindFrame(&self, token: u64) -> Option<Rc<LocalFrame>> {
        self.Page()?.FindFrame(token)
    }

    pub(super) fn FindSubframe(&self, token: u64) -> Option<Rc<LocalFrame>> {
        self.Page()?.FindSubframe(token)
    }
    /// LocalFrame::GetEventHandlerRegistry (core/frame/local_frame.cc):
    /// `LocalFrameRoot().event_handler_registry_`, the one registry every
    /// frame of the local root shares. None once the frame left its tree.
    pub(crate) fn GetEventHandlerRegistry(
        self: &Rc<Self>,
    ) -> Option<Rc<interaction::events::EventHandlerRegistryTargets>> {
        self.LocalFrameRoot()?.event_handler_registry.clone()
    }
    /// Frame::GetPage.
    pub(crate) fn Page(&self) -> Option<Rc<PageState, crate::MemoryAllocator>> {
        if self.state.Lifecycle().GetState() == dom::frame_lifecycle::FrameLifecycleState::Detached {
            return None;
        }
        self.page.upgrade()
    }
    /// Frame::Parent (None for the main frame, which has no owner element).
    pub(crate) fn Parent(&self) -> Option<Rc<LocalFrame>> {
        let parent = self.ParentId()?;
        self.FindFrame(parent)
    }
    /// LocalFrame::GetDocument: the frame's current Document.
    /// Keep the exact implementations alive across script or navigation.
    /// Hot paths needing a single engine can borrow its slot directly.
    pub(crate) fn CurrentDocument(&self) -> Option<DocumentEngines> {
        Some(DocumentEngines {
            document: self.document.borrow().as_ref()?.clone(),
            style: self.style.borrow().clone(),
            layout: self.layout.borrow().clone(),
            animation: self.animation.borrow().as_ref().unwrap().clone(),
            clients: self.document_clients.borrow().as_ref().unwrap().clone(),
        })
    }

    pub(super) fn TakeDocument(&self) -> Option<DocumentEngines> {
        Some(DocumentEngines {
            document: self.document.take()?,
            style: self.style.take(),
            layout: self.layout.take(),
            animation: self.animation.take().unwrap(),
            clients: self.document_clients.take().unwrap(),
        })
    }

    pub(super) fn HasBindings(&self, clients: &Rc<document_engines::DocumentBindings>) -> bool {
        self.state.Lifecycle().GetState() == dom::frame_lifecycle::FrameLifecycleState::Attached
            && self.document_clients.borrow().as_ref().is_some_and(|c| Rc::ptr_eq(c, clients))
    }

    pub(super) fn LayoutEngine(
        &self,
    ) -> std::cell::Ref<'_, RefCell<dyn layout::lifecycle::ILayoutEngine>> {
        std::cell::Ref::map(self.layout.borrow(), |layout| {
            layout.as_ref().expect("layout requires an installed engine").as_ref()
        })
    }

    pub(crate) fn DomWindow(&self) -> Option<Rc<LocalDOMWindow>> {
        self.document_clients.borrow().as_ref()?.window.borrow().clone()
    }
    /// LocalFrame::Loader (core/frame/local_frame.h): the frame's
    /// FrameLoader, created with the frame (LocalFrame::CreateChild, FrameLoader::
    /// Init) and living as long as it.
    pub(crate) fn Loader(&self) -> &Rc<dyn loader::IFrameLoaderEngine> {
        self.loader.get().expect("frame loader initialized")
    }
    /// LocalFrame::Client: the frame's LocalFrameClient, the one
    /// LocalFrameClientImpl of every frame (its embedder binding is the
    /// host's WebLocalFrameClient for the main frame, SubframeWebClient for a
    /// child).
    pub(crate) fn Client(&self) -> &Rc<LocalFrameClientImpl> {
        self.client
            .get()
            .expect("the LocalFrameClient is bound when the LocalFrame is created")
    }
    /// WebLocalFrameImpl::Client(): the frame's WebLocalFrameClient (the
    /// host's for the main frame, SubframeWebClient for a child).
    pub(crate) fn WebClient(&self) -> Rc<RefCell<dyn WebLocalFrameClient>> {
        self.Client().WebClient()
    }
    /// The frame's Window performance timeline (WindowPerformance's time
    /// origin); a reused Window keeps it across the Documents it serves.
    pub(crate) fn WindowPerformanceTiming(
        &self,
    ) -> Option<Rc<webapi::realm_global::WindowPerformanceTiming>> {
        Some(self.window_performance_timing.borrow().clone())
    }
    /// The frame's WindowProxyManager (WindowProxy identity survives the
    /// frame's Document commits).
    pub(crate) fn WindowProxy(&self) -> &Rc<script_runner::window_proxy::WindowProxyManager> {
        &self.window_proxy
    }
    /// LocalFrameView::ScheduleAnimation -> PageAnimator::
    /// ScheduleVisualUpdate(frame) (core/frame/local_frame_view.cc,
    /// core/page/page_animator.cc), the same for the main frame and every
    /// iframe: the frame tree records that a local frame needs its
    /// lifecycle, so no retained artifact skips it (LocalFrameView::
    /// UpdateLifecyclePhases runs every non-throttled local frame), and the
    /// local root's Page schedules the animation frame. The Document's
    /// lifecycle state is left as it is.
    pub(crate) fn ScheduleAnimation(&self) -> bool {
        let Some(page) = self.Page() else {
            return false;
        };
        page.frames_dirty.set(true);
        page.ScheduleVisualUpdate();
        true
    }
    /// Document::ScheduleLayoutTreeUpdate (core/dom/document.cc) for this
    /// frame's Document, then ScheduleAnimation: one request for the main
    /// frame and every iframe. The Document rewinds its lifecycle to
    /// kVisualUpdatePending.
    pub(crate) fn ScheduleVisualUpdate(&self) {
        if !self.ScheduleAnimation() {
            return;
        }
        if let Some(doc) = self.CurrentDocument() {
            // An owner that reports while it still holds its Document (a
            // focus-state or parser receiver) already scheduled that
            // Document's update; never re-borrow it here.
            if let Ok(owner) = doc.document.Handle().try_borrow() {
                owner.GetDocument().Lifecycle().ScheduleVisualUpdate();
            }
        }
    }
}

/// Each frame points weakly to the Page that owns its main frame.
pub(super) type WeakPage = Weak<PageState, crate::MemoryAllocator>;

/// The Page-wide facts a frame's Document StyleEngine binds: the Page's
/// media preferences and the main Document's CSSFontSelector (Blink reads
/// them through Frame::GetPage / Page::MainFrame).
pub(super) struct FrameStyleEnvironment {
    pub(super) preferred_color_scheme: PreferredColorScheme,
    pub(super) forced_colors: ForcedColors,
    /// Settings' pointer and hover types (MediaValues::
    /// CalculatePrimaryPointerType and friends).
    pub(super) pointer_device: style::media_queries::web_preferences::PointerDeviceSettings,
    /// The main frame's current Document, whose CSSFontSelector every
    /// child Document shares.
    pub(super) main_document: DocumentEngines,
    /// The Page's FrameEnvironment (Page::GetSettings and the device facts
    /// every frame shares).
    pub(super) frame_environment: std::sync::Arc<layout::values::FrameEnvironment>,
}

#[allow(non_snake_case)]
impl PageState {
    /// One dispatcher for the Page. Only a scripted Window or native
    /// input attachment brings in the default implementation.
    pub(super) fn DocumentEvents(
        &self,
        default: fn() -> crate::DocumentEventEngine,
    ) -> &crate::DocumentEventEngine {
        self.document_events.get_or_init(default)
    }

    pub(super) fn InteractionEngine(
        &self,
    ) -> Option<&dyn interaction::embedder::IInteractionEngine> {
        self.interaction
            .as_ref()
            .map(|registered| registered.engine())
    }

    pub(super) fn ApplyPageInteraction(
        &self,
        mutation: interaction::mutation::PageInteractionMutation<'_>,
    ) {
        if let Some(engine) = self.InteractionEngine() {
            engine.ApplyPage(mutation);
        }
    }

    /// Page::MainFrame is the root of the entire local frame hierarchy.
    pub(crate) fn MainFrame(&self) -> &Rc<LocalFrame> {
        &self.main_frame
    }

    pub(super) fn FindFrame(&self, token: u64) -> Option<Rc<LocalFrame>> {
        if token == self.MainFrame().state.Identity() {
            return Some(self.MainFrame().clone());
        }
        self.FindSubframe(token)
    }

    fn FindSubframe(&self, token: u64) -> Option<Rc<LocalFrame>> {
        self.subframes_by_id.borrow().get(&token)?.upgrade()
    }

    pub(super) fn IndexSubframe(&self, frame: &Rc<LocalFrame>) {
        self.subframes_by_id.borrow_mut().insert(frame.state.Identity(), Rc::downgrade(frame));
    }

    pub(super) fn UnindexSubframe(&self, token: u64) {
        self.subframes_by_id.borrow_mut().remove(&token);
    }

    pub(super) fn SubframeCount(&self) -> usize {
        self.subframes_by_id.borrow().len()
    }

    /// The main frame's FrameLoader (Page::MainFrame()->Loader()).
    pub(crate) fn MainFrameLoader(&self) -> &Rc<dyn loader::IFrameLoaderEngine> {
        self.MainFrame().Loader()
    }
    /// The Page's WindowAgent (the Agent every Window of the Page runs in);
    /// None for a scriptless Page.
    pub(crate) fn WindowAgent(&self) -> Option<&Rc<script_runner::window_agent::WindowAgent>> {
        self.window_agent.as_ref().map(|(agent, _)| agent)
    }
    /// Whether `document` is the main frame's current Document.
    pub(crate) fn IsMainDocument(&self, document: &DocumentEngines) -> bool {
        self.MainFrame().HasBindings(&document.clients)
    }
    /// Any local frame's Document has a scroll event queued for the next
    /// rendering opportunity's scroll steps (LocalFrame::HasPendingScrollEvents).
    pub(super) fn HasPendingScrollEvents(&self) -> bool {
        self.MainFrame().HasPendingScrollEvents()
    }
    /// The Page facts a frame's Document StyleEngine binds.
    pub(super) fn FrameStyleEnvironment(&self) -> FrameStyleEnvironment {
        FrameStyleEnvironment {
            preferred_color_scheme: self.settings.preferred_color_scheme.get(),
            forced_colors: self.settings.forced_colors.get(),
            pointer_device: self.settings.pointer_device.get(),
            frame_environment: self.FrameEnvironment(),
            main_document: self
                .MainFrame()
                .CurrentDocument()
                .expect("the main frame has a current Document"),
        }
    }
}

#[allow(non_snake_case)]
impl super::widget::WebFrameWidget {
    /// WebFrameWidgetImpl::LocalRootImpl()->GetFrame()->GetPage(): the Page
    /// of the widget's local root.
    pub(super) fn Page(&self) -> Option<Rc<PageState, crate::MemoryAllocator>> {
        self.LocalRoot()?.Page()
    }
}

// Moved from visual_viewport.rs: the Page core names PageState.
impl PageState {
    /// WebFrameWidgetImpl::ApplyVisualPropertiesSizing (web_frame_widget_impl.cc:
    /// 2105-2162) supplies the widget and visible viewport in Blink coordinates.
    /// The host keeps the main frame's layout size in CSS pixels. Apply layout
    /// zoom once, before rounding, just as for the widget's paint geometry.
    /// The visible viewport excludes overlapping controls and the keyboard.
    pub(super) fn VisibleViewportSize(&self) -> gfx::Size {
        let frame = self.WidgetViewportSize();
        gfx::Size::new(frame.width(), self.widget.ViewportInsets().visible_height(frame.height()))
    }
    pub(super) fn WidgetSize(&self) -> layout::values::Size {
        self.visual_viewport
            .WidgetSize()
            .unwrap_or_else(|| self.MainFrame().View().LayoutSize())
    }

    pub(super) fn MainFrameSize(&self) -> gfx::Size {
        let view = self.MainFrame().View();
        let size = match view.LayoutViewport().and_then(|v| v.root_scroller_visible_size) {
            Some(frame) => layout::values::Size { width: frame.width.into(), height: frame.height.into() },
            None => view.LayoutSize(),
        };
        self.ZoomedSize(size)
    }

    pub(super) fn WidgetViewportSize(&self) -> gfx::Size {
        self.ZoomedSize(self.WidgetSize())
    }

    pub(super) fn ZoomedSize(&self, size: layout::values::Size) -> gfx::Size {
        let zoom = self.FrameEnvironment().layout_zoom_factor;
        gfx::Size::new(
            (size.width * zoom).round() as i32,
            (size.height * zoom).round() as i32,
        )
    }
}
