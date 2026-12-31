// Copyright 2017 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the Chromium LICENSE file.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/platform/widget/input/widget_base_input_handler.cc:48-88,199-233
use super::{
    BorrowedInputPacket, IPointerInputClient, IPointerInputEngine, PointerPacket,
    WebInputEventResult, WebPointerEvent,
};
use interaction_input::public::common::input::{
    web_input_event::{Type, WebInputEventPayload},
    web_pointer_event::TouchState,
    web_pointer_properties::PointerType,
    web_touch_event::WebTouchEvent,
};

pub struct PointerInputEngine;

fn PointerSamples<'a>(
    events: impl ExactSizeIterator<Item = &'a dyn WebInputEventPayload>,
) -> Result<Vec<WebPointerEvent>, &'static str> {
    let mut pointers = Vec::with_capacity(events.len());
    for event in events {
        pointers.push(
            event
                .AsAny()
                .downcast_ref::<WebPointerEvent>()
                .ok_or("pointer sample")?
                .clone(),
        );
    }
    Ok(pointers)
}

// GetCoalescedWebPointerEventForTouch. Each vector contains samples for
// this contact alone, in queue order. Build the final typed storage once.
fn TouchSamples<'a>(
    pointer: &WebPointerEvent,
    events: impl ExactSizeIterator<Item = &'a dyn WebInputEventPayload>,
) -> Result<Vec<WebPointerEvent>, &'static str> {
    let mut pointers = Vec::with_capacity(events.len());
    for event in events {
        let touch = event
            .AsAny()
            .downcast_ref::<WebTouchEvent>()
            .ok_or("touch sample")?;
        for point in &touch.touches[..touch.touches_length] {
            if point.pointer_properties.id == pointer.pointer_properties.id
                && point.state != TouchState::kStateStationary
            {
                pointers.push(WebPointerEvent::FromTouch(touch, point));
            }
        }
    }
    Ok(pointers)
}

impl IPointerInputEngine for PointerInputEngine {
    fn HandleInput(
        &self,
        packet: BorrowedInputPacket<'_>,
        client: &dyn IPointerInputClient,
    ) -> Result<WebInputEventResult, &'static str> {
        let payload = packet.Event().AsAny();
        let unhandled = WebInputEventResult::kNotHandled;
        if let Some(pointer) = payload.downcast_ref::<WebPointerEvent>() {
            return Ok(client
                .HandlePointerEvent(PointerPacket {
                    event: pointer.clone(),
                    coalesced: PointerSamples(packet.CoalescedEvents())?,
                    predicted: PointerSamples(packet.PredictedEvents())?,
                })
                .unwrap_or(unhandled));
        }
        let touch = payload
            .downcast_ref::<WebTouchEvent>()
            .ok_or("expected pointer or touch packet")?;
        if touch.GetType() == Type::kTouchScrollStarted {
            let mut event = WebPointerEvent::CreatePointerCausesUaActionEvent(
                PointerType::kUnknown,
                touch.TimeStamp(),
            );
            event.SetQueuedTimeStamp(touch.QueuedTimeStamp());
            return Ok(client
                .HandlePointerEvent(PointerPacket {
                    event,
                    coalesced: Vec::new(),
                    predicted: Vec::new(),
                })
                .unwrap_or(unhandled));
        }
        for point in &touch.touches[..touch.touches_length] {
            if point.state == TouchState::kStateStationary {
                continue;
            }
            let mut event = WebPointerEvent::FromTouch(touch, point);
            event.SetQueuedTimeStamp(touch.QueuedTimeStamp());
            let converted = PointerPacket {
                coalesced: TouchSamples(&event, packet.CoalescedEvents())?,
                predicted: TouchSamples(&event, packet.PredictedEvents())?,
                event,
            };
            if client.HandlePointerEvent(converted).is_none() {
                return Ok(unhandled);
            }
        }
        Ok(client.DispatchBufferedTouchEvents())
    }
}
