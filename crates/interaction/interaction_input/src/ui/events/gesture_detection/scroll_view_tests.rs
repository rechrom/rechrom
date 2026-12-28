// Regression cases for the supplied UIKit 18.6 traces (§§3–6, 8.3, 9.5, 11).
// Exercise the same admission and disposition path as the widget.
use super::filtered_gesture_provider::{
    FilteredGestureProvider, GestureProviderConfig, TouchAction,
};
use crate::base::time::time::TimeTicks;
use crate::components::input::gesture_event_queue::GestureEventQueue;
use crate::host::input_event::{TouchArbitration, TouchArbitrationChange};
use crate::host::input_preferences::ScrollPreferences;
use crate::host::TouchDelivery;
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

fn arbitration(start_id: u32, state: TouchArbitration) -> TouchArbitrationChange {
    TouchArbitrationChange {
        start_id,
        state,
        time: touch(kTouchStart, start_id, [0.; 2]).delivery.unwrap().time,
    }
}

fn send(p: &mut FilteredGestureProvider, e: WebTouchEvent) -> Vec<WebGestureEvent> {
    assert!(p.OnTouchEvent(&e).succeeded);
    p.OnTouchEventAck(e.unique_touch_event_id, false, true)
}

#[test]
fn default_widget_pans_without_native_delivery_timing() {
    let config = GestureProviderConfig::ForWidget(ScrollPreferences::default());
    let slop = f64::from(config.touch_slop);
    let mut p = FilteredGestureProvider::new(config);
    // Desktop and Web touch packets need no mobile delivery metadata.
    for (id, kind, position, expected) in [
        (1, kTouchStart, [0., 0.], None),
        (2, kTouchMove, [slop + 4., 2.], Some([4., 0.])),
        (3, kTouchMove, [slop + 4., 9.], Some([0., 7.])),
    ] {
        let mut e = touch(kind, id, position);
        e.delivery = None;
        let events = send(&mut p, e);
        let delta = events
            .iter()
            .find(|g| g.GetType() == kGestureScrollUpdate)
            .map(|g| {
                let update = &g.data.scroll_update;
                assert!(update.host_pan);
                [update.delta_x, update.delta_y]
            });
        assert_eq!(delta, expected);
    }
}

