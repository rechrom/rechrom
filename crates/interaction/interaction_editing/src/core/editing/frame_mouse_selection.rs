//! Full source SelectionController ports over the same FrameSelection used by
//! gestures, editing commands and DOM selection. Ports live for one synchronous
//! input transaction; only source controller flags and bidi anchor persist.
//! The frame's view, Settings and hit test are its [`SelectionFrameView`];
//! the frame effects outside selection are its
//! [`SelectionControllerServices`].
use super::frame_selection_positions::{
    FrameFlatSelection as S, FrameSelectionPosition as P, FrameSelectionPositions,
    PointerHitResult as H, SelectionFrameView,
};
use crate::core::editing::editing_event_dispatch::EditingEventDispatch;
use crate::core::editing::editing_position_context::{
    CompositionTextQuery, CompositionTextResult, MouseSelectionCursor,
    MouseSelectionGeometryQuery as Q, MouseSelectionGeometryResult as V,
};
use crate::core::editing::{
    gesture_selection::{GestureSelectionGeometry as G, GestureSelectionOwner as O},
    selection_controller::{
        self as source, FlatPositionIterator, FlatSelection, PreparedSelectionGeometry,
        SelectionContextMenu, SelectionControllerOwner, SelectionControllerState,
        SelectionGeometry, SelectionGeometryPreparation,
    },
    set_selection_options::SetSelectionOptions,
    text_granularity::TextGranularity,
};
use interaction_event_dispatch::core::dom::events::{
    event::EventTargetRef, event_dispatch_result::DispatchEventResult as NativeDispatchEventResult,
};
use interaction_focus::core::dom::document_focus::DocumentFocus;
use layout::editing::EditingPositionWithAffinity;
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Clone, Copy)]
pub struct MouseSelectionSettings {
    pub select_trailing_whitespace: bool,
    pub spellcheck_enabled_by_default: bool,
    pub middle_click_paste_allowed: bool,
}
// Kept: upward facet. SelectionController calls EventHandler / MouseEventManager and ContextMenuController (core/input, core/page); the impl is interaction_event_handling's FrameSelectionServices.
// TODO(I2): merge with the other facade facets once one facade type owns them.
/// Native frame effects which are outside selection's algorithm/position
/// owner (Settings, EventHandler's context menu, the clipboard command).
/// Missing effects are errors, never successful placeholder methods. The
/// Document's markers, the selection paint invalidation, the
/// TextSuggestionController tap and LocalFrame::IsFocusedOrMainFrame are
/// FrameMouseSelection's own, over the frame's EditingEventDispatch.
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
    view: Rc<dyn SelectionFrameView + 'a>,
    services: &'a dyn SelectionControllerServices,
    error: RefCell<Option<MouseSelectionError>>,
}
impl<'a> FrameMouseSelection<'a> {
    pub fn new(
        dispatch: &'a dyn EditingEventDispatch,
        focus: Rc<DocumentFocus>,
        selection: Rc<SelectionControllerState>,
        view: Rc<dyn SelectionFrameView + 'a>,
        services: &'a dyn SelectionControllerServices,
    ) -> Rc<Self> {
        Rc::new(Self {
            positions: FrameSelectionPositions::new(
                dispatch,
                focus,
                selection,
                view.TextSettings(),
            ),
            view,
            services,
            error: Default::default(),
        })
    }
    pub fn Controller(self: &Rc<Self>) -> source::SelectionController<'_, S, H> {
        source::SelectionController::WithSharedState(
            self.clone(),
            self.clone(),
            foundation::RuntimeEnabledFeatures::LeftClickToHandleSuggestionEnabled(),
            self.positions.selection.clone(),
            &self.positions.state,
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
        if found {
            // Text suggestion menus are an Android embedder capability. The
            // retained host is optional on other platforms, as in Blink.
            if let Some(host) = editor.ime_typing.text_suggestion_host.borrow().as_ref() {
                host.StartSuggestionMenuTimer()?;
            }
        }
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
        G::VisibleSelection(&self.positions, &O::Current(&self.positions))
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
impl SelectionControllerOwner<S> for FrameMouseSelection<'_> {
    fn IsAvailable(&self) -> bool {
        O::IsAvailable(&self.positions)
    }
    fn Current(&self) -> S {
        self.CurrentVisible()
    }
    fn CurrentStartIsEditable(&self) -> bool {
        self.positions
            .frame
            .VisibleSelectionRootEditableElement()
            .is_some()
    }
    fn IsDirectional(&self) -> bool {
        O::IsDirectional(&self.positions)
    }
    fn Granularity(&self) -> TextGranularity {
        self.positions.frame.SelectionControllerFlags().0
    }
    fn IsHandleVisible(&self) -> bool {
        O::IsHandleVisible(&self.positions)
    }
    fn ShouldShrinkNextTap(&self) -> bool {
        self.positions.frame.SelectionControllerFlags().1
    }
    fn ShouldConsiderSelectionAsDirectional(&self) -> bool {
        O::ShouldConsiderSelectionAsDirectional(&self.positions)
    }
    fn ShouldToggleMenuWhenCaretTapped(&self) -> bool {
        self.positions.settings.as_ref().is_some_and(|s|s.editing_behavior==crate::core::editing::editing_behavior::EditingBehaviorType::ChromeOS)
    }
    fn IsSelectTrailingWhitespaceEnabled(&self) -> bool {
        self.services.Settings().select_trailing_whitespace
    }
    fn ShouldSelectOnContextualMenuClick(&self) -> bool {
        self.positions
            .settings
            .as_ref()
            .is_some_and(|s| s.editing_behavior.ShouldSelectOnContextualMenuClick())
    }
    fn SpellCheckEnabledByDefault(&self) -> bool {
        self.services.Settings().spellcheck_enabled_by_default
    }
    fn Contains(&self, p: (f64, f64)) -> bool {
        let Some(settings) = self.positions.settings.clone() else {
            self.Fault("Settings::editing behavior and UI locale");
            return false;
        };
        let point = foundation::PhysicalOffset::new(
            foundation::LayoutUnit::FromDoubleRound(p.0),
            foundation::LayoutUnit::FromDoubleRound(p.1),
        );
        match super::frame_selection_positions::ContainsPoint(
            self.positions.frame.clone(),
            self.positions.document.clone(),
            &*self.view,
            settings,
            point,
            self.positions.focus.lifecycle.HasFrame(),
        ) {
            Ok(value) => value,
            Err(error) => {
                *self.error.borrow_mut() = Some(MouseSelectionError::Geometry(error));
                false
            }
        }
    }
    fn SetSelection(&self, s: &S, o: SetSelectionOptions) {
        O::SetSelection(&self.positions, s, o)
    }
    fn SetSelectionAndEndTyping(&self, s: &S) {
        self.positions.frame.SetSelectionAndEndTyping(s.value)
    }
    fn NotifyTextControlOfSelectionChange(&self) {
        self.positions.frame.NotifyTextControlOfSelectionChange()
    }
    fn SelectFrameElementInParentIfFullySelected(&self) {
        self.positions
            .frame
            .SelectFrameElementInParentIfFullySelected()
    }
    fn ShowContextMenu(&self, k: SelectionContextMenu) {
        self.Effect(self.services.ShowContextMenu(k))
    }
    fn MarkSelectionEndpointsForRepaint(&self, s: &S) {
        // MarkSelectionEndpointsForRepaint (selection_controller.cc:145-160).
        self.positions
            .dispatch
            .FrameSelection()
            .MarkSelectionEndpointsForRepaint(s.value)
    }
    fn BindOriginalAnchorToCurrentContext(&self) {
        O::BindOriginalAnchorToCurrentContext(&self.positions)
    }
    fn HasPage(&self) -> bool {
        self.positions.focus.lifecycle.HasFrame()
    }
    fn MiddleClickPasteAllowed(&self) -> bool {
        self.services.Settings().middle_click_paste_allowed
    }
    fn IsFocusedOrMainFrame(&self) -> bool {
        self.positions.dispatch.FrameSelection().IsFocusedOrMainFrame()
    }
    fn ExecutePasteGlobalSelection(&self) -> bool {
        match self.services.ExecutePasteGlobalSelection() {
            Ok(v) => v,
            Err(e) => {
                self.Fault(e);
                false
            }
        }
    }
}

impl SelectionGeometry<S, H> for FrameMouseSelection<'_> {
    fn InnerPossiblyPseudoNode(&self, hit: &H) -> Option<EventTargetRef> {
        G::InnerPossiblyPseudoNode(&self.positions, hit)
    }
    fn HasLayoutObject(&self, node: &EventTargetRef) -> bool {
        G::HasLayoutObject(&self.positions, node)
    }
    fn CanStartSelection(&self, node: &EventTargetRef) -> bool {
        G::CanStartSelection(&self.positions, node)
    }
    fn IsSelectable(&self, node: &EventTargetRef) -> bool {
        G::IsSelectable(&self.positions, node)
    }
    fn IsEditable(&self, node: &EventTargetRef) -> bool {
        G::IsEditable(&self.positions, node)
    }
    fn IsConnected(&self, node: &EventTargetRef) -> bool {
        G::IsConnected(&self.positions, node)
    }
    fn IsLiveLink(&self, hit: &H) -> bool {
        G::IsLiveLink(&self.positions, hit)
    }
    fn HasImage(&self, hit: &H) -> bool {
        G::HasImage(&self.positions, hit)
    }
    fn PositionOfHit(&self, hit: &H, zero_image_offset: bool) -> Option<P> {
        G::PositionOfHit(&self.positions, hit, zero_image_offset)
    }
    fn FirstPositionInOrBefore(&self, node: &EventTargetRef) -> Option<P> {
        G::FirstPositionInOrBefore(&self.positions, node)
    }
    fn PositionIsConnected(&self, position: &P) -> bool {
        G::PositionIsConnected(&self.positions, position)
    }
    fn VisiblePositionOfPlain(&self, position: &P) -> Option<P> {
        G::VisiblePositionOfPlain(&self.positions, position)
    }
    fn Empty(&self) -> S {
        G::Empty(&self.positions)
    }
    fn Collapse(&self, position: &P) -> S {
        G::Collapse(&self.positions, position)
    }
    fn Build(&self, anchor: &P, focus: &P) -> S {
        G::Build(&self.positions, anchor, focus)
    }
    fn WithBaseAndExtent(&self, selection: &S, anchor: &P, focus: &P) -> S {
        G::WithBaseAndExtent(&self.positions, selection, anchor, focus)
    }
    fn VisibleSelection(&self, selection: &S) -> S {
        G::VisibleSelection(&self.positions, selection)
    }
    fn ResetInvalidSelectionAfterEvent(&self, selection: &S) -> S {
        G::ResetInvalidSelectionAfterEvent(&self.positions, selection)
    }
    fn RootUserSelectAllBounds(&self, node: &EventTargetRef) -> Option<(P, P)> {
        G::RootUserSelectAllBounds(&self.positions, node)
    }
    fn NodeIsText(&self, node: &EventTargetRef) -> bool {
        G::NodeIsText(&self.positions, node)
    }
    fn PlainText(&self, selection: &S) -> Vec<u16> {
        G::PlainText(&self.positions, selection)
    }
    fn ContainsOnlyWhitespaceAfterSimplifying(&self, text: &[u16]) -> bool {
        G::ContainsOnlyWhitespaceAfterSimplifying(&self.positions, text)
    }
    fn IsLastPositionInEditableRoot(&self, position: &P, selection: &S) -> bool {
        G::IsLastPositionInEditableRoot(&self.positions, position, selection)
    }
    fn SkipWhitespace(&self, position: &P) -> P {
        G::SkipWhitespace(&self.positions, position)
    }
    fn DispatchSelectStart(&self, node: &EventTargetRef) -> NativeDispatchEventResult {
        G::DispatchSelectStart(&self.positions, node)
    }
    fn InnerNode(&self, h: &H) -> Option<EventTargetRef> {
        self.positions
            .targets
            .LiveTarget(*h.InnerNode()?)
    }
    fn HasActivationBehavior(&self, n: &EventTargetRef) -> bool {
        self.NodeFact(n, |d, i| {
            d.PseudoElementFacts(i)
                .is_some_and(|f| f.HasActivationBehavior())
        })
    }
    fn IsPseudoElement(&self, n: &EventTargetRef) -> bool {
        n.IsPseudoElement()
    }
    fn TextAreaEmptyPlaceholderBreakEnabled(&self) -> bool {
        foundation::RuntimeEnabledFeatures::TextAreaEmptyPlaceholderBreakEnabled()
    }
    fn EnclosingTextControlValueIsEmpty(&self, n: &EventTargetRef) -> Option<bool> {
        self.positions
            .targets
            .ReadNode(n, |d, i| {
                crate::core::editing::editing_utilities::EnclosingTextControlInnerEditorValueIsEmpty(d, i)
            })
            .flatten()
    }
    fn RootEditableHasChildren(&self, n: &EventTargetRef) -> Option<bool> {
        match self.Query(Q::RootEditableHasChildren(self.positions.NodeId(n)?))? {
            V::OptionalBoolean(v) => v,
            _ => None,
        }
    }
    fn IsOverScrollbar(&self, h: &H) -> bool {
        h.GetScrollbar().is_some()
    }
    fn IsOverLink(&self, h: &H) -> bool {
        h.IsOverLink()
    }
    fn IsUserNodeDraggable(&self, h: &H) -> bool {
        h.InnerNode()
            .map(|n| n.Id())
            .and_then(|id| self.Query(Q::NodeDraggable(id)))
            .is_some_and(|v| matches!(v, V::Boolean(true)))
    }
    fn HitTestResultIsMisspelled(&self, h: &H, page_default: bool) -> bool {
        let Some(p) = G::PositionOfHit(&self.positions, h, false) else {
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
    fn SpellCheckMarkerGroupAtPosition(&self, p: &P) -> Option<(P, P)> {
        match self.Query(Q::MarkerGroup {
            position: p.value,
            owner: self.MarkerOwner(),
        })? {
            V::Bounds(Some((a, b))) => Some((self.positions.Position(a)?, self.positions.Position(b)?)),
            _ => None,
        }
    }
    fn AnnotationAtHit(
        &self,
        h: &H,
    ) -> Option<crate::core::editing::selection_hit_test::MarkerAnnotationType> {
        if h.InnerNode().is_none() || h.InnerNodeFrame().is_none() {
            return None;
        }
        let p = G::PositionOfHit(&self.positions, h, false)?;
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
    fn URLElement(&self, h: &H) -> Option<EventTargetRef> {
        self.positions
            .targets
            .LiveTarget(h.URLElement()?.AsNode())
    }
    fn PositionIsDescendantOf(&self, p: &P, n: &EventTargetRef) -> bool {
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
    fn ParentAnchoredPosition(&self, p: &P) -> Option<P> {
        self.PositionQuery(Q::ParentAnchored(p.value))
    }
    fn HasView(&self) -> bool {
        self.view.HasView()
    }
    fn ConvertRootPointToContents(&self, p: (f64, f64)) -> (f64, f64) {
        match self.view.ConvertFromRootFrame(p) {
            Some(p) => p,
            None => {
                self.Fault("LocalFrameView::ConvertFromRootFrame");
                p
            }
        }
    }
    fn PositionRespectingEditingBoundary(&self, h: &H) -> Option<P> {
        let selection = self.CurrentVisible();
        let focus = selection.Focus()?;
        let hit = G::PositionOfHit(&self.positions, h, false)?;
        let behavior = self.positions.settings.as_ref()?.editing_behavior;
        self.PositionQuery(Q::EditingBoundary {
            anchor: focus.value.position,
            target: h.InnerNode()?.Id(),
            hit: hit.value,
            local_point: *h.LocalPoint(),
            options: layout::editing::EditingPositionOptions {
                move_caret_to_horizontal_boundary_when_past_top_or_bottom: behavior
                    .ShouldMoveCaretToHorizontalBoundaryWhenPastTopOrBottom(),
                ..Default::default()
            },
        })
    }
    fn SelectionHasFocus(&self) -> bool {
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
    fn PositionIsValid(&self, p: &P) -> bool {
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
    fn PositionIsEquivalent(&self, a: &P, b: &P) -> bool {
        self.Query(Q::Equivalent(a.value.position, b.value.position))
            .is_some_and(|v| matches!(v, V::Boolean(true)))
    }
    fn VisiblePosition(&self, p: &P) -> Option<P> {
        G::VisiblePositionOfPlain(&self.positions, p)
    }
    fn WithAffinityOf(&self, s: &S, p: &P) -> S {
        let mut s = s.clone();
        if let Some(v) = s.value.as_mut() {
            v.affinity = p.value.affinity;
        }
        s
    }
    fn ExpandWithGranularity(&self, s: &S, g: TextGranularity) -> S {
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
    fn EnclosingBlock(&self, n: &EventTargetRef) -> Option<EventTargetRef> {
        let V::Node(node) = self.Query(Q::EnclosingBlock(self.positions.NodeId(n)?))? else {
            return None;
        };
        self.positions.targets.ResolveTarget(node?)
    }
    fn FirstPositionInNode(&self, n: &EventTargetRef) -> P {
        self.PositionQuery(Q::FirstInNode(
            self.positions.NodeId(n).expect("live source node"),
        ))
        .expect("source node has first position")
    }
    fn LastPositionInNode(&self, n: &EventTargetRef) -> P {
        self.PositionQuery(Q::LastInNode(
            self.positions.NodeId(n).expect("live source node"),
        ))
        .expect("source node has last position")
    }
    fn PositionIterator(&self, p: &P) -> Box<dyn FlatPositionIterator<P> + '_> {
        let state = match self.Query(Q::IteratorStart(p.value)) {
            Some(V::Cursor(v)) => Some(v),
            _ => None,
        };
        Box::new(MousePositionIterator {
            owner: self,
            state: RefCell::new(state),
            fallback: p.clone(),
        })
    }
    fn StartRespectingGranularity(&self, p: &P, g: TextGranularity) -> Option<P> {
        self.PositionQuery(Q::Start(p.value, g))
    }
    fn EndRespectingGranularity(&self, start: &P, p: &P, g: TextGranularity) -> Option<P> {
        self.PositionQuery(Q::End(start.value, p.value, g))
    }
    fn PreviousPosition(&self, p: &P) -> Option<P> {
        self.PositionQuery(Q::Previous(p.value))
    }
    fn TextDistance(&self, a: &P, b: &P) -> usize {
        G::PlainText(&self.positions, &G::Build(&self.positions, a, b)).len()
    }
    fn AdjustAtBidiBoundary(&self, a: &P, b: &P) -> S {
        match self.Query(Q::AdjustBidi(a.value, b.value)) {
            Some(V::Selection(s)) => self.positions.Selection(s),
            _ => self.positions.Selection(None),
        }
    }
    fn HandlePotentialSuggestionTap(&self, p: &P) {
        self.Effect(self.HandlePotentialSuggestionTapAt(p.value))
    }
    fn HitTestAtContentsPoint(&self, p: (f64, f64), m: bool) -> H {
        use interaction_hit_testing::core::layout::{
            hit_test_location::HitTestLocation, hit_test_request::RequestType,
            hit_test_result::HitTestResultRequest,
        };
        let location = HitTestLocation::FromPhysicalOffset(foundation::PhysicalOffset::new(
            foundation::LayoutUnit::FromDoubleRound(p.0),
            foundation::LayoutUnit::FromDoubleRound(p.1),
        ));
        let flags = RequestType::kReadOnly as u32
            | RequestType::kActive as u32
            | if m { RequestType::kMove as u32 } else { 0 };
        match self.view.HitTest(location.clone(), flags) {
            Ok(hit) => hit,
            Err(e) => {
                *self.error.borrow_mut() = Some(MouseSelectionError::Geometry(
                    super::frame_selection_positions::SelectionPositionsError::HitTest(e),
                ));
                H::new(&HitTestResultRequest::new(flags, None, None), &location)
            }
        }
    }
}
struct MousePositionIterator<'a, 'scope> {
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
impl FlatPositionIterator<P> for MousePositionIterator<'_, '_> {
    fn AtStart(&self) -> bool {
        self.state.borrow().as_ref().is_none_or(|c| c.at_start)
    }
    fn AtEnd(&self) -> bool {
        self.state.borrow().as_ref().is_none_or(|c| c.at_end)
    }
    fn Position(&self) -> P {
        self.state
            .borrow()
            .as_ref()
            .and_then(|c| c.position)
            .and_then(|p| self.owner.positions.Position(p))
            .unwrap_or_else(|| self.fallback.clone())
    }
    fn Node(&self) -> Option<EventTargetRef> {
        self.owner
            .positions
            .targets
            .ResolveTarget(self.state.borrow().as_ref()?.node?)
    }
    fn Decrement(&mut self) {
        self.Step(false)
    }
    fn Increment(&mut self) {
        self.Step(true)
    }
}
