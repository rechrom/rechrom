/*
 * Copyright (C) 2006, 2007, 2008, 2009, 2010, 2011 Apple Inc. All rights
 * reserved.
 * Copyright (C) 2006 Alexey Proskuryakov (ap@webkit.org)
 * Copyright (C) 2012 Digia Plc. and/or its subsidiary(-ies)
 *
 * Redistribution and use in source and binary forms, with or without
 * modification, are permitted provided that the following conditions
 * are met:
 * 1. Redistributions of source code must retain the above copyright
 *    notice, this list of conditions and the following disclaimer.
 * 2. Redistributions in binary form must reproduce the above copyright
 *    notice, this list of conditions and the following disclaimer in the
 *    documentation and/or other materials provided with the distribution.
 *
 * THIS SOFTWARE IS PROVIDED BY APPLE COMPUTER, INC. ``AS IS'' AND ANY
 * EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
 * IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
 * PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL APPLE COMPUTER, INC. OR
 * CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
 * EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
 * PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
 * PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY
 * OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
 * (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
 * OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
 */
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/input/event_handler.cc:1689-1749,1782-2182
// The LocalFrame, Document, clock and geometry ports name the original owners;
// all routing, target selection and lifecycle ordering below remain source logic.
use super::*;
use crate::core::input::{
    gesture_manager::GestureEventWithHitTestResults,
    touch_adjustment::{self, TouchAdjustmentCandidateType},
};
use foundation::{gfx, LayoutUnit, PhysicalOffset, PhysicalSize};
use interaction_input::public::common::input::{
    web_gesture_event::WebGestureEvent, web_input_event::Modifiers,
};