#[test]
fn free_pan_removes_slop_only_at_recognition_even_on_immediate_reversal() {
    let mut p = provider();
    for (id, translation, expected) in [
        (1, [0., 0.], [0., 0.]),
        (2, [80., -4.], [70., 0.]),
        (3, [80., -30.], [0., -26.]),
        (4, [4., -2.], [-76., 28.]),
        (5, [260., 200.], [256., 202.]),
    ] {
        let e = touch(
            if id == 1 { kTouchStart } else { kTouchMove },
            id,
            translation,
        );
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

#[test]
fn blocked_pan_uses_the_granted_origin_for_both_axes() {
    for blocked in [true, false] {
        let mut p = direct_pan();
        send(&mut p, touch(kTouchStart, 1, [0.; 2]));
        if blocked {
            p.TouchArbitrationChanged(arbitration(1, TouchArbitration::Pending));
        }
        let mut total = [0.; 2];
        for i in 1..=4 {
            let n = f64::from(i);
            for event in send(&mut p, touch(kTouchMove, i + 1, [43. * n, 4. * n])) {
                if event.GetType() == kGestureScrollUpdate {
                    let update = event.data.scroll_update;
                    total[0] += update.delta_x;
                    total[1] += update.delta_y;
                }
            }
            if blocked && i == 1 {
                p.TouchArbitrationChanged(arbitration(1, TouchArbitration::Granted));
            }
        }
        // Both paths follow the three 4 pt vertical steps after recognition.
        assert_eq!(total, if blocked { [129., 12.] } else { [162., 12.] });
    }
}

#[test]
fn velocity_uses_delivered_samples_once_and_first_step_uses_delivery_time() {
    for (delay, periods, expected) in [
        (0.059, 1., 1. / 120.),
        (0.001, 0.3, 0.),
    ] {
        let mut p = direct_pan();
        let mut last_sample = 45.;
        let mut last_delivery = None;
        for (id, x) in [(1, 0.), (2, 20.), (3, 30.), (4, 31.)] {
            if id > 1 {
                let mut historical = touch(kTouchMove, id, [800., -42.]);
                historical.sample_time = Some(last_sample + 0.005);
                p.AddHistoricalMovement(&historical);
            }
            let mut e = touch(if id == 1 { kTouchStart } else { kTouchMove }, id, [x, 0.]);
            last_sample = 45. + f64::from(id) * 0.0100005;
            e.sample_time = Some(last_sample);
            last_delivery = e.delivery;
            send(&mut p, e);
        }
        let mut up = touch(kTouchEnd, 5, [31., 0.]);
        up.sample_time = Some(last_sample + delay);
        up.delivery.as_mut().unwrap().time =
            last_delivery.unwrap().time + Duration::from_secs_f64(periods / 120.);
        let event = send(&mut p, up).pop().unwrap();
        assert_eq!(event.GetType(), kGestureFlingStart);
        let f = event.data.fling_start;
        assert_eq!(f.velocity_x, (15.55_f64 / 0.0100005) as f32);
        assert_eq!(f.velocity_y, 0.);
        assert_eq!(f.first_step, Some(Duration::from_secs_f64(expected)));
        assert_eq!(f.minimum_velocity, 250.);
    }
}

#[test]
fn slow_interval_between_deliveries_can_break_a_fast_flick_run() {
    let mut p = direct_pan();
    send(&mut p, contact(kTouchStart, 1, 0, [0.; 2]));
    // 2500, 200 and 2000 pt/s. The 110 ms middle interval counts.
    for (id, ms, y) in [(2, 10, 25.), (3, 120, 47.), (4, 130, 67.)] {
        send(&mut p, contact(kTouchMove, id, ms, [0., y]));
    }
    let up = send(&mut p, contact(kTouchEnd, 5, 135, [0., 67.]));
    let fling = up.last().unwrap().data.fling_start;
    assert!((fling.routed_current_velocity()[1] - 560.).abs() < 1e-5);
    assert!((fling.velocity_y - 1670.).abs() < 1e-3);
}

#[test]
fn last_recognized_stationary_action_sets_the_release_interval() {
    let mut p = direct_pan();
    send(&mut p, touch(kTouchStart, 1, [0.; 2]));
    for (id, y) in [(2, 20.), (3, 30.), (4, 30.)] {
        send(&mut p, touch(kTouchMove, id, [0., y]));
    }
    let historical = touch_at(kTouchMove, 5, 49_000, [0., 31.]);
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
fn diagonal_release_uses_contact_positions_and_host_sample_times() {
    // Last four actions from a 3x diagonal Scroll Probe recording.
    let mut p = provider();
    let mut down = touch(kTouchStart, 1, [0.; 2]);
    down.sample_time = Some(2.58);
    send(&mut p, down);
    for (id, seconds, y) in [
        (2, 2.591812958242, 404.666666667),
        (3, 2.598334624956, 399.),
        (4, 2.605740333267, 393.666666667),
        (5, 2.612581208290, 388.),
    ] {
        let mut e = touch(kTouchMove, id, [0., y - 581.]);
        e.sample_position = Some((7, [100., 300. + (y - 581.)]));
        e.sample_time = Some(seconds);
        send(&mut p, e);
    }
    let mut end = touch(kTouchEnd, 6, [0., -193.]);
    end.sample_time = Some(2.62);
    let fling = send(&mut p, end).pop().unwrap();
    let speed = fling.data.fling_start.routed_pan_velocity();
    // The raw positions retain subpixel precision lost in the old pan translation.
    assert!((speed[1] + 814.814642238).abs() < 1e-6, "{speed:?}");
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
    assert!((event.data.fling_start.routed_current_velocity()[0] - 180.).abs() < 0.01);
    assert_eq!(event.data.fling_start.minimum_velocity, 250.);
}

#[test]
fn lift_only_pan_waits_for_all_acks_and_never_replays_a_drag() {
    for consumed in 0..=4 {
        let mut p = direct_pan();
        if consumed == 4 {
            p.SetTouchAction(TouchAction::kNone);
        }
        p.OnTouchEvent(&touch(kTouchStart, 1, [0., 0.]));
        let pending = touch_at(kTouchMove, 2, 20_000, [0., -5.]);
        assert!(!p.OnTouchEvent(&pending).moved_beyond_slop_region);
        let end = touch_at(kTouchEnd, 3, 30_000, [0., -25.]);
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
        let fling = events[3].data.fling_start;
        // Two 10 ms intervals, -500 and -2000 pt/s, before any drag action.
        assert_eq!(fling.velocity_y, -800.);
        assert_eq!(fling.first_step, Some(Duration::ZERO));
        assert!((fling.routed_pan_velocity()[1] + 800.).abs() < 1e-6);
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
    let update = send(&mut p, moved.clone()).pop().unwrap();
    assert_eq!(update.data.scroll_update.delta_x, 5.);
    let mut up = touch(kTouchEnd, 5, [30., 0.]);
    up.touches_length = 2;
    up.touches[1] = moved.touches[1].clone();
    up.touches[1].state = kStateStationary;
    assert!(send(&mut p, up).is_empty());

    // Contact 8 moved 20 pt since the pointer-up and 30 pt since it joined.
    let mut next = touch(kTouchMove, 6, [120., 0.]);
    next.touches[0].pointer_properties.id = 8;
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
    for (distance, held) in [(1., false), (12., false), (1., true)] {
        let mut p = provider();
        send(&mut p, touch(kTouchStart, 1, [0., 0.]));
        if held {
            let events = p.OnTimeout(TimeTicks::FromInternalValue(700_000));
            assert_eq!(events.last().unwrap().GetType(), kGestureLongPress);
        }
        let up = touch(kTouchEnd, if held { 80 } else { 7 }, [0., -distance]);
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
        moved.sample_time = Some(1000. + time);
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
fn raw_contacts_drive_drag_release_and_timing() {
    let mut p = direct_pan();
    send(&mut p, touch(kTouchStart, 1, [0.; 2]));
    let mut updates = Vec::new();
    for (id, y) in [(2, -5.), (3, -20.), (4, -35.), (5, -55.)] {
        for gesture in send(&mut p, touch(kTouchMove, id, [0., y])) {
            if gesture.GetType() == kGestureScrollUpdate {
                updates.push(gesture.data.scroll_update.delta_y);
            }
        }
    }
    assert_eq!(updates, [-10., -15., -20.]);
    let end = send(&mut p, touch(kTouchEnd, 6, [0., -55.])).pop().unwrap();
    assert_eq!(end.GetType(), kGestureFlingStart);
    let fling = end.data.fling_start;
    assert_eq!(fling.velocity_y, -1525.);
    assert_eq!(fling.first_step, Some(Duration::from_secs_f64(1. / 120.)));
}

#[test]
fn raw_lift_only_flick_respects_slop_and_does_not_replay_a_drag() {
    for (y, expected) in [(-8., false), (-20., true)] {
        let mut provider = provider();
        let down = touch(kTouchStart, 1, [0.; 2]);
        send(&mut provider, down);
        let up = touch(kTouchEnd, 2, [0., y]);
        let result = send(&mut provider, up);
        assert_eq!(
            result.iter().any(|g| g.GetType() == kGestureFlingStart),
            expected
        );
        assert!(!result.iter().any(|g| g.GetType() == kGestureScrollUpdate));

        let mut blocked = direct_pan();
        send(&mut blocked, contact(kTouchStart, 1, 0, [0.; 2]));
        blocked.TouchArbitrationChanged(arbitration(1, TouchArbitration::Pending));
        let up = send(&mut blocked, contact(kTouchEnd, 2, 10, [0., y]));
        let kinds = up.iter().map(|g| g.GetType()).collect::<Vec<_>>();
        if expected {
            assert_eq!(kinds, [kGestureTapCancel]);
        } else {
            assert_eq!(kinds, [kGestureShowPress, kGestureTap]);
        }
    }
}

#[test]
fn delivered_contacts_charge_slop_once_and_keep_the_first_velocity_interval() {
    // One press and two moves. The first interval can include time held
    // before motion. Coalesced points must not replace either endpoint.
    let mut p = direct_pan();
    let raw = |kind, id, us, y| {
        touch_at(kind, id, us, [0., y])
    };
    send(&mut p, raw(kTouchStart, 1, 0, 0.));
    p.AddHistoricalMovement(&raw(kTouchMove, 2, 95_000, -4.));
    let first = send(&mut p, raw(kTouchMove, 2, 100_000, -15.));
    assert_eq!(first.last().unwrap().data.scroll_update.delta_y, -5.);
    p.AddHistoricalMovement(&raw(kTouchMove, 3, 105_000, -16.));
    let second = send(&mut p, raw(kTouchMove, 3, 110_000, -25.));
    assert_eq!(second.last().unwrap().data.scroll_update.delta_y, -10.);
    let end = send(&mut p, raw(kTouchEnd, 4, 114_000, -25.));
    let fling = end.last().unwrap();
    assert_eq!(fling.GetType(), kGestureFlingStart);
    // The two intervals give -150 and -1000 pt/s. Current pan velocity
    // is -320 pt/s, and the blended release is -192.5 pt/s.
    assert_eq!(fling.data.fling_start.velocity_y, -192.5);
}

#[test]
fn delivered_short_flick_blends_only_recognized_actions() {
    let mut p = direct_pan();
    let mut send_raw = |kind, id, us, y| {
        send(&mut p, touch_at(kind, id, us, [0., y]))
    };
    send_raw(kTouchStart, 1, 0, 0.);
    send_raw(kTouchMove, 2, 10_000, 8.);
    send_raw(kTouchMove, 3, 15_000, 11.);
    let end = send_raw(kTouchEnd, 4, 20_000, 13.).pop().unwrap();
    // 800 * .8 + 600 * .2. Only one move crossed slop.
    assert_eq!(end.data.fling_start.velocity_y, 760.);
}

#[test]
fn turning_a_corner_projects_both_actions_before_the_release_blend() {
    for (first, last, axes, expected) in [
        // A vertical start retains the 400 and 360 pt/s horizontal pan
        // velocities. Only a target that accepts X can use their blend.
        ([4., 20.], [6., 40.], [Some(2.), Some(30.)], [390., 2000.]),
        ([4., 20.], [6., 40.], [None, Some(30.)], [0., 2000.]),
        ([20., 0.], [20., 20.], [None, Some(10.)], [0., 400.]),
        ([0., 20.], [20., 20.], [Some(10.), None], [400., 0.]),
        ([20., 0.], [20., 20.], [Some(10.), Some(10.)], [1900., 100.]),
    ] {
        let mut p = direct_pan();
        send(&mut p, contact(kTouchStart, 1, 0, [0.; 2]));
        send(&mut p, contact(kTouchMove, 2, 10, first));
        send(&mut p, contact(kTouchMove, 3, 20, last));
        let end = send(&mut p, contact(kTouchEnd, 4, 22, last)).pop().unwrap();
        assert_eq!(end.GetType(), kGestureFlingStart);
        let mut queue = GestureEventQueue::<()>::ForWidget(ScrollPreferences::mobile());
        queue.TouchPanEnded(end.unique_touch_event_id, axes, false);
        queue.PassToFlingController(&end, end.TimeStamp(), false);
        let v = queue.CurrentFlingVelocity();
        assert_eq!([v.x(), v.y()], expected);
    }
}

#[test]
fn touch_action_cannot_restore_a_blocked_axis_when_the_target_arrives() {
    let mut p = direct_pan();
    p.SetTouchAction(TouchAction::kPanY);
    send(&mut p, contact(kTouchStart, 1, 0, [0.; 2]));
    send(&mut p, contact(kTouchMove, 2, 10, [20., 20.]));
    send(&mut p, contact(kTouchMove, 3, 20, [40., 40.]));
    let end = send(&mut p, contact(kTouchEnd, 4, 22, [40., 40.])).pop().unwrap();
    let mut fling = end.data.fling_start;
    assert_eq!([fling.velocity_x, fling.velocity_y], [0., 2000.]);
    fling.restrict_pan_axes([true, false]);
    assert_eq!(fling.routed_pan_velocity(), [0.; 2]);
    assert_eq!(fling.routed_current_velocity(), [0.; 2]);
}

#[test]
fn delivered_pan_stops_on_stationary_updates_not_a_timer() {
    // UIKitCore 23D8133, constant 1500 pt/s. A stationary move contributes
    // a zero interval to the recognizer. A gap without a move does not.
    for gap in [5, 55, 79, 80, 81, 150, 500] {
        for (stationary, current, release) in [
            (0, 1500., 1500.),
            (1, 1200., 1425.),
            (2, 0., 900.),
        ] {
            let mut p = direct_pan();
            send(&mut p, contact(kTouchStart, 1, 0, [0.; 2]));
            for i in 1..=3 + stationary {
                let y = f64::from(i.min(3)) * 15.;
                send(&mut p, contact(kTouchMove, i + 1, i64::from(i) * 10, [0., y]));
            }
            let lift = i64::from(3 + stationary) * 10 + gap;
            let up = contact(kTouchEnd, 5 + stationary, lift, [0., 45.]);
            let end = send(&mut p, up).pop().unwrap();
            assert_eq!(end.GetType(), kGestureFlingStart);
            let fling = end.data.fling_start;
            assert!((fling.routed_current_velocity()[1] - current).abs() < 1e-5, "{gap} ms");
            // The compositor checks current speed before allowing free
            // motion. At zero only a stretched edge may use the blend.
            assert_eq!(fling.velocity_y, release);
            let speed = fling.routed_current_velocity()[1];
            assert_eq!(speed < f64::from(fling.minimum_velocity), stationary == 2);
        }
    }
}

#[test]
fn raw_sample_pan_still_expires_after_a_long_gap() {
    let mut p = provider();
    send(&mut p, contact(kTouchStart, 1, 0, [0.; 2]));
    send(&mut p, contact(kTouchMove, 2, 10, [0., 15.]));
    send(&mut p, contact(kTouchMove, 3, 20, [0., 30.]));
    let up = send(&mut p, contact(kTouchEnd, 4, 170, [0., 30.]));
    assert_eq!(up.last().unwrap().GetType(), kGestureScrollEnd);
}

fn direct_pan() -> FilteredGestureProvider {
    FilteredGestureProvider::new(GestureProviderConfig::ForWidget(ScrollPreferences {
        velocity_from_deliveries: true,
        ..ScrollPreferences::mobile()
    }))
}

fn contact(kind: Type, id: u32, ms: i64, xy: [f64; 2]) -> WebTouchEvent {
    let mut e = touch_at(kind, id, ms * 1000, xy);
    e.delivery.as_mut().unwrap().time += Duration::from_millis(8);
    e
}

#[test]
fn grant_rebases_only_a_blocked_pan_and_never_replays_motion() {
    use TouchArbitration::{Granted, Pending};
    let mut p = direct_pan();
    send(&mut p, contact(kTouchStart, 1, 0, [0.; 2]));
    p.TouchArbitrationChanged(arbitration(1, Pending));
    let held = send(&mut p, contact(kTouchMove, 2, 8, [4., -15.]));
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].GetType(), kGestureTapCancel);
    p.TouchArbitrationChanged(arbitration(99, Granted));
    assert!(send(&mut p, contact(kTouchMove, 3, 16, [9., -39.])).is_empty());
    p.TouchArbitrationChanged(arbitration(1, Granted));
    let begin = send(&mut p, contact(kTouchMove, 4, 24, [12., -35.]));
    assert_eq!(begin[0].GetType(), kGestureScrollBegin);
    let delta = begin[1].data.scroll_update;
    assert_eq!((delta.delta_x, delta.delta_y), (3., 4.));
    p.TouchArbitrationChanged(arbitration(1, Pending));
    let next = send(&mut p, contact(kTouchMove, 5, 32, [21., -32.]));
    let delta = next[0].data.scroll_update;
    assert_eq!((delta.delta_x, delta.delta_y), (9., 3.));
}

#[test]
fn rebased_begin_keeps_its_velocity_even_without_a_scroll_delta() {
    use TouchArbitration::{Granted, Pending};
    for (first, second, slow) in [(10., 4., true), (-10., -16., false)] {
        let mut p = direct_pan();
        let change = |state| arbitration(1, state);
        send(&mut p, contact(kTouchStart, 1, 0, [0.; 2]));
        p.TouchArbitrationChanged(change(Pending));
        // Only the last blocked sample becomes Began. The first pair
        // blends to about -12 pt/s, the second to about -288 pt/s.
        send(&mut p, contact(kTouchMove, 2, 58, [0., first]));
        send(&mut p, contact(kTouchMove, 3, 66, [0., second]));
        p.TouchArbitrationChanged(change(Granted));
        for id in 4..=7 {
            let y = second - f64::from(id - 3) * 16.;
            send(&mut p, contact(kTouchMove, id, 66 + 8 * i64::from(id - 3), [0., y]));
        }
        let up = send(&mut p, contact(kTouchEnd, 8, 102, [0., second - 64.]));
        let fling = up.last().unwrap();
        assert_eq!(fling.GetType(), kGestureFlingStart);
        assert_eq!(fling.data.fling_start.pan_motion.slow_axis[1], slow);
        assert!(!fling.data.fling_start.pan_motion.positive[1]);
    }
}

#[test]
fn catching_a_fling_brakes_on_down_and_only_the_new_pan_can_restart_it() {
    use TouchArbitration::{Granted, Pending};

    for reverse in [false, true] {
        let mut p = direct_pan();
        let mut queue = GestureEventQueue::<()>::ForWidget(ScrollPreferences::mobile());
        send(&mut p, contact(kTouchStart, 1, 0, [0.; 2]));
        send(&mut p, contact(kTouchMove, 2, 10, [0., -30.]));
        let up = send(&mut p, contact(kTouchEnd, 3, 12, [0., -30.])).pop().unwrap();
        queue.PassToFlingController(&up, up.TimeStamp(), false);
        assert_eq!(queue.CurrentFlingVelocity().y(), -3000.);

        assert!(p.OnTouchEvent(&contact(kTouchStart, 4, 50, [0.; 2])).succeeded);
        let cancel = p.TakePendingFlingCancel().unwrap();
        let stop = queue.PassToFlingController(&cancel, cancel.TimeStamp(), false);
        assert!(stop.stopped_flinging);
        p.OnTouchEventAck(4, false, true);
        let change = |state| arbitration(4, state);
        p.TouchArbitrationChanged(change(Pending));
        if reverse {
            send(&mut p, contact(kTouchMove, 5, 60, [0., 15.]));
            send(&mut p, contact(kTouchMove, 6, 70, [0., 45.]));
        }
        let progress = queue.ProgressFling(TimeTicks::FromInternalValue(70_000), None);
        assert!(progress.generated.is_empty());
        p.TouchArbitrationChanged(change(Granted));
        let y = if reverse { 45. } else { 0. };
        let events = send(&mut p, contact(kTouchEnd, 7, 74, [0., y]));
        let next = events.iter().find(|e| e.GetType() == kGestureFlingStart);
        // Only one recognized action at grant, 0.8 * 1500 + 0.2 * 3000.
        assert_eq!(next.map(|e| e.data.fling_start.velocity_y), reverse.then_some(1800.));
    }
}

#[test]
fn caught_fling_rebases_only_when_the_first_move_shares_the_grant() {
    use TouchArbitration::{Granted, Pending, GrantQueued};
    for (catch, separate, expected) in [(false, false, -8.), (true, false, 0.), (true, true, -8.)] {
        let mut p = direct_pan();
        if catch {
            send(&mut p, contact(kTouchStart, 1, 0, [0.; 2]));
            send(&mut p, contact(kTouchMove, 2, 10, [0., -30.]));
            send(&mut p, contact(kTouchMove, 3, 20, [0., -60.]));
            let up = send(&mut p, contact(kTouchEnd, 4, 22, [0., -60.]));
            assert_eq!(up.last().unwrap().GetType(), kGestureFlingStart);
        }
        assert!(p.OnTouchEvent(&contact(kTouchStart, 5, 50, [0.; 2])).succeeded);
        assert_eq!(p.TakePendingFlingCancel().is_some(), catch);
        p.OnTouchEventAck(5, false, true);
        let change = |state| arbitration(5, state);
        p.TouchArbitrationChanged(change(Pending));
        p.TouchArbitrationChanged(change(GrantQueued));
        if separate {
            p.TouchArbitrationChanged(change(Granted));
        }
        let updates = send(&mut p, contact(kTouchMove, 6, 130, [0., -18.]));
        let dy = updates.iter().filter(|g| g.GetType() == kGestureScrollUpdate)
            .map(|g| g.data.scroll_update.delta_y).sum::<f32>();
        assert_eq!(dy, expected);
        p.TouchArbitrationChanged(change(Granted));
        let next = send(&mut p, contact(kTouchMove, 7, 150, [0., -36.]));
        assert_eq!(next.last().unwrap().data.scroll_update.delta_y, -18.);
    }
}

#[test]
fn catching_a_fling_rebases_even_before_crossing_slop() {
    use TouchArbitration::{Granted, GrantQueued, Pending};
    let mut p = direct_pan();
    send(&mut p, contact(kTouchStart, 1, 0, [0.; 2]));
    send(&mut p, contact(kTouchMove, 2, 10, [0., -30.]));
    send(&mut p, contact(kTouchEnd, 3, 15, [0., -30.]));
    assert!(p.OnTouchEvent(&contact(kTouchStart, 4, 50, [0.; 2])).succeeded);
    assert!(p.TakePendingFlingCancel().is_some());
    p.OnTouchEventAck(4, false, true);

    let change = |state| arbitration(4, state);
    p.TouchArbitrationChanged(change(Pending));
    send(&mut p, contact(kTouchMove, 5, 58, [0., -5.]));
    p.TouchArbitrationChanged(change(GrantQueued));
    send(&mut p, contact(kTouchMove, 6, 66, [0., -7.]));
    p.TouchArbitrationChanged(change(Granted));

    // Began was requested on down. The 10 pt threshold now starts at -7.
    let early = send(&mut p, contact(kTouchMove, 7, 74, [0., -13.]));
    assert!(!early.iter().any(|e| e.GetType() == kGestureScrollUpdate));
    let next = send(&mut p, contact(kTouchMove, 8, 82, [0., -22.]));
    assert_eq!(next.last().unwrap().data.scroll_update.delta_y, -5.);
}

#[test]
fn release_and_dispatch_can_straddle_the_first_crossing_of_slop() {
    use TouchArbitration::{Granted, Pending, GrantQueued};
    for (before, expected) in [(9., 3.), (11., 0.)] {
        let mut p = direct_pan();
        let change = |state| arbitration(1, state);
        send(&mut p, contact(kTouchStart, 1, 0, [0.; 2]));
        p.TouchArbitrationChanged(change(Pending));
        send(&mut p, contact(kTouchMove, 2, 8, [0., before]));
        p.TouchArbitrationChanged(change(GrantQueued));
        let updates = send(&mut p, contact(kTouchMove, 3, 16, [0., 13.]));
        let dy = updates.iter().filter(|g| g.GetType() == kGestureScrollUpdate)
            .map(|g| g.data.scroll_update.delta_y).sum::<f32>();
        assert_eq!(dy, expected);
        p.TouchArbitrationChanged(change(Granted));
        let next = send(&mut p, contact(kTouchMove, 4, 24, [0., 15.]));
        assert_eq!(next.last().unwrap().data.scroll_update.delta_y, 2.);
    }
}

#[test]
fn lift_immediately_after_grant_keeps_the_recognized_pan_velocity() {
    use TouchArbitration::{GrantQueued, Granted, Pending};
    for lift_delta in [2., 12.] {
        let mut p = direct_pan();
        let change = |state| arbitration(1, state);
        send(&mut p, contact(kTouchStart, 1, 0, [0.; 2]));
        p.TouchArbitrationChanged(change(Pending));
        send(&mut p, contact(kTouchMove, 2, 10, [0., 15.]));
        p.TouchArbitrationChanged(change(GrantQueued));
        assert!(send(&mut p, contact(kTouchMove, 3, 20, [0., 45.])).is_empty());
        p.TouchArbitrationChanged(change(Granted));

        let up = send(&mut p, contact(kTouchEnd, 4, 24, [0., 45. + lift_delta]));
        assert_eq!(
            up.iter().map(|e| e.GetType()).collect::<Vec<_>>(),
            [kGestureScrollBegin, kGestureFlingStart]
        );
        // Began observes 0.8 * 1500 + 0.2 * 3000 pt/s before the rebase.
        assert_eq!(up[1].data.fling_start.velocity_y, 1800.);
    }
}

#[test]
fn release_step_uses_strict_bounds_at_the_screens_maximum_rate() {
    for fps in [60., 120.] {
        let period = Duration::from_secs_f64(1. / fps);
        let lower = Duration::from_secs_f64(0.8 / fps);
        let upper = Duration::from_secs_f64(2.4 / fps);
        let us = Duration::from_micros(1);
        for (gap, expected) in [
            (lower - us, Duration::ZERO),
            (lower + us, period),
            (upper - us, period),
            (upper, Duration::ZERO),
        ] {
            let mut p = direct_pan();
            send(&mut p, contact(kTouchStart, 1, 0, [0.; 2]));
            let movement = contact(kTouchMove, 2, 10, [0., 20.]);
            let time = movement.delivery.unwrap().time + gap;
            send(&mut p, movement);
            let mut up = contact(kTouchEnd, 3, 14, [0., 20.]);
            up.delivery = Some(TouchDelivery { time, refresh_rate: fps });
            let end = send(&mut p, up).pop().unwrap();
            assert_eq!(end.data.fling_start.first_step, Some(expected));
        }
    }
}

#[test]
fn first_step_uses_a_blocked_pans_grant_even_without_visible_travel() {
    use TouchArbitration::{Granted, Pending};
    let period = Duration::from_secs_f64(1. / 120.);
    // Last blocked move is always 24 ms before lift. Only grant time varies.
    for (gap, expected) in [(3, Duration::ZERO), (9, period), (20, Duration::ZERO)] {
        let mut p = direct_pan();
        send(&mut p, contact(kTouchStart, 1, 0, [0.; 2]));
        p.TouchArbitrationChanged(arbitration(1, Pending));
        send(&mut p, contact(kTouchMove, 2, 10, [0., 20.]));
        let up = contact(kTouchEnd, 3, 34, [0., 20.]);
        p.TouchArbitrationChanged(TouchArbitrationChange {
            time: up.delivery.unwrap().time - Duration::from_millis(gap),
            ..arbitration(1, Granted)
        });
        let fling = send(&mut p, up).pop().unwrap();
        assert_eq!(fling.GetType(), kGestureFlingStart);
        assert_eq!(fling.data.fling_start.first_step, Some(expected));
    }
}

#[test]
fn early_grant_preserves_slop_and_pending_lift_or_cancel_cannot_fling() {
    use TouchArbitration::{Granted, Pending};
    for end in [kTouchCancel, kTouchEnd] {
        let mut p = direct_pan();
        send(&mut p, contact(kTouchStart, 1, 0, [0.; 2]));
        p.TouchArbitrationChanged(arbitration(1, Pending));
        send(&mut p, contact(kTouchMove, 2, 8, [0., -32.]));
        let events = send(&mut p, contact(end, 3, 10, [0., -32.]));
        assert!(events.iter().all(|g| g.GetType() == kGestureTapCancel));
        send(&mut p, contact(kTouchStart, 4, 50, [0.; 2]));
        p.TouchArbitrationChanged(arbitration(4, Pending));
        send(&mut p, contact(kTouchMove, 5, 58, [0., 8.]));
        p.TouchArbitrationChanged(arbitration(4, Granted));
        let events = send(&mut p, contact(kTouchMove, 6, 66, [0., 15.]));
        assert_eq!(events.last().unwrap().data.scroll_update.delta_y, 5.);
    }
}

#[test]
fn accumulated_travel_without_a_pan_preserves_tap() {
    let mut p = direct_pan();
    send(&mut p, contact(kTouchStart, 1, 0, [0.; 2]));
    send(&mut p, contact(kTouchMove, 2, 20, [6., 0.]));
    send(&mut p, contact(kTouchMove, 3, 40, [0., 0.]));
    let events = send(&mut p, contact(kTouchEnd, 4, 50, [0., 0.]));
    assert!(events.iter().any(|g| g.GetType() == kGestureTap));
    assert!(!events
        .iter()
        .any(|g| matches!(g.GetType(), kGestureScrollBegin | kGestureFlingStart)));
}

#[test]
fn raw_pan_at_threshold_cancels_tap_without_moving_content() {
    let mut p = direct_pan();
    send(&mut p, contact(kTouchStart, 1, 0, [0.; 2]));
    let cross = contact(kTouchMove, 2, 80, [0., -10.]);
    assert!(p.OnTouchEvent(&cross).moved_beyond_slop_region);
    let events = p.OnTouchEventAck(2, false, true);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].GetType(), kGestureTapCancel);
    assert!(p.NextDeadline().is_none());
    assert!(send(&mut p, contact(kTouchEnd, 3, 160, [0., -10.])).is_empty());
}

#[test]
fn raw_pan_delivers_excess_on_crossing_and_keeps_in_flight_reversal() {
    let mut p = direct_pan();
    send(&mut p, contact(kTouchStart, 1, 0, [0.; 2]));
    // The 8 ms sample arrives at 18 ms. The next two samples already exist.
    let cross = contact(kTouchMove, 2, 8, [7., -24.]);
    assert!(p.OnTouchEvent(&cross).moved_beyond_slop_region);
    let events = p.OnTouchEventAck(2, false, true);
    assert_eq!(
        events.iter().map(|g| g.GetType()).collect::<Vec<_>>(),
        [kGestureTapCancel, kGestureScrollBegin, kGestureScrollUpdate]
    );
    let delta = events[2].data.scroll_update;
    assert_eq!((delta.delta_x, delta.delta_y), (0., -14.));
    assert!(p.NextDeadline().is_none());
    for (id, ms, xy, expected) in [
        (3, 12, [9., -18.], (2., 6.)),
        (4, 16, [13., -5.], (4., 13.)),
    ] {
        let events = send(&mut p, contact(kTouchMove, id, ms, xy));
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].GetType(), kGestureScrollUpdate);
        let delta = events[0].data.scroll_update;
        assert_eq!((delta.delta_x, delta.delta_y), expected);
    }
}

