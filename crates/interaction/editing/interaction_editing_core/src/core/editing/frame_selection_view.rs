//! FrameSelection's reach into its LocalFrame, LocalFrameView and Document
//! (frame_selection.cc, selection_editor.cc, editing_utilities.cc,
//! visible_units.cc): the lifecycle door first (Document::
//! UpdateStyleAndLayout), outside any view, then one borrowed `FrameView`
//! per read. Every read here was a round trip through the embedder; the
//! computation is core/editing's, over the frame's own resident owners.
//!
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! core/editing/frame_selection.cc:253-465,1390-1442;
//! core/editing/selection_editor.cc:140-170;
//! core/editing/visible_units.cc:490-505;
//! core/frame/web_local_frame_impl.cc MoveCaretSelection / ViewportToFrame.
use std::rc::Rc;

use crate::core::editing::editing_owners::InteractionDocument;
use crate::core::editing::editing_position_context::{
    BeginDisplayLockForcedSelectionForFocus, CaretBoundsForSelectionForFocus,
    CaretSelectionForContentsHit,
    CreateVisibleDOMSelectionForFocus, CurrentDOMSelectionForFocus,
    EndDisplayLockForcedSelectionForFocus, EditingPositionContext,
    VisibleDOMSelectionRootEditableElementForFocus,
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
use interaction_hit_testing::frame::{FrameHostBinding, FrameView, LifecycleTarget};
use layout::values::{DOMSelection, SelectionState};

/// FrameSelection reads its own LayoutView, even at the local root.
/// This binding lives on the selection host. Whether a LayoutView exists
/// is a property of each live read, independent of the installed traversal.
pub struct FrameSelectionView {
    pub host: FrameHostBinding,
    pub modifier: Rc<dyn super::selection_modifier::ISelectionModifierEngine>,
    pub traversal: Option<Rc<HitTestEngines>>,
}

impl FrameSelectionView {
    /// Document::UpdateStyleAndLayout, then one view read. The read runs
    /// whatever the update reported, as the callers' EnsureLayoutOutput did.
    fn ReadAfterLayout<T>(&self, read: impl FnOnce(&FrameView<'_>) -> Option<T>) -> Option<T> {
        let _ = self.host.UpdateLifecycle(LifecycleTarget::StyleAndLayout);
        self.host.ReadView(read).ok().flatten()
    }

    pub fn HasLayoutView(&self) -> bool {
        self.host
            .ReadView(|view| view.view.has_view && view.LayoutOutput().is_some())
            .unwrap_or(false)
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
    pub fn HasFrame(&self, document: &InteractionDocument) -> bool {
        self.host
            .ReadView(|view| {
                Rc::ptr_eq(view.document, document) && view.dom.GetDocument().IsActive()
            })
            .unwrap_or(false)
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
        let result = self
            .host
            .ReadView(|view| {
                VisibleDOMSelectionRootEditableElementForFocus(
                    view.dom.GetDocument(),
                    view.LayoutOutput()?,
                    current,
                )
            })
            .ok()
            .flatten();
        let mut owner = document.borrow_mut();
        EndDisplayLockForcedSelectionForFocus(owner.GetDocumentMut(), forced);
        result
    }

    /// CreateVisibleSelection over the updated layout (visible_selection.cc).
    pub fn CreateVisibleSelection(&self, selection: Option<DOMSelection>) -> Option<DOMSelection> {
        self.ReadAfterLayout(|view| {
            CreateVisibleDOMSelectionForFocus(
                view.dom.GetDocument(),
                view.LayoutOutput()?,
                selection,
            )
        })
    }

    /// VisibleSelection::RootEditableElement over the updated layout.
    pub fn VisibleSelectionRootEditableElement(
        &self,
        selection: Option<DOMSelection>,
    ) -> Option<u64> {
        self.ReadAfterLayout(|view| {
            VisibleDOMSelectionRootEditableElementForFocus(
                view.dom.GetDocument(),
                view.LayoutOutput()?,
                selection,
            )
        })
    }

    /// Lend the current document and its resident positions for one computation.
    /// Layout can replace the document. Only the original owner may publish results.
    pub fn WithEditingPositions<T>(
        &self,
        document: &InteractionDocument,
        read: impl FnOnce(&EditingPositionContext<'_>) -> T,
    ) -> Option<T> {
        // Keep lifecycle preparation and the host callback shared across the
        // different result types. The visitor runs at most once, synchronously.
        let mut read = Some(read);
        let mut result = None;
        self.VisitEditingPositions(document, &mut |positions| {
            if let Some(read) = read.take() {
                result = Some(read(positions));
            }
        });
        result
    }

    fn VisitEditingPositions(
        &self,
        document: &InteractionDocument,
        visit: &mut dyn FnMut(&EditingPositionContext<'_>),
    ) {
        self.ReadAfterLayout(|view| {
            if !Rc::ptr_eq(view.document, document) {
                return None;
            }
            let dom = view.dom.GetDocument();
            let _lifecycle = dom.Lifecycle().DisallowTransition();
            let positions = EditingPositionContext::ForLayout(dom, view.LayoutOutput()?);
            Some(visit(&positions))
        });
    }

    /// Node::GetLayoutObject() is not null.
    pub fn HasLayoutObject(&self, node: u64) -> bool {
        self.host
            .ReadView(|view| {
                view.layout
                    .EventRegistry()
                    .EventRegistryLayout(Some(node))
                    .is_some()
            })
            .unwrap_or(false)
    }

    /// SelectionEditor's text-overflow containing block of `node`
    /// (LayoutObject::ContainingBlockForTextOverflow) after the layout
    /// update.
    pub fn ContainingBlockForTextOverflow(&self, node: u64) -> Option<SelectionTextOverflowOwner> {
        self.ReadAfterLayout(|view| {
            view.layout
                .Selection()
                .SelectionTextOverflowOwnerIdentity(node)
                .map(SelectionTextOverflowOwner)
        })
    }

    /// FrameSelection::AbsoluteCaretBounds / ComputeRectToScroll's caret
    /// bounds of `selection` over the updated layout, with the caret width
    /// of the frame's device scale (frame_caret.cc, caret_display_item).
    pub fn CaretBounds(
        &self,
        selection: Option<DOMSelection>,
        extent: RevealExtentOption,
    ) -> gfx::Rect {
        self.ReadAfterLayout(|view| {
            let output = view.LayoutOutput()?;
            let device_pixel_ratio = view.layout.Query().DevicePixelRatio();
            Some(CaretBoundsForSelectionForFocus(
                view.dom.GetDocument(),
                output,
                selection,
                extent,
                foundation::LayoutUnit::from_f64(device_pixel_ratio.max(1.0)).ToDouble(),
            ))
        })
        .unwrap_or_default()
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
