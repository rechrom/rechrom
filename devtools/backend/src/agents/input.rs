use crate::{CDPBackend, Inspector, TargetAction, MAX_BODY};
pub use browser_inspection::input::*;
use serde_json::{json, Value};
trait FromParams: Sized {
    fn from_params(params: &Value) -> Result<Self, String>;
}
impl FromParams for KeyInjection {
    fn from_params(params: &Value) -> Result<Self, String> {
        let event_type = match params.get("type").and_then(Value::as_str) {
            Some("rawKeyDown") => KeyAction::Down,
            Some("keyDown") => KeyAction::DownWithChar,
            Some("char") => KeyAction::Char,
            Some("keyUp") => KeyAction::Up,
            _ => return Err("type must be rawKeyDown, keyDown, char or keyUp".into()),
        };
        let key = params
            .get("key")
            .map(|v| v.as_str().ok_or("key must be a string"))
            .transpose()?
            .unwrap_or("");
        if key.len() > 256 {
            return Err("key exceeds 256 bytes".into());
        }
        let text = params
            .get("text")
            .map(|v| v.as_str().ok_or("text must be a string"))
            .transpose()?
            .unwrap_or("");
        let code = params
            .get("code")
            .map(|v| v.as_str().ok_or("code must be a string"))
            .transpose()?
            .unwrap_or("");
        let unmodified_text = params
            .get("unmodifiedText")
            .map(|v| v.as_str().ok_or("unmodifiedText must be a string"))
            .transpose()?
            .unwrap_or(text);
        let native_virtual_key_code = params
            .get("nativeVirtualKeyCode")
            .map(|v| {
                v.as_i64()
                    .and_then(|value| i32::try_from(value).ok())
                    .ok_or("nativeVirtualKeyCode must be a signed 32-bit integer")
            })
            .transpose()?
            .unwrap_or(0);
        let is_system_key = params
            .get("isSystemKey")
            .map(|v| v.as_bool().ok_or("isSystemKey must be a boolean"))
            .transpose()?
            .unwrap_or(false);
        if code.len() > 256 {
            return Err("code exceeds 256 bytes".into());
        }
        let windows_virtual_key_code = params
            .get("windowsVirtualKeyCode")
            .map(|v| {
                v.as_u64()
                    .and_then(|value| u32::try_from(value).ok())
                    .ok_or("windowsVirtualKeyCode must be an unsigned 32-bit integer")
            })
            .transpose()?
            .unwrap_or(0);
        let location = if params
            .get("isKeypad")
            .map(|v| v.as_bool().ok_or("isKeypad must be a boolean"))
            .transpose()?
            .unwrap_or(false)
        {
            3
        } else if code.ends_with("Left") {
            1
        } else if code.ends_with("Right") {
            2
        } else {
            0
        };
        if text.len() > MAX_BODY {
            return Err("text exceeds 64 KiB".into());
        }
        let modifiers = params
            .get("modifiers")
            .map(|v| {
                v.as_u64()
                    .filter(|n| *n <= 15)
                    .ok_or("modifiers must be an integer in [0, 15]")
            })
            .transpose()?
            .unwrap_or(0);
        let repeat = params
            .get("autoRepeat")
            .map(|v| v.as_bool().ok_or("autoRepeat must be a boolean"))
            .transpose()?
            .unwrap_or(false);
        let mut commands = params
            .get("commands")
            .map(|value| {
                value
                    .as_array()
                    .ok_or("commands must be an array of strings")?
                    .iter()
                    .map(|command| {
                        command
                            .as_str()
                            .map(str::to_owned)
                            .ok_or("commands must be an array of strings")
                    })
                    .collect::<Result<Vec<_>, _>>()
            })
            .transpose()?
            .unwrap_or_default();
        if event_type == KeyAction::Char {
            commands.clear();
        }
        Ok(Self {
            commands,
            event_type,
            key: key.into(),
            code: code.into(),
            text: text.into(),
            unmodified_text: unmodified_text.into(),
            native_virtual_key_code,
            is_system_key,
            windows_virtual_key_code,
            location,
            modifiers: modifiers as u8,
            repeat,
        })
    }
}

