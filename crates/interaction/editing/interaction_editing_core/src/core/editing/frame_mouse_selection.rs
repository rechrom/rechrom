//! Full source SelectionController ports over the same FrameSelection used by
//! gestures, editing commands and DOM selection. Ports live for one synchronous
//! input transaction; only source controller flags and bidi anchor persist.
//! The frame lends its own selection view for coordinates and hit testing;
//! the frame effects outside selection are its
//! [`SelectionControllerServices`].
use super::frame_selection_positions::{
    FrameFlatSelection as S, FrameSelectionPosition as P, FrameSelectionPositions,
    PointerHitResult as H,
};
use crate::core::editing::editing_event_dispatch::EditingEventDispatch;
use crate::core::editing::editing_position_context::{
    CompositionTextQuery, CompositionTextResult, MouseSelectionCursor,
    MouseSelectionGeometryQuery as Q, MouseSelectionGeometryResult as V,
};
use crate::core::editing::{
    selection_controller::{
        self as source, PreparedSelectionGeometry, SelectionContextMenu,
        SelectionControllerState, SelectionGeometryPreparation,
    },
    set_selection_options::{SetSelectionBy, SetSelectionOptions},
    text_granularity::TextGranularity,
};
use interaction_event_dispatch::core::dom::events::{
    event::EventTargetRef, event_dispatch_result::DispatchEventResult as NativeDispatchEventResult,
};
use interaction_focus::core::dom::document_focus::DocumentFocus;
use layout::values::EditingPositionWithAffinity;
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Clone, Copy)]
pub struct MouseSelectionSettings {
    pub select_trailing_whitespace: bool,
    pub left_click_to_handle_suggestion: bool,
    pub spellcheck_enabled_by_default: bool,
    pub middle_click_paste_allowed: bool,
}
// TODO(I2): merge with the other facade facets once one facade type owns them.
/// Native frame effects which are outside selection's algorithm/position
/// owner (Settings, EventHandler's context menu, the clipboard command).
/// Missing effects are errors, never successful placeholder methods. The
/// Document's markers, the selection paint invalidation, the
/// TextSuggestionController tap and LocalFrame::IsFocusedOrMainFrame are
/// FrameMouseSelection's own, over the frame's EditingEventDispatch.
// Kept: upward facet, SelectionController's EventHandler / ContextMenuController / Settings calls (selection_controller.cc); impl in interaction_event_handling (FrameSelectionServices).
pub trait SelectionControllerServices {
    fn Settings(&self) -> MouseSelectionSettings;
    fn ShowContextMenu(&self, kind: SelectionContextMenu) -> Result<(), &'static str>;
    fn ExecutePasteGlobalSelection(&self) -> Result<bool, &'static str>;
}
#[derive(Clone, Debug)]
pub enum MouseSelectionError {
    SourceLeaf(&'static str),
    Geometry(super::frame_selection_positions::SelectionPositionsError),
}
/// The frame's full SelectionController owner and geometry for one call.
pub struct FrameMouseSelection<'a> {
    pub positions: FrameSelectionPositions<'a>,
    services: &'a dyn SelectionControllerServices,
    error: RefCell<Option<MouseSelectionError>>,
}
impl<'a> FrameMouseSelection<'a> {
    pub fn new(
        dispatch: &'a dyn EditingEventDispatch,
        focus: Rc<DocumentFocus>,
        selection: Rc<SelectionControllerState>,
        services: &'a dyn SelectionControllerServices,
    ) -> Rc<Self> {
        Rc::new(Self {
            positions: FrameSelectionPositions::new(
                dispatch,
                focus,
                selection,
                dispatch.FrameSelection().InteractionTextSettings(),
            ),
            services,
            error: Default::default(),
        })
    }
    /// MouseEventManager's selection autoscroll eligibility for a pressed node.
    pub fn IsUserScrollable(&self, node: u64) -> bool {
        self.positions.focus.layout.IsUserScrollable(node)
    }

