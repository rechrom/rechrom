//! The frame's SelectionController position specialization: the selection
//! positions and flat selections over the canonical FrameSelection and live
//! native position queries, and the controller's base geometry (the gesture
//! leaves of selection_controller.cc that the full controller,
//! FrameMouseSelection, builds on). EventHandler's SelectionController member runs every
//! SelectionController entry point, the gesture ones included, over it.
//!
//! The positions read the frame's Document, FrameSelection, focus owner and
//! event dispatch (`EditingEventDispatch`, `DocumentFocus`) and the frame's
//! LocalFrameView and resident hit test ([`SelectionFrameView`]).
use text_break::word_break_iterator::TextBreakLocale;
use crate::core::editing::editing_behavior::InteractionTextSettings;
use crate::core::editing::editing_event_dispatch::EditingEventDispatch;
use crate::core::editing::editing_owners::InteractionDocument;
use crate::core::editing::editing_position_context::{
    CompositionTextQuery, CompositionTextResult, SelectionGeometryQuery as Query,
    SelectionGeometryResult as Value,
};
use crate::core::editing::local_frame_selection::PageFrameSelection;
use crate::core::editing::{
    gesture_selection::GestureSelectionState,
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
use interaction_hit_testing::core::layout::{
    hit_test_location::HitTestLocation, hit_test_result::HitTestResult,
};
use layout::values::{DOMSelection, EditingPosition, EditingPositionAnchorType, EditingPositionWithAffinity, EditingTextAffinity};
use std::cell::RefCell;
use std::rc::Rc;
use std::cmp::Ordering;

/// The HitTestResult the frame's SelectionController reads.
pub type PointerHitResult = HitTestResult<'static, ()>;

/// The frame's LocalFrameView, Settings and resident hit test as
/// SelectionController reads them (selection_controller.cc: frame_->View(),
/// frame_->GetSettings(), frame_->GetEventHandler().HitTestResultAtLocation).
pub trait SelectionFrameView {
    /// Settings::GetEditingBehaviorType and the UI locale.
    fn TextSettings(&self) -> Option<InteractionTextSettings>;
    /// frame_->View() is not null.
    fn HasView(&self) -> bool;
    /// LocalFrameView::ConvertFromRootFrame; None when the view's coordinate
    /// owner is unavailable.
    fn ConvertFromRootFrame(&self, point: (f64, f64)) -> Option<(f64, f64)>;
    /// A hit test of the frame's resident layout at `location` (contents
    /// coordinates) with the request type bits.
    fn HitTest(&self, location: HitTestLocation, request: u32) -> Result<PointerHitResult, String>;
    /// LayoutView::HitTest of this frame only (no child-frame content), as
    /// visible_units.cc:490-505 PositionForContentsPoint runs it.
    fn HitTestInLocalFrame(
        &self,
        location: HitTestLocation,
        request: u32,
    ) -> Result<PointerHitResult, String> {
        self.HitTest(location, request)
    }
}

#[derive(Clone)]
pub struct FrameSelectionPosition {
    pub value: EditingPositionWithAffinity,
    pub document: InteractionDocument,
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
        Rc::ptr_eq(&self.document, &other.document) && self.value.position == other.value.position
    }
}
impl PartialOrd for FrameSelectionPosition {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        if !Rc::ptr_eq(&self.document, &other.document) {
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
    pub document: InteractionDocument,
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
            document: self.document.clone(),
            frame: self.frame.clone(),
            locale: self.locale.clone(),
        }
    }
}
impl PartialEq for FrameFlatSelection {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.document, &other.document) && self.value == other.value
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
    HitTest(String),
}

