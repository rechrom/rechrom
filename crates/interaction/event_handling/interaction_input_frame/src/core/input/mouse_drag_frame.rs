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

use interaction_default::core::page::drag_controller::{SystemDragRequest, SystemDragSupport};
use interaction_default::core::page::drag_image_frame::DragImageFrame;
use std::rc::Rc;

use super::event_handler::{EventHandler, EventHandlerTurn, HitTestResult, LocalFrameEventDispatch};
use super::event_handler_drag::{
    DragTargetInput, DragTargetPhase, IDragTargetFrame,
};
use super::mouse_drag_layout;
use super::mouse_event_manager::{DragSourceFrame, MouseDragTransactionPorts, MouseEventManager};
use crate::core::frame::local_frame_view::LocalFramePage;
use interaction_default::core::page::drag_controller::{
    DragController, DragLayoutCursor, DragSourceContext, DragTargetAction, DragTargetContext,
    DragTargetOperation, DragTargetRoot,
};
use interaction_default::core::page::drag_data::DragData;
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

/// MouseEventManager's frame_ for its drag transaction: the frame's
/// EventHandler (hit test, PointerEventManager), dispatcher, LocalFrameView
/// and Page (DragController, ChromeClient), and the frame EventHandler's
/// SelectionController state (mouse_event_manager.cc:1256-1263).
pub struct FrameMouseDrag<'d, 'scope> {
    turn: &'d dyn EventHandlerTurn<'scope>,
    frame: &'d Rc<()>,
    dispatcher: &'d dyn LocalFrameEventDispatch<'scope>,
    page: &'d dyn LocalFramePage,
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
    pub fn SourceEngine(&self) -> Option<&dyn super::drag_source::IDragSourceEngine> {
        self.dispatcher.DragSourceEngine()
    }
    pub fn IsUserNodeDraggable(&self, node: &EventTargetRef) -> bool {
        self.LayoutObject(node)
            .is_some_and(|object| object.UserDrag() == style_values::EUserDrag::kElement)
    }
    pub fn Ports(&self) -> MouseDragTransactionPorts<'_, 'd, 'scope> {
        MouseDragTransactionPorts {
            drag: self,
            suppress_pointer_stream_after_drag:
                foundation::RuntimeEnabledFeatures::SuppressPointerStreamAfterDragEnabled(),
        }
    }
    /// frame_->GetPage()->GetDragController().
    fn Drag(&self) -> &DragController {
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
    fn Document(&self) -> Rc<DomEventTargets> {
        self.dispatcher.GetDocument()
    }
    /// The frame's resident LayoutView for one drag source read.
    fn WithLayout<T>(
        &self,
        read: impl FnOnce(layout::result::LayoutOutput<'_>) -> Option<T>,
    ) -> Option<T> {
        let view = self.dispatcher.View()?;
        mouse_drag_layout::WithFrameLayout(&*view, read).flatten()
    }
    pub fn HasView(&self) -> bool {
        self.dispatcher.View().is_some()
    }
}
// MouseEventManager's drag transaction leaves (mouse_event_manager.cc:
// 90-111,936-1198): the frame's nodes, view, selection and event dispatch,
// and the Page DragController's DragState and DataTransfer.
impl FrameMouseDrag<'_, '_> {
    pub fn SameDocument(&self, a: &EventTargetRef, b: &EventTargetRef) -> bool {
        let document = self.Document();
        document.DocumentArenaId(a) == document.DocumentArenaId(b)
    }
    pub fn HasPage(&self) -> bool {
        self.dispatcher.HasFrame()
    }
    // gfx::Point overload: preserve the view's integer conversion/rounding.
    pub fn ConvertIntPointFromRootFrame(&self, p: PointF) -> PointF {
        self.dispatcher
            .View()
            .and_then(|view| view.ConvertFromRootFrame(p))
            .map(|p| PointF::new(p.x().round(), p.y().round()))
            .unwrap_or_default()
    }
    // frame_->GetEventHandler().GetSelectionController()
    // .MouseDownMayStartSelect().
    pub fn MouseDownMayStartSelect(&self) -> bool {
        self.selection.MouseDownMayStartSelect()
    }
    // node->GetDocument().domWindow(): a node of the frame's Document while
    // the frame has a view.
    pub fn DocumentWindow(&self, n: &EventTargetRef) -> Option<AbstractViewRef> {
        let document = self.Document();
        document.ReadNode(n, |_, _| ())?;
        self.HasView().then(|| document.WindowView())
    }
    pub fn FrameDocumentWindow(&self) -> Option<AbstractViewRef> {
        self.HasView().then(|| self.Document().WindowView())
    }
    pub fn CoordinateContext(&self) -> MouseCoordinateContext {
        self.dispatcher.MouseCoordinateContext()
    }
    pub fn SourceCapabilities(&self, _: &AbstractViewRef, touch: bool) -> InputDeviceCapabilitiesRef {
        self.Document().InputDeviceCapabilities(touch)
    }
    // EventTarget::DispatchEvent of a trusted DragEvent.
    pub fn DispatchEvent(&self, target: &EventTargetRef, event: &EventRef) -> DispatchEventResult {
        event.borrow_mut().BaseEventMut().SetTrusted(true);
        self.dispatcher.DispatchEvent(target, event.clone())
    }
    pub fn CreateDragEvent(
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
    pub(super) fn HasDragSource(&self) -> bool {
        self.Drag().HasDragSource()
    }
    pub fn DragSource(&self) -> Option<EventTargetRef> {
        self.Drag().DragSource()
    }
    pub fn SetDragSource(&self, source: Option<&EventTargetRef>) {
        if source.is_some() {
            self.ObserveFrameDocument();
        }
        self.Drag().SetDragSource(source);
    }
    pub fn DragSourceHasFrame(&self, source: &EventTargetRef) -> bool {
        interaction_event_dispatch::core::dom::events::node_event_targets::HostTargetId(source).is_some() && self.dispatcher.HasFrame()
    }
    pub fn DragSourceFrameIsDescendantOfFrame(&self, source: &EventTargetRef) -> bool {
        interaction_event_dispatch::core::dom::events::node_event_targets::HostTargetId(source).is_some()
    }
    pub fn DataTransfer(&self) -> Option<Rc<DataTransfer>> {
        self.Drag().DataTransfer()
    }
    pub fn SetDestinationOperation(&self, op: DragOperation) {
        if let Some(transfer) = self.DataTransfer() {
            transfer.SetDestinationOperation(op);
        }
    }
    // frame_->GetEventHandler().HandlePointerEvent's pointer interruption
    // (mouse_event_manager.cc TryStartDrag:
    // WebPointerEvent::CreatePointerCausesUaActionEvent).
    pub fn HandlePointerCausesUaAction(&self, ty: PointerType, stamp: TimeTicks) {
        let event = WebPointerEvent::CreatePointerCausesUaActionEvent(ty, stamp);
        self.turn
            .Frame(self.frame)
            .Handler()
            .PointerEventManager()
            .HandlePointerInterruption(self.turn, &event);
    }
}

// Source-only effects. Lend individual operations to the installed engine
// without exposing the dispatcher, target transaction or Page controller.
impl DragSourceFrame<'_, '_> {
    pub fn HitTestMouseDownReadOnly(&self, point: PointF) -> Option<EventTargetRef> {
        let frame = self.MouseDrag();
        let hit = frame.Hit(point);
        frame.dispatcher.EventTargetForNode(hit.InnerNode()?)
    }

    pub fn DraggableNode(
        &self,
        node: &EventTargetRef,
        origin: PointF,
        delayed: bool,
    ) -> Option<EventTargetRef> {
        let frame = self.MouseDrag();
        frame.Drag().DraggableNode(frame, node, origin, delayed)
    }

    pub fn SetSource(&self, source: Option<&EventTargetRef>) {
        self.MouseDrag().SetDragSource(source);
    }

    pub fn HasSource(&self) -> bool {
        self.MouseDrag().HasDragSource()
    }

    pub fn CreateWritableTransfer(&self) {
        let frame = self.MouseDrag();
        let transfer = DataTransfer::CreateWritableDragAndDrop();
        frame.ObserveFrameDocument();
        frame.Drag().SetDataTransfer(&transfer);
    }

    pub fn PopulateTransfer(&self, origin: PointF, current: PointF) -> bool {
        let frame = self.MouseDrag();
        frame.HasView() && frame.Drag().PopulateDragDataTransfer(frame, origin, current)
    }

    pub fn HasLiveSource(&self) -> bool {
        self.MouseDrag().HasPage() && self.HasSource()
    }

    pub fn IsPasswordSelection(&self) -> bool {
        let frame = self.MouseDrag();
        frame.Drag().DragTypeIsSelection()
            && frame.Selection().is_some_and(|selection| selection.IsInPasswordField())
    }

    pub fn ProtectTransfer(&self) {
        self.MouseDrag()
            .DataTransfer()
            .expect("dragstart retains its DataTransfer owner")
            .SetAccessPolicyTypesReadable();
    }

    pub fn StartSystemDrag(&self, event: &WebMouseEvent, origin: PointF) -> bool {
        let frame = self.MouseDrag();
        frame.Drag().StartDrag(frame, event, origin)
    }
}

impl DragSourceContext for FrameMouseDrag<'_, '_> {
    fn SelectionContains(&self, p: PointF) -> bool {
        self.dispatcher.PointerSelection().is_some_and(|selection| selection.FrameSelectionContains(p))
    }
    fn LayoutObject(&self, n: &EventTargetRef) -> Option<Rc<dyn DragLayoutCursor>> {
        let document = self.Document();
        self.WithLayout(|layout| mouse_drag_layout::DragLayoutObject(layout, &document, n))
    }
    fn CanStartSelection(&self, n: &EventTargetRef) -> bool {
        self.dispatcher.PointerSelection().is_some_and(|selection| selection.CanStartSelection(n))
    }
    fn LoadsImagesAutomatically(&self) -> bool {
        true
    }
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
    fn MarkupExporter(&self) -> Option<&dyn interaction_editing::IMarkupExportEngine> {
        self.dispatcher.MarkupExporter()
    }
    fn Selection(
        &self,
    ) -> Option<&interaction_editing::core::editing::local_frame_selection::PageFrameSelection> {
        Some(self.dispatcher.PointerSelection()?.EditingDispatch().FrameSelection().as_ref())
    }
    fn CachedImage(
        &self,
        node: &EventTargetRef,
    ) -> Option<Rc<dom::persistent_document::DOMImageResourceContent>> {
        let document = self.Document();
        self.WithLayout(|layout| mouse_drag_layout::CachedImage(layout, &document, node))
    }
    fn BoundingBoxIncludingDescendants(&self, n: &EventTargetRef) -> Option<gfx::Rect> {
        let rect = self.WithLayout(|layout| {
            mouse_drag_layout::AbsoluteBoundingBoxIncludingDescendants(layout, n)
        })?;
        // LocalFrameView::ConvertToRootFrame.
        self.dispatcher.View()?.ConvertToRootFrame(rect)
    }
    fn ConvertFromRootFrame(&self, p: PointF) -> PointF {
        FrameMouseDrag::ConvertIntPointFromRootFrame(self, p)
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
    fn DragImageFrame(&self) -> Option<DragImageFrame> {
        self.page.DragImageFrame()
    }
    fn StartDragging(&self, request: SystemDragRequest) -> Option<SystemDragSupport> {
        self.page.StartDragging(request)
    }
    fn MissingSourceLeaf(&self, leaf: &'static str) {
        self.dispatcher.MissingSourceLeaf(leaf);
    }
}

/// The root binds the Page's DragController once. Every local frame lends
/// its own EventHandler state to the same drag engine for this transaction.
pub struct FrameDragTarget<'d, 'scope> {
    source: FrameMouseDrag<'d, 'scope>,
    engine: &'d dyn Fn(&DragTargetInput<'_>) -> WebInputEventResult,
    handler: &'d EventHandler,
}
impl<'d, 'scope> FrameDragTarget<'d, 'scope> {
    pub fn new(
        turn: &'d dyn EventHandlerTurn<'scope>,
        dispatcher: &'d dyn LocalFrameEventDispatch<'scope>,
        handler: &'d EventHandler,
        engine: &'d dyn Fn(&DragTargetInput<'_>) -> WebInputEventResult,
    ) -> Self {
        let selection = handler.MouseEventManager().SelectionState();
        Self {
            source: FrameMouseDrag::new(turn, handler.FrameIdentity(), dispatcher, selection),
            engine,
            handler,
        }
    }

    // The Page enters DragController once. DocumentAtPoint supplies the
    // destination frame for native defaults, while DOM dispatch starts at
    // the local root (drag_controller.cc:274-305,380-403).
    pub fn HandleTargetDrag(
        &self,
        drag: &DragController,
        action: &DragTargetAction,
        event: &WebMouseEvent,
    ) -> Result<DragTargetOperation, &'static str> {
        if matches!(action, DragTargetAction::Leave) || !self.source.HasView() {
            return drag.HandleTargetDrag(self, None, action, event);
        }
        let point = self.source.FromRootFrame(event.PositionInRootFrame());
        let hit = self.source.Hit(point);
        let Some(node) = hit.InnerNode() else {
            return drag.HandleTargetDrag(self, None, action, event);
        };
        if self.source.Document().ReadDocument(|doc| node.Index(doc).is_some()) {
            return drag.HandleTargetDrag(self, Some(self), action, event);
        }
        let turn = self.source.turn;
        let Some(child) = turn.Frame(self.source.frame).NodeFrame(turn, node) else {
            return drag.HandleTargetDrag(self, None, action, event);
        };
        let handler = child.Handler();
        let dispatcher = handler.Dispatcher(turn);
        let destination = FrameDragTarget::new(turn, &*dispatcher, &handler, self.engine);
        drag.HandleTargetDrag(self, Some(&destination), action, event)
    }

    fn DispatchTarget(
        &self, phase: DragTargetPhase, event: &WebMouseEvent, data: &Rc<DataTransfer>,
    ) -> WebInputEventResult {
        (self.engine)(&DragTargetInput {
            phase,
            state: self.handler.DragState(),
            frame: self,
            event,
            data,
        })
    }
    fn Mouse(&self) -> &MouseEventManager {
        self.handler.MouseEventManager().Manager()
    }
}
impl DragTargetContext for FrameDragTarget<'_, '_> {
    fn ConvertFromRootFrame(&self, point: PointF) -> PointF {
        self.source.FromRootFrame(point)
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
    fn HitTestInnerNodeAt(&self, point: PointF) -> Option<(dom::Node, Option<dom::Node>)> {
        let hit = self.source.Hit(point);
        Some((*hit.InnerNode()?, hit.InnerElement().map(|element| element.AsNode())))
    }
    fn SelectionContains(&self, point: PointF) -> bool {
        DragSourceContext::SelectionContains(&self.source, point)
    }
    fn GetTextSettings(
        &self,
    ) -> Option<interaction_editing::core::editing::editing_behavior::InteractionTextSettings> {
        self.source.page.GetTextSettings()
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
        self.source.dispatcher.ReceiveDroppedFiles(target, &data.Files())
    }
    fn DocumentTargets(&self) -> Rc<DomEventTargets> {
        self.source.Document()
    }
    fn DragEditor(&self) -> Option<interaction_editing::DragEditor<'_>> {
        self.source.dispatcher.DragEditor()
    }
}

