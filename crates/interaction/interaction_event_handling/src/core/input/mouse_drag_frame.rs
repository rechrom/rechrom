//! MouseEventManager's drag transaction and the Page's DragController drop
//! target over one LocalFrame (mouse_event_manager.cc:936-1198,
//! event_handler.cc:1358-1523, drag_controller.cc DragEnteredOrUpdated,
//! DragExited, PerformDrop): the frame's EventHandler hit test, its
//! LocalFrame, LocalFrameView and Page reached through the input's turn and
//! the frame's dispatcher ([`LocalFrameEventDispatch`]). DragState and the
//! DataTransfer stay with the Page's DragController; the drop target state
//! is EventHandler's own (`EventHandler::DragState`).
//!
//! Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
#![allow(non_snake_case)]

use std::rc::Rc;

use super::event_handler::{EventHandlerTurn, HitTestResult, LocalFrameEventDispatch};
use super::event_handler_drag::EventHandlerDragState;
use super::mouse_drag_layout;
use super::mouse_event_manager::{
    MouseDragEvent, MouseDragFramePort, MouseDragNodePort, MouseDragPort, MouseDragSelectionPort,
    MouseDragTransactionPorts, MouseEventDispatchPort, MouseEventManager, MouseEventManagerState,
};
use crate::core::frame::local_frame_view::LocalFramePage;
use foundation::gfx;
use interaction_default::core::page::drag_controller::{
    DragController, DragLayoutCursor, DragSourceContext, DragTargetContext, DraggableNodeContext,
};
use interaction_default::core::page::drag_data::DragData;
use interaction_default::core::page::drag_state::DragSourceAction;
use interaction_editing::core::editing::selection_controller::SelectionControllerState;
use interaction_event_dispatch::core::{
    clipboard::data_transfer::{DataTransfer, DragOperation},
    dom::events::event::{EventRef, EventTargetRef},
    dom::events::event_dispatch_result::DispatchEventResult,
    dom::events::node_event_targets::DomEventTargets,
    events::{
        drag_event::DragEvent,
        mouse_event::{MouseCoordinateContext, MouseEventInit, SyntheticEventType},
        ui_event::{AbstractViewRef, InputDeviceCapabilitiesRef},
    },
    input::event_handling_util::WebInputEventResult,
};
use interaction_hit_testing::core::layout::{
    hit_test_location::HitTestLocation, hit_test_request::RequestType,
};
use interaction_input::{
    base::time::time::TimeTicks,
    public::common::input::{
        web_mouse_event::WebMouseEvent,
        web_pointer_event::WebPointerEvent,
        web_pointer_properties::{PointF, PointerType},
    },
};
use interaction_scrolling::core::input::scroll_manager::ScrollManager;

/// A drag's mouse event (MouseEventManager::HandleDrag's event).
pub struct DragHit<'a> {
    pub event: &'a WebMouseEvent,
}
impl MouseDragEvent for DragHit<'_> {
    fn DragEvent(&self) -> &WebMouseEvent {
        self.event
    }
}