#[test]
fn raw_pan_respects_document_consumption_with_out_of_order_acks() {
    for consumed in [false, true] {
        let mut p = direct_pan();
        send(&mut p, contact(kTouchStart, 1, 0, [0.; 2]));
        p.OnTouchEvent(&contact(kTouchMove, 2, 10, [0., -20.]));
        p.OnTouchEvent(&contact(kTouchEnd, 3, 12, [0., -20.]));
        assert!(p.OnTouchEventAck(3, false, true).is_empty());
        let events = p.OnTouchEventAck(2, consumed, true);
        // A consumed move still brackets the scroll when down was accepted.
        // It must produce neither a displacement nor momentum.
        let kinds: Vec<_> = events.iter().map(|g| g.GetType()).collect();
        if consumed {
            assert_eq!(
                kinds,
                [kGestureTapCancel, kGestureScrollBegin, kGestureScrollEnd]
            );
        } else {
            assert_eq!(
                kinds,
                [
                    kGestureTapCancel,
                    kGestureScrollBegin,
                    kGestureScrollUpdate,
                    kGestureFlingStart
                ]
            );
            assert_eq!(events[2].data.scroll_update.delta_y, -10.);
            assert_eq!(events[3].data.fling_start.velocity_y, -2000.);
        }
    }
}

