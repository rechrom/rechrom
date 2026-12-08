//! Call-scoped assembly of native position and cursor frame queries, served
//! by the frame's `FrameClient`. Results retain source identities/DOM
//! position values, never a Layout/Paint loan.
use super::local_frame::{FrameTree, LocalFrame};
use super::pointer_geometry::{ClientDocument, PreparePointerLifecycle, SharedClient};
use super::*;
use foundation::{Persistent, PhysicalOffset};
use interaction::embedder::editing::ResidentEditingPositionQueries;
use interaction::embedder::hit_test::{CaretPositionQuery, HitTestPositionData};
use layout::object::LayoutObject;

/// The frame, the Document the client serves (an iframe's bound Document,
/// current or not) and the frame tree. Editing queries run only on live
/// owners.
fn EditingOwners(client: &FrameClient) -> (Rc<LocalFrame>, Rc<FrameDocument>, Rc<FrameTree>) {
    let frame = client.Frame().expect("live cursor frame");
    let doc = ClientDocument(client).expect("live cursor Document");
    let domain = frame.Tree().expect("live local root");
    (frame, doc, domain)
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

impl ResidentEditingPositionQueries for FrameClient {
    fn VisibleContentRectExcludingScrollbars(&self) -> gfx::RectF {
        let (frame, doc, _) = EditingOwners(self);
        // The VisualViewport belongs to the main frame (visual_viewport.h):
        // a scalable page reports its visible rect.
        if self.IsMainFrame() {
            let state = frame.Page().expect("live cursor frame");
            if state.web_view_zoom.borrow().Settings().minimum_scale
                != state.web_view_zoom.borrow().Settings().maximum_scale
            {
                let facts = state
                    .PageScaleViewportFacts()
                    .expect("active viewport geometry");
                return state.web_view_zoom.borrow().VisibleRect(facts.size);
            }
        }
        let _document_lease = super::LeaseLayoutDocument(&doc.document);
        let layout = doc.layout.borrow();
        let result = layout
            .Query().Output()
            .expect("cursor layout view")
            .CursorVisibleContentRectExcludingScrollbars()
            .expect("cursor frame geometry");
        result
    }
    fn SelectionContains(&self, point: &PhysicalOffset) -> bool {
        let (frame, doc, _) = EditingOwners(self);
        let settings = EditingSettings(&frame);
        // LocalFrame::Selection().Contains: the frame's FrameSelection, owned
        // by the EditingUnit for every attached frame, hit-tests the frame's
        // LayoutView (frame_selection.cc FrameSelection::Contains).
        let Some(selection) = frame
            .Page()
            .expect("live hit document")
            .interaction_engine
            .Current()
            .Editing()
            .FrameSelection(frame.state.Identity())
        else {
            return false;
        };
        let has_layout_view = doc.layout.borrow().Query().Output().is_some();
        interaction::embedder::editing::ContainsPoint(
            selection,
            doc.document.Handle(),
            &interaction::embedder::hit_test::PointerGeometrySelectionView(SharedClient(self)),
            settings,
            *point,
            has_layout_view,
        )
        // A frame whose LayoutView cannot be hit-tested contains no point.
        .unwrap_or(false)
    }
    fn VisibleSelectionInDomTreeIsNone(&self) -> bool {
        let (_, doc, _) = EditingOwners(self);
        let selections = &doc.editing.selections;
        selections.DOMSelection().is_none()
            && selections.Document().is_none()
            && selections.ActiveControl().is_none()
    }
    fn UpdateCursorStyleAndLayout(&self) {
        let (frame, _, _) = EditingOwners(self);
        // Document::UpdateStyleAndLayout for the frame's Document (its
        // ancestors' first), the same lifecycle step for every frame.
        let _ = frame
            .Page()
            .expect("live cursor frame")
            .UpdateStyleAndLayoutForFrame(frame.state.Identity());
    }
    fn UpdateSelectionStyleTree(&self, node: u64) {
        let (frame, doc, _) = EditingOwners(self);
        if !self.IsMainFrame() {
            let document = doc.document.borrow();
            assert!(
                document.GetDocument().Lifecycle().GetState()
                    >= dom::document_lifecycle::LifecycleState::PrePaintClean,
                "child cursor admitted only after its own lifecycle preparation"
            );
            return;
        }
        // Source node.cc:2038-2044; document.cc:2933-2958. Force only the
        // ancestor style/tree phase, then sync the existing attachment owner.
        let state = frame.Page().expect("live selection document");
        let scope = {
            let mut owner = doc.document.borrow_mut();
            let document = owner.GetDocumentMut();
            let Some(index) = document
                .FindNodeById(node)
                .filter(|&index| document.IsActive() && document.IsConnectedToDocument(index))
            else {
                return;
            };
            document.BeginNodeDisplayLockForcedScope(
                Some(index),
                dom::persistent_document::DisplayLockForcedPhase::StyleAndLayoutTree,
                false,
                false,
                true,
                false,
            )
        };
        state.ResolveStyles();
        {
            let mut layout = doc.layout.borrow_mut();
            let mut document = doc.document.borrow_mut();
            crate::page::lifecycle::layout_step::SynchronizeLayoutTreeWithEngine(
                &mut layout,
                &mut document,
                &doc.interaction_state.borrow(),
                &state.constraints.borrow(),
            );
        }
        dom::attribute_lifecycle::DrainAttributeLifecycle(&doc.document.Handle());
        doc.document
            .borrow_mut()
            .GetDocumentMut()
            .EndDisplayLockForcedUpdate(scope);
    }
    fn ContentLocalToRootAncestorPoint(
        &self,
        point: gfx::PointF,
    ) -> gfx::PointF {
        let (frame, doc, domain) = EditingOwners(self);
        let point = {
            let _document_lease = super::LeaseLayoutDocument(&doc.document);
            let layout = doc.layout.borrow();
            let point = layout
                .Query().Output()
                .expect("cursor layout view")
                .CursorContentLocalToRootAncestorPoint(point);
            point
        };
        domain.MapToRootFrame(frame.state.Identity(), point)
    }
    fn MapContentRectToRootAncestorSpace(
        &self,
        rect: gfx::RectF,
    ) -> gfx::RectF {
        let (frame, doc, domain) = EditingOwners(self);
        let rect = {
            let _document_lease = super::LeaseLayoutDocument(&doc.document);
            let layout = doc.layout.borrow();
            let rect = layout
                .Query().Output()
                .expect("cursor layout view")
                .CursorMapContentRectToRootAncestorSpace(rect);
            rect
        };
        domain.MapRectToRootFrame(frame.state.Identity(), rect)
    }

    fn PositionForPoint(
        &self,
        object: &Persistent<LayoutObject>,
        point: &PhysicalOffset,
    ) -> Option<HitTestPositionData> {
        let (frame, doc, _) = EditingOwners(self);
        // Rechrom: the main frame's query runs the local root's pre-paint
        // barrier; a child frame's is admitted only after its own.
        if self.IsMainFrame() {
            PreparePointerLifecycle(self).expect("resident editing pre-paint query");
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
        let (frame, doc, _) = EditingOwners(self);
        if self.IsMainFrame() {
            PreparePointerLifecycle(self).expect("resident editing pre-paint query");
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