/// FrameSelection::Contains uses the existing SelectionEditor endpoints and
/// a second native read-only active hit test, exactly at the source query.
pub fn ContainsPoint(
    frame: Rc<PageFrameSelection>,
    document: InteractionDocument,
    view: &dyn SelectionFrameView,
    settings: InteractionTextSettings,
    point: foundation::PhysicalOffset,
    has_layout_view: bool,
) -> Result<bool, SelectionPositionsError> {
    use crate::core::editing::local_frame_selection::FrameSelectionValue;
    use crate::core::editing::frame_selection::SelectionContainmentSource;
    struct Source<'v> {
        frame: Rc<PageFrameSelection>,
        document: InteractionDocument,
        view: &'v dyn SelectionFrameView,
        settings: InteractionTextSettings,
        has_layout_view: bool,
        error: RefCell<Option<SelectionPositionsError>>,
    }
    impl Source<'_> {
        fn Position(&self, value: EditingPositionWithAffinity) -> FrameSelectionPosition {
            FrameSelectionPosition {
                value,
                document: self.document.clone(),
                frame: self.frame.clone(),
                locale: self.settings.ui_locale.clone(),
            }
        }
    }
    impl SelectionContainmentSource<FrameSelectionValue> for Source<'_> {
        type Position = FrameSelectionPosition;
        fn HasLayoutView(&self) -> bool {
            self.has_layout_view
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
                &self.frame,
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
            use interaction_hit_testing::core::layout::{
                hit_test_request::RequestType,
                hit_test_result::{HitTestPositionAnchor as A, HitTestTextAffinity as F},
            };
            let hit = match self.view.HitTest(
                HitTestLocation::FromPhysicalOffset(*point),
                RequestType::kReadOnly as u32 | RequestType::kActive as u32,
            ) {
                Ok(hit) => hit,
                Err(error) => {
                    *self.error.borrow_mut() = Some(SelectionPositionsError::HitTest(error));
                    return None;
                }
            };
            let position = hit.GetPositionForInnerNodeOrImageMapImage()?.Value();
            if position.document != self.document.borrow().GetDocument().RootHandle().Identity() {
                return None;
            }
            Some(self.Position(EditingPositionWithAffinity {
                position: EditingPosition::WithAnchor(
                    position.node_id?,
                    position.offset,
                    match position.anchor {
                        A::OffsetInAnchor => EditingPositionAnchorType::OffsetInAnchor,
                        A::BeforeAnchor => EditingPositionAnchorType::BeforeAnchor,
                        A::AfterAnchor => EditingPositionAnchorType::AfterAnchor,
                        A::AfterChildren => EditingPositionAnchorType::AfterChildren,
                    },
                ),
                affinity: match position.affinity {
                    F::Downstream => EditingTextAffinity::Downstream,
                    F::Upstream => EditingTextAffinity::Upstream,
                },
            }))
        }
    }
    let source = Source {
        frame: frame.clone(),
        document,
        view,
        settings,
        has_layout_view,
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
    pub document: InteractionDocument,
    pub targets: Rc<DomEventTargets>,
    pub focus: Rc<DocumentFocus>,
    pub frame: Rc<PageFrameSelection>,
    pub settings: Option<InteractionTextSettings>,
    pub selection: Rc<SelectionControllerState>,
    pub state: Rc<GestureSelectionState>,
    pub error: RefCell<Option<SelectionPositionsError>>,
}
impl<'a> FrameSelectionPositions<'a> {
    pub fn new(
        dispatch: &'a dyn EditingEventDispatch,
        focus: Rc<DocumentFocus>,
        selection: Rc<SelectionControllerState>,
        settings: Option<InteractionTextSettings>,
    ) -> Self {
        let state = selection.gesture_state.clone();
        Self {
            dispatch,
            document: dispatch.Document().clone(),
            targets: dispatch.KeyboardTargets(),
            focus,
            frame: dispatch.FrameSelection().clone(),
            settings,
            selection,
            state,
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
        let value = GeometryQuery(&self.frame, self.Locale()?, query);
        if value.is_none() {
            *self.error.borrow_mut() = Some(SelectionPositionsError::UnavailableGeometry);
        }
        value
    }
    pub fn Position(&self, value: EditingPositionWithAffinity) -> Option<FrameSelectionPosition> {
        Some(FrameSelectionPosition {
            value,
            document: self.document.clone(),
            frame: self.frame.clone(),
            locale: self.Locale()?.clone(),
        })
    }
    pub fn Selection(&self, value: Option<DOMSelection>) -> FrameFlatSelection {
        FrameFlatSelection {
            value,
            document: self.document.clone(),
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
        let owner = self.document.borrow();
        (self.targets.DocumentArenaId(node)
            == Some(owner.GetDocument().ArenaId()))
        .then(|| interaction_event_dispatch::core::dom::events::node_event_targets::HostTargetId(node))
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
        let owner = self.document.borrow();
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
            .state
            .original_anchor
            .borrow()
            .as_ref()
            .is_none_or(|p| Rc::ptr_eq(&p.document, &self.document)));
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
        let adjusted = if zero_image_offset {
            let mut hit = h.clone();
            hit.SetNodeAndPosition(hit.InnerPossiblyPseudoHit(), Default::default());
            Some(hit)
        } else {
            None
        };
        let hit = adjusted.as_ref().unwrap_or(h);
        let p = hit.GetPosition()?.Value();
        if p.document
            != self
                .document
                .borrow()
                .GetDocument()
                .RootHandle()
                .Identity()
        {
            return None;
        }
        use interaction_hit_testing::core::layout::hit_test_result::{
            HitTestPositionAnchor as A, HitTestTextAffinity as F,
        };
        let native = EditingPositionWithAffinity {
            position: EditingPosition::WithAnchor(
                p.node_id?,
                p.offset,
                match p.anchor {
                    A::OffsetInAnchor => EditingPositionAnchorType::OffsetInAnchor,
                    A::BeforeAnchor => EditingPositionAnchorType::BeforeAnchor,
                    A::AfterAnchor => EditingPositionAnchorType::AfterAnchor,
                    A::AfterChildren => EditingPositionAnchorType::AfterChildren,
                },
            ),
            affinity: match p.affinity {
                F::Downstream => EditingTextAffinity::Downstream,
                F::Upstream => EditingTextAffinity::Upstream,
            },
        };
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
            let owner = self.document.borrow();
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
