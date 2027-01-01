// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/editing/selection_controller.cc:72-1524.
//! Live positions and flat selections for a pointer or gesture transaction.
use interaction_editing_core::core::editing::editing_behavior::InteractionTextSettings;
use interaction_editing_core::core::editing::editing_event_dispatch::EditingEventDispatch;
use interaction_editing_core::core::editing::editing_position_context::EditingPositionContext;
use interaction_editing_core::core::editing::frame_selection_positions::{
    FrameSelectionPosition, PointerHitResult, SelectionPositionsError,
};
use interaction_editing_core::core::editing::local_frame_selection::PageFrameSelection;
use interaction_editing_core::core::editing::{
    selection_controller::{
        PreparedSelectionGeometry, SelectionControllerState, SelectionGeometryPreparation,
    },
    set_selection_options::SetSelectionOptions,
};
use interaction_event_dispatch::core::dom::events::{
    event::{EventRef, EventTargetRef},
    event_dispatch_result::DispatchEventResult as NativeDispatchEventResult,
    node_event_targets::DomEventTargets,
};
use interaction_focus::core::dom::document_focus::DocumentFocus;
use layout::values::{
    DOMSelection, EditingPosition, EditingPositionWithAffinity, EditingTextAffinity,
};
use std::cell::RefCell;
use std::cmp::Ordering;
use std::rc::Rc;
use text_break::word_break_iterator::TextBreakLocale;

#[derive(Clone)]
pub struct FrameFlatSelection {
    pub value: Option<DOMSelection>,
    pub frame: Rc<PageFrameSelection>,
    pub locale: TextBreakLocale,
}
impl FrameFlatSelection {
    fn Position(&self, position: EditingPosition) -> FrameSelectionPosition {
        FrameSelectionPosition {
            value: EditingPositionWithAffinity {
                position,
                affinity: self
                    .value
                    .map_or(EditingTextAffinity::Downstream, |s| s.affinity),
            },
            frame: self.frame.clone(),
            locale: self.locale.clone(),
        }
    }
}
impl PartialEq for FrameFlatSelection {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(self.frame.DocumentOwner(), other.frame.DocumentOwner())
            && self.value == other.value
    }
}
// Source: VisibleSelectionTemplate<EditingInFlatTreeStrategy> accessors
// (visible_selection.h), over the SelectionEditor's flat-tree endpoints.
impl FrameFlatSelection {
    pub fn IsNone(&self) -> bool {
        self.value.is_none()
    }
    pub fn IsRange(&self) -> bool {
        self.value.is_some_and(|s| s.anchor != s.focus)
    }
    pub fn IsCaret(&self) -> bool {
        self.value.is_some_and(|s| s.anchor == s.focus)
    }
    pub fn IsAnchorFirst(&self) -> bool {
        self.value.is_none_or(|s| {
            FrameSelectionPosition::Compare(&self.frame, &self.locale, s.anchor, s.focus)
                != Some(Ordering::Greater)
        })
    }
    pub fn Endpoints(&self) -> Option<(FrameSelectionPosition, FrameSelectionPosition)> {
        let s = self.value?;
        let (start, end) = if self.IsAnchorFirst() {
            (s.anchor, s.focus)
        } else {
            (s.focus, s.anchor)
        };
        Some((self.Position(start), self.Position(end)))
    }
    pub fn Anchor(&self) -> Option<FrameSelectionPosition> {
        Some(self.Position(self.value?.anchor))
    }
    pub fn Focus(&self) -> Option<FrameSelectionPosition> {
        Some(self.Position(self.value?.focus))
    }
    pub fn Start(&self) -> Option<FrameSelectionPosition> {
        if self.IsAnchorFirst() {
            self.Anchor()
        } else {
            self.Focus()
        }
    }
    pub fn End(&self) -> Option<FrameSelectionPosition> {
        if self.IsAnchorFirst() {
            self.Focus()
        } else {
            self.Anchor()
        }
    }
}

