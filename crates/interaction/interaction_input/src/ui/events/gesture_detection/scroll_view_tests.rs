// Regression cases for the supplied UIKit 18.6 traces (§§3–6, 8.3, 9.5, 11).
// Exercise the same admission and disposition path as the widget.
use super::filtered_gesture_provider::{
    FilteredGestureProvider, GestureProviderConfig, TouchAction,
};
use crate::base::time::time::TimeTicks;
use crate::host::input_preferences::ScrollPreferences;
use crate::host::{HostPan, TouchDelivery};
use crate::public::common::input::web_gesture_event::WebGestureEvent;
use crate::public::common::input::web_input_event::Type::{self, *};
use crate::public::common::input::web_pointer_properties::PointerType;
use crate::public::common::input::web_touch_event::WebTouchEvent;
use crate::public::common::input::web_touch_point::TouchState::*;
use std::time::Duration;

fn provider() -> FilteredGestureProvider {
    FilteredGestureProvider::new(GestureProviderConfig::ForWidget(ScrollPreferences::mobile()))
}

fn touch(kind: Type, id: u32, translation: [f64; 2]) -> WebTouchEvent {
    touch_at(kind, id, i64::from(id) * 10_000, translation)
}

fn touch_at(kind: Type, id: u32, us: i64, translation: [f64; 2]) -> WebTouchEvent {
    let time = 1000. + us as f64 / 1e6;
    let mut e = WebTouchEvent::new(kind, 0, TimeTicks::FromInternalValue(us));
    e.unique_touch_event_id = id;
    e.sample_time = Some(time);
    static EPOCH: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    e.delivery = Some(TouchDelivery {
        time: *EPOCH.get_or_init(std::time::Instant::now) + Duration::from_secs_f64(time + 0.002),
        refresh_rate: 120.,
    });
    e.pan = Some(HostPan {
        translation,
        sample_time: time,
        recognized: kind != kTouchStart,
        ..Default::default()
    });
    e.touches_length = 1;
    let p = &mut e.touches[0];
    p.pointer_properties.id = 7;
    p.pointer_properties.pointer_type = PointerType::kTouch;
    p.pointer_properties
        .SetPositionInWidgetXY(100. + translation[0] as f32, 300. + translation[1] as f32);
    p.state = match kind {
        kTouchStart => kStatePressed,
        kTouchEnd => kStateReleased,
        kTouchCancel => kStateCancelled,
        _ => kStateMoved,
    };
    e
}

fn send(p: &mut FilteredGestureProvider, e: WebTouchEvent) -> Vec<WebGestureEvent> {
    assert!(p.OnTouchEvent(&e).succeeded);
    p.OnTouchEventAck(e.unique_touch_event_id, false, true)
}

#[test]
fn free_pan_charges_each_axis_once_even_on_immediate_reversal() {
    for raw in [false, true] {
        let mut p = provider();
        for (id, translation, expected) in [
            (1, [0., 0.], [0., 0.]),
            (2, [80., -4.], [70., 0.]),
            (3, [80., -30.], [0., -20.]),
            (4, [4., -2.], [-76., 28.]),
            (5, [260., 200.], [256., 202.]),
        ] {
            let mut e = touch(
                if id == 1 { kTouchStart } else { kTouchMove },
                id,
                translation,
            );
            if raw {
                e.pan = None;
            }
            let events = send(&mut p, e);
            if id == 1 {
                continue;
            }
            if id == 2 {
                let begin = &events
                    .iter()
                    .find(|g| g.GetType() == kGestureScrollBegin)
                    .unwrap()
                    .data
                    .scroll_begin;
                assert!(begin.host_pan);
                assert_eq!(begin.delta_x_hint, 70.);
            }
            let update = events.last().unwrap();
            assert_eq!(update.GetType(), kGestureScrollUpdate);
            let u = update.data.scroll_update;
            assert!(u.host_pan);
            assert_eq!([u.delta_x, u.delta_y], expected);
        }
    }
}

