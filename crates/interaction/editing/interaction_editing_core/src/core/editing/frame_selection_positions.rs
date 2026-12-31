//! The frame's SelectionController position specialization: the selection
//! positions and flat selections over the canonical FrameSelection and live
//! native position queries, and the controller's base geometry (the gesture
//! leaves of selection_controller.cc that the full controller,
//! FrameMouseSelection, builds on). EventHandler's SelectionController member runs every
//! SelectionController entry point, the gesture ones included, over it.
//!
//! The positions read the frame's Document, FrameSelection, focus owner and
//! event dispatch (`EditingEventDispatch`, `DocumentFocus`) and the frame's
//! LocalFrameView and resident hit test through the selection host.
use text_break::word_break_iterator::TextBreakLocale;
use crate::core::editing::editing_behavior::InteractionTextSettings;
use crate::core::editing::editing_event_dispatch::EditingEventDispatch;
use crate::core::editing::editing_position_context::{
    CompositionTextQuery, CompositionTextResult, SelectionGeometryQuery as Query,
    SelectionGeometryResult as Value,
};
use crate::core::editing::local_frame_selection::PageFrameSelection;
use crate::core::editing::{
    selection_controller::{
        PreparedSelectionGeometry, SelectionControllerState, SelectionGeometryPreparation,
    },
    set_selection_options::SetSelectionOptions,
    text_granularity::TextGranularity,
};
use interaction_event_dispatch::core::dom::events::{
    event::{EventRef, EventTargetRef},
    event_dispatch_result::DispatchEventResult as NativeDispatchEventResult,
    node_event_targets::DomEventTargets,
};
use interaction_focus::core::dom::document_focus::DocumentFocus;
use interaction_hit_testing::core::layout::hit_test_location::HitTestLocation;
use interaction_hit_testing::prepared::PointerGeometryError;
pub use interaction_hit_testing::prepared::PointerHitResult;
use layout::values::{DOMSelection, EditingPosition, EditingPositionWithAffinity, EditingTextAffinity};
use std::cell::RefCell;
use std::rc::Rc;
use std::cmp::Ordering;

/// Each selection is bound to one Document for life. Retain that selection
/// for a saved anchor and compare Documents, even after a frame navigates.
#[derive(Clone)]
pub struct FrameSelectionPosition {
    pub value: EditingPositionWithAffinity,
    pub frame: Rc<PageFrameSelection>,
    pub locale: TextBreakLocale,
}
fn GeometryQuery(frame: &PageFrameSelection, locale: &TextBreakLocale, query: Query) -> Option<Value> {
    match frame.CompositionText(CompositionTextQuery::SelectionGeometry {
        query,
        ui_locale: locale.clone(),
    })? {
        CompositionTextResult::SelectionGeometry(value) => Some(value),
        _ => None,
    }
}
impl PartialEq for FrameSelectionPosition {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(self.frame.DocumentOwner(), other.frame.DocumentOwner())
            && self.value.position == other.value.position
    }
}
impl PartialOrd for FrameSelectionPosition {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        if !Rc::ptr_eq(self.frame.DocumentOwner(), other.frame.DocumentOwner()) {
            return None;
        }
        match GeometryQuery(
            &self.frame,
            &self.locale,
            Query::Compare(self.value.position, other.value.position),
        )? {
            Value::Compare(order) => order,
            _ => None,
        }
    }
}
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
        self.Anchor()
            .zip(self.Focus())
            .is_none_or(|(a, f)| a.partial_cmp(&f) != Some(Ordering::Greater))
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
#[derive(Clone, Debug)]
pub enum SelectionPositionsError {
    MissingTextSettings,
    UnavailableGeometry,
    HitTest(PointerGeometryError),
}

