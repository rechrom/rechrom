use crate::embedder::components::{
    GestureTouchInput, IGestureDetectionEngine, InteractionComponents,
};
use crate::embedder::{InputPreferences, ScrollPreferences};
use crate::events::TimeTicks;
use crate::input_events::{
    web::GestureTouchActionFilterHandle, HostEventClock, TouchArbitrationChange, TouchDisposition,
    TouchEvent, TouchEventType, TouchPoint, WebGestureEvent,
};
use crate::mutation::PageBinding;
use crate::InteractionEngine;
use std::sync::{Arc, Mutex};
use std::time::Instant;

#[test]
fn widget_lends_the_installed_detector_to_both_sequences_across_commit() {
    #[derive(Default)]
    struct Observed {
        bindings: Vec<bool>,
        contacts: Vec<u32>,
        acks: Vec<u32>,
        commits: usize,
    }
    struct Detector(Arc<Mutex<Observed>>);
    impl IGestureDetectionEngine for Detector {
        fn BindWidget(&mut self, scroll: ScrollPreferences) -> GestureTouchActionFilterHandle {
            self.0
                .lock()
                .unwrap()
                .bindings
                .push(scroll.velocity_from_deliveries);
            Default::default()
        }
        fn OnTouchEvent(&mut self, input: GestureTouchInput<'_>) -> bool {
            self.0
                .lock()
                .unwrap()
                .contacts
                .push(input.event.unique_touch_event_id);
            true
        }
        fn OnTouchEventAck(&mut self, ack: TouchDisposition) -> Vec<WebGestureEvent> {
            self.0.lock().unwrap().acks.push(ack.unique_touch_event_id);
            Vec::new()
        }
        fn ResetForDocumentCommit(&mut self) {
            self.0.lock().unwrap().commits += 1;
        }
        fn SetDisplaySize(&mut self, _: i32, _: i32) {}
        fn TouchArbitrationChanged(&mut self, _: TouchArbitrationChange) {}
        fn TakePendingFlingCancel(&mut self) -> Option<WebGestureEvent> {
            None
        }
        fn NextDeadline(&self) -> Option<TimeTicks> {
            None
        }
        fn OnTimeout(&mut self, _: TimeTicks) -> Vec<WebGestureEvent> {
            Vec::new()
        }
        fn ResetDetection(&mut self, _: TimeTicks) -> Vec<WebGestureEvent> {
            Vec::new()
        }
    }

    let log = Arc::new(Mutex::new(Observed::default()));
    let engine = InteractionEngine::new(InteractionComponents {
        gesture_detection: Some(Box::new(Detector(log.clone()))),
        handling: None,
        ..Default::default()
    });
    let mut preferences = InputPreferences::default();
    preferences.scroll.velocity_from_deliveries = true;
    engine.Bind(PageBinding::Widget {
        clock: Arc::new(HostEventClock),
        preferences,
    });
    let input = engine.WidgetInput();
    let mut router = input.TouchRouter();
    let mut contact = TouchEvent {
        unique_touch_event_id: 11,
        r#type: TouchEventType::kStart,
        points: vec![TouchPoint::default()],
        ..Default::default()
    };
    let (_, stale) = router
        .Admit(
            &mut contact,
            Instant::now(),
            1.,
            input.InputDocumentGeneration(),
        )
        .unwrap();
    assert!(contact.moved_beyond_slop_region);
    let generation = input.ResetGestureDetectionForDocumentCommit();
    engine.Bind(PageBinding::Widget {
        clock: Arc::new(HostEventClock),
        preferences: Default::default(),
    });
    router.Ack(stale, 1.);
    contact.unique_touch_event_id = 12;
    let (_, current) = router
        .Admit(&mut contact, Instant::now(), 1., generation)
        .unwrap();
    router.Ack(current, 1.);
    let log = log.lock().unwrap();
    assert_eq!(log.bindings, [true]);
    assert_eq!(log.commits, 1);
    assert_eq!(log.contacts, [11, 12]);
    assert_eq!(log.acks, [12]);
}
