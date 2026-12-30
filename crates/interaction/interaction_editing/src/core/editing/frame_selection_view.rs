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
    CaretSelectionForContentsHit, CompositionTextQuery, CompositionTextResult,
    CreateVisibleDOMSelectionForFocus, CurrentDOMSelectionForFocus,
    EndDisplayLockForcedSelectionForFocus, QueryCompositionText,
    VisibleDOMSelectionRootEditableElementForFocus,
};
use crate::core::editing::editing_behavior::InteractionTextSettings;
use crate::core::editing::frame_selection::RevealExtentOption;
use crate::core::editing::frame_selection_positions::SelectionFrameView;
use crate::core::editing::local_frame_selection::SelectionTextOverflowOwner;
use cssom::editing_style::EditingStyleError;
use interaction_hit_testing::core::layout::{
    hit_test_location::HitTestLocation, hit_test_request::RequestType,
};
use interaction_hit_testing::frame::{
    AssertNoFrameViewOpen, EditingStyleAnswer, EditingStyleQuery, FrameHost, FrameView,
    FrameViewError, InteractionFrameId, LifecycleTarget,
};
use layout::values::{DOMSelection, SelectionState};

/// A frame's identity and its frame tree's FrameHost, as core/editing and
/// the default actions reach LocalFrame::View() / GetDocument().
#[derive(Clone)]
pub struct FrameHostRef {
    pub frame: InteractionFrameId,
    pub host: Rc<dyn FrameHost>,
}