/// The frame's selection positions for one call: its Document, Node
/// EventTargets, FrameSelection, focus owner (lifecycle, LayoutObject
/// reads), event dispatch, Settings and SelectionController state.
pub struct FrameSelectionPositions<'a> {
    pub dispatch: &'a dyn EditingEventDispatch,
    pub targets: Rc<DomEventTargets>,
    pub focus: Rc<DocumentFocus>,
    pub frame: &'a Rc<PageFrameSelection>,
    pub settings: Option<InteractionTextSettings>,
    pub selection: Rc<SelectionControllerState>,
    pub error: RefCell<Option<SelectionPositionsError>>,
}
impl<'a> FrameSelectionPositions<'a> {
    pub fn new(
        dispatch: &'a dyn EditingEventDispatch,
        focus: Rc<DocumentFocus>,
        selection: Rc<SelectionControllerState>,
        settings: Option<InteractionTextSettings>,
    ) -> Self {
        Self {
            dispatch,
            targets: dispatch.KeyboardTargets(),
            focus,
            frame: dispatch.FrameSelection(),
            settings,
            selection,
            error: RefCell::new(None),
        }
    }
    pub fn TakeError(&self) -> Option<SelectionPositionsError> {
        self.error.borrow_mut().take()
    }
    pub fn Locale(&self) -> Option<&TextBreakLocale> {
        if self.settings.is_none() {
            *self.error.borrow_mut() = Some(SelectionPositionsError::MissingTextSettings);
        }
        self.settings.as_ref().map(|settings| &settings.ui_locale)
    }
    // A successful read can itself return a null caret or an empty range.
    // Only a missing view or a replaced document fails the outer read.
    pub(super) fn Read<T>(&self, read: impl FnOnce(&EditingPositionContext<'_>) -> T) -> Option<T> {
        let value = self.frame.WithFlatPositions(self.Locale()?, read);
        self.CheckRead(value)
    }
    fn CheckRead<T>(&self, value: Option<T>) -> Option<T> {
        if value.is_none() {
            *self.error.borrow_mut() = Some(SelectionPositionsError::UnavailableGeometry);
        }
        value
    }
    pub fn Position(&self, value: EditingPositionWithAffinity) -> Option<FrameSelectionPosition> {
        Some(FrameSelectionPosition {
            value,
            frame: self.frame.clone(),
            locale: self.Locale()?.clone(),
        })
    }
    pub fn Selection(&self, value: Option<DOMSelection>) -> FrameFlatSelection {
        FrameFlatSelection {
            value,
            frame: self.frame.clone(),
            locale: self
                .settings
                .as_ref()
                .map(|s| s.ui_locale.clone())
                .unwrap_or_default(),
        }
    }
    pub fn NodeId(&self, node: &EventTargetRef) -> Option<u64> {
        TargetNodeId(self.frame, &self.targets, node)
    }
    pub fn NodeFact(
        &self,
        node: &EventTargetRef,
        read: impl FnOnce(&dom::Document, usize) -> bool,
    ) -> bool {
        let Some(id) = self.NodeId(node) else {
            return false;
        };
        let owner = self.frame.DocumentOwner().borrow();
        let d = owner.GetDocument();
        d.FindNodeById(id).is_some_and(|i| read(d, i))
    }
}
impl PreparedSelectionGeometry for FrameSelectionPositions<'_> {
    fn Prepare(&self, preparation: SelectionGeometryPreparation) {
        match preparation {
            SelectionGeometryPreparation::StyleAndLayoutTree => {
                self.focus.lifecycle.UpdateStyleAndLayoutTree()
            }
            SelectionGeometryPreparation::StyleAndLayoutForSelection
            | SelectionGeometryPreparation::StyleAndLayoutForInput => self.frame.PrepareEditing(),
        }
    }
}
// Source: selection_controller.cc (frame_->Selection() and Settings reads of
// the gesture transactions).
impl FrameSelectionPositions<'_> {
    pub fn IsAvailable(&self) -> bool {
        self.frame.IsAvailable()
    }
    pub fn Current(&self) -> FrameFlatSelection {
        self.Selection(self.frame.Current())
    }
    pub fn IsDirectional(&self) -> bool {
        self.frame.GestureSelectionFlags().1
    }
    pub fn IsHandleVisible(&self) -> bool {
        self.frame.GestureSelectionFlags().0
    }
    pub fn ShouldConsiderSelectionAsDirectional(&self) -> bool {
        self.settings
            .as_ref()
            .is_some_and(|s| s.editing_behavior.ShouldConsiderSelectionAsDirectional())
    }
    pub fn SetSelection(&self, s: &FrameFlatSelection, options: SetSelectionOptions) {
        self.frame.SetSelection(s.value, options);
        // TextControlElement::SelectionChanged's `select`, inside this
        // SetSelection (frame_selection.cc:420, text_control_element.cc:898).
        self.frame.DispatchPendingSelectEvent(self.dispatch);
    }
    pub fn BindOriginalAnchorToCurrentContext(&self) {
        assert!(self
            .selection
            .gesture_state
            .original_anchor
            .borrow()
            .as_ref()
            .is_none_or(|p| Rc::ptr_eq(p.frame.DocumentOwner(), self.frame.DocumentOwner())));
    }
}
// Source: selection_controller.cc gesture leaves (hit, node and position
// reads of SelectClosestWordFromHitTestResult / SetCaretAtHitTestResult).
impl FrameSelectionPositions<'_> {
    pub fn InnerPossiblyPseudoNode(&self, h: &PointerHitResult) -> Option<EventTargetRef> {
        self.targets.LiveTarget(*h.InnerPossiblyPseudoNode()?)
    }
    pub fn IsLiveLink(&self, h: &PointerHitResult) -> bool {
        h.IsLiveLink()
    }
    pub fn HasLayoutObject(&self, n: &EventTargetRef) -> bool {
        self.NodeId(n)
            .is_some_and(|id| self.focus.layout.HasLayoutObject(id))
    }
    pub fn IsSelectable(&self, n: &EventTargetRef) -> bool {
        self.NodeId(n)
            .and_then(|id| self.Read(|ctx| ctx.IsSelectable(&id)))
            .unwrap_or(false)
    }
    pub fn IsEditable(&self, n: &EventTargetRef) -> bool {
        self.NodeFact(n, |d, i| {
            dom_values::editable::IsEditable(
                &dom::persistent_document::DOMEditableFacts(d),
                d.Node(i).Id(),
                Default::default(),
            )
        })
    }
    pub fn NodeIsText(&self, n: &EventTargetRef) -> bool {
        self.NodeFact(n, |d, i| d.Node(i).Type() == dom::DOMNodeType::kText)
    }
    pub fn CanStartSelection(&self, n: &EventTargetRef) -> bool {
        let (Some(id), Some(locale)) = (self.NodeId(n), self.Locale()) else {
            return false;
        };
        self.CheckRead(CanStartSelection(self.frame, &self.focus, locale, id))
            .unwrap_or(false)
    }
    pub fn IsConnected(&self, n: &EventTargetRef) -> bool {
        self.NodeFact(n, |d, i| d.IsConnectedToDocument(i))
    }
    pub fn HasImage(&self, h: &PointerHitResult) -> bool {
        h.GetImage().is_some()
    }
    pub fn PositionOfHit(
        &self,
        h: &PointerHitResult,
        zero_image_offset: bool,
    ) -> Option<FrameSelectionPosition> {
        // The source hit retains a weak resident query service. Invoke it with
        // no DOM/Layout loan, because the query may prepare the native frame.
        let position = if zero_image_offset {
            // Re-evaluate the image map at the origin. GetPosition only
            // reads the target and local point, not the original hit list.
            let mut origin = PointerHitResult::default();
            origin.SetNodeAndPosition(h.InnerPossiblyPseudoHit(), Default::default());
            origin.GetPosition()
        } else {
            h.GetPosition()
        }?;
        let native = position.ResolveIn(self.frame.DocumentOwner().borrow().GetDocument())?;
        self.VisiblePosition(native)
    }
    pub fn Empty(&self) -> FrameFlatSelection {
        self.Selection(None)
    }
    pub fn Collapse(&self, p: &FrameSelectionPosition) -> FrameFlatSelection {
        self.Build(p, p)
    }
    pub fn Build(
        &self,
        a: &FrameSelectionPosition,
        f: &FrameSelectionPosition,
    ) -> FrameFlatSelection {
        self.Selection(Some(DOMSelection {
            anchor: a.value.position,
            focus: f.value.position,
            affinity: a.value.affinity,
        }))
    }
    pub fn WithBaseAndExtent(
        &self,
        selection: &FrameFlatSelection,
        a: &FrameSelectionPosition,
        f: &FrameSelectionPosition,
    ) -> FrameFlatSelection {
        let mut result = self.Build(a, f);
        if let (Some(old), Some(new)) = (selection.value, result.value.as_mut()) {
            new.affinity = old.affinity;
        }
        result
    }
    pub fn PositionIsConnected(&self, p: &FrameSelectionPosition) -> bool {
        p.value.position.node_id.is_some_and(|id| {
            let owner = self.frame.DocumentOwner().borrow();
            let d = owner.GetDocument();
            d.FindNodeById(id)
                .is_some_and(|i| d.IsConnectedToDocument(i))
        })
    }
    pub fn VisiblePositionOfPlain(
        &self,
        p: &FrameSelectionPosition,
    ) -> Option<FrameSelectionPosition> {
        self.VisiblePosition(p.value)
    }
    pub fn DispatchSelectStart(&self, n: &EventTargetRef) -> NativeDispatchEventResult {
        let event =
            interaction_event_dispatch::core::dom::events::event::Event::CreateCancelableBubble(
                "selectstart",
                self.dispatch.EventClock(),
            );
        self.dispatch.DispatchEvent(n, EventRef::new(event))
    }
}