    pub fn Controller(self: &Rc<Self>) -> source::SelectionController<'a> {
        source::SelectionController::WithSharedState(
            self.clone(),
            self.clone(),
            self.services.Settings().left_click_to_handle_suggestion,
            self.positions.selection.clone(),
            &self.positions.selection.gesture_state,
        )
    }
    pub fn TakeError(&self) -> Option<MouseSelectionError> {
        self.error
            .borrow_mut()
            .take()
            .or_else(|| self.positions.TakeError().map(MouseSelectionError::Geometry))
    }
    fn Fault(&self, leaf: &'static str) {
        *self.error.borrow_mut() = Some(MouseSelectionError::SourceLeaf(leaf));
    }
    /// The Document's DocumentMarkerController owner (Document::Markers())
    /// for this frame's Document.
    fn MarkerOwner(&self) -> crate::core::editing::editing_position_context::CompositionMarkerOwner {
        let dispatch = self.positions.dispatch;
        let identity = dispatch.Document().borrow().GetDocument().RootHandle().Identity();
        dispatch.EditingOwners().ime_typing.MarkerOwner(identity)
    }
    // Source: selection_controller.cc:554 with
    // text_suggestion_controller.cc:215-260 HandlePotentialSuggestionTap:
    // a tap on a spelling, grammar or suggestion marker starts the
    // suggestion menu timer unless the menu is already open.
    fn HandlePotentialSuggestionTapAt(
        &self,
        position: EditingPositionWithAffinity,
    ) -> Result<(), &'static str> {
        use crate::core::editing::editing_position_context::{
            CompositionTextQuery, CompositionTextResult,
        };
        let dispatch = self.positions.dispatch;
        let frame = dispatch.FrameSelection();
        let editor = dispatch.EditingOwners();
        if !frame.IsAvailable() || editor.ime_typing.text_suggestion.is_suggestion_menu_open.get() {
            return Ok(());
        }
        let owner = self.MarkerOwner();
        let Some(CompositionTextResult::PotentialSuggestionTap(found)) =
            frame.CompositionText(CompositionTextQuery::PotentialSuggestionTap { owner, position })
        else {
            return Err("TextSuggestionController marker geometry");
        };
        // A found marker calls text_suggestion_host_->
        // StartSuggestionMenuTimer(), whose receiver the browser binds only
        // on Android; on the supported desktop platforms it reaches no host.
        let _ = found;
        Ok(())
    }
    fn Effect(&self, result: Result<(), &'static str>) {
        if let Err(leaf) = result {
            self.Fault(leaf);
        }
    }
    fn Query(&self, q: Q) -> Option<V> {
        let result =
            self.positions
                .frame
                .CompositionText(CompositionTextQuery::MouseSelectionGeometry {
                    query: q,
                    ui_locale: self.positions.Locale()?.clone(),
                });
        match result {
            Some(CompositionTextResult::MouseSelectionGeometry(v)) => Some(v),
            _ => {
                self.Fault("SelectionController native mouse geometry");
                None
            }
        }
    }
    fn PositionQuery(&self, q: Q) -> Option<P> {
        match self.Query(q)? {
            V::Position(p) => self.positions.Position(p?),
            _ => None,
        }
    }
    fn CurrentVisible(&self) -> S {
        self.positions.VisibleSelection(&self.positions.Current())
    }
    fn NodeFact(&self, n: &EventTargetRef, f: impl FnOnce(&dom::Document, usize) -> bool) -> bool {
        self.positions.NodeFact(n, f)
    }
}
impl PreparedSelectionGeometry for FrameMouseSelection<'_> {
    fn Prepare(&self, p: SelectionGeometryPreparation) {
        self.positions.Prepare(p)
    }
}
// Source: selection_controller.cc reads of frame_->Selection(), Settings,
// the frame and its EventHandler (the SelectionController's owner side).
impl FrameMouseSelection<'_> {
    pub fn IsAvailable(&self) -> bool {
        self.positions.IsAvailable()
    }
    pub fn Current(&self) -> S {
        self.CurrentVisible()
    }
    pub fn CurrentStartIsEditable(&self) -> bool {
        self.positions
            .frame
            .VisibleSelectionRootEditableElement()
            .is_some()
    }
    pub fn IsDirectional(&self) -> bool {
        self.positions.IsDirectional()
    }
    pub fn Granularity(&self) -> TextGranularity {
        self.positions.frame.SelectionControllerFlags().0
    }
    pub fn IsHandleVisible(&self) -> bool {
        self.positions.IsHandleVisible()
    }
    pub fn ShouldShrinkNextTap(&self) -> bool {
        self.positions.frame.SelectionControllerFlags().1
    }
    pub fn ShouldConsiderSelectionAsDirectional(&self) -> bool {
        self.positions.ShouldConsiderSelectionAsDirectional()
    }
    pub fn ShouldToggleMenuWhenCaretTapped(&self) -> bool {
        self.positions.settings.as_ref().is_some_and(|s|s.editing_behavior==crate::core::editing::editing_behavior::EditingBehaviorType::ChromeOS)
    }
    pub fn IsSelectTrailingWhitespaceEnabled(&self) -> bool {
        self.services.Settings().select_trailing_whitespace
    }
    pub fn ShouldSelectOnContextualMenuClick(&self) -> bool {
        self.positions
            .settings
            .as_ref()
            .is_some_and(|s| s.editing_behavior.ShouldSelectOnContextualMenuClick())
    }
    pub fn SpellCheckEnabledByDefault(&self) -> bool {
        self.services.Settings().spellcheck_enabled_by_default
    }
    pub fn Contains(&self, p: (f64, f64)) -> bool {
        let Some(settings) = self.positions.settings.as_ref() else {
            self.Fault("Settings::editing behavior and UI locale");
            return false;
        };
        let point = foundation::PhysicalOffset::new(
            foundation::LayoutUnit::FromDoubleRound(p.0),
            foundation::LayoutUnit::FromDoubleRound(p.1),
        );
        match super::frame_selection_positions::ContainsPoint(self.positions.frame, settings, point)
        {
            Ok(value) => value,
            Err(error) => {
                *self.error.borrow_mut() = Some(MouseSelectionError::Geometry(error));
                false
            }
        }
    }
    pub fn SetSelection(&self, s: &S, o: SetSelectionOptions) {
        self.positions.SetSelection(s, o)
    }
    pub fn SetSelectionAndEndTyping(&self, s: &S) {
        self.positions.frame.SetSelectionAndEndTyping(s.value);
        self.positions
            .frame
            .DispatchPendingSelectEvent(self.positions.dispatch);
    }
    // Source: selection_controller.cc HandleMouseReleaseEvent →
    // FrameSelection::NotifyTextControlOfSelectionChange(kUser) →
    // TextControlElement::SelectionChanged(true), which dispatches `select`.
    pub fn NotifyTextControlOfSelectionChange(&self) {
        self.positions
            .frame
            .NotifyTextControlOfSelectionChange(SetSelectionBy::kUser);
        self.positions
            .frame
            .DispatchPendingSelectEvent(self.positions.dispatch);
    }
    pub fn SelectFrameElementInParentIfFullySelected(&self) {
        self.positions
            .frame
            .SelectFrameElementInParentIfFullySelected()
    }
    pub fn ShowContextMenu(&self, k: SelectionContextMenu) {
        self.Effect(self.services.ShowContextMenu(k))
    }
    pub fn MarkSelectionEndpointsForRepaint(&self, s: &S) {
        // MarkSelectionEndpointsForRepaint (selection_controller.cc:145-160).
        self.positions
            .dispatch
            .FrameSelection()
            .MarkSelectionEndpointsForRepaint(s.value)
    }
    pub fn BindOriginalAnchorToCurrentContext(&self) {
        self.positions.BindOriginalAnchorToCurrentContext()
    }
    pub fn HasPage(&self) -> bool {
        self.positions.focus.lifecycle.HasFrame()
    }
    pub fn MiddleClickPasteAllowed(&self) -> bool {
        self.services.Settings().middle_click_paste_allowed
    }
    pub fn IsFocusedOrMainFrame(&self) -> bool {
        self.positions.dispatch.FrameSelection().IsFocusedOrMainFrame()
    }
    pub fn ExecutePasteGlobalSelection(&self) -> bool {
        match self.services.ExecutePasteGlobalSelection() {
            Ok(v) => v,
            Err(e) => {
                self.Fault(e);
                false
            }
        }
    }
}