#[test]
fn host_pan_consumes_slop_once_per_axis_and_preserves_reversal() {
    let mut p = provider();
    send(&mut p, touch(kTouchStart, 1, [0.; 2]));
    let mut updates = Vec::new();
    for (id, travel, translation) in [
        (2, [20., 2.], [0., 0.]),
        (3, [30., 6.], [10., 4.]),
        (4, [40., 13.], [20., 11.]),
        (5, [40., -5.], [20., -7.]),
    ] {
        let mut e = touch(kTouchMove, id, travel);
        e.pan.as_mut().unwrap().translation = translation;
        for event in send(&mut p, e) {
            if event.GetType() == kGestureScrollUpdate {
                let u = event.data.scroll_update;
                updates.push([u.delta_x, u.delta_y]);
            }
        }
    }
    assert_eq!(updates, [[10., 0.], [10., 3.], [0., -18.]]);

    // Reversal after recognition but before the first nonzero translation.
    let mut p = provider();
    send(&mut p, touch(kTouchStart, 1, [0.; 2]));
    let mut began = touch(kTouchMove, 2, [-11., 0.]);
    began.pan.as_mut().unwrap().translation = [0.; 2];
    assert!(send(&mut p, began).is_empty());
    let mut turn = touch(kTouchMove, 3, [-9.5, 0.]);
    turn.pan.as_mut().unwrap().translation = [1.5, 0.];
    let update = send(&mut p, turn).pop().unwrap();
    assert_eq!(update.data.scroll_update.delta_x, 1.5);
}

#[test]
fn deferred_pan_measures_the_second_axis_from_its_recognized_origin() {
    for rebased in [true, false] {
        let mut p = provider();
        send(&mut p, touch(kTouchStart, 1, [0.; 2]));
        let mut total = 0.;
        for i in 1..=4 {
            let n = f64::from(i);
            let mut e = touch(kTouchMove, i + 1, [43. * n, 4. * n]);
            let host = e.pan.as_mut().unwrap();
            host.recognized = i > 1;
            host.rebased = rebased && i == 2;
            host.translation = [43. * (n - 1.), 4. * (n - 1.)];
            for event in send(&mut p, e) {
                if event.GetType() == kGestureScrollUpdate {
                    total += event.data.scroll_update.delta_y;
                }
            }
        }
        assert_eq!(total, if rebased { 2. } else { 6. });
    }
}

#[test]
fn recognition_rebases_the_translation_and_velocity_together() {
    for rebase in [false, true] {
        let mut p = provider();
        send(&mut p, touch(kTouchStart, 1, [0., 0.]));
        let mut pending = touch(kTouchMove, 2, [4., 0.]);
        pending.pan.as_mut().unwrap().recognized = false;
        assert!(send(&mut p, pending).is_empty());
        let mut begin = touch(kTouchMove, 3, [4., 0.]);
        if rebase {
            let host = begin.pan.as_mut().unwrap();
            host.rebased = true;
            host.translation = [0., 0.];
        }
        assert!(send(&mut p, begin).is_empty());
        let mut moved = touch(kTouchMove, 4, [16., 0.]);
        if rebase {
            moved.pan.as_mut().unwrap().translation[0] = 12.;
        }
        let events = send(&mut p, moved);
        assert_eq!(
            events.last().unwrap().data.scroll_update.delta_x,
            if rebase { 2. } else { 6. }
        );
        if rebase {
            let fling = send(&mut p, touch(kTouchEnd, 5, [12., 0.])).pop().unwrap();
            assert_eq!(fling.data.fling_start.velocity_x, 1200.);
        }
    }
}

