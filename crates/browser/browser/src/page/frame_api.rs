//! The frame-facing API (Blink LocalFrame / FrameTree): what frame code asks
//! of its frame, its tree and its Page. Frame code reaches the Page through
//! these methods, not through PageState fields.
use super::local_frame::{FrameTree, LocalFrame};
use super::local_frame_client::LocalFrameClientImpl;
use super::*;

#[allow(non_snake_case)]
impl LocalFrame {
    /// The frame tree this frame belongs to.
    pub(crate) fn Tree(&self) -> Option<Rc<FrameTree>> {
        self.domain.upgrade()
    }
    /// Frame::IsMainFrame (frame.h: `!Tree().Parent()`). Every child
    /// LocalFrame is created for its owner element (FrameTree::Create); the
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
    pub(crate) fn LocalFrameRoot(self: &Rc<Self>) -> Option<Rc<LocalFrame>> {
        let mut frame = self.clone();
        while !frame.IsLocalRoot() {
            frame = frame.Parent()?;
        }
        Some(frame)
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
        self.Tree()?.Page()
    }
    /// Frame::Parent (None for the main frame, which has no owner element).
    pub(crate) fn Parent(&self) -> Option<Rc<LocalFrame>> {
        let parent = self.ParentId()?;
        self.Tree()?.FrameOrMain(parent)
    }
    /// LocalFrame::GetDocument: the frame's current Document.
    pub(crate) fn CurrentDocument(&self) -> Option<Rc<FrameDocument>> {
        self.runtime.borrow().clone()
    }
    /// LocalFrame::DomWindow(): the Window of the frame's current Document
    /// (None on a scriptless Page, and for an initial empty Document, the
    /// main frame's or a child frame's, until script first reaches its
    /// Window: LocalFrame::EnsureDomWindow).
    pub(crate) fn DomWindow(&self) -> Option<Rc<LocalDOMWindow>> {
        self.runtime.borrow().as_ref().and_then(|runtime| runtime.Window())
    }
    /// LocalFrame::Loader (core/frame/local_frame.h): the frame's
    /// FrameLoader, created with the frame (FrameTree::Create, FrameLoader::
    /// Init) and living as long as it.
    pub(crate) fn Loader(&self) -> &Rc<dyn loader::IFrameLoaderEngine> {
        self.loader
            .get()
            .expect("FrameLoader::Init runs when the LocalFrame is created")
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
        let Some(tree) = self.Tree() else {
            return false;
        };
        tree.dirty.set(true);
        let Some(page) = tree.Page() else {
            return false;
        };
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
            if let Ok(owner) = doc.engines.document.Handle().try_borrow() {
                owner.GetDocument().Lifecycle().ScheduleVisualUpdate();
            }
        }
    }
}

/// Frame::GetPage's owner as the frame tree holds it (Blink's FrameTree
/// reaches its Page through its frames): weak, as the Page owns the tree.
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
    pub(super) main_document: Rc<FrameDocument>,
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

    /// The Page's frame tree (Page::MainFrame and its descendants).
    pub(super) fn FrameTree(&self) -> &Rc<FrameTree> {
        &self.local_frames
    }
    /// Page::MainFrame.
    pub(crate) fn MainFrame(&self) -> &Rc<LocalFrame> {
        &self.local_frames.main_frame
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
    pub(crate) fn IsMainDocument(&self, document: &FrameDocument) -> bool {
        self.local_frames
            .main_frame
            .runtime
            .borrow()
            .as_ref()
            .is_some_and(|current| std::ptr::eq(Rc::as_ptr(current), document))
    }
    /// Any local frame's Document has a scroll event queued for the next
    /// rendering opportunity's scroll steps (FrameTree::HasPendingScrollEvents).
    pub(super) fn HasPendingScrollEvents(&self) -> bool {
        self.FrameTree().HasPendingScrollEvents()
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

#[allow(non_snake_case)]
impl FrameTree {
    /// Frame::GetPage for every frame of the tree.
    pub(crate) fn Page(&self) -> Option<Rc<PageState, crate::MemoryAllocator>> {
        self.page.upgrade()
    }
    /// The frame with identity `token`, the main frame included.
    pub(crate) fn FrameOrMain(&self, token: u64) -> Option<Rc<LocalFrame>> {
        if token == self.root {
            return Some(self.main_frame.clone());
        }
        self.Frame(token)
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
            .unwrap_or_else(|| self.MainFrame().View().layout_size.get())
    }

    pub(super) fn MainFrameSize(&self) -> gfx::Size {
        let view = self.MainFrame().View();
        let size = match view.layout_viewport.get().and_then(|v| v.root_scroller_visible_size) {
            Some(frame) => layout::values::Size { width: frame.width.into(), height: frame.height.into() },
            None => view.layout_size.get(),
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
