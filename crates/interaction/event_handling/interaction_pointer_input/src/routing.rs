// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// WidgetEventHandler and EventHandler pointer delivery, including local child frames.
use super::{PointerInput, PointerPacket, WebInputEventResult, WebPointerEvent};
use interaction_hit_testing::core::layout::{
    hit_test_location::HitTestLocation, hit_test_request::RequestType,
};
use interaction_input::public::common::input::web_input_event::Type;
use interaction_input_frame::core::{
    events::web_input_event_conversion::TransformPointerPacket,
    input::event_handler::EventHandlerFrame,
};
use std::rc::Rc;

impl<'scope> PointerInput<'_, 'scope> {
    // widget_event_handler.cc:206-218. A previous contact may have run script.
    pub(super) fn DispatchPointer(&self, mut packet: PointerPacket) -> Option<WebInputEventResult> {
        (self.notify)(&packet.event);
        let view = (self.view)()?;
        TransformPointerPacket(&view, &mut packet);
        Some(self.HandlePointerEvent(&packet.event, &packet.coalesced, &packet.predicted))
    }

    // Source: event_handler.cc:856-858. The local root's TouchEventManager::
    // FlushEvents dispatches the touch event of every target; the touch
    // points this local root routed to another local frame's manager
    // (HandlePointerEvent) are flushed by that frame's manager.
    pub(super) fn DispatchBufferedTouchEvents(&self) -> WebInputEventResult {
        let turn = self.frame.turn;
        let mut result = self.frame.handler.PointerEventManager().FlushEvents(turn);
        let frames = self.frame.handler.TakeTouchFlushFrames();
        for identity in frames {
            if let Some(frame) = turn.TryFrame(&identity) {
                result =
                    interaction_event_dispatch::core::input::event_handling_util::MergeEventResult(
                        result,
                        frame.Handler().PointerEventManager().FlushEvents(turn),
                    );
            }
        }
        result
    }

    // Source: event_handler.cc:860-866.
    fn HandlePointerEvent(
        &self,
        event: &WebPointerEvent,
        coalesced: &[WebPointerEvent],
        predicted: &[WebPointerEvent],
    ) -> WebInputEventResult {
        let turn = self.frame.turn;
        let handler = self.frame.handler;
        if event.GetType() == Type::kPointerCausedUaAction {
            // PointerEventManager::HandlePointerInterruption cancels every
            // non-hovering pointer the local root's manager holds, those of
            // child-frame targets included.
            for frame in handler.TouchPointerFrames() {
                if let Some(frame) = turn.TryFrame(&frame) {
                    frame
                        .Handler()
                        .PointerEventManager()
                        .HandlePointerEvent(turn, event, coalesced, predicted);
                }
            }
            handler.ClearTouchPointerFrames();
        } else if let Some(frame) = self.TouchPointerTargetFrame(event) {
            handler.QueueTouchFlush(frame.Identity());
            return frame
                .Handler()
                .PointerEventManager()
                .HandlePointerEvent(turn, event, coalesced, predicted);
        }
        handler
            .PointerEventManager()
            .HandlePointerEvent(turn, event, coalesced, predicted)
    }

    /// PointerEventManager::ComputePointerEventTarget's target frame for a
    /// touch or pen pointer of the local root (pointer_event_manager.cc:
    /// 567-604): a pointerdown, or a pointer without a pending capture,
    /// hit-tests through EventHandler::HitTestResultAtLocation, which
    /// descends into child frame content (event_handler.cc:444-447), and
    /// the target's frame is target->GetDocument().GetFrame(); a captured
    /// pointer stays with its capture target's frame. Blink's local root
    /// manager then dispatches into that frame's Document directly; here
    /// each frame's PointerEventManager and TouchEventManager dispatch only
    /// into their own Document, so the pointer is handled by the target
    /// frame's EventHandler, as PointerEventManager::HandlePointerEvent hands
    /// a pointer-locked element's event to its frame (cc:731-741). Returns
    /// None when this frame's own manager handles the event.
    fn TouchPointerTargetFrame(
        &self,
        event: &WebPointerEvent,
    ) -> Option<Rc<dyn EventHandlerFrame<'scope> + 'scope>> {
        use interaction_input::public::common::input::web_pointer_properties::PointerType;
        let pointer_type = event.pointer_properties.pointer_type;
        if !matches!(
            pointer_type,
            PointerType::kTouch | PointerType::kPen | PointerType::kEraser
        ) || !matches!(
            event.GetType(),
            Type::kPointerDown | Type::kPointerMove | Type::kPointerUp | Type::kPointerCancel
        ) {
            return None;
        }
        let turn = self.frame.turn;
        let handler = self.frame.handler;
        let frame = turn.Frame(handler.FrameIdentity());
        if !frame.IsLocalRoot() {
            return None;
        }
        let ends =
            matches!(event.GetType(), Type::kPointerUp | Type::kPointerCancel) && !event.hovering;
        let captured = if event.GetType() == Type::kPointerDown {
            None
        } else {
            handler.TouchPointerFrame(event)
        };
        let target = match captured {
            Some(identity) => {
                if Rc::ptr_eq(&identity, handler.FrameIdentity()) {
                    Some(frame.clone())
                } else {
                    turn.TryFrame(&identity)
                }
            }
            None => {
                // cc:579-593 (the local root's hit test of its frame).
                let point = *event
                    .WebPointerEventInRootFrame()
                    .pointer_properties
                    .PositionInWidget();
                let location = frame.HitTesting().ConvertLocationFromRoot(
                    &HitTestLocation::FromPhysicalOffset(
                        foundation::PhysicalOffset::FromPointFRound(&gfx::PointF::new(
                            point.x(),
                            point.y(),
                        )),
                    ),
                );
                let result = handler.HitTestResultAtLocation(
                    turn,
                    &location,
                    RequestType::kTouchEvent as u32
                        | RequestType::kReadOnly as u32
                        | RequestType::kActive as u32,
                    false,
                );
                result
                    .InnerElement()
                    .map(|element| element.AsNode())
                    .and_then(|node| frame.NodeFrame(turn, &node))
            }
        };
        // The pointer's frame: its implicit touch capture (SendTouchPointerEvent,
        // cc:659-670) keeps a down's frame until its up or cancel.
        if ends {
            handler.SetTouchPointerFrame(event, None);
        } else if event.GetType() == Type::kPointerDown && !event.hovering {
            let identity = target.as_ref().map_or_else(
                || handler.FrameIdentity().clone(),
                |target| target.Identity(),
            );
            handler.SetTouchPointerFrame(event, Some(identity));
        }
        target.filter(|target| !Rc::ptr_eq(&target.Identity(), handler.FrameIdentity()))
    }
}