#[test]
fn velocity_uses_pan_samples_once_and_first_step_uses_delivery_time() {
    for (delay, periods, expected) in [
        (0.059, 1., Some(1. / 120.)),
        (0.001, 0.3, Some(0.)),
        (0.10, 1., None),
    ] {
        let mut p = provider();
        let mut last = HostPan::default();
        let mut last_delivery = None;
        for (id, x) in [(1, 0.), (2, 20.), (3, 30.), (4, 31.)] {
            if id > 1 {
                let mut historical = touch(kTouchMove, id, [800., -42.]);
                historical.pan = None;
                historical.sample_time = Some(last.sample_time + 0.005);
                p.AddHistoricalMovement(&historical);
            }
            let mut e = touch(if id == 1 { kTouchStart } else { kTouchMove }, id, [x, 0.]);
            // Scheduling ticks and DOM coordinates deliberately disagree
            // with the native sample period and cumulative translation.
            e.touches[0]
                .pointer_properties
                .SetPositionInWidgetXY(900. - id as f32, 2.);
            let pan = e.pan.as_mut().unwrap();
            pan.sample_time = 45. + f64::from(id) * 0.0100005;
            last = *pan;
            last_delivery = e.delivery;
            e.sample_time = Some(pan.sample_time);
            send(&mut p, e);
        }
        let mut up = touch(kTouchEnd, 5, [31., 0.]);
        let pan = up.pan.as_mut().unwrap();
        pan.sample_time = last.sample_time + delay;
        up.delivery.as_mut().unwrap().time =
            last_delivery.unwrap().time + Duration::from_secs_f64(periods / 120.);
        pan.release_velocity = Some([-5000., 0.]);
        up.sample_time = Some(pan.sample_time);
        let event = send(&mut p, up).pop().unwrap();
        if let Some(step) = expected {
            assert_eq!(event.GetType(), kGestureFlingStart);
            let f = event.data.fling_start;
            assert_eq!(f.velocity_x, (15.55_f64 / 0.0100005) as f32);
            assert_eq!(f.velocity_y, 0.);
            assert_eq!(f.first_step, Some(Duration::from_secs_f64(step)));
            assert!(!f.requires_stretch);
        } else {
            assert_eq!(event.GetType(), kGestureScrollEnd);
        }
    }
}

#[test]
fn last_recognized_stationary_action_sets_the_release_interval() {
    let mut p = provider();
    send(&mut p, touch(kTouchStart, 1, [0.; 2]));
    for (id, y) in [(2, 20.), (3, 30.), (4, 30.)] {
        send(&mut p, touch(kTouchMove, id, [0., y]));
    }
    let mut historical = touch_at(kTouchMove, 5, 49_000, [0., 31.]);
    historical.pan = None;
    p.AddHistoricalMovement(&historical);
    // Just over one period after the stationary action, over 2.4 periods
    // after the last visible displacement.
    let end = touch_at(kTouchEnd, 5, 51_000, [0., 30.]);
    let fling = send(&mut p, end).pop().unwrap();
    assert_eq!(fling.GetType(), kGestureFlingStart);
    assert_eq!(
        fling.data.fling_start.first_step,
        Some(Duration::from_secs_f64(1. / 120.))
    );
}

#[test]
fn diagonal_release_uses_pan_translations_and_host_sample_times() {
    // Last four actions from a 3x diagonal Scroll Probe recording.
    let mut p = provider();
    let mut down = touch(kTouchStart, 1, [0.; 2]);
    down.pan.as_mut().unwrap().sample_time = 2.58;
    send(&mut p, down);
    for (id, seconds, y, translation) in [
        (2, 2.591812958242, 404.666666667, -166.6666717529297),
        (3, 2.598334624956, 399., -172.3333282470703),
        (4, 2.605740333267, 393.666666667, -177.6666717529297),
        (5, 2.612581208290, 388., -183.3333282470703),
    ] {
        let mut e = touch(kTouchMove, id, [0., y - 581.]);
        let host = e.pan.as_mut().unwrap();
        host.sample_time = seconds;
        host.translation[1] = translation;
        send(&mut p, e);
    }
    let mut end = touch(kTouchEnd, 6, [0., -193.]);
    end.pan.as_mut().unwrap().sample_time = 2.62;
    let fling = send(&mut p, end).pop().unwrap();
    let speed = fling.data.fling_start.pan_velocity.unwrap();
    assert!((speed[1] + 814.814113).abs() < 0.000001, "{speed:?}");
}

