//! Window placement routing for typed input. Pages remain independent domains;
//! retained targets are document identities, never Page/DOM/rendering owners.
use crate::controller::page_presentation::Document;
use interaction::input_events::web::{GestureDevice, WebGestureEvent, Type, Phase};
use interaction::input_events::{
    InputEvent, KeyEvent, KeyEventType, MouseEvent, MouseEventType, Offset, PointerEvent, PointerEventType,
    TouchArbitration, TouchArbitrationChange, TouchEvent, TouchEventType, TouchPointState, WheelEvent,
};
use interaction::mutation::{DragOperation, DragTargetAction};
use platform::host::drag::{Phase as DragPhase, Target};
use std::sync::{atomic::Ordering, Arc};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SurfaceRoute {
    pub document: Document,
    pub origin: Offset,
}

impl SurfaceRoute {
    pub(super) fn local(&self, point: Offset) -> Offset {
        Offset {
            x: point.x - self.origin.x,
            y: point.y - self.origin.y,
        }
    }

    fn translate(self, input: &mut InputEvent) {
        if self.origin == Offset::default() {
            return;
        }
        match input {
            InputEvent::Wheel(event) => event.position = self.local(event.position),
            InputEvent::Pointer(event) => TranslatePointer(event, self.origin),
            InputEvent::Touch(event) => TranslateTouch(event, self.origin),
            InputEvent::Gesture(event) => TranslateGesture(event, self.origin),
            _ => unreachable!(),
        }
    }
}

#[derive(Default)]
pub(crate) struct InputSurfaceRouting {
    page_clients: HashMap<Document, browser::page::PageChromeState>,
    autoscroll: HashMap<Document, AutoscrollHostState>,
    pointer_contacts: HashMap<(u8, u32), SurfaceRoute>,
    pointer_hover: HashMap<(u8, u32), SurfaceRoute>,
    touch_target: Option<(u32, SurfaceRoute)>,
    before_down: Option<TouchArbitrationChange>,
    active_touches: usize,
    touchscreen_targets: HashMap<u32, SurfaceRoute>,
    touchscreen_gesture_target: Option<SurfaceRoute>,
    touchpad_gesture_target: Option<SurfaceRoute>,
    last_fling_target: Option<SurfaceRoute>,
    wheel_target: Option<SurfaceRoute>,
    mouse_hover: Option<Document>,
    widget_mouse_capture: Option<SurfaceRoute>,
    last_mouse_down_target: Option<SurfaceRoute>,
    mouse_buttons: u16,
    keyboard_origin: Option<(Document, std::time::Instant)>,
}
#[derive(Default)]
struct AutoscrollHostState {
    selection_active: bool,
    ended: bool,
    middle_click:
        interaction::input_events::router::MiddleClickAutoscroll,
}

