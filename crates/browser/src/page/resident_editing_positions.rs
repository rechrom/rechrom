//! The frame's resident editing positions a hit node hands on
//! (`FrameView::editing_positions`: PositionForPoint, CaretPosition,
//! FrameSelection::Contains and EventHandler's cursor queries), served by
//! the frame's `FrameClient` until FrameCaret / FrameSelection's
//! position owners move into Interaction. Every read goes through the
//! frame tree's `FrameViewHost` (one lifecycle door, then a borrowed
//! `FrameView`); results keep source identities and DOM position values,
//! never a Layout/Paint loan.
use super::frame_view_host::{FrameViewHost, PreparePrePaintClean, UpdateStyleAndLayoutTreeForNode};
use super::local_frame::LocalFrame;
use super::*;
use foundation::{Persistent, PhysicalOffset};
use interaction::embedder::editing::ResidentEditingPositionQueries;
use interaction::embedder::frame::{FrameHost, FrameView};
use interaction::embedder::hit_test::{CaretPositionQuery, HitTestPositionData};
use layout::object::LayoutObject;

/// The frame and the Document the client serves (an iframe's bound
/// Document, current or not). Editing queries run only on live owners.
fn EditingOwners(client: &FrameClient) -> (Rc<LocalFrame>, Rc<FrameDocument>) {
    let frame = client.Frame().expect("live cursor frame");
    let doc = client.document.upgrade().expect("live cursor Document");
    (frame, doc)
}
fn EditingSettings(
    frame: &LocalFrame,
) -> interaction::embedder::hit_test::InteractionTextSettings {
    frame
        .Page()
        .expect("live local root")
        .interaction_text_settings
        .borrow()
        .clone()
        .expect("embedding interaction text settings")
}
/// One read of the client's frame view (LocalFrameView of the frame).
fn ReadView<T>(client: &FrameClient, read: impl FnOnce(&FrameView<'_>) -> T) -> T {
    let (frame, _) = EditingOwners(client);
    let host: Rc<dyn FrameHost> = FrameViewHost::For(&frame.Tree().expect("live local root"));
    (*host)
        .ReadFrameView(frame.state.Identity(), read)
        .expect("cursor frame view")
}

impl ResidentEditingPositionQueries for FrameClient {
    fn VisibleContentRectExcludingScrollbars(&self) -> gfx::RectF {
        // LocalFrameView::VisibleContentRect(kExcludeScrollbars): the
        // VisualViewport's visible rect for a scalable main frame, else the
        // LayoutView scroller's (FrameView conversions).
        ReadView(self, |view| {
            view.VisibleContentRectExcludingScrollbars()
                .expect("cursor frame geometry")
        })
    }
    fn SelectionContains(&self, point: &PhysicalOffset) -> bool {
        let (frame, doc) = EditingOwners(self);
        let settings = EditingSettings(&frame);
        // LocalFrame::Selection().Contains: the frame's FrameSelection, owned
        // by the EditingUnit for every attached frame, hit-tests the frame's
        // LayoutView through its own frame view (frame_selection.cc
        // FrameSelection::Contains).
        let Some(selection) = frame
            .Page()
            .expect("live hit document")
            .interaction_engine
            .Editing()
            .FrameSelection(frame.state.Identity())
        else {
            return false;
        };
        let Some(view) = selection.SelectionView() else {
            return false;
        };
        let has_layout_view = doc.layout.borrow().Query().Output().is_some();
        interaction::embedder::editing::ContainsPoint(
            selection,
            doc.document.Handle(),
            view.as_ref(),
            settings,
            *point,
            has_layout_view,
        )
        // A frame whose LayoutView cannot be hit-tested contains no point.
        .unwrap_or(false)
    }
    fn VisibleSelectionInDomTreeIsNone(&self) -> bool {
        let (_, doc) = EditingOwners(self);
        let selections = &doc.editing.selections;
        selections.DOMSelection().is_none()
            && selections.Document().is_none()
            && selections.ActiveControl().is_none()
    }
    fn UpdateCursorStyleAndLayout(&self) {
        let (frame, _) = EditingOwners(self);
        // Document::UpdateStyleAndLayout for the frame's Document (its
        // ancestors' first), the same lifecycle step for every frame.
        let _ = frame
            .Page()
            .expect("live cursor frame")
            .UpdateStyleAndLayoutForFrame(frame.state.Identity());
    }
    fn UpdateSelectionStyleTree(&self, node: u64) {
        // The FrameHost's node-scoped forced style/tree lifecycle step
        // (LifecycleTarget::StyleAndLayoutTreeForNode).
        let (frame, doc) = EditingOwners(self);
        UpdateStyleAndLayoutTreeForNode(&frame, &doc, node);
    }
    fn ContentLocalToRootAncestorPoint(&self, point: gfx::PointF) -> gfx::PointF {
        ReadView(self, |view| {
            let point = view
                .LayoutOutput()
                .expect("cursor layout view")
                .CursorContentLocalToRootAncestorPoint(point);
            view.ConvertToRootFrame(point)
        })
    }
    fn MapContentRectToRootAncestorSpace(&self, rect: gfx::RectF) -> gfx::RectF {
        ReadView(self, |view| {
            let rect = view
                .LayoutOutput()
                .expect("cursor layout view")
                .CursorMapContentRectToRootAncestorSpace(rect);
            view.ConvertToRootFrameRect(rect)
        })
    }

    fn PositionForPoint(
        &self,
        object: &Persistent<LayoutObject>,
        point: &PhysicalOffset,
    ) -> Option<HitTestPositionData> {
        let (frame, doc) = EditingOwners(self);
        // Rechrom: the main frame's query runs the local root's pre-paint
        // barrier; a child frame's is admitted only after its own.
        if frame.IsMainFrame() {
            PreparePrePaintClean(&frame).expect("resident editing pre-paint query");
        }
        let settings = EditingSettings(&frame);
        let document = doc.document.borrow();
        let _document_lease = layout::lifecycle::DocumentLease::new(document.GetDocument());
        let layout = doc.layout.borrow();
        interaction::embedder::editing::QueryPositionForPoint(
            document.GetDocument(),
            layout.Query().Output()?,
            unsafe { object.Get().as_ref() }?,
            point,
            layout::values::EditingPositionOptions {
                move_caret_to_horizontal_boundary_when_past_top_or_bottom: settings
                    .editing_behavior
                    .ShouldMoveCaretToHorizontalBoundaryWhenPastTopOrBottom(),
                ..Default::default()
            },
            &settings.ui_locale,
        )
    }
    fn CaretPosition(&self, node: u64, kind: CaretPositionQuery) -> Option<HitTestPositionData> {
        let (frame, doc) = EditingOwners(self);
        if frame.IsMainFrame() {
            PreparePrePaintClean(&frame).expect("resident editing pre-paint query");
        }
        let settings = EditingSettings(&frame);
        let document = doc.document.borrow();
        let _document_lease = layout::lifecycle::DocumentLease::new(document.GetDocument());
        let layout = doc.layout.borrow();
        interaction::embedder::editing::QueryCaretPosition(
            document.GetDocument(),
            layout.Query().Output()?,
            node,
            kind,
            &settings.ui_locale,
        )
    }
}

/// The main frame's editing positions, held by page/scroll.rs until it holds
/// the main frame's `FrameClient`; every call is the client's.
pub(super) struct PageResidentEditingPositions(pub(super) Weak<PageState>);
impl PageResidentEditingPositions {
    /// The main frame's client (Page::MainFrame), inert once the Page is gone.
    fn Client(&self) -> Rc<FrameClient> {
        match self.0.upgrade() {
            Some(page) => FrameClient::For(&page.FrameTree().main_frame),
            None => FrameClient::Detached(),
        }
    }
}
impl ResidentEditingPositionQueries for PageResidentEditingPositions {
    fn VisibleContentRectExcludingScrollbars(&self) -> gfx::RectF {
        ResidentEditingPositionQueries::VisibleContentRectExcludingScrollbars(&*self.Client())
    }
    fn SelectionContains(&self, point: &PhysicalOffset) -> bool {
        ResidentEditingPositionQueries::SelectionContains(&*self.Client(), point)
    }
    fn VisibleSelectionInDomTreeIsNone(&self) -> bool {
        ResidentEditingPositionQueries::VisibleSelectionInDomTreeIsNone(&*self.Client())
    }
    fn UpdateCursorStyleAndLayout(&self) {
        ResidentEditingPositionQueries::UpdateCursorStyleAndLayout(&*self.Client())
    }
    fn UpdateSelectionStyleTree(&self, node: u64) {
        ResidentEditingPositionQueries::UpdateSelectionStyleTree(&*self.Client(), node)
    }
    fn ContentLocalToRootAncestorPoint(&self, point: gfx::PointF) -> gfx::PointF {
        ResidentEditingPositionQueries::ContentLocalToRootAncestorPoint(&*self.Client(), point)
    }
    fn MapContentRectToRootAncestorSpace(&self, rect: gfx::RectF) -> gfx::RectF {
        ResidentEditingPositionQueries::MapContentRectToRootAncestorSpace(&*self.Client(), rect)
    }
    fn PositionForPoint(
        &self,
        object: &Persistent<LayoutObject>,
        point: &PhysicalOffset,
    ) -> Option<HitTestPositionData> {
        ResidentEditingPositionQueries::PositionForPoint(&*self.Client(), object, point)
    }
    fn CaretPosition(&self, node: u64, kind: CaretPositionQuery) -> Option<HitTestPositionData> {
        ResidentEditingPositionQueries::CaretPosition(&*self.Client(), node, kind)
    }
}