#[test]
fn current_pan_gates_motion_independently_of_release_velocity() {
    let mut p = provider();
    send(&mut p, touch(kTouchStart, 1, [0., 0.]));
    for (id, x) in [(2, 20.), (3, 22.), (4, 23.)] {
        send(&mut p, touch(kTouchMove, id, [x, 0.]));
    }
    // 0.8 * 200 + 0.2 * 100 = 180, while the blended release exceeds 250.
    let event = send(&mut p, touch(kTouchEnd, 5, [23., 0.])).pop().unwrap();
    assert_eq!(event.GetType(), kGestureFlingStart);
    assert_eq!(event.data.fling_start.velocity_x, 1275.);
    assert!((event.data.fling_start.current_pan_velocity.unwrap()[0] - 180.).abs() < 0.01);
    assert!(event.data.fling_start.requires_stretch);
}

#[test]
fn lift_only_pan_waits_for_all_acks_and_never_replays_a_drag() {
    for consumed in 0..=4 {
        let mut p = provider();
        if consumed == 4 {
            p.SetTouchAction(TouchAction::kNone);
        }
        p.OnTouchEvent(&touch(kTouchStart, 1, [0., 0.]));
        let mut pending = touch_at(kTouchMove, 2, 68_000, [0., -15.]);
        pending.pan.as_mut().unwrap().recognized = false;
        assert!(!p.OnTouchEvent(&pending).moved_beyond_slop_region);
        let mut end = touch_at(kTouchEnd, 3, 72_000, [0., -95.]);
        end.pan.as_mut().unwrap().release_velocity = Some([0., -1709.604908]);
        p.OnTouchEvent(&end);
        assert!(p.OnTouchEventAck(3, consumed == 3, true).is_empty());
        assert!(p.OnTouchEventAck(2, consumed == 2, true).is_empty());
        let events = p.OnTouchEventAck(1, consumed == 1, true);
        if consumed != 0 {
            assert!(events
                .iter()
                .all(|g| matches!(g.GetType(), kGestureTapDown | kGestureTapCancel)));
            continue;
        }
        assert_eq!(
            events.iter().map(|e| e.GetType()).collect::<Vec<_>>(),
            [
                kGestureTapDown,
                kGestureTapCancel,
                kGestureScrollBegin,
                kGestureFlingStart
            ]
        );
        assert_eq!(events[2].PositionInWidget().y(), 300.);
        assert_eq!(events[2].primary_unique_touch_event_id, 1);
        assert_eq!(events[3].unique_touch_event_id, 3);
        assert_eq!(
            events[3].data.fling_start.velocity_y,
            -1709.604908_f64 as f32
        );
        assert_eq!(events[3].data.fling_start.first_step, Some(Duration::ZERO));
        assert_eq!(
            events[3].data.fling_start.pan_velocity,
            Some([0., -1709.604908])
        );
        assert!(p.NextDeadline().is_none());
    }
}