impl InputSurfaceRouting {
    /// Only an unlatched sequence needs a new RenderWidget target. In
    /// particular a move, extra finger or touch release stays on the impl
    /// input path even if the contact has crossed another HTML control.
    pub fn HitTestPoint(&self, input: &InputEvent) -> Option<Offset> {
        match input {
            InputEvent::Touch(e)
                if e.r#type == TouchEventType::kStart && self.active_touches == 0 =>
            {
                e.points.first().map(|point| point.position)
            }
            InputEvent::Pointer(e)
                if e.r#type != PointerEventType::kLeave
                    && !self
                        .pointer_contacts
                        .contains_key(&(e.pointer_type as u8, e.pointer_id)) =>
            {
                Some(e.position)
            }
            InputEvent::Mouse(e)
                if e.r#type != MouseEventType::kLeave
                    && (self.widget_mouse_capture.is_none()
                        || e.r#type == MouseEventType::kUp
                        || (e.r#type == MouseEventType::kMove && e.buttons == 0)
                        || (e.r#type == MouseEventType::kDown && self.mouse_buttons == 0)) =>
            {
                Some(e.position)
            }
            InputEvent::Wheel(e) if Self::BeginsWheel(e) => Some(e.position),
            InputEvent::Gesture(e) => {
                let needs_hit = match e.SourceDevice() {
                    GestureDevice::kTouchscreen => {
                        e.unique_touch_event_id == 0
                            || (e.GetType() == Type::kGestureTapDown
                                && !self
                                    .touchscreen_targets
                                    .contains_key(&e.unique_touch_event_id))
                    }
                    GestureDevice::kTouchpad => matches!(
                        e.GetType(),
                        Type::kGesturePinchBegin
                            | Type::kGestureDoubleTap
                            | Type::kGestureFlingCancel
                    ),
                    _ => false,
                };
                needs_hit.then(|| {
                    let point = e.PositionInRootFrame();
                    Offset {
                        x: point.x().into(),
                        y: point.y().into(),
                    }
                })
            }
            _ => None,
        }
    }

    /// Resolve the target in window coordinates before localizing the
    /// packet, including coalesced and predicted samples.
    pub(super) fn Route(
        &mut self,
        input: &mut InputEvent,
        hit: Option<SurfaceRoute>,
    ) -> Option<(SurfaceRoute, Option<TouchArbitrationChange>)> {
        let (target, initial) = match input {
            InputEvent::Wheel(event) => (self.Wheel(event, hit), None),
            InputEvent::Pointer(event) => (self.Pointer(event, hit), None),
            InputEvent::Touch(event) => self.Touch(event, hit),
            InputEvent::Gesture(event) => (self.Gesture(event, hit), None),
            _ => return None,
        };
        let route = target?;
        route.translate(input);
        Some((route, initial))
    }

    /// RawKeyDown and its native Char belong to the same originating widget,
    /// even if that key changes embedding focus. Retain only identity/time;
    /// the Page's WidgetKeyboardState owns all handled/keypress policy.
    pub fn Keyboard(&mut self, event: &KeyEvent, current: Option<Document>) -> Option<Document> {
        match event.r#type {
            KeyEventType::kDown => {
                self.keyboard_origin = current.zip(event.timestamp);
                current
            }
            KeyEventType::kUp => {
                self.keyboard_origin = None;
                current
            }
            KeyEventType::kChar => {
                let origin = self.keyboard_origin.take();
                match origin {
                    Some((document, timestamp)) if event.timestamp == Some(timestamp) => {
                        Some(document)
                    }
                    _ if event.is_standalone_char => current,
                    _ => None,
                }
            }
        }
    }
    /// Shared native/headless ChromeClient consumer. The Document generation
    /// prevents a replaced Page from updating its successor's host state.
    pub fn PageClientEffect(
        &mut self,
        document: Document,
        effect: browser::page::EventHandlerChromeEffect,
    ) {
        self.page_clients.entry(document).or_default().Apply(effect);
    }

    pub fn PageClientState(&self, document: Document) -> Option<&browser::page::PageChromeState> {
        self.page_clients.get(&document)
    }

    // RenderWidgetHostInputEventRouter::SendMouseEnterOrLeaveEvents.
    // Retain the generation, not the position. A layout change can move the
    // widget without leaving it. The old widget receives exactly one leave.
    pub fn UpdateMouseHover(&mut self, target: Option<Document>) -> Option<Document> {
        let previous = std::mem::replace(&mut self.mouse_hover, target);
        previous.filter(|&document| Some(document) != target)
    }

    pub fn OwnsCursor(&self, document: Document) -> bool {
        self.mouse_hover == Some(document)
    }

    // Source components/input/render_widget_host_input_event_router.cc and
    // SetMouseCaptureTargetValidation: capture is accepted only from the most
    // recent mouse-down target, and mouse-up synchronously clears both owners.
    pub(super) fn MouseTarget(
        &mut self,
        event: &MouseEvent,
        hit: Option<SurfaceRoute>,
        picker: Option<Document>,
    ) -> Option<SurfaceRoute> {
        let pressed = self.last_mouse_down_target;
        let target = self.CapturedMouseTarget(event).or(hit);
        if event.r#type == MouseEventType::kDown {
            if let Some(route) = target {
                self.last_mouse_down_target = Some(route);
                self.mouse_buttons = event.buttons | event.button.ButtonsMask();
            }
        } else if let Some(picker) = picker {
            // A drag across a select popup boundary stays with its initial
            // widget in either direction. An outside press cannot pick a row.
            if (event.r#type == MouseEventType::kUp || event.buttons != 0)
                && (pressed.is_some_and(|r| r.document == picker)
                    || target.is_some_and(|r| r.document == picker))
            {
                return pressed;
            }
        }
        target
    }

    pub fn CaptureMouseEventsToWidget(&mut self, route: SurfaceRoute, capture: bool) {
        if capture {
            if self.mouse_buttons != 0
                && self
                    .last_mouse_down_target
                    .is_some_and(|target| target.document == route.document)
            {
                self.widget_mouse_capture = Some(route);
            }
        } else if self
            .widget_mouse_capture
            .is_some_and(|current| current.document == route.document)
        {
            self.widget_mouse_capture = None;
        }
    }
    fn CapturedMouseTarget(&mut self, event: &MouseEvent) -> Option<SurfaceRoute> {
        if event.r#type == MouseEventType::kUp {
            self.mouse_buttons = event.buttons;
            self.last_mouse_down_target = None;
            return self.widget_mouse_capture.take();
        }
        if event.r#type == MouseEventType::kMove && event.buttons == 0 {
            // Blink treats a no-button move as recovery from a lost native up.
            self.mouse_buttons = 0;
            self.last_mouse_down_target = None;
            self.widget_mouse_capture = None;
            return None;
        }
        if event.r#type == MouseEventType::kDown && self.mouse_buttons == 0 {
            // A fresh native press starts with hit testing. An asynchronous
            // capture effect from the completed sequence must not turn this
            // press into a continuation of the previous widget's sequence.
            self.last_mouse_down_target = None;
            self.widget_mouse_capture = None;
            return None;
        }
        if event.buttons != 0 {
            self.mouse_buttons = event.buttons;
        }
        (event.buttons != 0)
            .then_some(self.widget_mouse_capture)
            .flatten()
    }
    pub fn ReleaseMouseCapture(&mut self) {
        self.widget_mouse_capture = None;
    }
    fn BeginsWheel(event: &WheelEvent) -> bool {
        let phase = event.phase.ToWebPhase();
        phase == Phase::kPhaseBegan || phase == Phase::kPhaseMayBegin
    }

    // Source render_widget_host_input_event_router.cc:769-828,1836-1856.
    fn Wheel(&mut self, event: &WheelEvent, hit: Option<SurfaceRoute>) -> Option<SurfaceRoute> {
        // MouseWheelPhaseHandler has already normalized phase-less native
        // samples into the canonical Blink phase carried by `event.phase`.
        // Routing from the raw Cocoa phase loses that synthesized Began (the
        // raw value remains zero), so no surface is ever latched for ordinary
        // mouse wheels. Chromium's router consumes the post-handler event.
        let phase = event.phase.ToWebPhase().0;
        let momentum = event
            .native
            .map_or(0, |native| native.momentum_phase as u32);
        if Self::BeginsWheel(event) {
            self.wheel_target = hit;
        }
        let target = self.wheel_target;
        if phase == Phase::kPhaseEnded.0 || momentum == Phase::kPhaseEnded.0 {
            self.wheel_target = None;
        }
        target
    }
    // WidgetInputHandlerHost::SetAutoscrollSelectionActiveInMainFrame and
    // ChromeClient::AutoscrollEnd share this document-generation routing owner.
    pub fn Autoscroll(
        &mut self,
        document: Document,
        effect: interaction::embedder::event_handler::AutoscrollHostEffect,
    ) -> Vec<WebGestureEvent> {
        use interaction::embedder::event_handler::AutoscrollHostEffect;
        let state = self.autoscroll.entry(document).or_default();
        let now = interaction::input_events::HostEventClock::TimeForInstant(
            std::time::Instant::now(),
        );
        match effect {
            AutoscrollHostEffect::AutoscrollSelectionActive(active) => {
                state.selection_active = active;
                Vec::new()
            }
            AutoscrollHostEffect::AutoscrollStart { position } => {
                state.middle_click.Start(position);
                state.ended = false;
                Vec::new()
            }
            AutoscrollHostEffect::AutoscrollFling { velocity } => {
                state.middle_click.Fling(velocity, now)
            }
            AutoscrollHostEffect::AutoscrollEnd => {
                state.ended = true;
                state.middle_click.End(now)
            }
        }
    }
    fn Pointer(
        &mut self,
        event: &PointerEvent,
        hit: Option<SurfaceRoute>,
    ) -> Option<SurfaceRoute> {
        let key = (event.pointer_type as u8, event.pointer_id);
        let route = self.pointer_contacts.get(&key).copied().or_else(|| {
            if event.r#type == PointerEventType::kLeave {
                self.pointer_hover.get(&key).copied()
            } else {
                hit
            }
        });
        if let Some(route) = route {
            if event.r#type == PointerEventType::kDown {
                self.pointer_contacts.insert(key, route);
            }
            if event.r#type != PointerEventType::kLeave {
                self.pointer_hover.insert(key, route);
            }
        }
        if matches!(
            event.r#type,
            PointerEventType::kUp | PointerEventType::kCancel
        ) {
            self.pointer_contacts.remove(&key);
        }
        if matches!(
            event.r#type,
            PointerEventType::kLeave | PointerEventType::kCancel
        ) || (event.r#type == PointerEventType::kUp && !event.hovering)
        {
            self.pointer_hover.remove(&key);
        }
        route
    }

    // Only the down event can identify the target. Hold at most one
    // pre-down decision and consume it even if the next hit misses.
    pub fn TouchArbitrationChanged(&mut self, change: TouchArbitrationChange) -> Option<SurfaceRoute> {
        if change.start_id == 0 {
            return None;
        }
        if self.active_touches != 0 {
            let (start_id, target) = self.touch_target?;
            return (start_id == change.start_id).then_some(target);
        }
        match change.state {
            TouchArbitration::Pending => self.before_down = Some(change),
            TouchArbitration::GrantQueued | TouchArbitration::Granted => {
                if self.before_down.is_some_and(|p| p.start_id == change.start_id) {
                    self.before_down = None;
                }
            }
        }
        None
    }

    // Source components/input/render_widget_host_input_event_router.h:428,468;
    // .cc:902-1009. The initial hit owns the complete native touch sequence.
    fn Touch(
        &mut self,
        event: &TouchEvent,
        hit: Option<SurfaceRoute>,
    ) -> (Option<SurfaceRoute>, Option<TouchArbitrationChange>) {
        let mut initial = None;
        if event.r#type == TouchEventType::kStart {
            let pressed = event
                .points
                .iter()
                .filter(|point| point.state == TouchPointState::kPressed)
                .count();
            if self.active_touches == 0 {
                initial = self.before_down.take()
                    .filter(|p| p.start_id == event.unique_touch_event_id);
                self.touch_target = hit.map(|target| (event.unique_touch_event_id, target));
                self.active_touches = pressed;
                if event.unique_touch_event_id != 0 {
                    if let Some(route) = hit {
                        self.touchscreen_targets
                            .insert(event.unique_touch_event_id, route);
                    }
                }
            } else {
                self.active_touches = self.active_touches.saturating_add(pressed);
            }
        }
        let route = self.touch_target.map(|(_, target)| target);
        if matches!(event.r#type, TouchEventType::kEnd | TouchEventType::kCancel) {
            let ended = event
                .points
                .iter()
                .filter(|point| {
                    matches!(
                        point.state,
                        TouchPointState::kReleased | TouchPointState::kCancelled
                    )
                })
                .count();
            self.active_touches = self.active_touches.saturating_sub(ended);
            if self.active_touches == 0 {
                self.touch_target = None;
                self.before_down = None;
            }
        }
        (route, initial)
    }

    // Source render_widget_host_input_event_router.cc:1655-1785,1805-1903.
    fn Gesture(
        &mut self,
        event: &WebGestureEvent,
        hit: Option<SurfaceRoute>,
    ) -> Option<SurfaceRoute> {
        match event.SourceDevice() {
            GestureDevice::kTouchscreen => {
                if event.GetType() == Type::kGestureFlingCancel && self.last_fling_target.is_some()
                {
                    return self.last_fling_target;
                }
                if event.unique_touch_event_id == 0 {
                    self.touchscreen_gesture_target = hit;
                } else if event.GetType() == Type::kGestureTapDown {
                    self.touchscreen_gesture_target = self
                        .touchscreen_targets
                        .remove(&event.unique_touch_event_id)
                        .or(hit);
                }
                let route = self.touchscreen_gesture_target;
                if event.GetType() == Type::kGestureFlingStart {
                    self.last_fling_target = route;
                }
                if matches!(
                    event.GetType(),
                    Type::kGestureTap
                        | Type::kGestureLongTap
                        | Type::kGestureDoubleTap
                        | Type::kGestureTwoFingerTap
                        | Type::kGestureScrollEnd
                        | Type::kGestureFlingStart
                ) {
                    self.touchscreen_gesture_target = None;
                }
                route
            }
            GestureDevice::kTouchpad => {
                if event.GetType() == Type::kGestureFlingStart {
                    self.last_fling_target = self.wheel_target;
                    return self.wheel_target;
                }
                if event.GetType() == Type::kGestureFlingCancel {
                    return self.last_fling_target.or(hit);
                }
                if matches!(
                    event.GetType(),
                    Type::kGesturePinchBegin | Type::kGestureDoubleTap
                ) {
                    self.touchpad_gesture_target = hit;
                }
                let route = self.touchpad_gesture_target;
                if matches!(
                    event.GetType(),
                    Type::kGesturePinchEnd | Type::kGestureDoubleTap
                ) {
                    self.touchpad_gesture_target = None;
                }
                route
            }
            // Scrollbar/autoscroll gestures already have a Page target and
            // enter that Page's typed handle, rather than a window hit test.
            _ => None,
        }
    }

    pub fn HandledTouchStartOrFirstTouchMove(&mut self, document: Document, id: u32) {
        if self
            .touchscreen_targets
            .get(&id)
            .is_some_and(|route| route.document == document)
        {
            self.touchscreen_targets.remove(&id);
        }
    }

    // A hidden tab or detached mount can return with the same DOM. Clear
    // its :hover state while the old widget is still reachable.
    pub(super) fn SurfaceHidden(&mut self, page: &super::page::Handle) {
        if self.OwnsCursor(page.document) {
            page.mouse_leave(0, std::time::Instant::now());
        }
        self.SurfaceRemoved(page.document);
    }

    // Source render_widget_host_input_event_router.cc:394-420. A removed or
    // unembedded target cannot redirect a continuation into another Page.
    pub fn SurfaceRemoved(&mut self, document: Document) {
        // A pending keyboard origin remains a tombstone until Char/KeyUp/new
        // RawKeyDown. The embedding drops delivery when that exact Document
        // has disappeared; it must never redirect Char into a successor Page.
        self.page_clients.remove(&document);
        if self.OwnsCursor(document) {
            self.mouse_hover = None;
        }
        if self
            .widget_mouse_capture
            .is_some_and(|route| route.document == document)
        {
            self.widget_mouse_capture = None;
        }
        if self
            .last_mouse_down_target
            .is_some_and(|route| route.document == document)
        {
            self.last_mouse_down_target = None;
            self.mouse_buttons = 0;
        }
        if self
            .wheel_target
            .is_some_and(|target| target.document == document)
        {
            self.wheel_target = None;
        }
        self.autoscroll.remove(&document);
        self.pointer_contacts
            .retain(|_, target| target.document != document);
        self.pointer_hover
            .retain(|_, target| target.document != document);
        self.touchscreen_targets
            .retain(|_, target| target.document != document);
        if self
            .touch_target
            .is_some_and(|(_, target)| target.document == document)
        {
            self.touch_target = None;
            self.active_touches = 0;
        }
        if self
            .touchscreen_gesture_target
            .is_some_and(|target| target.document == document)
        {
            self.touchscreen_gesture_target = None;
        }
        if self
            .touchpad_gesture_target
            .is_some_and(|target| target.document == document)
        {
            self.touchpad_gesture_target = None;
        }
        if self
            .last_fling_target
            .is_some_and(|target| target.document == document)
        {
            self.last_fling_target = None;
        }
    }
}

