//! FrameSelection's reach into its LocalFrame, LocalFrameView and Document
//! (frame_selection.cc, selection_editor.cc, editing_utilities.cc,
//! visible_units.cc): the lifecycle door first (Document::
//! UpdateStyleAndLayout), then a borrowed selection query. Native position
//! walks borrow the layout alone. Hit testing still takes a FrameView.
//!
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! core/editing/frame_selection.cc:253-465,1390-1442;
//! core/editing/selection_editor.cc:140-170;
//! core/editing/visible_units.cc:490-505;
//! core/frame/web_local_frame_impl.cc MoveCaretSelection / ViewportToFrame.
use std::rc::Rc;

use crate::core::editing::editing_owners::InteractionDocument;
use crate::core::editing::editing_position_context::{
    BeginDisplayLockForcedSelectionForFocus, CaretSelectionForContentsHit,
    CurrentDOMSelectionForFocus,
    EndDisplayLockForcedSelectionForFocus,
};
use crate::core::editing::editing_behavior::InteractionTextSettings;
use crate::core::editing::frame_selection::RevealExtentOption;
use interaction_hit_testing::{
    prepared::{PointerGeometryError, PointerHitResult, WithPreparedHitTest},
    HitTestEngines,
};
use crate::core::editing::local_frame_selection::SelectionTextOverflowOwner;
use cssom::editing_style::EditingStyleError;
use interaction_hit_testing::core::layout::{
    hit_test_location::HitTestLocation, hit_test_request::RequestType,
};
use interaction_hit_testing::frame::{FrameHostBinding, LifecycleTarget, QueryRequest, SelectionQuery};
use layout::values::{DOMSelection, SelectionState};

/// FrameSelection reads its own LayoutView, even at the local root.
/// This binding lives on the selection host. Whether a LayoutView exists
/// is a property of each live read, independent of the installed traversal.
pub struct FrameSelectionView {
    /// A frame can outlive its Document. Keep only the arena-qualified root
    /// from BindDocument, never a borrowed view or layout result.
    pub document_root: dom::Node,
    pub host: FrameHostBinding,
    pub modifier: Rc<dyn super::selection_modifier::ISelectionModifierEngine>,
    pub traversal: Option<Rc<HitTestEngines>>,
}

impl FrameSelectionView {
    /// The caller selects the lifecycle barrier. Paint invalidation reads
    /// the last committed tree without forcing a fresh layout.
    pub(super) fn QuerySelection(&self, query: SelectionQuery<'_>) {
        self.host.Query(QueryRequest::Selection {
            document: self.document_root,
            query,
        });
    }

    /// LayoutSelection::AbsoluteSelectionBounds reads the range committed
    /// by the caller. Do not run a second lifecycle pass after that commit.
    pub fn CommittedSelectionBounds(&self) -> Option<gfx::Rect> {
        let mut result = None;
        self.QuerySelection(SelectionQuery::AbsoluteBounds { result: &mut result });
        result
    }

    fn QueryAfterLayout(&self, query: SelectionQuery<'_>) {
        let _ = self.host.UpdateLifecycle(LifecycleTarget::StyleAndLayout);
        self.QuerySelection(query);
    }

    pub fn HasLayoutView(&self) -> bool {
        let mut result = false;
        self.host.Query(QueryRequest::HasLayoutView {
            document: self.document_root,
            result: &mut result,
        });
        result
    }

    pub fn ConvertFromRootFrame(&self, p: (f64, f64)) -> Option<(f64, f64)> {
        self.host
            .ReadView(|view| {
                if !view.view.has_view || view.LayoutOutput().is_none() {
                    return None;
                }
                let point = view.ConvertFromRootFrame(gfx::PointF::new(p.0 as f32, p.1 as f32))?;
                Some((point.x() as f64, point.y() as f64))
            })
            .ok()
            .flatten()
    }

    /// frame_selection.cc:931-954, selection_controller.cc:1183-1219 and
    /// visible_units.cc:490-505 all call the Document's LayoutView::HitTest.
    /// EventHandler's child-frame routing belongs to the original input.
    pub fn HitTestInLocalFrame(
        &self,
        location: HitTestLocation,
        request: u32,
    ) -> Result<PointerHitResult, PointerGeometryError> {
        self.host.UpdateLifecycle(LifecycleTarget::PrePaintClean)?;
        let hit = self.host.ReadView(|view| {
            WithPreparedHitTest(view, self.traversal.as_deref(), |query| {
                query.HitTestInLocalFrame(location, request)
            })
        })??;
        hit.map(|hit| hit.result).map_err(PointerGeometryError::Resident)
    }