#[test]
fn cancelled_raw_pan_ends_without_a_fling_and_allows_the_next_tap() {
    let mut p = direct_pan();
    send(&mut p, contact(kTouchStart, 1, 0, [0.; 2]));
    send(&mut p, contact(kTouchMove, 2, 10, [0., 15.]));
    let cancel = send(&mut p, contact(kTouchCancel, 3, 11, [0., 15.]));
    assert!(cancel.iter().any(|g| g.GetType() == kGestureScrollEnd));
    assert!(!cancel
        .iter()
        .any(|g| matches!(g.GetType(), kGestureTap | kGestureFlingStart)));
    assert!(
        !p.OnTouchEvent(&contact(kTouchStart, 4, 12, [0.; 2]))
            .moved_beyond_slop_region
    );
    p.OnTouchEventAck(4, false, true);
    let tap = send(&mut p, contact(kTouchEnd, 5, 13, [0.; 2]));
    assert!(tap.iter().any(|g| g.GetType() == kGestureTap));
}

#[test]
fn raw_pan_uses_displacement_from_down_across_reversals() {
    let mut p = direct_pan();
    send(&mut p, contact(kTouchStart, 1, 0, [0.; 2]));
    for (id, ms, y) in [(2, 5, 5.), (3, 10, -1.), (4, 16, -7.)] {
        let e = contact(kTouchMove, id, ms, [0., y]);
        assert!(!p.OnTouchEvent(&e).moved_beyond_slop_region);
        assert!(p.OnTouchEventAck(id, false, true).is_empty());
    }
    let begin = send(&mut p, contact(kTouchMove, 5, 24, [0., -13.]));
    assert_eq!(begin[0].GetType(), kGestureTapCancel);
    assert_eq!(begin[1].GetType(), kGestureScrollBegin);
    assert_eq!(begin[2].GetType(), kGestureScrollUpdate);
    assert_eq!(begin[2].data.scroll_update.delta_y, -3.);
}

#[test]
fn raw_pan_displacement_is_independent_of_delivery_time() {
    for delay_ms in [0, 32] {
        let mut p = direct_pan();
        send(&mut p, contact(kTouchStart, 1, 0, [0.; 2]));
        let mut cross = contact(kTouchMove, 2, 8, [0., -14.]);
        cross.delivery.as_mut().unwrap().time += Duration::from_millis(delay_ms);
        let begin = send(&mut p, cross);
        assert_eq!(begin[2].data.scroll_update.delta_y, -4.);
        let mut reverse = contact(kTouchMove, 3, 12, [0., -11.]);
        reverse.delivery.as_mut().unwrap().time += Duration::from_millis(delay_ms);
        let next = send(&mut p, reverse);
        assert_eq!(next[0].data.scroll_update.delta_y, 3.);
    }
}
