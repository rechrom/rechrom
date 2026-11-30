//! Call-scoped source drag transaction. DragState and DataTransfer retain their
//! canonical owners; each native Layout query releases its borrow before JS.
use super::pointer_input::PagePointerContext;
use super::*;
use crate::scrolling_unit::pointer_scroll_controls::PagePointerScrollControlOwners;
use crate::{
    hit_testing_unit::pointer_hit_test::{PagePointerGeometry, PointerHitResult},
    event_handling_unit::source_input_managers::ResidentCursorOwners,
};
use crate::core::input::mouse_event_manager::{
    DragAndDropToolType, DragHandlingResult, MouseDragEvent, MouseDragFramePort, MouseDragNodePort,
    MouseDragPort, MouseDragSelectionPort, MouseDragTransactionPorts, MouseEventDispatchPort,
    MouseEventManager,
};
use crate::core::input::mouse_drag_layout;
use crate::core::input::pointer_event_manager::PointerEventDOMPort;
use foundation::gfx;

use interaction_editing::core::editing::gesture_selection::GestureSelectionGeometry;
use interaction_default::core::page::drag_controller::{
    DragLayoutCursor, DragSourceContext, DraggableNodeContext,
};
use interaction_default::core::page::drag_state::DragSourceAction;
use interaction_event_dispatch::core::{
    clipboard::data_transfer::{DataTransfer, DragOperation},
    events::{
        drag_event::DragEvent,
        mouse_event::{MouseEventInit, SyntheticEventType},
    },
};
use interaction_hit_testing::core::layout::{
    hit_test_location::HitTestLocation, hit_test_request::RequestType,
};
use interaction_input::{
    base::time::time::TimeTicks,
    public::common::input::{
        web_pointer_event::WebPointerEvent, web_pointer_properties::PointerType,
    },
};