// Source: selection_controller.cc hit, node and position reads (HitTestResult,
// Node, LayoutObject and visible_units calls of the SelectionController).
impl<'scope> FrameMouseSelection<'scope> {
    pub fn InnerPossiblyPseudoNode(&self, hit: &H) -> Option<EventTargetRef> {
        self.positions.InnerPossiblyPseudoNode(hit)
    }
    pub fn HasLayoutObject(&self, node: &EventTargetRef) -> bool {
        self.positions.HasLayoutObject(node)
    }
    pub fn CanStartSelection(&self, node: &EventTargetRef) -> bool {
        self.positions.CanStartSelection(node)
    }
    pub fn IsSelectable(&self, node: &EventTargetRef) -> bool {
        self.positions.IsSelectable(node)
    }
    pub fn IsEditable(&self, node: &EventTargetRef) -> bool {
        self.positions.IsEditable(node)
    }
    pub fn IsConnected(&self, node: &EventTargetRef) -> bool {
        self.positions.IsConnected(node)
    }
    pub fn IsLiveLink(&self, hit: &H) -> bool {
        self.positions.IsLiveLink(hit)
    }
    pub fn HasImage(&self, hit: &H) -> bool {
        self.positions.HasImage(hit)
    }
    pub fn PositionOfHit(&self, hit: &H, zero_image_offset: bool) -> Option<P> {
        self.positions.PositionOfHit(hit, zero_image_offset)
    }
    pub fn FirstPositionInOrBefore(&self, node: &EventTargetRef) -> Option<P> {
        self.positions.FirstPositionInOrBefore(node)
    }
    pub fn PositionIsConnected(&self, position: &P) -> bool {
        self.positions.PositionIsConnected(position)
    }
    pub fn VisiblePositionOfPlain(&self, position: &P) -> Option<P> {
        self.positions.VisiblePositionOfPlain(position)
    }
    pub fn Empty(&self) -> S {
        self.positions.Empty()
    }
    pub fn Collapse(&self, position: &P) -> S {
        self.positions.Collapse(position)
    }
    pub fn Build(&self, anchor: &P, focus: &P) -> S {
        self.positions.Build(anchor, focus)
    }
    pub fn WithBaseAndExtent(&self, selection: &S, anchor: &P, focus: &P) -> S {
        self.positions.WithBaseAndExtent(selection, anchor, focus)
    }
    pub fn VisibleSelection(&self, selection: &S) -> S {
        self.positions.VisibleSelection(selection)
    }
    pub fn ResetInvalidSelectionAfterEvent(&self, selection: &S) -> S {
        self.positions.ResetInvalidSelectionAfterEvent(selection)
    }
    pub fn RootUserSelectAllBounds(&self, node: &EventTargetRef) -> Option<(P, P)> {
        self.positions.RootUserSelectAllBounds(node)
    }
    pub fn NodeIsText(&self, node: &EventTargetRef) -> bool {
        self.positions.NodeIsText(node)
    }
    pub fn PlainText(&self, selection: &S) -> Vec<u16> {
        self.positions.PlainText(selection)
    }
    pub fn ContainsOnlyWhitespaceAfterSimplifying(&self, text: &[u16]) -> bool {
        self.positions.ContainsOnlyWhitespaceAfterSimplifying(text)
    }
    pub fn IsLastPositionInEditableRoot(&self, position: &P, selection: &S) -> bool {
        self.positions.IsLastPositionInEditableRoot(position, selection)
    }
    pub fn SkipWhitespace(&self, position: &P) -> P {
        self.positions.SkipWhitespace(position)
    }
    pub fn DispatchSelectStart(&self, node: &EventTargetRef) -> NativeDispatchEventResult {
        self.positions.DispatchSelectStart(node)
    }
    pub fn InnerNode(&self, h: &H) -> Option<EventTargetRef> {
        self.positions
            .targets
            .LiveTarget(*h.InnerNode()?)
    }
    pub fn HasActivationBehavior(&self, n: &EventTargetRef) -> bool {
        self.NodeFact(n, |d, i| {
            d.PseudoElementFacts(i)
                .is_some_and(|f| f.HasActivationBehavior())
        })
    }
    pub fn IsPseudoElement(&self, n: &EventTargetRef) -> bool {
        n.IsPseudoElement()
    }
    pub fn TextAreaEmptyPlaceholderBreakEnabled(&self) -> bool {
        foundation::RuntimeEnabledFeatures::TextAreaEmptyPlaceholderBreakEnabled()
    }
    pub fn EnclosingTextControlValueIsEmpty(&self, n: &EventTargetRef) -> Option<bool> {
        self.positions
            .targets
            .ReadNode(n, |d, i| {
                crate::core::editing::editing_utilities::EnclosingTextControlInnerEditorValueIsEmpty(d, i)
            })
            .flatten()
    }
    pub fn RootEditableHasChildren(&self, n: &EventTargetRef) -> Option<bool> {
        match self.Query(Q::RootEditableHasChildren(self.positions.NodeId(n)?))? {
            V::OptionalBoolean(v) => v,
            _ => None,
        }
    }
    pub fn IsOverScrollbar(&self, h: &H) -> bool {
        h.GetScrollbar().is_some()
    }
    pub fn IsOverLink(&self, h: &H) -> bool {
        h.IsOverLink()
    }
    pub fn IsUserNodeDraggable(&self, h: &H) -> bool {
        h.InnerNode()
            .map(|n| n.Id())
            .and_then(|id| self.Query(Q::NodeDraggable(id)))
            .is_some_and(|v| matches!(v, V::Boolean(true)))
    }
    pub fn HitTestResultIsMisspelled(&self, h: &H, page_default: bool) -> bool {
        let Some(p) = self.positions.PositionOfHit(h, false) else {
            return false;
        };
        let focused = self
            .positions
            .dispatch
            .KeyboardState()
            .borrow()
            .focused_element
            .map(dom::Element::Id);
        self.Query(Q::Misspelled {
            position: p.value,
            owner: self.MarkerOwner(),
            focused,
            page_default,
        })
        .is_some_and(|v| matches!(v, V::Boolean(true)))
    }
    pub fn SpellCheckMarkerGroupAtPosition(&self, p: &P) -> Option<(P, P)> {
        match self.Query(Q::MarkerGroup {
            position: p.value,
            owner: self.MarkerOwner(),
        })? {
            V::Bounds(Some((a, b))) => Some((self.positions.Position(a)?, self.positions.Position(b)?)),
            _ => None,
        }
    }
    pub fn AnnotationAtHit(
        &self,
        h: &H,
    ) -> Option<crate::core::editing::selection_hit_test::MarkerAnnotationType> {
        if h.InnerNode().is_none() || h.InnerNodeFrame().is_none() {
            return None;
        }
        let p = self.positions.PositionOfHit(h, false)?;
        match self.Query(Q::Annotation {
            position: p.value,
            owner: self.MarkerOwner(),
            has_inner_node: true,
            has_frame: true,
        })? {
            V::Annotation(a) => a,
            _ => None,
        }
    }
    pub fn IsOverAnnotation(&self, hit: &H) -> bool {
        self.AnnotationAtHit(hit).is_some()
    }
    pub fn URLElement(&self, h: &H) -> Option<EventTargetRef> {
        self.positions
            .targets
            .LiveTarget(h.URLElement()?.AsNode())
    }
    pub fn PositionIsDescendantOf(&self, p: &P, n: &EventTargetRef) -> bool {
        let Some(anchor) = p.value.position.node_id else {
            return false;
        };
        self.positions
            .targets
            .ReadNode(n, |d, ancestor| {
                d.FindNodeById(anchor).is_some_and(|node| {
                    crate::core::editing::editing_utilities::IsFlatTreeDescendantOf(
                        d, node, ancestor,
                    )
                })
            })
            .unwrap_or(false)
    }
    pub fn ParentAnchoredPosition(&self, p: &P) -> Option<P> {
        self.PositionQuery(Q::ParentAnchored(p.value))
    }
    pub fn HasView(&self) -> bool {
        self.positions.frame.SelectionView().HasLayoutView()
    }
    pub fn ConvertRootPointToContents(&self, p: (f64, f64)) -> (f64, f64) {
        match self.positions.frame.SelectionView().ConvertFromRootFrame(p) {
            Some(p) => p,
            None => {
                self.Fault("LocalFrameView::ConvertFromRootFrame");
                p
            }
        }
    }
    pub fn PositionRespectingEditingBoundary(&self, h: &H) -> Option<P> {
        let selection = self.CurrentVisible();
        let focus = selection.Focus()?;
        let hit = self.positions.PositionOfHit(h, false)?;
        let behavior = self.positions.settings.as_ref()?.editing_behavior;
        self.PositionQuery(Q::EditingBoundary {
            anchor: focus.value.position,
            target: h.InnerNode()?.Id(),
            hit: hit.value,
            local_point: *h.LocalPoint(),
            options: layout::values::EditingPositionOptions {
                move_caret_to_horizontal_boundary_when_past_top_or_bottom: behavior
                    .ShouldMoveCaretToHorizontalBoundaryWhenPastTopOrBottom(),
                ..Default::default()
            },
        })
    }
    pub fn SelectionHasFocus(&self) -> bool {
        self.positions.frame.PrepareEditing();
        let focused = self
            .positions
            .dispatch
            .KeyboardState()
            .borrow()
            .focused_element
            .map(dom::Element::Id);
        self.Query(Q::SelectionFocus {
            selection: self.positions.frame.Current(),
            focused,
        })
        .is_some_and(|v| matches!(v, V::Boolean(true)))
    }
    pub fn PositionIsValid(&self, p: &P) -> bool {
        self.positions
            .Query(
                crate::core::editing::editing_position_context::SelectionGeometryQuery::IsValid(
                    p.value,
                ),
            )
            .is_some_and(|v| {
                matches!(
                    v,
                    crate::core::editing::editing_position_context::SelectionGeometryResult::Boolean(
                        true
                    )
                )
            })
    }
    pub fn PositionIsEquivalent(&self, a: &P, b: &P) -> bool {
        self.Query(Q::Equivalent(a.value.position, b.value.position))
            .is_some_and(|v| matches!(v, V::Boolean(true)))
    }
    pub fn VisiblePosition(&self, p: &P) -> Option<P> {
        self.positions.VisiblePositionOfPlain(p)
    }
    pub fn WithAffinityOf(&self, s: &S, p: &P) -> S {
        let mut s = s.clone();
        if let Some(v) = s.value.as_mut() {
            v.affinity = p.value.affinity;
        }
        s
    }
    pub fn ExpandWithGranularity(&self, s: &S, g: TextGranularity) -> S {
        s.value
            .and_then(|selection| {
                self.Query(Q::Expand {
                    selection,
                    granularity: g,
                })
            })
            .and_then(|v| match v {
                V::Selection(s) => s,
                _ => None,
            })
            .map_or_else(
                || self.positions.Selection(None),
                |s| self.positions.Selection(Some(s)),
            )
    }
    pub fn EnclosingBlock(&self, n: &EventTargetRef) -> Option<EventTargetRef> {
        let V::Node(node) = self.Query(Q::EnclosingBlock(self.positions.NodeId(n)?))? else {
            return None;
        };
        self.positions.targets.ResolveTarget(node?)
    }
    pub fn FirstPositionInNode(&self, n: &EventTargetRef) -> P {
        self.PositionQuery(Q::FirstInNode(
            self.positions.NodeId(n).expect("live source node"),
        ))
        .expect("source node has first position")
    }
    pub fn LastPositionInNode(&self, n: &EventTargetRef) -> P {
        self.PositionQuery(Q::LastInNode(
            self.positions.NodeId(n).expect("live source node"),
        ))
        .expect("source node has last position")
    }
    pub fn PositionIterator(&self, p: &P) -> MousePositionIterator<'_, 'scope> {
        let state = match self.Query(Q::IteratorStart(p.value)) {
            Some(V::Cursor(v)) => Some(v),
            _ => None,
        };
        MousePositionIterator {
            owner: self,
            state: RefCell::new(state),
            fallback: p.clone(),
        }
    }
    pub fn StartRespectingGranularity(&self, p: &P, g: TextGranularity) -> Option<P> {
        self.PositionQuery(Q::Start(p.value, g))
    }
    pub fn EndRespectingGranularity(&self, start: &P, p: &P, g: TextGranularity) -> Option<P> {
        self.PositionQuery(Q::End(start.value, p.value, g))
    }
    pub fn PreviousPosition(&self, p: &P) -> Option<P> {
        self.PositionQuery(Q::Previous(p.value))
    }
    pub fn TextDistance(&self, a: &P, b: &P) -> usize {
        self.positions.PlainText(&self.positions.Build(a, b)).len()
    }
    pub fn AdjustAtBidiBoundary(&self, a: &P, b: &P) -> S {
        match self.Query(Q::AdjustBidi(a.value, b.value)) {
            Some(V::Selection(s)) => self.positions.Selection(s),
            _ => self.positions.Selection(None),
        }
    }
    pub fn HandlePotentialSuggestionTap(&self, p: &P) {
        self.Effect(self.HandlePotentialSuggestionTapAt(p.value))
    }
    pub fn HitTestAtContentsPoint(&self, p: (f64, f64), m: bool) -> H {
        use interaction_hit_testing::core::layout::{
            hit_test_location::HitTestLocation, hit_test_request::RequestType,
            hit_test_result::HitTestResultRequest,
        };
        let point = foundation::PhysicalOffset::new(
            foundation::LayoutUnit::FromDoubleRound(p.0),
            foundation::LayoutUnit::FromDoubleRound(p.1),
        );
        let flags = RequestType::kReadOnly as u32
            | RequestType::kActive as u32
            | if m { RequestType::kMove as u32 } else { 0 };
        let hit = self
            .positions
            .frame
            .SelectionView()
            .HitTestInLocalFrame(HitTestLocation::FromPhysicalOffset(point), flags);
        match hit {
            Ok(hit) => hit,
            Err(e) => {
                *self.error.borrow_mut() = Some(MouseSelectionError::Geometry(
                    super::frame_selection_positions::SelectionPositionsError::HitTest(e),
                ));
                H::new(&HitTestResultRequest::new(flags, None), &HitTestLocation::FromPhysicalOffset(point))
            }
        }
    }
}
/// PositionIteratorAlgorithm<EditingInFlatTreeStrategy> (position_iterator.h)
/// over the frame's resident position cursor.
pub struct MousePositionIterator<'a, 'scope> {
    owner: &'a FrameMouseSelection<'scope>,
    state: RefCell<Option<MouseSelectionCursor>>,
    fallback: P,
}
impl MousePositionIterator<'_, '_> {
    fn Step(&self, forward: bool) {
        let cursor = self.state.borrow_mut().take();
        let next = cursor.and_then(|c| self.owner.Query(Q::IteratorStep(c.iterator, forward)));
        *self.state.borrow_mut() = match next {
            Some(V::Cursor(c)) => Some(c),
            _ => None,
        };
    }
}
impl MousePositionIterator<'_, '_> {
    pub fn AtStart(&self) -> bool {
        self.state.borrow().as_ref().is_none_or(|c| c.at_start)
    }
    pub fn AtEnd(&self) -> bool {
        self.state.borrow().as_ref().is_none_or(|c| c.at_end)
    }
    pub fn Position(&self) -> P {
        self.state
            .borrow()
            .as_ref()
            .and_then(|c| c.position)
            .and_then(|p| self.owner.positions.Position(p))
            .unwrap_or_else(|| self.fallback.clone())
    }
    pub fn Node(&self) -> Option<EventTargetRef> {
        self.owner
            .positions
            .targets
            .ResolveTarget(self.state.borrow().as_ref()?.node?)
    }
    pub fn Decrement(&mut self) {
        self.Step(false)
    }
    pub fn Increment(&mut self) {
        self.Step(true)
    }
}