impl DragTargetRoot for FrameDragTarget<'_, '_> {
    // A previous file target can belong to a different document from the
    // new pointer position. Resolve the input's own frame for both changes.
    fn SetCanReceiveDroppedFiles(&self, target: &EventTargetRef, value: bool) {
        let Some(node) = target.ToNode() else { return };
        let turn = self.source.turn;
        if let Some(frame) = turn.Frame(self.source.frame).NodeFrame(turn, &node) {
            frame.Handler().Dispatcher(turn).SetCanReceiveDroppedFiles(target, value);
        }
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
        self.DispatchTarget(DragTargetPhase::Update, event, data) != WebInputEventResult::kNotHandled
    }
    fn CancelDragAndDrop(&self, event: &WebMouseEvent, data: &Rc<DataTransfer>) {
        self.DispatchTarget(DragTargetPhase::Cancel, event, data);
    }
    fn PerformDragAndDrop(&self, event: &WebMouseEvent, data: &Rc<DataTransfer>) -> bool {
        self.DispatchTarget(DragTargetPhase::Drop, event, data) != WebInputEventResult::kNotHandled
    }
}
// EventHandler's drop target reads (event_handler.cc:1376-1523).
impl IDragTargetFrame for FrameDragTarget<'_, '_> {
    fn HasView(&self) -> bool {
        self.source.HasView()
    }
    fn GetDocument(&self) -> Rc<DomEventTargets> {
        self.source.Document()
    }
    // PerformMouseEventHitTest stays in this Document (event_handler.cc:
    // 1383-1390). HitTestResultAtLocation would enter child content before
    // the parent could retain its frame owner as the target.
    fn HitTestInnerElement(&self, event: &WebMouseEvent) -> Option<EventTargetRef> {
        let turn = self.source.turn;
        let frame = turn.Frame(self.source.frame);
        let location = frame.HitTesting().ContentPointFromRootFrame(event);
        let hit = self.handler.PerformMouseEventHitTest(
            turn, RequestType::kReadOnly as u32, &location, event,
        );
        self.source.dispatcher.EventTargetForNode(&hit.InnerElement()?.AsNode())
    }
    // LocalFrameFromTargetNode (event_handler.cc). Resolve the current
    // child again after callbacks, without retaining its frame or dispatcher.
    fn DispatchToLocalFrame(
        &self,
        target: &EventTargetRef,
        input: &DragTargetInput<'_>,
    ) -> Option<WebInputEventResult> {
        let turn = self.source.turn;
        let identity = turn.Frame(self.source.frame).LocalFrameFromTargetNode(target)?;
        let child = turn.TryFrame(&identity)?;
        let dispatcher = turn.Dispatcher(&identity);
        let handler = child.Handler();
        let target = FrameDragTarget::new(turn, &*dispatcher, &handler, self.engine);
        Some(target.DispatchTarget(input.phase, input.event, input.data))
    }
    fn UpdateAutoscroll(&self, target: Option<&EventTargetRef>, event: &WebMouseEvent) {
        super::mouse_selection_frame::UpdateDragAndDropAutoscroll(
            self.source.turn,
            self.source.frame,
            self.source.dispatcher,
            target,
            event,
        );
    }
    fn DispatchSourceDrag(&self, event: &WebMouseEvent) {
        if self.source.HasDragSource() {
            self.Mouse()
                .DispatchDragSrcEventWithPorts(&self.source.Ports(), "drag", event);
        }
    }
    fn DispatchDrag(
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
    fn ClearDragState(&self) {
        let dispatcher = self.source.dispatcher;
        self.handler.GetScrollManager()
            .StopAutoscrollWithNodeRelease(&|node| dispatcher.StopNodeAutoscroll(node));
        self.handler.CursorState().ClearMouseCapture();
    }
}