impl FromParams for WheelInjection {
    fn from_params(params: &Value) -> Result<Self, String> {
        // Bound the local control input independently of any browser types.
        // The embedding performs normal viewport hit testing after queueing.
        let number = |name: &str, minimum: f64| -> Result<f64, String> {
            params
                .get(name)
                .and_then(Value::as_f64)
                .filter(|value| value.is_finite() && (minimum..=1_000_000.0).contains(value))
                .ok_or_else(|| format!("{name} must be finite and in [{minimum}, 1000000]"))
        };
        let phase = match params
            .get("phase")
            .map(|v| v.as_str().ok_or("phase must be a string"))
            .transpose()?
        {
            None | Some("changed" | "none") => ScrollPhase::Changed,
            Some("began") => ScrollPhase::Began,
            Some("ended") => ScrollPhase::Ended,
            Some("cancelled") => ScrollPhase::Cancelled,
            _ => return Err("phase must be began, changed, ended, cancelled or none".into()),
        };
        let precise = match params.get("precise") {
            None => true,
            Some(value) => value.as_bool().ok_or("precise must be a boolean")?,
        };
        let optional_number = |name: &str| -> Result<Option<f64>, String> {
            params
                .get(name)
                .map(|value| {
                    value
                        .as_f64()
                        .filter(|value| value.is_finite())
                        .ok_or_else(|| format!("{name} must be finite"))
                })
                .transpose()
        };
        let optional_u64 = |name: &str| -> Result<Option<u64>, String> {
            params
                .get(name)
                .map(|value| {
                    value
                        .as_u64()
                        .ok_or_else(|| format!("{name} must be an unsigned integer"))
                })
                .transpose()
        };
        let native = match (
            optional_number("timestamp_seconds")?,
            optional_u64("platform_phase")?,
            optional_u64("momentum_phase")?,
        ) {
            (Some(timestamp_seconds), Some(phase), Some(momentum_phase)) => Some(WheelTiming {
                timestamp_seconds,
                phase,
                momentum_phase,
            }),
            (None, None, None) => None,
            _ => {
                return Err(
                    "platform timestamp, phase and momentum phase must be provided together".into(),
                )
            }
        };
        Ok(Self {
            x: number("x", 0.0)?,
            y: number("y", 0.0)?,
            delta_x: number("delta_x", -1_000_000.0)?,
            delta_y: number("delta_y", -1_000_000.0)?,
            phase,
            precise,
            native,
            scale_factor: optional_number("scale_factor")?,
        })
    }
}

/// CDP `Input.synthesizeScrollGesture`, generated in-process like Chromium's
/// SyntheticGestureController / SyntheticSmoothMoveGesture
/// (content/common/input/synthetic_gesture_controller.cc,
/// synthetic_smooth_move_gesture.cc). A repeating timer at
/// `kFlushInputRateInMs` emits the precise wheel delta accumulated since the
/// gesture began, so pacing does not depend on the protocol client.
struct ScrollGesture {
    x: f64,
    y: f64,
    distance_x: f64,
    distance_y: f64,
    speed: f64,
}

impl ScrollGesture {
    // Source: content/common/input/synthetic_gesture_controller.cc
    const FLUSH_INPUT_RATE: std::time::Duration = std::time::Duration::from_millis(16);