fn TargetNodeId(
    frame: &PageFrameSelection,
    targets: &DomEventTargets,
    node: &EventTargetRef,
) -> Option<u64> {
    use interaction_event_dispatch::core::dom::events::node_event_targets::HostTargetId;
    let owner = frame.DocumentOwner().borrow();
    if targets.DocumentArenaId(node) != Some(owner.GetDocument().ArenaId()) {
        return None;
    }
    HostTargetId(node)
}

// Node::CanStartSelection can unlock the element. Do not hold a document
// borrow while preparing layout, and re-query the live frame afterwards.
fn CanStartSelection(
    frame: &PageFrameSelection,
    focus: &DocumentFocus,
    locale: &TextBreakLocale,
    id: u64,
) -> Option<bool> {
    use interaction_hit_testing::core::dom::node_hit_test;
    let answer = frame.WithFlatPositions(locale, |ctx| {
        node_hit_test::CanStartSelection(&ctx.SelectionStartFacts(id))
    })?;
    match answer {
        Ok(allowed) => Some(allowed),
        Err(_) => {
            focus.lifecycle.UpdateStyleAndLayoutTreeForElement(id);
            frame.WithFlatPositions(locale, |ctx| {
                node_hit_test::CanStartSelectionAfterLayoutTreeUpdate(&ctx.SelectionStartFacts(id))
            })
        }
    }
}

/// Label and event dispatch only need a node query, without gesture state.
pub fn CanStartSelectionForTarget(
    dispatch: &dyn EditingEventDispatch,
    focus: &DocumentFocus,
    settings: Option<&InteractionTextSettings>,
    node: &EventTargetRef,
) -> bool {
    let Some(settings) = settings else {
        return false;
    };
    let frame = dispatch.FrameSelection();
    TargetNodeId(frame, &dispatch.KeyboardTargets(), node)
        .and_then(|id| CanStartSelection(frame, focus, &settings.ui_locale, id))
        .unwrap_or(false)
}