fn TranslatePointer(event: &mut PointerEvent, origin: Offset) {
    event.position.x -= origin.x;
    event.position.y -= origin.y;
    for sample in &mut event.coalesced {
        TranslatePointer(sample, origin);
    }
    for sample in &mut event.predicted {
        TranslatePointer(sample, origin);
    }
}
fn TranslateTouch(event: &mut TouchEvent, origin: Offset) {
    for point in &mut event.points {
        point.position.x -= origin.x;
        point.position.y -= origin.y;
    }
    for sample in &mut event.coalesced {
        TranslateTouch(sample, origin);
    }
    for sample in &mut event.predicted {
        TranslateTouch(sample, origin);
    }
}
fn TranslateGesture(event: &mut WebGestureEvent, origin: Offset) {
    let point = event.PositionInWidget();
    let scale = event.FrameScale();
    event.SetPositionInWidget(gfx::PointF::new(
        point.x() - origin.x as f32 * scale,
        point.y() - origin.y as f32 * scale,
    ));
}

/// One native drop session can cross several widgets. Retain the most
/// recent packet so a replacement Enter can release the previous widget.
pub(super) struct NativeDropRoute {
    data: Arc<interaction::embedder::drag::WebDragData>,
    route: Option<SurfaceRoute>,
    last: Target,
}