pub(crate) fn HandleDrag(
    dispatcher: &EventDispatcher<'_, '_>,
    owners: &ResidentCursorOwners,
    geometry: Rc<dyn PagePointerGeometry>,
    controls: Rc<PagePointerScrollControlOwners>,
    event: &WebMouseEvent,
    _location: &HitTestLocation,
    _hit: &PointerHitResult,
    initiator: DragAndDropToolType,
) -> Result<DragHandlingResult, PointerInputError> {
    let (result, _) = dispatcher.WithPointerManager(owners, geometry, controls, |_, pointer| {
        let context = PageMouseDrag { pointer };
        let hit = DragHit { event };
        let result = MouseEventManager::WithState(owners.mouse.clone()).HandleDragWithPorts(
            &context.Ports(),
            &hit,
            initiator,
        );
        Ok(result)
    })?;
    Ok(result)
}
pub(crate) fn HandleTouchDrag(
    dispatcher: &EventDispatcher<'_, '_>,
    owners: &ResidentCursorOwners,
    geometry: Rc<dyn PagePointerGeometry>,
    controls: Rc<PagePointerScrollControlOwners>,
    gesture: &crate::core::input::gesture_manager::GestureEventWithHitTestResults<
        super::gesture_input::PageGestureHit,
    >,
    pointer_id: i32,
) -> Result<DragHandlingResult, PointerInputError> {
    let (result, _) = dispatcher.WithPointerManager(owners, geometry, controls, |_, pointer| {
        let context = PageMouseDrag { pointer };
        let manager = MouseEventManager::WithState(owners.mouse.clone());
        let event = manager.PrepareDragDropMouseEvent(
            dispatcher.units.event_dispatch.clock.as_ref(),
            &gesture.event,
            pointer_id,
        );
        let _hit = pointer
            .geometry
            .HitTest(
                HitTestLocation::FromPointF(event.PositionInRootFrame()),
                RequestType::kReadOnly as u32,
            )
            .map_err(PointerInputError::Geometry)?;
        let hit = DragHit { event: &event };
        Ok(manager.HandleDragDropIfPossibleWithPorts(
            &context.Ports(),
            &hit,
            gesture.event.primary_pointer_type,
        ))
    })?;
    Ok(result)
}
pub(crate) fn EndDrag(
    dispatcher: &EventDispatcher<'_, '_>,
    owners: &ResidentCursorOwners,
    geometry: Rc<dyn PagePointerGeometry>,
    controls: Rc<PagePointerScrollControlOwners>,
    event: &WebMouseEvent,
    operation: DragOperation,
) -> Result<(), PointerInputError> {
    dispatcher.WithPointerManager(owners, geometry, controls, |_, pointer| {
        let context = PageMouseDrag { pointer };
        MouseEventManager::WithState(owners.mouse.clone()).DragSourceEndedAtWithPorts(
            &context.Ports(),
            event,
            operation,
        );
        dispatcher.units.event_handling.DragController().DragEnded();
        Ok(())
    })?;
    Ok(())
}
struct DragHit<'a> {
    event: &'a WebMouseEvent,
}
impl MouseDragEvent for DragHit<'_> {
    fn DragEvent(&self) -> &WebMouseEvent {
        self.event
    }
}
pub(crate) struct PageMouseDrag<'a, 'scope, 'listener, 'frame> {
    pub(crate) pointer: &'a PagePointerContext<'scope, 'listener, 'frame>,
}
impl<'a, 'scope, 'listener, 'frame> PageMouseDrag<'a, 'scope, 'listener, 'frame> {
    pub(crate) fn Ports(&self) -> MouseDragTransactionPorts<'_, Self> {
        MouseDragTransactionPorts {
            nodes: self,
            dispatch: self,
            view: self,
            selection: self,
            frame_selection: crate::core::input::event_handler::LocalFrameDOMDispatch::Selection(
                self.pointer.dispatcher,
            ),
            drag: self,
            suppress_pointer_stream_after_drag:
                foundation::RuntimeEnabledFeatures::SuppressPointerStreamAfterDragEnabled(),
        }
    }
    /// frame_->GetPage()->GetDragController().
    fn Drag(&self) -> Rc<interaction_default::core::page::drag_controller::DragController> {
        self.pointer.dispatcher.units.event_handling.DragController()
    }
    /// The Page's DragController now holds this frame's drag source state
    /// and observes the frame's Document.
    fn ObserveFrameDocument(&self) {
        let handling = &self.pointer.dispatcher.units.event_handling;
        handling
            .DragController()
            .SetExecutionContext(handling.ExecutionContextKey());
    }
    fn Fault(&self, leaf: &'static str) {
        self.pointer.Fault(PointerInputError::SourceLeaf(leaf));
    }
    fn Hit(&self, p: PointF) -> Option<PointerHitResult> {
        match self.pointer.geometry.HitTest(
            HitTestLocation::FromPointF(p),
            RequestType::kReadOnly as u32,
        ) {
            Ok(hit) => Some(hit.result),
            Err(error) => {
                self.pointer.Fault(PointerInputError::Geometry(error));
                None
            }
        }
    }
    fn SelectionPositions(
        &self,
    ) -> interaction_editing::core::editing::frame_selection_positions::FrameSelectionPositions<'scope> {
        self.pointer
            .dispatcher
            .SelectionPositions(self.pointer.geometry.clone())
    }
    /// The frame's resident LayoutView (core `LocalFrameView::
    /// WithLayoutOutput`'s embedding owner) for one drag source read.
    fn WithLayout<T>(&self, read: impl FnOnce(layout::output::LayoutOutput<'_>) -> Option<T>) -> Option<T> {
        let mut read = Some(read);
        let mut result = None;
        self.pointer.frame.WithLayoutOutput(&mut |layout| {
            if let Some(read) = read.take() {
                result = read(layout);
            }
        });
        result
    }
    fn ImageContent(
        &self,
        node: &EventTargetRef,
    ) -> Option<Rc<dom::persistent_document::DOMImageResourceContent>> {
        self.WithLayout(|layout| mouse_drag_layout::CachedImage(layout, &self.pointer.dispatcher.targets, node))
    }
    fn SourceId(&self, n: &EventTargetRef) -> Option<u64> {
        self.pointer.dispatcher.targets.NodeId(n)
    }
}
impl MouseDragNodePort for PageMouseDrag<'_, '_, '_, '_> {
    fn SameDocument(&self, a: &EventTargetRef, b: &EventTargetRef) -> bool {
        self.pointer.dispatcher.targets.OwnerDocumentHandle(a)
            == self.pointer.dispatcher.targets.OwnerDocumentHandle(b)
    }
}
impl MouseDragFramePort for PageMouseDrag<'_, '_, '_, '_> {
    fn HasView(&self) -> bool {
        self.pointer.frame.HasFrameView()
    }
    fn HasPage(&self) -> bool {
        self.pointer.dispatcher.focus_services.lifecycle.HasFrame()
    }
    fn ConvertIntPointFromRootFrame(&self, p: PointF) -> PointF {
        self.pointer
            .frame
            .ConvertFromRootFrame(p)
            .map(|p| PointF::new(p.x().round(), p.y().round()))
            .unwrap_or_default()
    }
}
impl MouseDragSelectionPort for PageMouseDrag<'_, '_, '_, '_> {
    fn MouseDownMayStartSelect(&self) -> bool {
        self.pointer.owners.selection.MouseDownMayStartSelect()
    }
}
impl MouseEventDispatchPort for PageMouseDrag<'_, '_, '_, '_> {
    fn DocumentWindow(&self, n: &EventTargetRef) -> Option<AbstractViewRef> {
        PointerEventDOMPort::ViewForElement(self.pointer, n)
    }
    fn FrameDocumentWindow(&self) -> Option<AbstractViewRef> {
        PointerEventDOMPort::View(self.pointer)
    }
    fn CoordinateContext(&self) -> MouseCoordinateContext {
        self.pointer.dispatcher.MouseCoordinateContext()
    }
    fn SourceCapabilities(&self, _: &AbstractViewRef, touch: bool) -> InputDeviceCapabilitiesRef {
        self.pointer
            .dispatcher
            .targets
            .InputDeviceCapabilities(touch)
    }
    fn DispatchEvent(
        &self,
        target: &EventTargetRef,
        event: &EventRef,
    ) -> NativeDispatchEventResult {
        self.pointer.DispatchCanonical(target, event.clone())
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
impl MouseDragPort for PageMouseDrag<'_, '_, '_, '_> {
    fn DragSource(&self) -> Option<EventTargetRef> {
        self.Drag()
            .GetDragState()
            .drag_src
            .borrow()
            .clone()
    }
    fn SetDragSource(&self, source: Option<&EventTargetRef>) {
        if source.is_some() {
            self.ObserveFrameDocument();
        }
        self.Drag()
            .GetDragState()
            .drag_src
            .replace(source.cloned());
    }
    fn DragSourceHasFrame(&self, source: &EventTargetRef) -> bool {
        self.SourceId(source).is_some() && self.HasPage()
    }
    fn DragSourceFrameIsDescendantOfFrame(&self, source: &EventTargetRef) -> bool {
        self.SourceId(source).is_some()
    }
    fn HitTestMouseDownReadOnly(&self, p: PointF) -> Option<EventTargetRef> {
        self.pointer
            .dispatcher
            .targets
            .ResolveTarget(self.Hit(p)?.InnerNode()?.DOMNodeId()?)
    }
    fn DraggableNode(
        &self,
        node: &EventTargetRef,
        p: PointF,
        delayed: bool,
    ) -> Option<EventTargetRef> {
        self.Drag()
            .DraggableNode(self, node, p, delayed)
    }
    fn DataTransfer(&self) -> Option<Rc<DataTransfer>> {
        self.Drag()
            .GetDragState()
            .drag_data_transfer
            .borrow()
            .clone()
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
        self.Drag()
            .PopulateDragDataTransfer(self, origin, current)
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
    fn HandlePointerCausesUaAction(&self, ty: PointerType, stamp: TimeTicks) {
        let event = WebPointerEvent::CreatePointerCausesUaActionEvent(ty, stamp);
        let result = self.pointer.dispatcher.WithPointerManager(
            self.pointer.owners,
            self.pointer.geometry.clone(),
            self.pointer.controls.clone(),
            |manager, _| {
                manager.HandlePointerInterruption(&event);
                Ok(())
            },
        );
        if let Err(error) = result {
            self.pointer.Fault(error);
        }
    }
}
impl DraggableNodeContext for PageMouseDrag<'_, '_, '_, '_> {
    fn SelectionContains(&self, p: PointF) -> bool {
        let Some(settings) = self.pointer.geometry.InteractionTextSettings() else {
            self.Fault("Settings drag selection containment");
            return false;
        };
        let frame = &self.pointer.dispatcher.frame_selection;
        match interaction_editing::core::editing::frame_selection_positions::ContainsPoint(
            frame.clone(),
            self.pointer.dispatcher.document.clone(),
            &*self
                .pointer
                .dispatcher
                .SelectionFrameView(self.pointer.geometry.clone()),
            settings,
            foundation::PhysicalOffset::new(
                foundation::LayoutUnit::FromFloatRound(p.x()),
                foundation::LayoutUnit::FromFloatRound(p.y()),
            ),
            self.HasView(),
        ) {
            Ok(v) => v,
            Err(_) => {
                self.Fault("FrameSelection::Contains drag geometry");
                false
            }
        }
    }
    fn LayoutObject(&self, n: &EventTargetRef) -> Option<Rc<dyn DragLayoutCursor>> {
        self.WithLayout(|layout| {
            mouse_drag_layout::DragLayoutObject(layout, &self.pointer.dispatcher.targets, n)
        })
    }
    fn GetDocument(&self) -> Rc<DomEventTargets> {
        DragSourceContext::GetDocument(self)
    }
    fn CanStartSelection(&self, n: &EventTargetRef) -> bool {
        GestureSelectionGeometry::CanStartSelection(&self.SelectionPositions(), n)
    }
    fn LoadsImagesAutomatically(&self) -> bool {
        true
    }
}
impl DragSourceContext for PageMouseDrag<'_, '_, '_, '_> {
    fn HasViewAndContentLayout(&self) -> bool {
        self.HasView() && self.pointer.frame.HasContentLayout()
    }
    fn GenerateOverlayBeforeDragStart(&self) -> bool {
        false
    }
    fn HitTestResultAtLocation(&self, p: PointF) -> Option<PointerHitResult> {
        self.Hit(p)
    }
    fn GetDocument(&self) -> Rc<DomEventTargets> {
        crate::core::input::event_handler::LocalFrameDOMDispatch::GetDocument(
            self.pointer.dispatcher,
        )
    }
    fn Selection(
        &self,
    ) -> Rc<interaction_editing::core::editing::local_frame_selection::PageFrameSelection> {
        crate::core::input::event_handler::LocalFrameDOMDispatch::Selection(
            self.pointer.dispatcher,
        )
    }
    fn CachedImage(
        &self,
        node: &EventTargetRef,
    ) -> Option<Rc<dom::persistent_document::DOMImageResourceContent>> {
        self.ImageContent(node)
    }
    fn BoundingBoxIncludingDescendants(&self, n: &EventTargetRef) -> Option<gfx::Rect> {
        let rect = self.WithLayout(|layout| {
            mouse_drag_layout::AbsoluteBoundingBoxIncludingDescendants(
                layout,
                &self.pointer.dispatcher.targets,
                n,
            )
        })?;
        // LocalFrameView::ConvertToRootFrame.
        self.pointer.frame.NonLocatedRectToRootFrame(rect)
    }
    fn ConvertFromRootFrame(&self, p: PointF) -> PointF {
        MouseDragFramePort::ConvertIntPointFromRootFrame(self, p)
    }
    fn FrameToViewport(&self, p: gfx::Point) -> gfx::Point {
        self.pointer
            .frame
            .DragFrameToViewport(p)
            .unwrap_or_else(|| {
                self.Fault("LocalFrameView::FrameToViewport drag coordinates");
                Default::default()
            })
    }
    fn GetChromeClient(
        &self,
    ) -> Option<Rc<dyn interaction_default::core::page::chrome_client::ChromeClient + '_>> {
        let pointer = self.pointer;
        Some(Rc::new(
            crate::event_handling_unit::page_chrome_client::PageChromeClient {
                frame: pointer.frame.clone(),
                failed: Box::new(move || pointer.error.borrow().is_some()),
            },
        ))
    }
    fn MissingSourceLeaf(&self, leaf: &'static str) {
        self.Fault(leaf);
    }
}

/// Target-side EventHandler uses the same current dispatch and native hit owner
/// as the source transaction. Page supplies its retained ScrollManager only for
/// ClearDragState; no manager or callback is retained in the target state.
pub(crate) fn TargetDrag(
    dispatcher: &EventDispatcher<'_, '_>,
    owners: &ResidentCursorOwners,
    geometry: Rc<dyn PagePointerGeometry>,
    controls: Rc<PagePointerScrollControlOwners>,
    scroll: Option<Rc<interaction_scrolling::core::input::scroll_manager::ScrollManager>>,
    event: &WebMouseEvent,
    action: &interaction_default::core::page::drag_controller::DragTargetAction,
) -> Result<interaction_default::core::page::drag_controller::DragTargetOperation, PointerInputError>
{
    let (result, _) = dispatcher.WithPointerManager(owners, geometry, controls, |_, pointer| {
        let source = PageMouseDrag { pointer };
        let context = PageDragTarget { source, scroll };
        let handling = &dispatcher.units.event_handling;
        handling
            .DragController()
            .SetExecutionContext(handling.ExecutionContextKey());
        handling.DragController()
            .HandleTargetDrag(&context, action, event)
            .map_err(PointerInputError::SourceLeaf)
    })?;
    Ok(result)
}
struct PageDragTarget<'a, 'scope, 'listener, 'frame> {
    source: PageMouseDrag<'a, 'scope, 'listener, 'frame>,
    scroll: Option<Rc<interaction_scrolling::core::input::scroll_manager::ScrollManager>>,
}
impl interaction_default::core::page::drag_controller::DragTargetContext
    for PageDragTarget<'_, '_, '_, '_>
{
    fn HasDocumentAt(&self, event: &WebMouseEvent) -> bool {
        self.HasDocumentAt(event)
    }
    fn DocumentIsEditable(&self) -> bool {
        self.DocumentIsEditable()
    }
    fn NotifyDropUserActivation(&self) {
        self.source.pointer.owners.pointer_frame.activation.borrow_mut().Activate(
            interaction_input::public::common::frame::user_activation_state::UserActivationNotificationType::kInteraction,
            self.source.pointer.dispatcher.units.event_dispatch.clock.Now(),
        );
        self.source.pointer.dispatcher.PopupLifecycle().SetHadUserInteraction(true);
    }
    fn EditTarget(
        &self,
        event: &WebMouseEvent,
        data: &interaction_default::core::page::drag_data::DragData,
        did_initiate: bool,
    ) -> Result<
        Option<interaction_default::core::page::drag_controller::DragEditTarget>,
        &'static str,
    > {
        self.EditTarget(event, data, did_initiate)
    }
    fn SetCanReceiveDroppedFiles(&self, target: &EventTargetRef, value: bool) {
        self.SetCanReceiveDroppedFiles(target, value)
    }
    fn SelectionFacts(
        &self,
    ) -> interaction_default::core::page::drag_controller::DragSelectionFacts {
        self.SelectionFacts()
    }
    fn SmartInsertDeleteEnabled(&self) -> bool {
        false
    }
    fn DispatchDropTextInput(
        &self,
        caret: &interaction_default::core::page::drag_controller::DragCaret,
        data: &interaction_default::core::page::drag_data::DragData,
    ) -> bool {
        self.DispatchDropTextInput(caret, data)
    }
    fn ReceiveDroppedFiles(
        &self,
        target: &EventTargetRef,
        data: &interaction_default::core::page::drag_data::DragData,
    ) -> Result<bool, &'static str> {
        self.ReceiveDroppedFiles(target, data)
    }
    fn CreateDropFragment(
        &self,
        data: &interaction_default::core::page::drag_data::DragData,
        caret: &interaction_default::core::page::drag_controller::DragCaret,
        move_selection: bool,
    ) -> Result<
        Option<(
            Rc<dyn interaction_default::core::page::drag_controller::DragFragment>,
            bool,
        )>,
        &'static str,
    > {
        self.CreateDropFragment(data, caret, move_selection)
    }
    fn BeginDragAndDropCommandGroup(&self) {
        self.BeginDragAndDropCommandGroup()
    }
    fn DeleteSelectionAfterDraggingWithEvents(
        &self,
        caret: &interaction_default::core::page::drag_controller::DragCaret,
        smart: bool,
    ) -> Result<bool, &'static str> {
        self.DeleteSelectionAfterDraggingWithEvents(caret, smart)
    }
    fn Selection(
        &self,
    ) -> Rc<interaction_editing::core::editing::local_frame_selection::PageFrameSelection> {
        crate::core::input::event_handler::LocalFrameDOMDispatch::Selection(
            self.source.pointer.dispatcher,
        )
    }
    fn ReplaceSelectionAfterDraggingWithEvents(
        &self,
        target: &EventTargetRef,
        data: &interaction_default::core::page::drag_data::DragData,
        fragment: &dyn interaction_default::core::page::drag_controller::DragFragment,
        smart: bool,
        plain: bool,
    ) -> Result<bool, &'static str> {
        self.ReplaceSelectionAfterDraggingWithEvents(target, data, fragment, smart, plain)
    }
    fn RootEditableElement(&self) -> Option<EventTargetRef> {
        self.RootEditableElement()
    }
    fn UpdateDragStateAfterEdit(&self, root: Option<&EventTargetRef>) {
        self.UpdateDragStateAfterEdit(root)
    }
    fn AcceptsLoadDrops(&self) -> bool {
        self.source.pointer.frame.AcceptsLoadDrops()
    }
    fn LoadDroppedURL(&self, url: &str, foreground: bool) {
        self.source.pointer.frame.LoadDroppedURL(
            url,
            foreground,
            self.source
                .pointer
                .owners
                .pointer_frame
                .activation
                .borrow()
                .IsActive(self.source.pointer.dispatcher.units.event_dispatch.clock.Now()),
        )
    }
    fn HasView(&self) -> bool {
        self.source.HasView()
    }
    fn UpdateDragAndDrop(&self, event: &WebMouseEvent, data: &Rc<DataTransfer>) -> bool {
        self.source.pointer.owners.drag_target.UpdateDragAndDrop(self, event, data) != interaction_event_dispatch::core::input::event_handling_util::WebInputEventResult::kNotHandled
    }
    fn CancelDragAndDrop(&self, event: &WebMouseEvent, data: &Rc<DataTransfer>) {
        self.source
            .pointer
            .owners
            .drag_target
            .CancelDragAndDrop(self, event, data);
    }
    fn PerformDragAndDrop(&self, event: &WebMouseEvent, data: &Rc<DataTransfer>) -> bool {
        self.source.pointer.owners.drag_target.PerformDragAndDrop(self, event, data) != interaction_event_dispatch::core::input::event_handling_util::WebInputEventResult::kNotHandled
    }
}
impl crate::core::input::event_handler_drag::DragTargetPort for PageDragTarget<'_, '_, '_, '_> {
    fn HasView(&self) -> bool {
        self.source.HasView()
    }
    fn GetDocument(&self) -> Rc<DomEventTargets> {
        crate::core::input::event_handler::LocalFrameDOMDispatch::GetDocument(
            self.source.pointer.dispatcher,
        )
    }
    fn HitTestInnerElement(&self, event: &WebMouseEvent) -> Option<EventTargetRef> {
        let hit = self.source.Hit(event.PositionInRootFrame())?;
        self.source
            .pointer
            .dispatcher
            .targets
            .ResolveTarget(hit.InnerElement()?.DOMNodeId()?)
    }
    fn UpdateAutoscroll(&self, target: Option<&EventTargetRef>, event: &WebMouseEvent) {
        let p = self.source.pointer;
        let layout = target
            .and_then(|n| self.source.SourceId(n))
            .and_then(|id| p.frame.AutoscrollLayoutForNode(id));
        let defaults = super::gesture_mouse_defaults::PageGestureMouseDefaults::new(
            p.dispatcher,
            p.owners,
            p.geometry.clone(),
            p.controls.clone(),
        );
        if let Err(error) = defaults.UpdateDragAutoscroll(layout, event) {
            p.Fault(error);
        }
    }
    fn DispatchSourceDrag(&self, event: &WebMouseEvent) {
        if self.source.DragSource().is_some() {
            MouseEventManager::WithState(self.source.pointer.owners.mouse.clone())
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
    ) -> interaction_event_dispatch::core::input::event_handling_util::WebInputEventResult {
        MouseEventManager::WithState(self.source.pointer.owners.mouse.clone())
            .DispatchDragEventWithPorts(
                &self.source.Ports(),
                kind,
                Some(target),
                related,
                event,
                Some(data),
            )
    }
    fn ClearDragState(&self) {
        let p = self.source.pointer;
        let release = |id| {
            crate::default_actions_unit::input_type::StopSelectControlAutoscroll(
                &p.dispatcher.Context(),
                id,
            )
        };
        if let Some(scroll) = &self.scroll {
            scroll.StopAutoscrollWithNodeRelease(&release);
        } else if let Some(owner) = p.dispatcher.units.event_handling.AutoscrollServices() {
            owner.StopAutoscrollWithNodeRelease(&release);
        }
        p.owners.event_handler.ClearMouseCapture();
    }
}

mod editing;

pub(crate) use editing::{CurrentDragCaret, DirectoryFilesChosen};