/// FrameSelection::Contains (frame_selection.cc:931-970). Resolve endpoints
/// and the point in the same frame. Only materialized positions retain owners.
pub fn ContainsPoint(
    frame: &Rc<PageFrameSelection>,
    settings: &InteractionTextSettings,
    point: foundation::PhysicalOffset,
) -> Result<bool, SelectionPositionsError> {
    use crate::core::editing::local_frame_selection::FrameSelectionValue;
    use crate::core::editing::frame_selection::SelectionContainmentSource;
    struct Source<'v> {
        frame: &'v Rc<PageFrameSelection>,
        settings: &'v InteractionTextSettings,
        error: RefCell<Option<SelectionPositionsError>>,
    }
    impl Source<'_> {
        fn Position(&self, value: EditingPositionWithAffinity) -> FrameSelectionPosition {
            FrameSelectionPosition {
                value,
                frame: self.frame.clone(),
                locale: self.settings.ui_locale.clone(),
            }
        }
    }
    impl SelectionContainmentSource<FrameSelectionValue> for Source<'_> {
        type Position = FrameSelectionPosition;
        fn HasLayoutView(&self) -> bool {
            self.frame.SelectionView().HasLayoutView()
        }
        fn ComputeVisibleSelectionInDOMTreeIsNonNull(
            &self,
            selection: &FrameSelectionValue,
        ) -> bool {
            self.frame.CreateVisibleSelection(selection.0).is_some()
        }
        fn VisibleFlatSelectionEndpoints(
            &self,
            selection: &FrameSelectionValue,
        ) -> Option<(FrameSelectionPosition, FrameSelectionPosition)> {
            let Value::Selection(selection) = GeometryQuery(
                self.frame,
                &self.settings.ui_locale,
                Query::VisibleSelection {
                    selection: selection.0?,
                    word: false,
                },
            )?
            else {
                return None;
            };
            let selection = selection?;
            let a = self.Position(EditingPositionWithAffinity {
                position: selection.anchor,
                affinity: selection.affinity,
            });
            let f = self.Position(EditingPositionWithAffinity {
                position: selection.focus,
                affinity: selection.affinity,
            });
            Some(if a.partial_cmp(&f) == Some(Ordering::Greater) {
                (f, a)
            } else {
                (a, f)
            })
        }
        fn HitTestPositionReadOnlyActive(
            &self,
            point: &foundation::PhysicalOffset,
        ) -> Option<FrameSelectionPosition> {
            use interaction_hit_testing::core::layout::hit_test_request::RequestType;
            let hit = match self.frame.SelectionView().HitTestInLocalFrame(
                HitTestLocation::FromPhysicalOffset(*point),
                RequestType::kReadOnly as u32 | RequestType::kActive as u32,
            ) {
                Ok(hit) => hit,
                Err(error) => {
                    *self.error.borrow_mut() = Some(SelectionPositionsError::HitTest(error));
                    return None;
                }
            };
            let position = hit.GetPosition()?;
            let native = position.ResolveIn(self.frame.DocumentOwner().borrow().GetDocument())?;
            Some(self.Position(native))
        }
    }
    let source = Source {
        frame,
        settings,
        error: RefCell::new(None),
    };
    let contains = frame.ContainsWithSource(&source, &point);
    let error = source.error.borrow_mut().take();
    error.map_or(Ok(contains), Err)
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
    pub fn Query(&self, query: Query) -> Option<Value> {
        // The outer Option describes the availability of the host's resident
        // query. Source null positions, selections, user-select-all bounds and
        // unordered positions are successful Value variants containing None.
        let value = GeometryQuery(self.frame, self.Locale()?, query);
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
    pub fn PositionQuery(&self, query: Query) -> Option<FrameSelectionPosition> {
        match self.Query(query)? {
            Value::Position(value) => self.Position(value?),
            _ => None,
        }
    }
    pub fn NodeId(&self, node: &EventTargetRef) -> Option<u64> {
        let owner = self.frame.DocumentOwner().borrow();
        (self.targets.DocumentArenaId(node) == Some(owner.GetDocument().ArenaId()))
            .then(|| {
                interaction_event_dispatch::core::dom::events::node_event_targets::HostTargetId(
                    node,
                )
            })
            .flatten()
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
            SelectionGeometryPreparation::StyleAndLayoutTree => self
                .focus
                .lifecycle
                .UpdateStyleAndLayoutTree(),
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
        self.targets
            .LiveTarget(*h.InnerPossiblyPseudoNode()?)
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
            .and_then(|n| self.Query(Query::NodeSelectable(n)))
            .is_some_and(|v| matches!(v, Value::Boolean(true)))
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
        let Some(id) = self.NodeId(n) else {
            return false;
        };
        if self
            .Query(Query::NodeSelectionLocked(id))
            .is_some_and(|v| matches!(v, Value::Boolean(true)))
        {
            self.focus.lifecycle.UpdateStyleAndLayoutTreeForElement(id);
        }
        self.Query(Query::NodeCanStartSelection(id))
            .is_some_and(|v| matches!(v, Value::Boolean(true)))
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
        self.PositionQuery(Query::Visible(native))
    }
    pub fn FirstPositionInOrBefore(&self, n: &EventTargetRef) -> Option<FrameSelectionPosition> {
        self.PositionQuery(Query::FirstPosition(self.NodeId(n)?))
    }
    pub fn Empty(&self) -> FrameFlatSelection {
        self.Selection(None)
    }
    pub fn Collapse(&self, p: &FrameSelectionPosition) -> FrameFlatSelection {
        self.Build(p, p)
    }
    pub fn Build(&self, a: &FrameSelectionPosition, f: &FrameSelectionPosition) -> FrameFlatSelection {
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
    pub fn ExpandWithGranularity(
        &self,
        s: &FrameFlatSelection,
        g: TextGranularity,
    ) -> FrameFlatSelection {
        assert!(
            matches!(g, TextGranularity::kWord),
            "gesture source expands word granularity"
        );
        s.value
            .and_then(|selection| {
                match self.Query(Query::VisibleSelection {
                    selection,
                    word: true,
                })? {
                    Value::Selection(s) => s,
                    _ => None,
                }
            })
            .map_or_else(|| self.Empty(), |s| self.Selection(Some(s)))
    }
    pub fn RootUserSelectAllBounds(
        &self,
        n: &EventTargetRef,
    ) -> Option<(FrameSelectionPosition, FrameSelectionPosition)> {
        match self.Query(Query::UserSelectAll(self.NodeId(n)?))? {
            Value::Bounds(Some((a, b))) => Some((self.Position(a)?, self.Position(b)?)),
            _ => None,
        }
    }
    pub fn PlainText(&self, s: &FrameFlatSelection) -> Vec<u16> {
        s.value
            .and_then(|s| self.Query(Query::PlainText(s)))
            .and_then(|v| {
                if let Value::Text(v) = v {
                    Some(v)
                } else {
                    None
                }
            })
            .unwrap_or_default()
    }
    pub fn ContainsOnlyWhitespaceAfterSimplifying(&self, text: &[u16]) -> bool {
        text.iter()
            .all(|ch| foundation::unicode::IsSpaceOrNewline(*ch))
    }
    pub fn IsLastPositionInEditableRoot(&self, p: &FrameSelectionPosition, s: &FrameFlatSelection) -> bool {
        s.value
            .and_then(|selection| {
                self.Query(Query::LastPositionInEditableRoot {
                    position: p.value.position,
                    selection,
                })
            })
            .is_some_and(|v| matches!(v, Value::Boolean(true)))
    }
    pub fn SkipWhitespace(&self, p: &FrameSelectionPosition) -> FrameSelectionPosition {
        self.PositionQuery(Query::SkipWhitespace(p.value))
            .unwrap_or_else(|| p.clone())
    }
    pub fn ResetInvalidSelectionAfterEvent(&self, s: &FrameFlatSelection) -> FrameFlatSelection {
        if [s.Anchor(), s.Focus()].iter().flatten().all(|p| {
            self.Query(Query::IsValid(p.value))
                .is_some_and(|v| matches!(v, Value::Boolean(true)))
        }) {
            s.clone()
        } else {
            self.Empty()
        }
    }
    pub fn VisibleSelection(&self, s: &FrameFlatSelection) -> FrameFlatSelection {
        s.value
            .and_then(|selection| {
                match self.Query(Query::VisibleSelection {
                    selection,
                    word: false,
                })? {
                    Value::Selection(s) => s,
                    _ => None,
                }
            })
            .map_or_else(|| self.Empty(), |s| self.Selection(Some(s)))
    }
    pub fn PositionIsConnected(&self, p: &FrameSelectionPosition) -> bool {
        p.value.position.node_id.is_some_and(|id| {
            let owner = self.frame.DocumentOwner().borrow();
            let d = owner.GetDocument();
            d.FindNodeById(id)
                .is_some_and(|i| d.IsConnectedToDocument(i))
        })
    }
    pub fn VisiblePositionOfPlain(&self, p: &FrameSelectionPosition) -> Option<FrameSelectionPosition> {
        self.PositionQuery(Query::Visible(p.value))
    }
    pub fn DispatchSelectStart(&self, n: &EventTargetRef) -> NativeDispatchEventResult {
        let event = interaction_event_dispatch::core::dom::events::event::Event::CreateCancelableBubble(
            "selectstart",
            self.dispatch.EventClock(),
        );
        self.dispatch.DispatchEvent(n, EventRef::new(event))
    }
}