impl FrameHostRef {
    /// The frame's view for one read.
    pub fn Read<T>(&self, read: impl FnOnce(&FrameView<'_>) -> T) -> Result<T, FrameViewError> {
        (*self.host).ReadFrameView(self.frame, read)
    }
    /// The frame's lifecycle door (never entered while a view is open).
    pub fn UpdateLifecycle(&self, target: LifecycleTarget) -> Result<(), FrameViewError> {
        AssertNoFrameViewOpen("FrameHost::UpdateLifecycle");
        self.host.UpdateLifecycle(self.frame, target)
    }
    /// LocalFrame::IsMainFrame (the local root of the frame tree).
    pub fn IsMainFrame(&self) -> bool {
        self.host.Root() == self.frame
    }
    /// Document::UpdateStyleAndLayout, then one view read. The read runs
    /// whatever the update reported, as the callers' EnsureLayoutOutput did.
    pub fn ReadAfterLayout<T>(&self, read: impl FnOnce(&FrameView<'_>) -> Option<T>) -> Option<T> {
        let _ = self.UpdateLifecycle(LifecycleTarget::StyleAndLayout);
        self.Read(read).ok().flatten()
    }
    /// The editing-style computation over the frame's StyleEngine
    /// (editing_style.cc), after its style and layout are updated.
    pub fn ComputeEditingStyle(
        &self,
        query: EditingStyleQuery<'_>,
    ) -> Result<EditingStyleAnswer, EditingStyleError> {
        AssertNoFrameViewOpen("FrameHost::ComputeEditingStyle");
        self.host.ComputeEditingStyle(self.frame, query)
    }
    /// Layout's mutation door for the frame (LayoutObject paint
    /// invalidations FrameSelection and the editing controls request).
    pub fn ApplyLayout(
        &self,
        mutation: layout::mutation::LayoutMutation<'_>,
    ) -> foundation::LifecycleInvalidation {
        AssertNoFrameViewOpen("FrameHost::ApplyLayout");
        self.host.ApplyLayout(self.frame, mutation)
    }
    /// The frame's LayoutView lent mutably for one change returning a value
    /// (scroll into view, LayoutSelection commit, scroll-anchor scope).
    pub fn MutateLayout<T>(&self, write: impl FnOnce(&mut dyn layout::lifecycle::ILayoutEngine) -> T) -> Option<T> {
        (*self.host).MutateLayout(self.frame, write)
    }
    /// A native scroll result of the frame's Layout, routed by its scroll
    /// owner (scroll events, programmatic scrolls, repaint).
    pub fn DidScroll(&self, result: layout::values::NativeScrollResult) {
        AssertNoFrameViewOpen("FrameHost::DidScroll");
        self.host.DidScroll(self.frame, result)
    }
    /// ScrollMarkerGroupPseudoElement::ActivateScrollMarker's
    /// ScrollIntoViewNoVisualUpdate (scroll_marker_group_pseudo_element.cc:
    /// 96-104, element.cc:2321-2361): the ::scroll-marker's originating
    /// element `target` is scrolled into view up to the scroll container
    /// `container` (the group's ultimate originating element), including
    /// that container's own area when `include_self`; the frame's scroll
    /// owner routes the result. Nothing without a LayoutObject.
    pub fn ScrollMarkerTargetIntoView(&self, target: u64, container: u64, include_self: bool) {
        let result = self
            .MutateLayout(|layout| {
                layout
                    .ScrollMut()
                    .NativeScrollSource(target)
                    .map(|mut source| source.ScrollMarkerTargetIntoView(container, include_self))
            })
            .flatten();
        if let Some(result) = result {
            self.DidScroll(result);
        }
    }
    /// StyleEngine's mutation door for the frame.
    pub fn ApplyStyle(
        &self,
        mutation: style::mutation::StyleMutation<'_>,
    ) -> foundation::LifecycleInvalidation {
        AssertNoFrameViewOpen("FrameHost::ApplyStyle");
        self.host.ApplyStyle(self.frame, mutation)
    }
    /// FrameSelection::FocusedOrActiveStateChanged's style step
    /// (frame_selection.cc:1206-1231): the focused element's :focus /
    /// :focus-visible match follows the frame and page activation; the
    /// frame's StyleEngine records the invalidation.
    pub fn PageFocusChanged(&self, focused_and_active: bool, page_active: bool) {
        self.ApplyStyle(style::mutation::StyleMutation::PageFocusChanged {
            focused_and_active,
            page_active,
        });
    }
    /// The LayoutObject presence of each node (Node::GetLayoutObject() is
    /// not null), from one read of the frame's view.
    pub fn HasLayoutObjects(&self, nodes: &[u64]) -> Vec<bool> {
        self.Read(|view| {
            nodes
                .iter()
                .map(|node| {
                    view.layout
                        .EventRegistry()
                        .EventRegistryLayout(Some(*node))
                        .is_some()
                })
                .collect()
        })
        .unwrap_or_else(|_| vec![false; nodes.len()])
    }
    /// LayoutSelection::InvalidateStyleAndPaintForSelection
    /// (frame_selection.cc:1218-1220): the frame's LayoutSelection marks the
    /// selected objects for paint invalidation and returns the nodes whose
    /// ::selection style the Document invalidates.
    pub fn InvalidateStyleAndPaintForSelection(&self) -> Vec<u64> {
        self.MutateLayout(|layout| {
            layout
                .SelectionMut()
                .InvalidateStyleAndPaintForSelection()
                .selection_pseudo_elements
        })
        .unwrap_or_default()
    }
}

/// The LocalFrame of one FrameSelection: its FrameHost and the frame view's
/// resident hit test SelectionController reads (`SelectionFrameView`).
#[derive(Clone)]
pub struct FrameSelectionView {
    pub host: FrameHostRef,
    pub view: Rc<dyn SelectionFrameView>,
}

impl FrameSelectionView {
    /// LocalFrame::GetDocument() is attached and active
    /// (FrameSelection::IsAvailable).
    pub fn HasFrame(&self) -> bool {
        self.host
            .Read(|view| view.dom.GetDocument().IsActive())
            .unwrap_or(false)
    }

    /// LocalFrameView::ViewportToFrame for the WebLocalFrame entry points:
    /// the VisualViewport to the root frame, rounded, then
    /// ConvertFromRootFrame, rounded (web_local_frame_impl.cc).
    pub fn ViewportToContentsPoint(&self, point: (i32, i32)) -> Option<(i32, i32)> {
        self.host
            .Read(|view| {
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
            .view
            .HitTestInLocalFrame(
                location,
                RequestType::kMove as u32
                    | RequestType::kReadOnly as u32
                    | RequestType::kActive as u32
                    | RequestType::kIgnoreClipping as u32,
            )
            .ok()?;
        let target = hit.InnerNode()?.Id();
        // The HitTestResult owns the pseudo/default caret branches and asks
        // the resident Layout for PositionForPoint (hit_test_result.cc).
        let position = hit.GetPosition().map(|position| position.Value());
        let selection = {
            let owner = document.borrow();
            CurrentDOMSelectionForFocus(owner.GetDocument(), selections)?
        };
        let local_point = *hit.LocalPoint();
        self.host
            .Read(|view| {
                CaretSelectionForContentsHit(
                    view.dom.GetDocument(),
                    view.LayoutOutput()?,
                    selection,
                    target,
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
            .Read(|view| {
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
        self.host.ReadAfterLayout(|view| {
            CreateVisibleDOMSelectionForFocus(view.dom.GetDocument(), view.LayoutOutput()?, selection)
        })
    }

    /// VisibleSelection::RootEditableElement over the updated layout.
    pub fn VisibleSelectionRootEditableElement(&self, selection: Option<DOMSelection>) -> Option<u64> {
        self.host.ReadAfterLayout(|view| {
            VisibleDOMSelectionRootEditableElementForFocus(
                view.dom.GetDocument(),
                view.LayoutOutput()?,
                selection,
            )
        })
    }

    /// The composition, IME and selection geometry queries over the updated
    /// layout (input_method_controller.cc, frame_selection.cc).
    pub fn CompositionText(&self, query: CompositionTextQuery) -> Option<CompositionTextResult> {
        self.host.ReadAfterLayout(|view| {
            QueryCompositionText(view.dom.GetDocument(), view.LayoutOutput()?, query)
        })
    }

    /// Node::GetLayoutObject() is not null.
    pub fn HasLayoutObject(&self, node: u64) -> bool {
        self.host
            .Read(|view| view.layout.EventRegistry().EventRegistryLayout(Some(node)).is_some())
            .unwrap_or(false)
    }

    /// SelectionEditor's text-overflow containing block of `node`
    /// (LayoutObject::ContainingBlockForTextOverflow) after the layout
    /// update.
    pub fn ContainingBlockForTextOverflow(&self, node: u64) -> Option<SelectionTextOverflowOwner> {
        self.host.ReadAfterLayout(|view| {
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
        self.host
            .ReadAfterLayout(|view| {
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
            .Read(|view| {
                style::editing_style::ElementIsStyledSpanOrHtmlEquivalent(
                    view.dom.GetDocument(),
                    node,
                )
            })
            .unwrap_or(Err(EditingStyleError::MissingStyle))
    }
}