    fn from_params(params: &Value) -> Result<Self, String> {
        let number = |name: &str, default: Option<f64>| -> Result<f64, String> {
            match params.get(name) {
                None => default.ok_or_else(|| format!("{name} is required")),
                Some(value) => value
                    .as_f64()
                    .filter(|value| value.is_finite() && value.abs() <= 1_000_000.0)
                    .ok_or_else(|| format!("{name} must be finite and within 1000000")),
            }
        };
        // Source: protocol Input.synthesizeScrollGesture; speed defaults to 800.
        let speed = number("speed", Some(800.0))?;
        if speed <= 0.0 {
            return Err("speed must be positive".into());
        }
        Ok(Self {
            x: number("x", None)?,
            y: number("y", None)?,
            distance_x: number("xDistance", Some(0.0))?,
            distance_y: number("yDistance", Some(0.0))?,
            speed,
        })
    }

    fn event(&self, delta_x: f64, delta_y: f64, phase: ScrollPhase) -> WheelInjection {
        WheelInjection {
            x: self.x,
            y: self.y,
            delta_x,
            delta_y,
            phase,
            precise: true,
            native: None,
            scale_factor: None,
        }
    }

    fn run(&self, backend: &CDPBackend) -> Result<(), String> {
        let wheel = |sample| backend.apply(TargetAction::Wheel(sample));
        let total = self.distance_x.hypot(self.distance_y);
        let duration = std::time::Duration::from_secs_f64(total / self.speed);
        // CDP distances are content movement: positive yDistance scrolls up,
        // which is a negative wheel scroll delta.
        let (unit_x, unit_y) = if total > 0.0 {
            (-self.distance_x / total, -self.distance_y / total)
        } else {
            (0.0, 0.0)
        };
        // SyntheticSmoothMoveGesture::ForwardMouseWheelInputEvents sends no
        // separate zero-delta began event: the first nonzero delta carries
        // kPhaseBegan (needs_scroll_begin_), later ones kPhaseChanged. Blink
        // dispatches a DOM wheel event for every began/changed event
        // (MouseWheelEventManager::HandleWheelEvent), so a zero-delta began
        // would add a DOM wheel event Chromium never fires.
        let mut needs_scroll_begin = true;
        let start = std::time::Instant::now();
        let mut sent = 0.0;
        let mut tick = 1u32;
        while sent < total {
            let due = start + Self::FLUSH_INPUT_RATE * tick;
            let now = std::time::Instant::now();
            if due > now {
                std::thread::sleep(due - now);
            }
            tick += 1;
            // SyntheticSmoothMoveGesture::GetPositionDeltaAtTime.
            let elapsed = start.elapsed();
            let progress = if elapsed >= duration || duration.is_zero() {
                total
            } else {
                total * elapsed.as_secs_f64() / duration.as_secs_f64()
            };
            let delta = progress - sent;
            if delta > 0.0 {
                let phase = if needs_scroll_begin {
                    ScrollPhase::Began
                } else {
                    ScrollPhase::Changed
                };
                wheel(self.event(unit_x * delta, unit_y * delta, phase))?;
                needs_scroll_begin = false;
                sent = progress;
            }
        }
        wheel(self.event(0.0, 0.0, ScrollPhase::Ended))
    }
}

