//! The one object through which Interaction reaches a frame: it implements
//! every Interaction embedder trait for that frame (grouped by Interaction as
//! FrameViewServices, FrameServices and ChromeClient, after Blink's
//! LocalFrameView, LocalFrame and ChromeClient). Every frame's client, the
//! main frame's as an iframe's, is bound to the Document it was created for
//! (LocalFrame::GetDocument at that time) and goes inert once a navigation
//! replaces that Document.
use super::local_frame::{FrameTree, LocalFrame};
use super::*;

pub(crate) struct FrameClient {
    pub(crate) frame: Weak<LocalFrame>,
    /// The Document this client serves.
    pub(crate) document: Weak<FrameDocument>,
}

/// The live owners a `FrameClient` resolves for one call (Blink: the
/// service's LocalFrame and, through LocalFrame::GetDocument, its Document).
/// Every frame service of the client (focus, FrameSelection, select controls,
/// popups) reaches its own frame's `FrameDocument` this way, the main frame
/// as an iframe.
pub(super) struct LocalFrameOwners {
    /// Frame::GetPage, for the Page-level engines and ChromeClient.
    pub(super) page: Rc<PageState>,
    pub(super) frame: Rc<LocalFrame>,
    pub(super) document: Rc<FrameDocument>,
    /// Frame::IsMainFrame.
    pub(super) is_main: bool,
}

#[allow(non_snake_case)]
impl FrameClient {
    /// The client for `frame`, bound to the frame's current Document.
    pub(crate) fn For(frame: &Rc<LocalFrame>) -> Rc<Self> {
        let document = frame
            .CurrentDocument()
            .map_or_else(Weak::new, |document| Rc::downgrade(&document));
        Rc::new(Self {
            frame: Rc::downgrade(frame),
            document,
        })
    }
    /// A client that serves no frame (its Page is gone).
    pub(super) fn Detached() -> Rc<Self> {
        Rc::new(Self {
            frame: Weak::new(),
            document: Weak::new(),
        })
    }
    pub(crate) fn Frame(&self) -> Option<Rc<LocalFrame>> {
        self.frame.upgrade()
    }
    pub(crate) fn Tree(&self) -> Option<Rc<FrameTree>> {
        self.Frame()?.Tree()
    }
    pub(crate) fn Page(&self) -> Option<Rc<PageState>> {
        self.Frame()?.Page()
    }
    pub(crate) fn IsMainFrame(&self) -> bool {
        self.Frame().is_some_and(|frame| frame.IsMainFrame())
    }
    /// The live owners; a client whose bound Document was replaced (or whose
    /// frame detached) has none.
    pub(super) fn BoundOwners(&self) -> Option<LocalFrameOwners> {
        let frame = self.Frame()?;
        let page = frame.Page()?;
        let document = self.document.upgrade()?;
        if !frame.IsCurrentRuntime(&document) {
            return None;
        }
        Some(LocalFrameOwners {
            page,
            is_main: frame.IsMainFrame(),
            frame,
            document,
        })
    }
    /// The frame's Document this client serves, or None once the bound
    /// Document was replaced or the frame detached.
    pub(crate) fn Document(&self) -> Option<Rc<FrameDocument>> {
        let current = self.Frame()?.CurrentDocument()?;
        let bound = self.document.upgrade()?;
        Rc::ptr_eq(&bound, &current).then_some(bound)
    }
    /// LocalFrameView::ConvertToRootFrame for this client's frame: each
    /// parent view maps through its owner element until the root view,
    /// which has no parent view (local_frame_view.cc).
    pub(super) fn PointToRootFrame(&self, point: gfx::PointF) -> Option<gfx::PointF> {
        let frame = self.Frame()?;
        Some(frame.Tree()?.MapToRootFrame(frame.state.Identity(), point))
    }
    /// LocalFrameView::ConvertToRootFrame(gfx::RectF) for this client's
    /// frame.
    pub(super) fn RectToRootFrame(&self, rect: gfx::RectF) -> Option<gfx::RectF> {
        let frame = self.Frame()?;
        Some(frame.Tree()?.MapRectToRootFrame(frame.state.Identity(), rect))
    }
}