type Frame<'scope> = Rc<dyn EventHandlerFrame<'scope> + 'scope>;
pub struct UnboundedGestureTarget<'scope> {
    pub frame: Frame<'scope>,
    pub location: HitTestLocation,
    pub result: HitTestResult,
}
/// Only source leaf operations cross this interface. Frame-chain construction,
/// adjustment policy and hover/mouse transitions are owned by EventHandler.
pub trait EventHandlerGestureTargeting<'scope> {
    fn Now(&self) -> TimeTicks;
    fn InnerNodeFrame(&self, result: &HitTestResult) -> Option<Frame<'scope>>;
    fn NodeFrame(&self, node: &NodeRef) -> Option<Frame<'scope>>;
    fn ParentLocalFrame(&self) -> Option<Frame<'scope>>;
    fn OwnerElement(&self) -> Option<NodeRef>;
    fn HoverElement(&self) -> Option<NodeRef>;
    fn ContentFrameForOwner(&self, node: &NodeRef) -> Option<Frame<'scope>>;
    fn SubframeForActiveUnboundedElement(
        &self,
        point: gfx::PointF,
    ) -> Option<UnboundedGestureTarget<'scope>>;
    fn AdjustmentScales(&self) -> (f32, f32, f32);
    fn IsOverResizer(&self, result: &HitTestResult) -> bool;
    /// Assembles the native candidate/geometry context for this query only.
    /// A Layout loan must not escape through the retained source binding.
    fn FindBestTouchAdjustmentCandidate(
        &self,
        candidate: TouchAdjustmentCandidateType,
        location: &HitTestLocation,
        result: &HitTestResult,
    ) -> Option<(touch_adjustment::NodeRef, gfx::Point)>;
    fn ResolveRectBasedTest(
        &self,
        result: &mut HitTestResult,
        node: &touch_adjustment::NodeRef,
        point: PhysicalOffset,
    ) -> HitTestLocation;
}
fn same_frame<'scope>(
    a: &Frame<'scope>,
    b: &Frame<'scope>,
) -> bool {
    Rc::ptr_eq(&a.Identity(), &b.Identity())
}
fn same_node(a: &Option<NodeRef>, b: &Option<NodeRef>) -> bool {
    SameOptionalNode(a.as_ref(), b.as_ref())
}
impl<'scope> EventHandler {
    // Source: event_handler.cc:1689-1704.
    pub fn HandleGestureEvent(&self, turn: &dyn EventHandlerTurn<'scope>, event: &WebGestureEvent) -> WebInputEventResult {
        debug_assert!(self.Frame(turn).IsLocalRoot());
        debug_assert_ne!(event.FrameScale(), 0.0);
        debug_assert!(!event.IsScrollEvent());
        let targeted = self.TargetGestureEvent(turn, event, false);
        self.HandleTargetedGestureEvent(turn, &targeted)
    }
    // Source: event_handler.cc:1706-1749.
    pub fn HandleTargetedGestureEvent(
        &self, turn: &dyn EventHandlerTurn<'scope>,
        event: &GestureEventWithHitTestResults<HitTestResult>,
    ) -> WebInputEventResult {
        if !self.Frame(turn).HasPage() {
            return WebInputEventResult::kNotHandled;
        }
        debug_assert!(self.Frame(turn).IsLocalRoot());
        debug_assert!(!event.event.IsScrollEvent());
        if event.event.GetType() == Type::kGestureShowPress {
            self.last_show_press_timestamp_
                .set(Some(self.GestureTargeting(turn).Now()));
        }
        if event.event.GetType() == Type::kGestureTap {
            self.UpdateGestureTargetNodeForMouseEvent(turn, event);
        }
        if let Some(target) = self
            .GestureTargeting(turn)
            .SubframeForActiveUnboundedElement(event.event.PositionInRootFrame())
        {
            return target.frame.Handler().HandleGestureEventInFrame(turn, 
                &GestureEventWithHitTestResults {
                    event: event.event.clone(),
                    location: target.location,
                    result: target.result,
                },
            );
        }
        if let Some(frame) = self.GestureTargeting(turn).InnerNodeFrame(&event.result) {
            return frame.Handler().HandleGestureEventInFrame(turn, event);
        }
        self.GestureManager(turn).HandleGestureEventInFrame(event)
    }
    // Source: event_handler.cc:1782-1791.
    pub fn ShouldApplyTouchAdjustment(&self, event: &WebGestureEvent) -> bool {
        crate::core::input::gesture_targeting::ShouldApplyTouchAdjustment(event)
    }
    // Source: event_handler.cc:1793-1797.
    pub fn CacheTouchAdjustmentResult(&self, id: u32, point: gfx::PointF) {
        self.cursor_state_.CacheTouchAdjustmentResult(id, point);
    }
    // Source: event_handler.cc:1799-1824.
    pub fn GestureCorrespondsToAdjustedTouch(&self, event: &WebGestureEvent) -> bool {
        crate::core::input::gesture_targeting::GestureCorrespondsToAdjustedTouch(
            event,
            &self.should_use_touch_event_adjusted_point_,
            self.cursor_state_.TouchAdjustmentUniqueEventId(),
            self.cursor_state_.TouchAdjustmentPoint(),
        )
    }
    // Source: event_handler.cc:1826-1868.
    pub fn BestNodeForHitTestResult(
        &self, turn: &dyn EventHandlerTurn<'scope>,
        candidate: TouchAdjustmentCandidateType,
        location: &HitTestLocation,
        result: &HitTestResult,
    ) -> Option<(touch_adjustment::NodeRef, gfx::Point)> {
        assert!(location.IsRectBasedTest());
        if candidate != TouchAdjustmentCandidateType::kContextMenu
            && (result.GetScrollbar().is_some() || self.GestureTargeting(turn).IsOverResizer(result))
        {
            return None;
        }
        let root = self
            .Frame(turn)
            .HitTesting()
            .ConvertLocationToRoot(location, false);
        let area = root.ToEnclosingRect();
        if area.IsEmpty() {
            return None;
        }
        let bounds = location.BoundingBox();
        let point = location.Point();
        assert!(
            (bounds.X() <= point.left
                && point.left < bounds.Right()
                && bounds.Y() <= point.top
                && point.top < bounds.Bottom())
                || (bounds.Right() == LayoutUnit::Max() && point.left == LayoutUnit::Max())
                || (bounds.Bottom() == LayoutUnit::Max() && point.top == LayoutUnit::Max())
        );
        self.GestureTargeting(turn)
            .FindBestTouchAdjustmentCandidate(candidate, location, result)
    }
    // Source: event_handler.cc:1875-1933.
    pub fn UpdateCrossFrameHoverActiveState(&self, turn: &dyn EventHandlerTurn<'scope>, active: bool, element: Option<NodeRef>) {
        debug_assert!(self.Frame(turn).IsLocalRoot());
        let mut new_chain = Vec::new();
        let mut new_frame = element
            .as_ref()
            .and_then(|n| self.GestureTargeting(turn).NodeFrame(n));
        while let Some(frame) = new_frame {
            if same_frame(&frame, &self.Frame(turn)) {
                break;
            }
            new_chain.push(frame.clone());
            new_frame = frame.Handler().GestureTargeting(turn).ParentLocalFrame();
        }
        let mut old = self.GestureTargeting(turn).HoverElement();
        if !same_node(&element, &old) {
            let mut index = new_chain.len();
            while let Some(node) = old {
                let Some(old_frame) = self.GestureTargeting(turn).ContentFrameForOwner(&node) else {
                    break;
                };
                let new_frame = if index > 0 {
                    index -= 1;
                    Some(&new_chain[index])
                } else {
                    None
                };
                let handler = old_frame.Handler();
                old = handler.GestureTargeting(turn).HoverElement();
                if new_frame.is_none_or(|new| !same_frame(new, &old_frame)) {
                    old_frame
                        .HitTesting()
                        .UpdateHoverActiveState(active, true, None);
                }
            }
        }
        self.Frame(turn)
            .HitTesting()
            .UpdateHoverActiveState(active, true, element);
    }
    // Source: event_handler.cc:1938-2026.
    pub fn UpdateGestureTargetNodeForMouseEvent(&self, turn: &dyn EventHandlerTurn<'scope>, event: &GestureEventWithHitTestResults<HitTestResult>) {
        debug_assert!(self.Frame(turn).IsLocalRoot());
        let mut entered = Vec::new();
        let mut frame = self.GestureTargeting(turn).InnerNodeFrame(&event.result);
        while let Some(current) = frame {
            entered.push(current.clone());
            frame = current.Handler().GestureTargeting(turn).ParentLocalFrame();
        }
        let mut index = entered.len();
        let mut exited = Vec::new();
        let mut frame = Some(self.Frame(turn).clone());
        while let Some(current) = frame {
            let handler = current.Handler();
            let Some(node) = handler.MouseEventManager(turn).GetElementUnderMouse() else {
                break;
            };
            let next = handler.GestureTargeting(turn).ContentFrameForOwner(&node);
            if !exited.is_empty() {
                exited.push(current.clone());
            } else if index == 0 || !same_frame(&current, &entered[index - 1]) {
                exited.push(current.clone());
            } else if next.is_some() && index != 0 {
                index -= 1;
            }
            frame = next;
        }
        let mouse = WebMouseEvent::FromGesture(
            Type::kMouseMove,
            &event.event,
            Button::kNoButton,
            0,
            event.event.GetModifiers() | Modifiers::kIsCompatibilityEventForTouch as i32,
            event.event.TimeStamp(),
            PointerId::default(),
        );
        for frame in exited.into_iter().rev() {
            frame
                .Handler()
                .MouseEventManager(turn)
                .SetElementUnderMouse(self.EffectiveMouseEventTargetElement(turn, None), &mouse);
        }
        while index != 0 {
            index -= 1;
            let target = entered[index].Handler();
            if let Some(parent) = target.GestureTargeting(turn).ParentLocalFrame() {
                parent.Handler().MouseEventManager(turn).SetElementUnderMouse(
                    self.EffectiveMouseEventTargetElement(turn, target.GestureTargeting(turn).OwnerElement()),
                    &mouse,
                );
            }
        }
    }
    // Source: event_handler.cc:2028-2075.
    pub fn TargetGestureEvent(
        &self, turn: &dyn EventHandlerTurn<'scope>,
        event: &WebGestureEvent,
        read_only: bool,
    ) -> GestureEventWithHitTestResults<HitTestResult> {
        debug_assert!(self.Frame(turn).IsLocalRoot());
        debug_assert!(!event.IsScrollEvent());
        match crate::core::input::gesture_targeting::TargetGestureEvent(
            &SourceGestureQuery(self, turn),
            event,
            read_only,
        ) {
            Ok(targeted) => targeted,
            Err(impossible) => match impossible {},
        }
    }
    // Source: event_handler.cc:2077-2145.
    pub fn HitTestResultForGestureEvent(
        &self, turn: &dyn EventHandlerTurn<'scope>,
        event: &WebGestureEvent,
        hit_type: u32,
    ) -> GestureEventWithHitTestResults<HitTestResult> {
        match crate::core::input::gesture_targeting::HitTestResultForGestureEvent(
            &SourceGestureQuery(self, turn),
            event,
            hit_type,
        ) {
            Ok(result) => result,
            Err(impossible) => match impossible {},
        }
    }
    // Source: event_handler.cc:2146-2182.
    pub fn ApplyTouchAdjustment(
        &self, turn: &dyn EventHandlerTurn<'scope>,
        event: &mut WebGestureEvent,
        location: &mut HitTestLocation,
        result: &mut HitTestResult,
    ) {
        let candidate = match event.GetType() {
            Type::kGestureTap
            | Type::kGestureTapUnconfirmed
            | Type::kGestureTapDown
            | Type::kGestureShowPress => TouchAdjustmentCandidateType::kClickable,
            Type::kGestureShortPress
            | Type::kGestureLongPress
            | Type::kGestureLongTap
            | Type::kGestureTwoFingerTap => TouchAdjustmentCandidateType::kContextMenu,
            _ => panic!("touch adjustment requires a tap or press gesture"),
        };
        if let Some((node, point)) = self.BestNodeForHitTestResult(turn, candidate, location, result) {
            let local = self
                .Frame(turn)
                .HitTesting()
                .ConvertLocationFromRoot(&HitTestLocation::FromPoint(point));
            debug_assert!(location.ContainsPoint(*local.TransformedPoint()));
            debug_assert!(location.IsRectBasedTest());
            *location = self
                .GestureTargeting(turn)
                .ResolveRectBasedTest(result, &node, *local.Point());
            event.ApplyTouchAdjustment(gfx::PointF::new(point.x() as f32, point.y() as f32));
        }
    }
}
impl<'scope>
    crate::core::input::gesture_targeting::GestureTargetingQuery<HitTestResult>
    for SourceGestureQuery<'_, 'scope>
{
    fn HitTypeForGesture(&self, kind: Type) -> u32 {
        self.0.GestureManager(self.1).GetHitTypeForGestureType(kind)
    }
    fn Now(&self) -> TimeTicks {
        self.0.GestureTargeting(self.1).Now()
    }
    fn LastShowPressTimestamp(&self) -> Option<TimeTicks> {
        self.0.last_show_press_timestamp_.get()
    }
    fn UpdateHoverActiveState(&self, active: bool, result: &HitTestResult) {
        self.0
            .UpdateCrossFrameHoverActiveState(self.1, active, result.InnerPossiblyPseudoElement().cloned());
    }
    fn DeferTapActiveState(&self, result: &HitTestResult, delay: u64) -> Result<(), Self::Error> {
        self.0
            .last_deferred_tap_element_
            .replace(result.InnerElement().cloned());
        self.0
            .active_interval_timer_
            .StartOneShotMicroseconds(delay);
        Ok(())
    }
}