    /// LocalFrame::GetDocument() is attached and active
    /// (FrameSelection::IsAvailable).
    pub fn HasFrame(&self) -> bool {
        let mut active = None;
        self.host.Query(QueryRequest::ActiveDocument { result: &mut active });
        active == Some(self.document_root)
    }

    /// LocalFrameView::ViewportToFrame for the WebLocalFrame entry points:
    /// the VisualViewport to the root frame, rounded, then
    /// ConvertFromRootFrame, rounded (web_local_frame_impl.cc).
    pub fn ViewportToContentsPoint(&self, point: (i32, i32)) -> Option<(i32, i32)> {
        self.host
            .ReadView(|view| {
                let root =
                    view.ViewportToRootFrame(gfx::PointF::new(point.0 as f32, point.1 as f32));
                let root = gfx::PointF::new(root.x().round(), root.y().round());
                let point = view.ConvertFromRootFrame(root)?;
                Some((point.x().round() as i32, point.y().round() as i32))
            })
            .ok()
            .flatten()
    }

    /// CreateVisiblePosition(PositionForContentsPointRespectingEditingBoundary)
    /// (visible_units.cc:490-505): LayoutView::HitTest of the frame with
    /// kMove | kReadOnly | kActive | kIgnoreClipping, then the hit's caret
    /// selection respecting the current selection's editing boundary.
    pub fn CaretSelectionForContentsPoint(
        &self,
        document: &InteractionDocument,
        selections: &SelectionState,
        settings: Option<InteractionTextSettings>,
        point: (i32, i32),
    ) -> Option<DOMSelection> {
        let settings = settings?;
        let location = HitTestLocation::FromPhysicalOffset(foundation::PhysicalOffset::new(
            foundation::LayoutUnit::FromDoubleRound(f64::from(point.0)),
            foundation::LayoutUnit::FromDoubleRound(f64::from(point.1)),
        ));
        let hit = self
            .HitTestInLocalFrame(
                location,
                RequestType::kMove as u32
                    | RequestType::kReadOnly as u32
                    | RequestType::kActive as u32
                    | RequestType::kIgnoreClipping as u32,
            )
            .ok()?;
        let target = *hit.InnerNode()?;
        // The HitTestResult owns the pseudo/default caret branches and asks
        // the resident Layout for PositionForPoint (hit_test_result.cc).
        let position = hit.GetPosition();
        let selection = {
            let owner = document.borrow();
            CurrentDOMSelectionForFocus(owner.GetDocument(), selections)?
        };
        let local_point = *hit.LocalPoint();
        self.host
            .ReadView(|view| {
                let document = view.dom.GetDocument();
                target.Index(document)?;
                CaretSelectionForContentsHit(
                    document,
                    view.LayoutOutput()?,
                    selection,
                    target.Id(),
                    position,
                    local_point,
                    layout::values::EditingPositionOptions {
                        move_caret_to_horizontal_boundary_when_past_top_or_bottom: settings
                            .editing_behavior
                            .ShouldMoveCaretToHorizontalBoundaryWhenPastTopOrBottom(),
                        ..Default::default()
                    },
                    &settings.ui_locale,
                )
            })
            .ok()
            .flatten()
    }

    /// FrameSelection::ComputeVisibleSelectionInDOMTreeDeprecated's root
    /// editable element: forces the selection's display locks, updates
    /// style and layout, reads the current selection's root editable
    /// element, then ends the forced scope (frame_selection.cc).
    pub fn ComputeVisibleSelectionRootEditableElementDeprecated(
        &self,
        document: &InteractionDocument,
        selections: &SelectionState,
        selection: Option<DOMSelection>,
    ) -> Option<u64> {
        let forced = {
            let mut owner = document.borrow_mut();
            BeginDisplayLockForcedSelectionForFocus(owner.GetDocumentMut(), selection, false)
        };
        let _ = self.host.UpdateLifecycle(LifecycleTarget::StyleAndLayout);
        let current = {
            let owner = document.borrow();
            CurrentDOMSelectionForFocus(owner.GetDocument(), selections)
        };
        let mut result = None;
        self.QuerySelection(SelectionQuery::RootEditableElement {
            selection: current.as_ref(),
            result: &mut result,
        });
        let mut owner = document.borrow_mut();
        EndDisplayLockForcedSelectionForFocus(owner.GetDocumentMut(), forced);
        result
    }

    /// CreateVisibleSelection over the updated layout (visible_selection.cc).
    pub fn CreateVisibleSelection(&self, selection: Option<DOMSelection>) -> Option<DOMSelection> {
        let mut result = None;
        self.QueryAfterLayout(SelectionQuery::Visible {
            selection: selection.as_ref(),
            result: &mut result,
            editable_caret: None,
        });
        result
    }