impl FromParams for MouseInjection {
    fn from_params(params: &Value) -> Result<Self, String> {
        let target_id = params
            .get("target_id")
            .map(|v| {
                v.as_u64()
                    .filter(|id| matches!(*id, 1 | 2))
                    .ok_or("target_id must be 1 (page) or 2 (browser toolbar)")
            })
            .transpose()?
            .unwrap_or(1);
        let number = |name: &str| -> Result<f64, String> {
            params
                .get(name)
                .and_then(Value::as_f64)
                .filter(|value| value.is_finite() && (0.0..=1_000_000.0).contains(value))
                .ok_or_else(|| format!("{name} must be finite and in [0, 1000000]"))
        };
        let event_type = match params.get("type").and_then(Value::as_str) {
            Some("mouseMoved") => MouseAction::Move,
            Some("mousePressed") => MouseAction::Down,
            Some("mouseReleased") => MouseAction::Up,
            None => return Err("type must be a string".into()),
            _ => return Err("type must be mouseMoved, mousePressed or mouseReleased".into()),
        };
        let button = match params.get("button").and_then(Value::as_str) {
            None if event_type == MouseAction::Move => PointerButton::None,
            None | Some("left") => PointerButton::Left,
            Some("none") => PointerButton::None,
            Some("right") => PointerButton::Right,
            Some("middle") => PointerButton::Middle,
            _ => return Err("button must be none, left, right or middle".into()),
        };
        let click_count = params
            .get("clickCount")
            .map(|value| {
                value
                    .as_u64()
                    .ok_or("clickCount must be an unsigned integer")
            })
            .transpose()?
            .unwrap_or(1);
        // Chromium's InputHandler::DispatchMouseEvent passes clickCount through
        // unchanged (content/browser/devtools/protocol/input_handler.cc), so a
        // triple click reaches SelectionController::HandleTripleClick.
        let click_count = u32::try_from(click_count).map_err(|_| "clickCount is too large")?;
        Ok(Self {
            target_id,
            event_type,
            x: number("x")?,
            y: number("y")?,
            button,
            click_count: i32::try_from(click_count).unwrap_or(i32::MAX),
        })
    }
}

fn parse_touch_points(params: &Value) -> Result<Vec<TouchPointInjection>, String> {
    let list = match params.get("touchPoints") {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(Value::Array(list)) => list,
        Some(_) => return Err("touchPoints must be an array".into()),
    };
    let mut points: Vec<TouchPointInjection> = Vec::with_capacity(list.len());
    for (index, point) in list.iter().enumerate() {
        let number = |name: &str, default: Option<f64>| -> Result<f64, String> {
            match point.get(name) {
                None | Some(Value::Null) => {
                    default.ok_or_else(|| format!("touchPoints[{index}].{name} is required"))
                }
                Some(value) => value
                    .as_f64()
                    .filter(|value| value.is_finite() && value.abs() <= 1_000_000.0)
                    .ok_or_else(|| format!("touchPoints[{index}].{name} must be finite")),
            }
        };
        // input_handler.cc: a point without an id takes its index.
        let id = match point.get("id") {
            None | Some(Value::Null) => index as u64,
            Some(value) => value
                .as_f64()
                .filter(|id| id.is_finite() && *id >= 0.0 && id.fract() == 0.0)
                .map(|id| id as u64)
                .ok_or_else(|| format!("touchPoints[{index}].id must be a non-negative integer"))?,
        };
        if points.iter().any(|p| p.id == id) {
            return Err("TouchPoint ids must be unique".into());
        }
        points.push(TouchPointInjection {
            id,
            x: number("x", None)?,
            y: number("y", None)?,
            radius_x: number("radiusX", Some(1.0))?,
            radius_y: number("radiusY", Some(1.0))?,
            rotation_angle: number("rotationAngle", Some(0.0))?,
            force: number("force", Some(f64::NAN))?,
        });
    }
    Ok(points)
}