impl NativeDropRoute {
    pub fn dispatch(
        previous: Option<Self>,
        target: Target,
        hit: Option<SurfaceRoute>,
        send: impl Fn(Document, Target, DragTargetAction),
    ) -> Option<Self> {
        // Each request publishes a new feedback token before the Page sees it.
        let dispatch = |route: SurfaceRoute, packet: Target, action| {
            let mut packet = packet.for_request();
            packet.position.0 -= route.origin.x as f32;
            packet.position.1 -= route.origin.y as f32;
            send(route.document, packet, action);
        };
        let (data, old) = match (target.phase, previous) {
            (DragPhase::Enter, previous) => {
                if let Some(Self {
                    route: Some(route),
                    last,
                    ..
                }) = previous
                {
                    dispatch(route, last, DragTargetAction::Leave);
                }
                let Some(data) = target.data.clone() else {
                    target.operation.store(0, Ordering::Release);
                    return None;
                };
                (data, None)
            }
            (_, Some(session)) => (session.data, session.route),
            (_, None) => {
                target.operation.store(0, Ordering::Release);
                return None;
            }
        };
        if target.phase == DragPhase::Leave {
            if let Some(route) = old {
                dispatch(route, target, DragTargetAction::Leave);
            }
            return None;
        }
        let source_operations = target.source_operations;
        if old != hit {
            if let Some(route) = old {
                dispatch(route, target.clone(), DragTargetAction::Leave);
            }
            if let Some(route) = hit {
                let enter = DragTargetAction::Enter {
                    data: data.clone(),
                    source_operations,
                };
                dispatch(route, target.clone(), enter);
            }
        } else if target.phase == DragPhase::Over {
            if let Some(route) = hit {
                dispatch(
                    route,
                    target.clone(),
                    DragTargetAction::Update { source_operations },
                );
            }
        }
        if target.phase == DragPhase::Drop {
            let route = hit?;
            let operation = match target.operation.load(Ordering::Acquire) {
                1 => DragOperation::Copy,
                2 => DragOperation::Link,
                16 => DragOperation::Move,
                _ => DragOperation::None,
            };
            dispatch(route, target, DragTargetAction::Drop { operation });
            return None;
        }
        Some(Self {
            data,
            route: hit,
            last: target,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arbitration_follows_the_initial_touch_and_expires_with_its_target() {
        let mut routes = InputSurfaceRouting::default();
        let target = SurfaceRoute { document: (7, 2), origin: Offset::default() };
        let down = |id| TouchEvent {
            unique_touch_event_id: id,
            r#type: TouchEventType::kStart,
            points: vec![interaction::input_events::TouchPoint {
                state: TouchPointState::kPressed,
                ..Default::default()
            }],
            ..Default::default()
        };
        let pending = TouchArbitrationChange {
            start_id: 1,
            state: TouchArbitration::Pending,
            time: std::time::Instant::now(),
        };
        let grant = TouchArbitrationChange { state: TouchArbitration::Granted, ..pending };
        assert_eq!(routes.TouchArbitrationChanged(pending), None);
        assert_eq!(routes.Touch(&down(1), Some(target)), (Some(target), Some(pending)));
        assert_eq!(routes.TouchArbitrationChanged(grant), Some(target));
        routes.SurfaceRemoved(target.document);
        assert_eq!(routes.TouchArbitrationChanged(pending), None);
        assert_eq!(routes.Touch(&down(2), Some(target)), (Some(target), None));
        assert_eq!(routes.TouchArbitrationChanged(grant), None);
    }

    #[test]
    fn only_first_contact_selects_a_widget_and_all_samples_keep_their_clock() {
        use interaction::input_events::TouchPoint;
        let mut router = InputSurfaceRouting::default();
        let target = SurfaceRoute {
            document: (4, 1),
            origin: Offset { x: 72., y: 80. },
        };
        let sample = |time, kind, state| TouchEvent {
            r#type: kind,
            sample_time: Some(time),
            points: vec![TouchPoint {
                position: Offset { x: 126., y: 202. },
                state,
                ..Default::default()
            }],
            ..Default::default()
        };
        let down = sample(1., TouchEventType::kStart, TouchPointState::kPressed);
        assert_eq!(
            router.HitTestPoint(&InputEvent::Touch(down.clone())),
            Some(down.points[0].position)
        );
        router.Touch(&down, Some(target));
        assert_eq!(router.HitTestPoint(&InputEvent::Touch(down.clone())), None);
        let mut moved = sample(2., TouchEventType::kMove, TouchPointState::kMoved);
        moved
            .coalesced
            .push(sample(1.5, TouchEventType::kMove, TouchPointState::kMoved));
        moved
            .predicted
            .push(sample(2.5, TouchEventType::kMove, TouchPointState::kMoved));
        assert_eq!(router.HitTestPoint(&InputEvent::Touch(moved.clone())), None);
        let mut input = InputEvent::Touch(moved);
        assert_eq!(router.Route(&mut input, None).unwrap().0, target);
        let InputEvent::Touch(moved) = input else { unreachable!() };
        for (point, time) in [
            (&moved, 2.),
            (&moved.coalesced[0], 1.5),
            (&moved.predicted[0], 2.5),
        ] {
            assert_eq!(point.points[0].position, Offset { x: 54., y: 122. });
            assert_eq!(point.sample_time, Some(time));
        }
        let up = sample(3., TouchEventType::kEnd, TouchPointState::kReleased);
        assert_eq!(router.Touch(&up, None).0, Some(target));
        assert!(router.HitTestPoint(&InputEvent::Touch(down)).is_some());
    }

    #[test]
    fn raw_char_routing_preserves_widget_identity_across_focus_and_removal() {
        let origin = (u64::MAX, 1);
        let next = (7, 2);
        let now = std::time::Instant::now();
        let mut raw = KeyEvent {
            r#type: KeyEventType::kDown,
            timestamp: Some(now),
            ..Default::default()
        };
        let mut character = raw.clone();
        character.r#type = KeyEventType::kChar;
        let mut routes = InputSurfaceRouting::default();
        assert_eq!(routes.Keyboard(&raw, Some(origin)), Some(origin));
        routes.SurfaceRemoved(origin);
        // Returning the original identity lets the embedding drop a removed
        // producer rather than accidentally selecting the newly focused Page.
        assert_eq!(routes.Keyboard(&character, Some(next)), Some(origin));
        assert_eq!(routes.Keyboard(&character, Some(next)), None);
        assert_eq!(routes.Keyboard(&raw, Some(origin)), Some(origin));
        character.timestamp = Some(now + std::time::Duration::from_millis(1));
        assert_eq!(routes.Keyboard(&character, Some(next)), None);
        character.is_standalone_char = true;
        assert_eq!(routes.Keyboard(&character, Some(next)), Some(next));
        assert_eq!(routes.Keyboard(&raw, Some(origin)), Some(origin));
        raw.r#type = KeyEventType::kUp;
        assert_eq!(routes.Keyboard(&raw, Some(next)), Some(next));
        character.is_standalone_char = false;
        character.timestamp = Some(now);
        assert_eq!(routes.Keyboard(&character, Some(next)), None);
    }

    #[test]
    fn phase_less_native_wheel_latches_from_normalized_begin() {
        let route = SurfaceRoute {
            document: (7, 3),
            origin: Offset { x: 4.0, y: 8.0 },
        };
        let event = WheelEvent {
            phase: interaction::input_events::WheelPhase::kBegan,
            native: Some(interaction::input_events::WheelMetadata {
                timestamp_seconds: 1.0,
                phase: 0,
                momentum_phase: 0,
            }),
            ..Default::default()
        };
        let mut routes = InputSurfaceRouting::default();

        let mut input = InputEvent::Wheel(event);
        assert_eq!(routes.Route(&mut input, Some(route)), Some((route, None)));
        let InputEvent::Wheel(wheel) = input else { unreachable!() };
        assert_eq!(wheel.position, Offset { x: -4.0, y: -8.0 });
    }

    #[test]
    fn late_cursor_updates_cannot_follow_a_replaced_document() {
        let mut routes = InputSurfaceRouting::default();
        let old = (7, 1);
        let current = (7, 2);
        assert_eq!(routes.UpdateMouseHover(Some(old)), None);
        assert_eq!(routes.UpdateMouseHover(Some(old)), None);
        assert_eq!(routes.UpdateMouseHover(Some(current)), Some(old));
        assert!(!routes.OwnsCursor(old));
        routes.SurfaceRemoved(old);
        assert!(routes.OwnsCursor(current));
        routes.SurfaceRemoved(current);
        assert!(!routes.OwnsCursor(current));
        assert_eq!(routes.UpdateMouseHover(None), None);
    }

    #[test]
    fn crossing_a_picker_during_a_drag_keeps_the_press_owner() {
        let owner = SurfaceRoute { document: (3, 1), origin: Offset::default() };
        let popup = SurfaceRoute { document: (4, 1), origin: Offset { x: 0., y: 52. } };
        let picker = Some(popup.document);
        let mut routes = InputSurfaceRouting::default();
        let down = MouseEvent { r#type: MouseEventType::kDown, buttons: 1, ..Default::default() };
        let drag = MouseEvent { buttons: 1, ..Default::default() };
        let up = MouseEvent { r#type: MouseEventType::kUp, ..Default::default() };
        for (from, to) in [(owner, popup), (popup, owner)] {
            assert_eq!(routes.MouseTarget(&down, Some(from), picker), Some(from));
            assert_eq!(routes.MouseTarget(&drag, Some(to), picker), Some(from));
            assert_eq!(routes.MouseTarget(&up, Some(to), picker), Some(from));
            assert_eq!(routes.MouseTarget(&MouseEvent::default(), Some(to), picker), Some(to));
        }
    }

    #[test]
    fn mouse_up_ends_capture_before_a_delayed_page_effect() {
        let toolbar = SurfaceRoute {
            document: (1, 1),
            origin: Offset::default(),
        };
        let page = SurfaceRoute {
            document: (2, 1),
            origin: Offset { x: 0.0, y: 86.0 },
        };
        let mut routes = InputSurfaceRouting::default();
        let down = MouseEvent {
            r#type: MouseEventType::kDown,
            button: interaction::input_events::MouseButton::kPrimary,
            buttons: 1,
            ..Default::default()
        };
        assert_eq!(routes.MouseTarget(&down, Some(toolbar), None), Some(toolbar));
        routes.CaptureMouseEventsToWidget(toolbar, true);

        let up = MouseEvent {
            r#type: MouseEventType::kUp,
            ..Default::default()
        };
        assert_eq!(routes.MouseTarget(&up, None, None), Some(toolbar));
        assert!(routes.widget_mouse_capture.is_none());

        // The renderer effect can arrive after the raw up. It must not revive
        // capture and steal the next press from another Page surface.
        routes.CaptureMouseEventsToWidget(toolbar, true);
        assert!(routes.widget_mouse_capture.is_none());
        assert_eq!(routes.MouseTarget(&down, Some(page), None), Some(page));
        // A capture effect from the prior toolbar sequence can arrive after
        // the next press, but it cannot capture a different document.
        routes.CaptureMouseEventsToWidget(toolbar, true);
        assert!(routes.widget_mouse_capture.is_none());
        routes.CaptureMouseEventsToWidget(page, true);
        assert_eq!(routes.widget_mouse_capture, Some(page));
    }
}