#[test]
fn alternating_contacts_preserve_focus_and_the_last_fingers_raw_history() {
    let mut p = provider();
    send(&mut p, touch(kTouchStart, 1, [0., 0.]));
    send(&mut p, touch(kTouchMove, 2, [30., 0.]));
    let mut pair = touch(kTouchStart, 3, [30., 0.]);
    pair.touches_length = 2;
    pair.touches[0].state = kStateStationary;
    pair.touches[1] = touch(kTouchStart, 3, [90., 0.]).touches[0].clone();
    pair.touches[1].pointer_properties.id = 8;
    assert!(send(&mut p, pair.clone()).is_empty());
    let mut moved = touch(kTouchMove, 4, [100., 0.]);
    moved.touches_length = 2;
    moved.touches[1] = moved.touches[0].clone();
    moved.touches[1].pointer_properties.id = 8;
    moved.touches[0] = pair.touches[0].clone();
    moved.pan = None;
    let update = send(&mut p, moved.clone()).pop().unwrap();
    assert_eq!(update.data.scroll_update.delta_x, 5.);
    let mut up = touch(kTouchEnd, 5, [30., 0.]);
    up.touches_length = 2;
    up.touches[1] = moved.touches[1].clone();
    up.touches[1].state = kStateStationary;
    assert!(send(&mut p, up).is_empty());

    // The host translation is now in a different space. Contact 8 has
    // moved 20 pt since the pointer-up and 30 pt since it joined.
    let mut next = touch(kTouchMove, 6, [120., 0.]);
    next.touches[0].pointer_properties.id = 8;
    next.pan.as_mut().unwrap().translation = [-200., 0.];
    let update = send(&mut p, next).pop().unwrap();
    assert_eq!(update.data.scroll_update.delta_x, 20.);
    let mut end = touch(kTouchEnd, 7, [120., 0.]);
    end.touches[0].pointer_properties.id = 8;
    let fling = send(&mut p, end).pop().unwrap();
    assert_eq!(fling.GetType(), kGestureFlingStart);
    assert_eq!(fling.primary_unique_touch_event_id, 1);
    assert_eq!(fling.data.fling_start.velocity_x, 1000.);
}

#[test]
fn opposite_fingers_can_pinch_and_cancel_without_a_spurious_fling() {
    let mut p = provider();
    send(&mut p, touch(kTouchStart, 1, [0., 0.]));
    let mut join = touch(kTouchStart, 2, [0., 0.]);
    join.touches_length = 2;
    join.touches[0].state = kStateStationary;
    join.touches[1] = touch(kTouchStart, 2, [140., 0.]).touches[0].clone();
    join.touches[1].pointer_properties.id = 8;
    send(&mut p, join);
    // These opposite velocities also move the centroid beyond slop.
    // Without conflict handling the second contact would launch a fling.
    let mut pinch = touch(kTouchMove, 3, [-20., 0.]);
    pinch.touches_length = 2;
    pinch.touches[1] = touch(kTouchMove, 3, [200., 0.]).touches[0].clone();
    pinch.touches[1].pointer_properties.id = 8;
    let events = send(&mut p, pinch);
    assert!(events.iter().any(|e| e.GetType() == kGesturePinchBegin));
    let mut up = touch(kTouchEnd, 4, [-20., 0.]);
    up.touches_length = 2;
    up.touches[1] = touch(kTouchMove, 4, [200., 0.]).touches[0].clone();
    up.touches[1].pointer_properties.id = 8;
    up.touches[1].state = kStateStationary;
    let events = send(&mut p, up);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].GetType(), kGesturePinchEnd);
    let mut end = touch(kTouchEnd, 5, [200., 0.]);
    end.touches[0].pointer_properties.id = 8;
    end.pan.as_mut().unwrap().release_velocity = Some([5000., 0.]);
    assert_eq!(
        send(&mut p, end).last().unwrap().GetType(),
        kGestureScrollEnd
    );

    send(&mut p, touch(kTouchStart, 6, [0., 0.]));
    send(&mut p, touch(kTouchMove, 7, [20., 0.]));
    let events = send(&mut p, touch(kTouchCancel, 8, [20., 0.]));
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].GetType(), kGestureScrollEnd);
    assert!(p.NextDeadline().is_none());
}

#[test]
fn quick_release_requires_recognition_speed_and_no_long_press() {
    for (recognized, speed, held) in [
        (false, 1700., false),
        (true, 240., false),
        (true, 1700., true),
    ] {
        let mut p = provider();
        send(&mut p, touch(kTouchStart, 1, [0., 0.]));
        if held {
            let events = p.OnTimeout(TimeTicks::FromInternalValue(700_000));
            assert_eq!(events.last().unwrap().GetType(), kGestureLongPress);
        }
        let mut up = touch(kTouchEnd, if held { 80 } else { 7 }, [0., -1.]);
        let pan = up.pan.as_mut().unwrap();
        pan.recognized = recognized;
        pan.release_velocity = Some([0., speed]);
        let events = send(&mut p, up);
        assert!(!events
            .iter()
            .any(|e| matches!(e.GetType(), kGestureScrollBegin | kGestureFlingStart)));
        assert_eq!(
            events.last().unwrap().GetType(),
            if held { kGestureLongTap } else { kGestureTap }
        );
    }
}