/// MouseEventManager's frame_ for its drag transaction: the frame's
/// EventHandler (hit test, PointerEventManager), dispatcher, LocalFrameView
/// and Page (DragController, ChromeClient), and the frame EventHandler's
/// SelectionController state (mouse_event_manager.cc:1256-1263).
pub struct FrameMouseDrag<'d, 'scope> {
    turn: &'d dyn EventHandlerTurn<'scope>,
    frame: &'d Rc<()>,
    dispatcher: &'d dyn LocalFrameEventDispatch<'scope>,
    page: Rc<dyn LocalFramePage + 'd>,
    selection: &'d SelectionControllerState,
}
impl<'d, 'scope> FrameMouseDrag<'d, 'scope> {
    pub fn new(
        turn: &'d dyn EventHandlerTurn<'scope>,
        frame: &'d Rc<()>,
        dispatcher: &'d dyn LocalFrameEventDispatch<'scope>,
        selection: &'d SelectionControllerState,
    ) -> Self {
        Self {
            turn,
            frame,
            dispatcher,
            page: dispatcher.GetPage(),
            selection,
        }
    }
    pub fn Ports(&self) -> MouseDragTransactionPorts<'_, Self> {
        MouseDragTransactionPorts {
            nodes: self,
            dispatch: self,
            view: self,
            selection: self,
            frame_selection: self.dispatcher.Selection(),
            drag: self,
            suppress_pointer_stream_after_drag:
                foundation::RuntimeEnabledFeatures::SuppressPointerStreamAfterDragEnabled(),
        }
    }
    /// frame_->GetPage()->GetDragController().
    fn Drag(&self) -> Rc<DragController> {
        self.page.GetDragController()
    }
    /// The Page's DragController holds this frame's drag source state and
    /// observes the frame's Document.
    fn ObserveFrameDocument(&self) {
        self.Drag()
            .SetExecutionContext(self.dispatcher.ExecutionContextIdentity());
    }
    /// frame_->GetEventHandler().HitTestResultAtLocation(location,
    /// HitTestRequest::kReadOnly) (event_handler.cc:401-451).
    fn Hit(&self, point: PointF) -> HitTestResult {
        self.turn.Frame(self.frame).Handler().HitTestResultAtLocation(
            self.turn,
            &HitTestLocation::FromPointF(point),
            RequestType::kReadOnly as u32,
            false,
        )
    }
    /// A root-frame point in this frame's coordinates
    /// (LocalFrameView::ConvertFromRootFrame).
    fn FromRootFrame(&self, point: PointF) -> PointF {
        self.dispatcher
            .View()
            .and_then(|view| view.ConvertFromRootFrame(point))
            .unwrap_or(point)
    }
    fn InnerElementAt(&self, point: PointF) -> Option<EventTargetRef> {
        let hit = self.Hit(point);
        self.dispatcher.EventTargetForNode(&hit.InnerElement()?.AsNode())
    }
    fn Document(&self) -> Rc<DomEventTargets> {
        self.dispatcher.GetDocument()
    }
    /// The frame's resident LayoutView for one drag source read.
    fn WithLayout<T>(
        &self,
        read: impl FnOnce(layout::output::LayoutOutput<'_>) -> Option<T>,
    ) -> Option<T> {
        let view = self.dispatcher.View()?;
        mouse_drag_layout::WithFrameLayout(&*view, read).flatten()
    }
    fn HasView(&self) -> bool {
        self.dispatcher.View().is_some()
    }
}
impl MouseDragNodePort for FrameMouseDrag<'_, '_> {
    fn SameDocument(&self, a: &EventTargetRef, b: &EventTargetRef) -> bool {
        let document = self.Document();
        document.DocumentArenaId(a) == document.DocumentArenaId(b)
    }
}
impl MouseDragFramePort for FrameMouseDrag<'_, '_> {
    fn HasView(&self) -> bool {
        FrameMouseDrag::HasView(self)
    }
    fn HasPage(&self) -> bool {
        self.dispatcher.HasFrame()
    }
    fn ConvertIntPointFromRootFrame(&self, p: PointF) -> PointF {
        self.dispatcher
            .View()
            .and_then(|view| view.ConvertFromRootFrame(p))
            .map(|p| PointF::new(p.x().round(), p.y().round()))
            .unwrap_or_default()
    }
}
impl MouseDragSelectionPort for FrameMouseDrag<'_, '_> {
    // frame_->GetEventHandler().GetSelectionController()
    // .MouseDownMayStartSelect().
    fn MouseDownMayStartSelect(&self) -> bool {
        self.selection.MouseDownMayStartSelect()
    }
}
impl MouseEventDispatchPort for FrameMouseDrag<'_, '_> {
    // node->GetDocument().domWindow(): a node of the frame's Document while
    // the frame has a view.
    fn DocumentWindow(&self, n: &EventTargetRef) -> Option<AbstractViewRef> {
        let document = self.Document();
        document.ReadNode(n, |_, _| ())?;
        self.HasView().then(|| document.WindowView())
    }
    fn FrameDocumentWindow(&self) -> Option<AbstractViewRef> {
        self.HasView().then(|| self.Document().WindowView())
    }
    fn CoordinateContext(&self) -> MouseCoordinateContext {
        self.dispatcher.MouseCoordinateContext()
    }
    fn SourceCapabilities(&self, _: &AbstractViewRef, touch: bool) -> InputDeviceCapabilitiesRef {
        self.Document().InputDeviceCapabilities(touch)
    }
    // EventTarget::DispatchEvent of a trusted DragEvent.
    fn DispatchEvent(&self, target: &EventTargetRef, event: &EventRef) -> DispatchEventResult {
        event.borrow_mut().BaseEventMut().SetTrusted(true);
        self.dispatcher.DispatchEvent(target, event.clone())
    }
    fn CreateDragEvent(
        &self,
        kind: &str,
        init: &MouseEventInit,
        transfer: Option<&Rc<DataTransfer>>,
        stamp: TimeTicks,
        synthetic: SyntheticEventType,
    ) -> EventRef {
        EventRef::new(DragEvent::new(
            kind,
            init,
            transfer.cloned(),
            stamp,
            synthetic,
            self.CoordinateContext(),
        ))
    }
}
impl MouseDragPort for FrameMouseDrag<'_, '_> {
    fn DragSource(&self) -> Option<EventTargetRef> {
        self.Drag().GetDragState().drag_src.borrow().clone()
    }
    fn SetDragSource(&self, source: Option<&EventTargetRef>) {
        if source.is_some() {
            self.ObserveFrameDocument();
        }
        self.Drag().GetDragState().drag_src.replace(source.cloned());
    }
    fn DragSourceHasFrame(&self, source: &EventTargetRef) -> bool {
        interaction_event_dispatch::core::dom::events::node_event_targets::HostTargetId(source).is_some() && self.dispatcher.HasFrame()
    }
    fn DragSourceFrameIsDescendantOfFrame(&self, source: &EventTargetRef) -> bool {
        interaction_event_dispatch::core::dom::events::node_event_targets::HostTargetId(source).is_some()
    }
    // mouse_event_manager.cc:1033-1040: the read-only hit test at the mouse
    // down position.
    fn HitTestMouseDownReadOnly(&self, p: PointF) -> Option<EventTargetRef> {
        let hit = self.Hit(p);
        self.dispatcher.EventTargetForNode(hit.InnerNode()?)
    }
    fn DraggableNode(
        &self,
        node: &EventTargetRef,
        p: PointF,
        delayed: bool,
    ) -> Option<EventTargetRef> {
        self.Drag().DraggableNode(self, node, p, delayed)
    }
    fn DataTransfer(&self) -> Option<Rc<DataTransfer>> {
        self.Drag().GetDragState().drag_data_transfer.borrow().clone()
    }
    fn SetDataTransfer(&self, t: &Rc<DataTransfer>) {
        self.ObserveFrameDocument();
        self.Drag()
            .GetDragState()
            .drag_data_transfer
            .replace(Some(t.clone()));
    }
    fn CreateWritableDragAndDropDataTransfer(&self) -> Rc<DataTransfer> {
        DataTransfer::CreateWritableDragAndDrop()
    }
    fn PopulateDragDataTransfer(&self, origin: PointF, current: PointF) -> bool {
        self.Drag().PopulateDragDataTransfer(self, origin, current)
    }
    fn DragTypeIsSelection(&self) -> bool {
        self.Drag().GetDragState().drag_type.get() == DragSourceAction::Selection
    }
    fn StartDrag(&self, event: &WebMouseEvent, p: PointF) -> bool {
        self.Drag().StartDrag(self, event, p)
    }
    fn SetDestinationOperation(&self, op: DragOperation) {
        if let Some(transfer) = self.DataTransfer() {
            transfer.SetDestinationOperation(op);
        }
    }
    // frame_->GetEventHandler().HandlePointerEvent's pointer interruption
    // (mouse_event_manager.cc TryStartDrag:
    // WebPointerEvent::CreatePointerCausesUaActionEvent).
    fn HandlePointerCausesUaAction(&self, ty: PointerType, stamp: TimeTicks) {
        let event = WebPointerEvent::CreatePointerCausesUaActionEvent(ty, stamp);
        self.turn
            .Frame(self.frame)
            .Handler()
            .PointerEventManager()
            .HandlePointerInterruption(self.turn, &event);
    }
}
impl DraggableNodeContext for FrameMouseDrag<'_, '_> {
    fn SelectionContains(&self, p: PointF) -> bool {
        self.dispatcher.FrameSelectionContains(p)
    }
    fn LayoutObject(&self, n: &EventTargetRef) -> Option<Rc<dyn DragLayoutCursor>> {
        let document = self.Document();
        self.WithLayout(|layout| mouse_drag_layout::DragLayoutObject(layout, &document, n))
    }
    fn GetDocument(&self) -> Rc<DomEventTargets> {
        self.Document()
    }
    fn CanStartSelection(&self, n: &EventTargetRef) -> bool {
        self.dispatcher.CanStartSelection(n)
    }
    fn LoadsImagesAutomatically(&self) -> bool {
        true
    }
}
impl DragSourceContext for FrameMouseDrag<'_, '_> {
    fn HasViewAndContentLayout(&self) -> bool {
        self.HasView() && self.dispatcher.HasContentLayoutObject()
    }
    fn GenerateOverlayBeforeDragStart(&self) -> bool {
        false
    }
    fn HitTestResultAtLocation(&self, p: PointF) -> Option<HitTestResult> {
        Some(self.Hit(p))
    }
    fn GetDocument(&self) -> Rc<DomEventTargets> {
        self.Document()
    }
    fn Selection(
        &self,
    ) -> Rc<interaction_editing::core::editing::local_frame_selection::PageFrameSelection> {
        self.dispatcher.Selection()
    }
    fn CachedImage(
        &self,
        node: &EventTargetRef,
    ) -> Option<Rc<dom::persistent_document::DOMImageResourceContent>> {
        let document = self.Document();
        self.WithLayout(|layout| mouse_drag_layout::CachedImage(layout, &document, node))
    }
    fn BoundingBoxIncludingDescendants(&self, n: &EventTargetRef) -> Option<gfx::Rect> {
        let document = self.Document();
        let rect = self.WithLayout(|layout| {
            mouse_drag_layout::AbsoluteBoundingBoxIncludingDescendants(layout, &document, n)
        })?;
        // LocalFrameView::ConvertToRootFrame.
        self.dispatcher.View()?.ConvertToRootFrame(rect)
    }
    fn ConvertFromRootFrame(&self, p: PointF) -> PointF {
        MouseDragFramePort::ConvertIntPointFromRootFrame(self, p)
    }
    fn FrameToViewport(&self, p: gfx::Point) -> gfx::Point {
        self.dispatcher
            .View()
            .and_then(|view| view.FrameToViewport(p))
            .unwrap_or_else(|| {
                self.dispatcher
                    .MissingSourceLeaf("LocalFrameView::FrameToViewport drag coordinates");
                Default::default()
            })
    }
    fn GetChromeClient(
        &self,
    ) -> Option<Rc<dyn interaction_default::core::page::chrome_client::ChromeClient + '_>> {
        self.page.GetChromeClient()
    }
    fn MissingSourceLeaf(&self, leaf: &'static str) {
        self.dispatcher.MissingSourceLeaf(leaf);
    }
}