struct SourceGestureQuery<'a, 'scope>(&'a EventHandler, &'a dyn EventHandlerTurn<'scope>);
impl<'scope> crate::core::input::gesture_targeting::GestureTargetQuery<HitTestResult>
    for SourceGestureQuery<'_, 'scope>
{
    type Error = std::convert::Infallible;
    fn ShouldApplyTouchAdjustment(&self, event: &WebGestureEvent) -> bool {
        self.0.ShouldApplyTouchAdjustment(event)
    }
    fn GestureCorrespondsToAdjustedTouch(&self, event: &WebGestureEvent) -> bool {
        self.0.GestureCorrespondsToAdjustedTouch(event)
    }
    fn AdjustedTouchPoint(&self) -> gfx::PointF {
        self.0.cursor_state_.touch_adjustment_point_.get()
    }
    fn HitTestRectSize(&self, width: f32, height: f32) -> PhysicalSize {
        let (device, inspector, page) = self.0.GestureTargeting(self.1).AdjustmentScales();
        touch_adjustment::GetHitTestRectForAdjustment(
            PhysicalSize::new(LayoutUnit::from_f32(width), LayoutUnit::from_f32(height)),
            device,
            inspector,
            page,
        )
    }
    fn HitTest(&self, location: HitTestLocation, bits: u32) -> Result<HitTestResult, Self::Error> {
        Ok(self
            .0
            .Frame(self.1)
            .LocalFrameRoot()
            .Handler()
            .HitTestResultAtLocation(self.1, &location, bits, false))
    }
    fn BestNodeForHitTestResult(
        &self,
        candidate: TouchAdjustmentCandidateType,
        location: &HitTestLocation,
        result: &HitTestResult,
    ) -> Result<Option<gfx::Point>, Self::Error> {
        Ok(self
            .0
            .BestNodeForHitTestResult(self.1, candidate, location, result)
            .map(|(_, point)| point))
    }
}