#[test]
fn duplicate_or_backwards_sample_times_never_create_extra_intervals() {
    let mut p = provider();
    send(&mut p, touch(kTouchStart, 1, [0., 0.]));
    for (id, time, distance) in [(2, 0.020, 15.), (3, 0.020, 20.), (4, 0.019, 30.)] {
        let mut moved = touch(kTouchMove, id, [distance, 0.]);
        moved.pan.as_mut().unwrap().sample_time = 1000. + time;
        send(&mut p, moved);
    }
    let fling = send(&mut p, touch(kTouchEnd, 5, [30., 0.])).pop().unwrap();
    assert_eq!(fling.data.fling_start.velocity_x, 2000.);
}

#[test]
fn touch_action_applies_to_both_free_pan_deltas_and_fling_axes() {
    let mut p = provider();
    p.SetTouchAction(TouchAction::kPanY);
    send(&mut p, touch(kTouchStart, 1, [0., 0.]));
    let update = send(&mut p, touch(kTouchMove, 2, [30., -50.]))
        .pop()
        .unwrap();
    let data = update.data.scroll_update;
    assert_eq!((data.delta_x, data.delta_x_unconstrained), (0., 0.));
    assert_eq!(data.delta_y, -40.);
    let end = send(&mut p, touch(kTouchEnd, 3, [30., -50.]))
        .pop()
        .unwrap();
    assert_eq!(end.data.fling_start.velocity_x, 0.);
    assert_eq!(end.data.fling_start.velocity_y, -5000.);
    assert_eq!(end.data.fling_start.routed_pan_velocity()[0], 0.);
}

#[test]
fn raw_contacts_and_equivalent_pan_actions_share_drag_release_and_timing() {
    let run = |native: bool| {
        let mut provider = provider();
        let mut updates = Vec::new();
        for (id, y) in [
            (1, 0.),
            (2, -5.),
            (3, -20.),
            (4, -35.),
            (5, -55.),
            (6, -55.),
        ] {
            let kind = match id {
                1 => kTouchStart,
                6 => kTouchEnd,
                _ => kTouchMove,
            };
            let mut e = touch(kind, id, [0., y]);
            if !native {
                e.pan = None;
            }
            for gesture in send(&mut provider, e) {
                match gesture.GetType() {
                    kGestureScrollUpdate => updates.push(gesture.data.scroll_update.delta_y),
                    kGestureFlingStart => {
                        let fling = gesture.data.fling_start;
                        return (
                            updates,
                            fling.pan_velocity.unwrap(),
                            fling.current_pan_velocity.unwrap(),
                            fling.first_step,
                        );
                    }
                    _ => {}
                }
            }
        }
        panic!("expected a fling")
    };
    let raw = run(false);
    assert_eq!(raw, run(true));
    assert_eq!(raw.0, [-10., -15., -20.]);
    assert_eq!(raw.3, Some(Duration::from_secs_f64(1. / 120.)));
}

#[test]
fn raw_lift_only_flick_respects_slop_and_does_not_replay_a_drag() {
    for (y, expected) in [(-8., false), (-20., true)] {
        let mut provider = provider();
        let mut down = touch(kTouchStart, 1, [0.; 2]);
        down.pan = None;
        send(&mut provider, down);
        let mut up = touch(kTouchEnd, 2, [0., y]);
        up.pan = None;
        let result = send(&mut provider, up);
        assert_eq!(
            result.iter().any(|g| g.GetType() == kGestureFlingStart),
            expected
        );
        assert!(!result.iter().any(|g| g.GetType() == kGestureScrollUpdate));
    }
}
