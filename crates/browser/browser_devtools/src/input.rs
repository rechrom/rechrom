//! Translate protocol input to the same window samples used by the platform.
use crate::{
    inspection::{
        ImeCompositionInjection, KeyInjection, MouseInjection, TouchInjection, WheelInjection,
    },
    Command, TabTarget,
};
use interaction::input_events::InputEvent;
use std::time::Instant;
use window_compositor::Viewport;

impl TabTarget {
    fn input(&self, event: InputEvent, queued_at: Instant) -> Result<(), String> {
        self.send(Command::Input(event, queued_at))
            .map_err(str::to_owned)
    }
}

fn target_top(viewport: Viewport, target: u64) -> f64 {
    match target {
        crate::CONTENT_TRACE_TARGET => viewport.content_top_dip(),
        crate::TOOLBAR_TRACE_TARGET => f64::from(viewport.toolbar_top()) / viewport.scale,
        _ => 0.0,
    }
}

impl TabTarget {
    pub(super) fn wheel(&self, wheel: WheelInjection) -> Result<(), String> {
        use interaction::input_events::EventModifiers;
        use interaction::input_events::Offset;
        let phase = match wheel.phase.as_str() {
            "began" => interaction::input_events::WheelPhase::kBegan,
            "changed" | "none" => interaction::input_events::WheelPhase::kChanged,
            "ended" => interaction::input_events::WheelPhase::kEnded,
            "cancelled" => interaction::input_events::WheelPhase::kCancelled,
            _ => return Err("Unsupported wheel phase".into()),
        };
        let scale = wheel.scale_factor.unwrap_or(1.0);
        let platform_metadata = match (
            wheel.timestamp_seconds,
            wheel.platform_phase,
            wheel.momentum_phase,
        ) {
            (Some(timestamp_seconds), Some(phase), Some(momentum_phase)) => {
                Some(interaction::input_events::WheelMetadata {
                    timestamp_seconds,
                    phase,
                    momentum_phase,
                })
            }
            (None, None, None) => None,
            _ => {
                return Err(
                    "platform timestamp, phase and momentum phase must be provided together".into(),
                )
            }
        };
        // Both synthetic control input and captured platform replay enter before
        // the common phase handler, rails filter and frame-aligned queue.
        let sample = platform::host::wheel::WheelSample {
            delta: Offset {
                x: -wheel.delta_x * scale,
                y: -wheel.delta_y * scale,
            },
            precise: true,
            phase,
            native: platform_metadata,
            position: Offset {
                x: wheel.x,
                y: wheel.y,
            },
            modifiers: EventModifiers::default(),
            scale,
            observed_at: Instant::now(),
        };
        self.send(Command::Wheel(sample))
            .map_err(|error| error.to_string())
    }

    pub(super) fn mouse(&self, mouse: MouseInjection) -> Result<(), String> {
        use interaction::input_events::Offset;
        use interaction::input_events::{InputEvent, MouseButton, MouseEvent, MouseEventType};
        let button = match mouse.button.as_str() {
            "none" => MouseButton::kNone,
            "left" => MouseButton::kPrimary,
            "right" => MouseButton::kSecondary,
            "middle" => MouseButton::kMiddle,
            _ => return Err("Unsupported mouse button".into()),
        };
        let kind = match mouse.event_type.as_str() {
            "mouseMoved" => MouseEventType::kMove,
            "mousePressed" => MouseEventType::kDown,
            "mouseReleased" => MouseEventType::kUp,
            _ => return Err("Unsupported mouse event type".into()),
        };
        // Mouse moves report pressed buttons independently of the changed button.
        let event = MouseEvent {
            r#type: kind,
            button: if kind == MouseEventType::kMove {
                MouseButton::kNone
            } else {
                button
            },
            click_count: i32::try_from(mouse.click_count).unwrap_or(i32::MAX),
            buttons: if kind == MouseEventType::kUp {
                0
            } else {
                button.ButtonsMask()
            },
            position: Offset {
                x: mouse.x,
                y: mouse.y + target_top(*self.window.viewport.lock().unwrap(), mouse.target_id),
            },
            ..Default::default()
        };
        self.input(InputEvent::Mouse(event), Instant::now())
    }