/// InputHandler::DispatchTouchEvent (content/browser/devtools/protocol/
/// input_handler.cc): "One event per any changed point (compared to previous
/// touch event in a sequence) is generated, emulating pressing/moving/
/// releasing points one by one." Points missing from the new list are
/// released one at a time, moved points go out together in one move, then
/// each new point is pressed in its own start. touchCancel cancels every
/// active point; touchEnd / touchCancel carry no points.
fn touch_packets(
    target_id: u64,
    kind: &str,
    points: Vec<TouchPointInjection>,
    active: &mut Vec<TouchPointInjection>,
) -> Result<Vec<TouchInjection>, String> {
    let ends = matches!(kind, "touchEnd" | "touchCancel");
    if !matches!(
        kind,
        "touchStart" | "touchMove" | "touchEnd" | "touchCancel"
    ) {
        return Err("type must be touchStart, touchMove, touchEnd or touchCancel".into());
    }
    if ends && !points.is_empty() {
        return Err("TouchEnd and TouchCancel must not have any touch points.".into());
    }
    if !ends && points.is_empty() {
        return Err("TouchStart and TouchMove must have at least one touch point.".into());
    }
    fn snapshot(
        active: &[TouchPointInjection],
        state_of: &dyn Fn(u64) -> TouchInjectionPointState,
    ) -> Vec<(TouchInjectionPointState, TouchPointInjection)> {
        active.iter().map(|p| (state_of(p.id), p.clone())).collect()
    }
    let mut packets = Vec::new();
    if kind == "touchCancel" {
        if !active.is_empty() {
            packets.push(TouchInjection {
                target_id,
                event_type: TouchInjectionType::Cancel,
                points: snapshot(active, &|_| TouchInjectionPointState::Cancelled),
            });
        }
        active.clear();
        return Ok(packets);
    }
    // Released points, one by one.
    while let Some(index) = active
        .iter()
        .position(|p| !points.iter().any(|n| n.id == p.id))
    {
        let released = active[index].id;
        packets.push(TouchInjection {
            target_id,
            event_type: TouchInjectionType::End,
            points: snapshot(active, &|id| {
                if id == released {
                    TouchInjectionPointState::Released
                } else {
                    TouchInjectionPointState::Stationary
                }
            }),
        });
        active.remove(index);
    }
    // Moved points, together.
    let mut moved = Vec::new();
    for point in active.iter_mut() {
        if let Some(next) = points.iter().find(|n| n.id == point.id) {
            if next != point {
                *point = next.clone();
                moved.push(point.id);
            }
        }
    }
    if !moved.is_empty() {
        packets.push(TouchInjection {
            target_id,
            event_type: TouchInjectionType::Move,
            points: snapshot(active, &|id| {
                if moved.contains(&id) {
                    TouchInjectionPointState::Moved
                } else {
                    TouchInjectionPointState::Stationary
                }
            }),
        });
    }
    // Pressed points, one by one.
    for point in points {
        if active.iter().any(|p| p.id == point.id) {
            continue;
        }
        let pressed = point.id;
        active.push(point);
        packets.push(TouchInjection {
            target_id,
            event_type: TouchInjectionType::Start,
            points: snapshot(active, &|id| {
                if id == pressed {
                    TouchInjectionPointState::Pressed
                } else {
                    TouchInjectionPointState::Stationary
                }
            }),
        });
    }
    Ok(packets)
}
pub(crate) fn dispatch(
    backend: &CDPBackend,
    inspector: &Inspector,
    method: &str,
    params: &Value,
) -> Result<Value, String> {
    match method {
        "Input.dispatchWheel" => {
            let input = WheelInjection::from_params(params)?;
            backend.apply(TargetAction::Wheel(input))?;
            // This acknowledges queueing, not completion or presentation.
            Ok(json!({}))
        }
        "Input.synthesizeScrollGesture" => {
            let gesture = ScrollGesture::from_params(params)?;
            // Like CDP, respond once every event of the gesture has been queued.
            gesture.run(backend)?;
            Ok(json!({}))
        }
        "Input.dispatchMouseEvent" => {
            let input = MouseInjection::from_params(params)?;
            backend.apply(TargetAction::Mouse(input))?;
            // This acknowledges queueing, not completion or presentation.
            Ok(json!({}))
        }
        "Input.dispatchTouchEvent" => {
            let target_id = params
                .get("target_id")
                .map(|v| {
                    v.as_u64()
                        .filter(|id| matches!(*id, 1 | 2))
                        .ok_or("target_id must be 1 (page) or 2 (browser toolbar)")
                })
                .transpose()?
                .unwrap_or(1);
            let kind = params
                .get("type")
                .and_then(Value::as_str)
                .ok_or("type must be a string")?;
            let points = parse_touch_points(params)?;
            let target = backend.target()?;
            let packets = {
                let mut active = inspector.active_touch_points.lock().unwrap();
                touch_packets(target_id, kind, points, &mut active)?
            };
            for packet in packets {
                target.apply(TargetAction::Touch(packet))?;
            }
            // Acknowledges queueing, not dispatch.
            Ok(json!({}))
        }
        "Input.insertText" => {
            let text = params
                .get("text")
                .and_then(Value::as_str)
                .ok_or("text must be a string")?;
            if text.len() > MAX_BODY {
                return Err("text exceeds 64 KiB".into());
            }
            backend.apply(TargetAction::Text(text.to_owned()))?;
            // This acknowledges queueing, not completion or presentation.
            Ok(json!({}))
        }
        "Input.imeSetComposition" => {
            let text = params
                .get("text")
                .and_then(Value::as_str)
                .ok_or("text must be a string")?;
            if text.len() > MAX_BODY {
                return Err("text exceeds 64 KiB".into());
            }
            let utf16_length = text.encode_utf16().count();
            let offset = |name: &str| -> Result<usize, String> {
                params
                    .get(name)
                    .and_then(Value::as_u64)
                    .and_then(|value| usize::try_from(value).ok())
                    .filter(|value| *value <= utf16_length)
                    .ok_or_else(|| format!("{name} must be a UTF-16 offset within text"))
            };
            let input = ImeCompositionInjection {
                text: text.to_owned(),
                selection_start: offset("selectionStart")?,
                selection_end: offset("selectionEnd")?,
            };
            backend.apply(TargetAction::Composition(input))?;
            Ok(json!({}))
        }
        "Input.dispatchKeyEvent" => {
            let input = KeyInjection::from_params(params)?;
            backend.apply(TargetAction::Key(input))?;
            // This acknowledges queueing, not dispatch or navigation completion.
            Ok(json!({}))
        }
        _ => Err(format!("Unknown method: {method}")),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wheel_control_validates_coordinates_units_and_gesture_phase() {
        let params = json!({"x":640,"y":350,"delta_x":-0.625,"delta_y":12.25});
        let wheel = WheelInjection::from_params(&params).unwrap();
        assert_eq!(wheel.delta_x, -0.625);
        assert_eq!(wheel.delta_y, 12.25);
        assert_eq!(wheel.phase, ScrollPhase::Changed);
        assert!(wheel.precise);
        for (field, invalid) in [
            ("x", json!(-1)),
            ("y", json!(1_000_001)),
            ("delta_x", json!("12")),
            ("delta_y", Value::Null),
            ("phase", json!("momentum")),
            ("precise", json!(1)),
        ] {
            let mut bad = params.clone();
            bad[field] = invalid;
            assert!(WheelInjection::from_params(&bad).is_err(), "{field}");
        }
        let mut boundary = params;
        boundary["phase"] = json!("ended");
        boundary["precise"] = json!(false);
        assert!(!WheelInjection::from_params(&boundary).unwrap().precise);
    }
    #[test]
    fn key_and_mouse_parameters() {
        let key = KeyInjection::from_params(&json!({"type":"rawKeyDown", "key":"Enter"})).unwrap();
        assert_eq!(key.key, "Enter");
        assert_eq!(key.modifiers, 0);
        let character = KeyInjection::from_params(&json!({"type":"char", "text":"a", "unmodifiedText":"a", "nativeVirtualKeyCode":0, "isSystemKey":false})).unwrap();
        assert_eq!(character.event_type, KeyAction::Char);
        assert_eq!(character.text, "a");
        assert_eq!(character.unmodified_text, "a");
        assert!(
            KeyInjection::from_params(&json!({"type":"keyDown", "key":"a", "modifiers":16}))
                .is_err()
        );
        assert_eq!(
            MouseInjection::from_params(
                &json!({"type":"mousePressed", "x":200, "y":60, "target_id":2})
            )
            .unwrap()
            .target_id,
            2
        );
        assert!(MouseInjection::from_params(
            &json!({"type":"mouseMoved", "x":0, "y":0, "target_id":3})
        )
        .is_err());
    }
}