    /// EditorCommand reads editability only for a visible caret. Normalize
    /// and resolve that caret against the same document and layout.
    pub fn VisibleSelectionForCommand(
        &self,
        document: &InteractionDocument,
        selection: Option<DOMSelection>,
    ) -> Option<(DOMSelection, bool)> {
        let mut result = None;
        let mut editable_caret = false;
        self.QueryForDocument(document, SelectionQuery::Visible {
            selection: selection.as_ref(),
            result: &mut result,
            editable_caret: Some(&mut editable_caret),
        });
        Some((result?, editable_caret))
    }

    /// VisibleSelection::RootEditableElement over the updated layout.
    pub fn VisibleSelectionRootEditableElement(
        &self,
        selection: Option<DOMSelection>,
    ) -> Option<u64> {
        let mut result = None;
        self.QueryAfterLayout(SelectionQuery::RootEditableElement {
            selection: selection.as_ref(),
            result: &mut result,
        });
        result
    }

    /// Prepare once, then resolve all related facts against the same layout.
    /// An external range may refer to a document that navigation replaced.
    pub fn WithEditingPositions<T>(
        &self,
        document: &InteractionDocument,
        read: impl FnOnce(&dyn interaction_query::IEditingPositionQuery) -> T,
    ) -> Option<T> {
        let mut read = Some(read);
        let mut result = None;
        self.QueryForDocument(document, SelectionQuery::Positions {
            read: &mut |positions| {
                if let Some(read) = read.take() {
                    result = Some(read(positions));
                }
            },
        });
        result
    }

    /// The view is permanently bound to one arena-qualified document root,
    /// including across synchronous script reentry.
    pub fn IsBoundDocument(&self, document: &InteractionDocument) -> bool {
        document.try_borrow().is_ok_and(|owner| {
            owner.GetDocument().RootHandle() == self.document_root
        })
    }

    fn QueryForDocument(&self, document: &InteractionDocument, query: SelectionQuery<'_>) {
        let _ = self.host.UpdateLifecycle(LifecycleTarget::StyleAndLayout);
        if self.IsBoundDocument(document) {
            self.QuerySelection(query);
        }
    }

    pub fn WithCommandPositions<T>(
        &self,
        document: &InteractionDocument,
        read: impl FnOnce(&dyn interaction_query::commands::ISelectionCommandQuery) -> T,
    ) -> Result<T, interaction_query::commands::CommandQueryError> {
        use interaction_query::commands::CommandQueryError::MissingLayout;
        let mut read = Some(read);
        let mut result = None;
        let mut status = Err(MissingLayout);
        self.QueryForDocument(document, SelectionQuery::CommandPositions {
            status: &mut status,
            read: &mut |positions| {
                if let Some(read) = read.take() {
                    result = Some(read(positions));
                }
            },
        });
        status.and(result.ok_or(MissingLayout))
    }

    /// Node::GetLayoutObject() is not null.
    pub fn HasLayoutObject(&self, node: u64) -> bool {
        let mut result = false;
        self.host.Query(QueryRequest::HasLayoutObject {
            document: self.document_root,
            node,
            result: &mut result,
        });
        result
    }

    /// SelectionEditor's text-overflow containing block of `node`
    /// (LayoutObject::ContainingBlockForTextOverflow) after the layout
    /// update.
    pub fn ContainingBlockForTextOverflow(&self, node: u64) -> Option<SelectionTextOverflowOwner> {
        let mut result = None;
        self.QueryAfterLayout(SelectionQuery::TextOverflowOwner { node, result: &mut result });
        result.map(SelectionTextOverflowOwner)
    }

    /// FrameSelection::AbsoluteCaretBounds / ComputeRectToScroll's caret
    /// bounds of `selection` over the updated layout, with the caret width
    /// of the frame's device scale (frame_caret.cc, caret_display_item).
    pub fn CaretBounds(
        &self,
        selection: Option<DOMSelection>,
        extent: RevealExtentOption,
    ) -> Option<gfx::Rect> {
        let mut result = None;
        self.QueryAfterLayout(SelectionQuery::CaretBounds {
            selection: selection.as_ref(),
            extent,
            result: &mut result,
        });
        result
    }

    /// HTMLElementEquivalent / IsStyledSpan over the frame's computed style
    /// (editing_style.cc ElementIsStyledSpanOrHTMLEquivalent).
    pub fn ElementIsStyledSpanOrHtmlEquivalent(&self, node: u64) -> Result<bool, EditingStyleError> {
        self.host
            .ReadView(|view| {
                style::editing_style::ElementIsStyledSpanOrHtmlEquivalent(
                    view.dom.GetDocument(),
                    node,
                )
            })
            .unwrap_or(Err(EditingStyleError::MissingStyle))
    }
}