/// The local root's drop target for one of WebFrameWidgetImpl's drag target
/// actions: the Page's DragController runs it over the frame's drag
/// transaction (`source`), EventHandler's drop target state, its
/// MouseEventManager (the drag events) and ScrollManager (ClearDragState).
pub struct FrameDragTarget<'d, 'scope> {
    pub source: FrameMouseDrag<'d, 'scope>,
    pub mouse: Rc<MouseEventManagerState>,
    pub state: Rc<EventHandlerDragState>,
    pub scroll: Rc<ScrollManager>,
}
impl FrameDragTarget<'_, '_> {
    fn Mouse(&self) -> MouseEventManager {
        MouseEventManager::WithState(self.mouse.clone())
    }
}
impl DragTargetContext for FrameDragTarget<'_, '_> {
    // DragController::DragEnteredOrUpdated / PerformDrop: the Document under
    // the event (DocumentAtPoint, drag_controller.cc).
    fn HasDocumentAt(&self, event: &WebMouseEvent) -> bool {
        let point = self.source.FromRootFrame(event.PositionInRootFrame());
        self.source
            .Hit(point)
            .InnerNode()
            .map(|node| node.Id())
            .is_some()
    }
    fn NotifyDropUserActivation(&self) {
        self.source.dispatcher.NotifyUserActivation();
    }
    fn UpdateAllLifecyclePhasesExceptPaint(&self) -> Result<(), &'static str> {
        match self.source.dispatcher.View() {
            Some(view) if view.UpdateAllLifecyclePhasesExceptPaint() => Ok(()),
            _ => Err("DragController target lifecycle"),
        }
    }
    fn HitTestInnerNodeAt(&self, point: PointF) -> Option<(u64, Option<u64>)> {
        let hit = self.source.Hit(point);
        let node = hit.InnerNode()?.Id();
        Some((node, hit.InnerElement().map(|element| element.Id())))
    }
    fn SelectionContains(&self, point: PointF) -> bool {
        DraggableNodeContext::SelectionContains(&self.source, point)
    }
    fn GetTextSettings(
        &self,
    ) -> Option<interaction_editing::core::editing::editing_behavior::InteractionTextSettings> {
        self.source.page.GetTextSettings()
    }
    fn SetCanReceiveDroppedFiles(&self, target: &EventTargetRef, value: bool) {
        self.source.dispatcher.SetCanReceiveDroppedFiles(target, value)
    }
    fn SmartInsertDeleteEnabled(&self) -> bool {
        false
    }
    // HTMLInputElement::ReceiveDroppedFiles (html_input_element.cc), the
    // file input's FileInputType::ReceiveDroppedFiles.
    fn ReceiveDroppedFiles(
        &self,
        target: &EventTargetRef,
        data: &DragData,
    ) -> Result<bool, &'static str> {
        let Some(input) = self.source.dispatcher.FileInput(target) else {
            return Ok(false);
        };
        interaction_default::core::html::forms::file_input_type::ReceiveDroppedFiles(
            &*input,
            &data.Files(),
        )
    }
    fn EditingDispatch(
        &self,
    ) -> &dyn interaction_editing::core::editing::editing_event_dispatch::EditingEventDispatch {
        self.source.dispatcher.EditingDispatch()
    }
    fn Selection(
        &self,
    ) -> Rc<interaction_editing::core::editing::local_frame_selection::PageFrameSelection> {
        self.source.dispatcher.Selection()
    }
    fn AcceptsLoadDrops(&self) -> bool {
        self.source.dispatcher.AcceptsLoadDrops()
    }
    fn LoadDroppedURL(&self, url: &str, foreground: bool) {
        self.source.dispatcher.LoadDroppedURL(url, foreground)
    }
    fn HasView(&self) -> bool {
        self.source.HasView()
    }
    fn UpdateDragAndDrop(&self, event: &WebMouseEvent, data: &Rc<DataTransfer>) -> bool {
        self.state.UpdateDragAndDrop(self, event, data) != WebInputEventResult::kNotHandled
    }
    fn CancelDragAndDrop(&self, event: &WebMouseEvent, data: &Rc<DataTransfer>) {
        self.state.CancelDragAndDrop(self, event, data);
    }
    fn PerformDragAndDrop(&self, event: &WebMouseEvent, data: &Rc<DataTransfer>) -> bool {
        self.state.PerformDragAndDrop(self, event, data) != WebInputEventResult::kNotHandled
    }
}
// EventHandler's drop target reads (event_handler.cc:1376-1523).
impl FrameDragTarget<'_, '_> {
    pub(crate) fn HasView(&self) -> bool {
        self.source.HasView()
    }
    pub(crate) fn GetDocument(&self) -> Rc<DomEventTargets> {
        self.source.Document()
    }
    // event_handling_util::PerformMouseEventHitTest's inner element
    // (event_handler.cc:1386-1390).
    pub(crate) fn HitTestInnerElement(&self, event: &WebMouseEvent) -> Option<EventTargetRef> {
        self.source
            .InnerElementAt(self.source.FromRootFrame(event.PositionInRootFrame()))
    }
    pub(crate) fn UpdateAutoscroll(&self, target: Option<&EventTargetRef>, event: &WebMouseEvent) {
        super::mouse_selection_frame::UpdateDragAndDropAutoscroll(
            self.source.turn,
            self.source.frame,
            self.source.dispatcher,
            target,
            event,
        );
    }
    pub(crate) fn DispatchSourceDrag(&self, event: &WebMouseEvent) {
        if self.source.DragSource().is_some() {
            self.Mouse()
                .DispatchDragSrcEventWithPorts(&self.source.Ports(), "drag", event);
        }
    }
    pub(crate) fn DispatchDrag(
        &self,
        kind: &str,
        target: &EventTargetRef,
        related: Option<&EventTargetRef>,
        event: &WebMouseEvent,
        data: &Rc<DataTransfer>,
    ) -> WebInputEventResult {
        self.Mouse().DispatchDragEventWithPorts(
            &self.source.Ports(),
            kind,
            Some(target),
            related,
            event,
            Some(data),
        )
    }
    // EventHandler::ClearDragState (event_handler.cc:1516-1523): the
    // ScrollManager's StopAutoscroll and the mouse capture.
    pub(crate) fn ClearDragState(&self) {
        let dispatcher = self.source.dispatcher;
        self.scroll
            .StopAutoscrollWithNodeRelease(&|node| dispatcher.StopNodeAutoscroll(node));
        self.source
            .turn
            .Frame(self.source.frame)
            .Handler()
            .CursorState()
            .ClearMouseCapture();
    }
}