/// LocalFrameView::ConvertToRootFrame / ConvertFromRootFrame
/// (local_frame_view.cc): a frame view converts through its parent view
/// (`ParentFrameView()`, the owner element's content box in the parent
/// LayoutView) until the root frame view, which has no parent view and
/// converts nothing. One walk serves every frame; the main frame is the
/// walk's end, not a separate case.
#[allow(non_snake_case)]
impl FrameTree {
    pub(super) fn MapToRootFrame(&self, token: u64, point: gfx::PointF) -> gfx::PointF {
        // FrameTree::Frame lists only frames with a parent frame view.
        let Some(frame) = self.Frame(token) else {
            return point;
        };
        let point = self.WithParentLayout(&frame, |layout| {
            layout
                .Query().Output()
                .expect("prepared parent LayoutView")
                .Node(frame.state.Owner().unwrap().Id())
                .expect("native embedded owner")
                .EmbeddedContentPointToDocument(point)
        });
        self.MapToRootFrame(frame.parent, point)
    }
    pub(super) fn MapRectToRootFrame(&self, token: u64, rect: gfx::RectF) -> gfx::RectF {
        let Some(frame) = self.Frame(token) else {
            return rect;
        };
        let rect = self.WithParentLayout(&frame, |layout| {
            layout
                .Query().Output()
                .expect("prepared parent LayoutView")
                .Node(frame.state.Owner().unwrap().Id())
                .expect("native embedded owner")
                .EmbeddedContentRectToDocument(rect)
        });
        self.MapRectToRootFrame(frame.parent, rect)
    }
    /// LocalFrameView::ConvertFromRootFrame: the parent view converts first,
    /// then the owner element's content box; None while an ancestor has no
    /// prepared layout or owner.
    pub(super) fn MapFromRootFrame(&self, token: u64, point: gfx::PointF) -> Option<gfx::PointF> {
        let Some(frame) = self.Frame(token) else {
            return Some(point);
        };
        let point = self.MapFromRootFrame(frame.parent, point)?;
        self.WithParentLayout(&frame, |layout| {
            layout
                .Query().Output()?
                .Node(frame.state.Owner()?.Id())?
                .DocumentPointToEmbeddedContent(point)
        })
    }
}

/// Page::GetAutoscrollController (page.h `autoscroll_controller_`): the one
/// AutoscrollController of the Page, shared by every frame. Its embedding
/// host lives with the Page's input controllers (the EventHandlingUnit's
/// `PageInputControllers`), which every attached frame's EventHandler
/// reaches as LocalFrame::GetPage()'s.
#[allow(non_snake_case)]
impl PageState {
    pub(super) fn AutoscrollController(
        &self,
    ) -> Option<Rc<interaction::embedder::event_handler::PageMouseAutoscroll>> {
        let engine = &self.interaction_engine;
        let services = engine.EventHandling().Page().autoscroll_services.borrow().clone();
        services
    }
    /// The Page's AutoscrollController host, created by the first frame
    /// that binds its scroll owners.
    pub(super) fn EnsureAutoscrollController(
        self: &Rc<Self>,
    ) -> Rc<interaction::embedder::event_handler::PageMouseAutoscroll> {
        let engine = &self.interaction_engine;
        let input = engine.EventHandling().Page().clone();
        let autoscroll = input
            .autoscroll_services
            .borrow_mut()
            .get_or_insert_with(|| {
                interaction::embedder::event_handler::PageMouseAutoscroll::new(
                    input.autoscroll_controller.clone(),
                    Rc::new(super::mouse_autoscroll::PageAutoscrollStop(Rc::downgrade(self))),
                )
            })
            .clone();
        autoscroll
    }
}

/// The frame's page-level ChromeClient reach (Frame::GetPage()->
/// GetChromeClient()): the Page's VisualViewport extent, the host's
/// middle-click autoscroll effects (autoscroll_controller.cc:357-456,
/// 539-613) and the Page and frame identity the EventHandler's chrome
/// calls address.
#[allow(non_snake_case)]
impl FrameClient {
    /// The frame's Page and frame-tree identity, while attached.
    pub(super) fn PageAndToken(&self) -> Option<(Rc<PageState>, u64)> {
        let frame = self.Frame()?;
        Some((frame.Page()?, frame.state.Identity()))
    }
    /// Frame::GetPage, held weakly (the autoscroll stop services).
    pub(super) fn PageWeak(&self) -> Weak<PageState> {
        self.Page().as_ref().map_or_else(Weak::new, Rc::downgrade)
    }
    /// VisualViewport::MaximumScrollOffset of the Page's WebViewImpl.
    pub(super) fn PageVisualViewportMaximumScrollOffset(&self) -> (f64, f64) {
        let page = self.Page().expect("live middle-click Page");
        let Some(facts) = page.PageScaleViewportFacts() else {
            return (0.0, 0.0);
        };
        let maximum = page.web_view_zoom.borrow().MaximumScrollOffset(&facts);
        (maximum.x() as f64, maximum.y() as f64)
    }
    /// ChromeClient::AutoscrollStart / AutoscrollFling.
    pub(super) fn PageDidAutoscroll(
        &self,
        effect: interaction::embedder::event_handler::AutoscrollHostEffect,
    ) {
        self.Page()
            .expect("live middle-click Page")
            .view_client
            .borrow_mut()
            .DidAutoscroll(effect);
    }
}