    pub(super) fn touch(&self, touch: TouchInjection) -> Result<(), String> {
        use crate::inspection::{TouchInjectionPointState as S, TouchInjectionType as T};
        use interaction::input_events::{
            InputEvent, Offset, TouchEvent, TouchEventType, TouchPoint, TouchPointState,
        };
        // ui::GetNextTouchEventId: one process-wide sequence. Native window
        // touches count from 1 in the input state; protocol touches take the
        // upper half so the two never share an id.
        static NEXT_ID: std::sync::atomic::AtomicU32 =
            std::sync::atomic::AtomicU32::new(0x8000_0000);
        let kind = match touch.event_type {
            T::Start => TouchEventType::kStart,
            T::Move => TouchEventType::kMove,
            T::End => TouchEventType::kEnd,
            T::Cancel => TouchEventType::kCancel,
        };
        let y_offset = target_top(*self.window.viewport.lock().unwrap(), touch.target_id);
        let points = touch
            .points
            .into_iter()
            .map(|(state, point)| TouchPoint {
                pointer_id: u32::try_from(point.id).unwrap_or(u32::MAX),
                state: match state {
                    S::Pressed => TouchPointState::kPressed,
                    S::Moved => TouchPointState::kMoved,
                    S::Stationary => TouchPointState::kStationary,
                    S::Released => TouchPointState::kReleased,
                    S::Cancelled => TouchPointState::kCancelled,
                },
                // Both Page targets use local CSS coordinates; the native
                // queue uses full-window CSS coordinates (as the mouse above).
                position: Offset {
                    x: point.x,
                    y: point.y + y_offset,
                },
                pressure: point.force as f32,
                radius_x: point.radius_x as f32,
                radius_y: point.radius_y as f32,
                rotation_angle: point.rotation_angle as f32,
                ..Default::default()
            })
            .collect();
        let now = Instant::now();
        let event = TouchEvent {
            r#type: kind,
            points,
            timestamp: Some(now),
            touch_start_or_first_touch_move: kind == TouchEventType::kStart,
            unique_touch_event_id: NEXT_ID
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
                .max(0x8000_0000),
            ..Default::default()
        };
        self.input(InputEvent::Touch(event), now)
    }

    pub(super) fn text(&self, text: String) -> Result<(), String> {
        use interaction::input_events::{InputEvent, TextInputEvent};
        let event = TextInputEvent {
            text,
            ..Default::default()
        };
        self.input(InputEvent::TextInput(event), Instant::now())
    }

    pub(super) fn composition(&self, composition: ImeCompositionInjection) -> Result<(), String> {
        use interaction::input_events::{CompositionEvent, CompositionEventType, InputEvent};

        // CDP already uses Blink's UTF-16 composition-selection contract.
        let selection = Some((composition.selection_start, composition.selection_end));
        let event = CompositionEvent {
            r#type: CompositionEventType::kUpdate,
            data: composition.text,
            selection,
            ..Default::default()
        };
        self.input(InputEvent::Composition(event), Instant::now())
    }

    pub(super) fn key(&self, key: KeyInjection) -> Result<(), String> {
        use interaction::input_events::{
            DomCodeForKey, EventModifiers, InputEvent, KeyEvent, KeyEventType, LegacyKeyCode,
        };
        let modifiers = EventModifiers {
            alt: key.modifiers & 1 != 0,
            control: key.modifiers & 2 != 0,
            meta: key.modifiers & 4 != 0,
            shift: key.modifiers & 8 != 0,
        };
        let combined = key.event_type == "keyDown";
        let queued_at = Instant::now();
        let mut input = KeyEvent {
            is_standalone_char: key.event_type == "char",
            timestamp: Some(queued_at),
            edit_commands: key
                .commands
                .iter()
                .map(|command| {
                    interaction::input_events::web::EditCommand::new(command.to_string())
                })
                .collect(),
            r#type: match key.event_type.as_str() {
                "keyUp" => KeyEventType::kUp,
                "char" => KeyEventType::kChar,
                _ => KeyEventType::kDown,
            },
            code: if key.code.is_empty() {
                DomCodeForKey(&key.key)
            } else {
                key.code
            },
            key_code: if key.windows_virtual_key_code == 0 {
                LegacyKeyCode(&key.key)
            } else {
                key.windows_virtual_key_code
            },
            location: key.location,
            key: key.key,
            text: key.text,
            unmodified_text: key.unmodified_text,
            native_key_code: key.native_virtual_key_code,
            is_system_key: key.is_system_key,
            modifiers,
            repeat: key.repeat,
            ..Default::default()
        };
        if input.r#type == KeyEventType::kChar {
            input.edit_commands.clear();
        }
        let character = (combined && !input.text.is_empty()).then(|| {
            let mut event = input.clone();
            event.r#type = KeyEventType::kChar;
            event.edit_commands.clear();
            event
        });
        self.input(InputEvent::Key(input), queued_at)?;
        if let Some(character) = character {
            self.input(InputEvent::Key(character), queued_at)?;
        }
        Ok(())
    }
}
