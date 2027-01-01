//! Shared DevTools attachment for native and displayless application hosts.
//!
//! Both hosts expose the same page commands and the same completed Renderer
//! pixels through the local CDP backend. Transport belongs to the embedding.
#[cfg(target_arch = "wasm32")]
pub(crate) mod web;
#[cfg(target_arch = "wasm32")]
pub(crate) use web::{document, network, runtime};
#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod document;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod network;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod runtime;
pub(crate) mod tracing;

use browser::page::PageHostInput;
use crate::controller::engine::{Command, CopyOutputTarget, FrameMailbox, ResizeRequest, Viewport};
use std::{
    sync::{mpsc, Arc, Mutex},
    time::{Duration, Instant},
};

use crate::InspectionHost;
use crate::inspection::{CdpChannel, CdpError, CdpEvent, CdpTarget, TargetInfo};

#[cfg(not(target_arch = "wasm32"))]
pub(crate) type DocumentReply = serde_json::Value;
#[cfg(target_arch = "wasm32")]
pub(crate) type DocumentReply = ();

struct ActiveTarget {
    factory: Option<fn() -> InspectionHost>,
    info: Arc<TargetInfo>,
    inspector: std::sync::Weak<crate::inspection::Inspector>,
}

/// A window-scoped attachment point. Does not own window shutdown or a socket.
#[derive(Clone)]
pub struct CdpEndpoint {
    pub(crate) commands: mpsc::Sender<Command>,
    target: Arc<Mutex<ActiveTarget>>,
    viewport: Arc<Mutex<Viewport>>,
    mailbox: Option<FrameMailbox>,
    #[cfg(not(target_arch = "wasm32"))]
    profiler: Option<crate::inspection::SamplingProfilerHandler>,
}

impl CdpEndpoint {
    pub(crate) fn new<P>(
        commands: mpsc::Sender<Command>,
        viewport: Viewport,
        mailbox: Option<FrameMailbox>,
        tab: &crate::controller::tabs::Tab<P>,
        address: &str,
        toolbar: bool,
    ) -> Self {
        browser_tracing::register_target(1, "Page", address);
        if toolbar {
            browser_tracing::register_target(2, "Browser toolbar", "browser://toolbar");
        }
        Self {
            commands,
            mailbox,
            viewport: Arc::new(Mutex::new(viewport)),
            #[cfg(not(target_arch = "wasm32"))]
            profiler: None,
            target: Arc::new(Mutex::new(ActiveTarget {
                #[cfg(not(target_arch = "wasm32"))]
                factory: Some(InspectionHost::default),
                #[cfg(target_arch = "wasm32")]
                factory: None,
                info: Arc::new(TargetInfo {
                    id: tab.id,
                    url: address.into(),
                    title: tab.contents.status.title.clone(),
                }),
                inspector: Arc::downgrade(&tab.inspector),
            })),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn with_sampling_profiler(
        mut self,
        handler: crate::inspection::SamplingProfilerHandler,
    ) -> Self {
        self.profiler = Some(handler);
        self
    }

    pub(crate) fn update<P>(&self, tab: &crate::controller::tabs::Tab<P>) {
        let mut target = self.target.lock().unwrap();
        let status = &tab.contents.status;
        if target.info.id != tab.id {
            Arc::make_mut(&mut target.info).id = tab.id;
            target.inspector = Arc::downgrade(&tab.inspector);
        }
        if target.info.title != status.title {
            Arc::make_mut(&mut target.info)
                .title
                .clone_from(&status.title);
        }
        if target.info.url != status.location {
            Arc::make_mut(&mut target.info)
                .url
                .clone_from(&status.location);
        }
    }

    pub(crate) fn page_error(&self, error: serde_json::Value) {
        if let Some(inspector) = self.target.lock().unwrap().inspector.upgrade() {
            inspector.report_page_error(error);
        }
    }

    pub fn active_target(&self) -> Result<TargetInfo, CdpError> {
        let target = self.target.lock().unwrap();
        if target.inspector.strong_count() == 0 {
            return Err(CdpError::Closed);
        }
        Ok(target.info.as_ref().clone())
    }

    /// Change the factory for future connections. Live sessions keep their
    /// own operations and target. Never call a factory under the window lock.
    pub fn set_cdp_backend(&self, factory: Option<fn() -> InspectionHost>) {
        self.target.lock().unwrap().factory = factory;
    }

    #[cfg(feature = "devtools-panel")]
    pub(crate) fn has_cdp_backend(&self) -> bool {
        self.target.lock().unwrap().factory.is_some()
    }

    pub fn get_cdp(
        &self,
        target: CdpTarget,
        on_event: impl FnMut(CdpEvent) + Send + 'static,
    ) -> Result<CdpChannel, CdpError> {
        let (page, inspector, factory) = {
            let active = self.target.lock().unwrap();
            if active.inspector.strong_count() == 0 {
                return Err(CdpError::Closed);
            }
            (active.info.clone(), active.inspector.clone(), active.factory.ok_or(CdpError::NotReady)?)
        };
        let target = match target {
            CdpTarget::ActiveTab => CdpTarget::Id(page.id),
            CdpTarget::Id(id) if id != page.id => return Err(CdpError::UnknownTarget),
            target => target,
        };
        self.attach_cdp_backend(factory(), page, inspector, target, on_event)
    }

    // Entry to the optional session code, after the registration check.
    fn attach_cdp_backend(
        &self,
        mut backend: InspectionHost,
        page: Arc<TargetInfo>,
        inspector: std::sync::Weak<crate::inspection::Inspector>,
        target: CdpTarget,
        on_event: impl FnMut(CdpEvent) + Send + 'static,
    ) -> Result<CdpChannel, CdpError> {
        let commands = TargetCommands {
            sender: self.commands.clone(),
            tab: page.id,
            active: self.target.clone(),
        };
        // Canonicalize with the same URL implementation as the browser.
        backend.parse_origin = Some(|s| {
            url::Url::parse(s).ok().map(|u| u.origin().ascii_serialization())
        });
        #[cfg(not(target_arch = "wasm32"))]
        if self.profiler.is_some() {
            backend.sampling_profiler_handler = self.profiler.clone();
        }
        #[cfg(not(target_arch = "wasm32"))]
        tracing::install(&mut backend, crate::controller::page::CONTENT_TRACE_TARGET);
        if let Some(mailbox) = &self.mailbox {
            attach_screenshots(&mut backend, mailbox.clone(), commands.clone());
        } else {
            attach_offscreen_screenshots(&mut backend, &commands, self.viewport.clone());
            #[cfg(not(target_arch = "wasm32"))]
            crate::controller::screencast::attach(&mut backend);
        }
        let initial = *self.viewport.lock().unwrap();
        attach_commands(&mut backend, &commands, self.viewport.clone(), initial);
        let active = self.target.clone();
        backend.attach(
            target,
            inspector,
            move || {
                let current = active.lock().unwrap();
                (current.info.id == page.id).then(|| current.info.clone())
            },
            on_event,
        )
    }
}

// Never redirect a packet to an unrelated tab after an activation. The
// browser sequence checks again when dequeuing the command.
#[derive(Clone)]
struct TargetCommands {
    sender: mpsc::Sender<Command>,
    tab: u64,
    active: Arc<Mutex<ActiveTarget>>,
}
impl TargetCommands {
    fn send(&self, command: Command) -> Result<(), &'static str> {
        if self.active.lock().unwrap().info.id != self.tab {
            return Err("Target is not active");
        }
        self.sender
            .send(Command::ForTab(self.tab, Box::new(command)))
            .map_err(|_| "Window closed")
    }
}

fn attach_screenshots(backend: &mut InspectionHost, mailbox: FrameMailbox, commands: TargetCommands) {
    backend.screenshot_handler = Some(Arc::new(move |target_id| {
        // Snapshot one completed frame under the publication lock. PNG
        // compression must not block Display from publishing the next frame.
        let frame = {
            let _copy = browser_tracing::span("devtools", "Screenshot.CopyPixels");
            let active = commands.active.lock().unwrap();
            if active.info.id != commands.tab {
                return Err("Target is not active".into());
            }
            let frame = mailbox.lock().unwrap();
            let frame = frame.as_ref().ok_or("No completed frame")?;
            copy_screenshot(frame, target_id)?
        };
        encode_screenshot(frame, target_id)
    }));
}

/// Install the displayless CopyOutput path. Unlike native diagnostics, an
/// offscreen target remains owned by Display after presentation, so screenshot
/// readback can be deferred until DevTools actually asks for it.
fn attach_offscreen_screenshots(
    backend: &mut InspectionHost,
    commands: &TargetCommands,
    expected_viewport: Arc<Mutex<Viewport>>,
) {
    let commands = commands.clone();
    backend.screenshot_handler = Some(Arc::new(move |target_id| {
        let target = match target_id {
            1 => CopyOutputTarget::Page,
            2 => CopyOutputTarget::Toolbar,
            3 => CopyOutputTarget::Root,
            _ => {
                return Err(
                    "target_id must be 1 (page), 2 (browser toolbar), or 3 (browser root)".into(),
                )
            }
        };
        let expected_viewport = *expected_viewport.lock().unwrap();
        let (reply, result) = mpsc::channel();
        commands
            .send(Command::CopyOutput {
                expected_viewport,
                target,
                reply,
            })
            .map_err(|error| error.to_string())?;
        let output = result
            .recv_timeout(Duration::from_secs(10))
            .map_err(|error| error.to_string())??;
        encode_screenshot(
            (
                output.width,
                output.height,
                output.pixels,
                output.provenance,
            ),
            target_id,
        )
    }));
}

fn copy_screenshot(
    frame: &crate::controller::engine::WindowFrame,
    target_id: u64,
) -> Result<
    (
        u32,
        u32,
        Vec<u8>,
        Option<crate::controller::page_presentation::FrameProvenance>,
    ),
    String,
> {
    let surface = match target_id {
        1 => &frame.content,
        2 if frame.toolbar.size().1 == 0 => return Err("no toolbar in this window".into()),
        2 => &frame.toolbar,
        3 => {
            let (toolbar_width, toolbar_height) = frame.toolbar.size();
            let (content_width, content_height) = frame.content.size();
            if toolbar_width != content_width {
                return Err("browser root child widths do not match".into());
            }
            let mut pixels =
                Vec::with_capacity(frame.toolbar.pixels().len() + frame.content.pixels().len());
            let regions = if frame.viewport.toolbar_at_bottom {
                [&frame.content, &frame.toolbar]
            } else {
                [&frame.toolbar, &frame.content]
            };
            for region in regions {
                pixels.extend_from_slice(region.pixels());
            }
            return Ok((
                toolbar_width,
                toolbar_height + content_height,
                pixels,
                frame.provenance,
            ));
        }
        _ => {
            return Err(
                "target_id must be 1 (page), 2 (browser toolbar), or 3 (browser root)".into(),
            )
        }
    };
    let (width, height) = surface.size();
    Ok((width, height, surface.pixels().to_vec(), frame.provenance))
}

fn encode_screenshot(
    (width, height, mut pixels, provenance): (
        u32,
        u32,
        Vec<u8>,
        Option<crate::controller::page_presentation::FrameProvenance>,
    ),
    target_id: u64,
) -> Result<Vec<u8>, String> {
    if crate::controller::engine::memory_diagnostics_enabled() {
        eprintln!(
            "pipeline-capture time_ns={} target={} provenance={:?}",
            crate::controller::engine::diagnostic_time_ns(),
            target_id,
            provenance
        );
    }
    // Page.captureScreenshot returns the composited page against its default
    // canvas background. Keep the protocol image opaque like Chromium during
    // ordinary use. Raster parity diagnostics can preserve the completed
    // surface alpha so coverage can be compared before the final white blend.
    let _encode = browser_tracing::span("devtools", "Screenshot.Encode");
    if std::env::var("RECHROM_TRANSPARENT_BACKGROUND").as_deref() != Ok("1") {
        for pixel in pixels.chunks_exact_mut(4) {
            pixel[3] = 255;
        }
    }
    let mut encoded = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut encoded, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().map_err(|error| error.to_string())?;
        writer
            .write_image_data(&pixels)
            .map_err(|error| error.to_string())?;
    }
    Ok(encoded)
}

fn target_top(viewport: Viewport, target: u64) -> f64 {
    match target {
        1 => viewport.content_top_dip(),
        2 => f64::from(viewport.toolbar_top()) / viewport.scale,
        _ => 0.0,
    }
}

fn attach_commands(
    backend: &mut InspectionHost,
    commands: &TargetCommands,
    viewport_state: Arc<Mutex<Viewport>>,
    initial: Viewport,
) {
    let mouse_viewport = viewport_state.clone();
    let touch_viewport = viewport_state.clone();
    let resize_commands = commands.clone();
    backend.device_metrics_handler = Some(Arc::new(move |metrics| {
        let scale = metrics.device_scale_factor;
        let mut viewport =
            Viewport::for_content(metrics.width, metrics.height, scale, initial.toolbar_height);
        viewport.toolbar_at_bottom = initial.toolbar_at_bottom;
        if !viewport.valid() {
            return Err("device viewport exceeds render target limits".into());
        }
        *viewport_state.lock().unwrap() = viewport;
        resize_commands
            .send(Command::Resize(ResizeRequest::new(
                viewport,
                Instant::now(),
            )))
            .map_err(|error| error.to_string())
    }));
    let navigate_commands = commands.clone();
    backend.navigate_handler = Some(Arc::new(move |url| {
        navigate_commands
            .send(Command::Navigate(url))
            .map_err(|error| error.to_string())
    }));
    let reload_commands = commands.clone();
    backend.reload_handler = Some(Arc::new(move || {
        reload_commands
            .send(Command::Reload)
            .map_err(|error| error.to_string())
    }));
    let picker_commands = commands.clone();
    backend.pick = Some(Arc::new(move |picker| {
        picker_commands.send(Command::Pick(picker)).map_err(str::to_owned)
    }));
    let overlay_commands = commands.clone();
    backend.highlight = Some(Arc::new(move |highlight| {
        overlay_commands.send(Command::Highlight(highlight)).map_err(str::to_owned)
    }));
    let inspect_commands = commands.clone();
    backend.inspect = Some(Arc::new(move |command| {
        let (reply, result) = mpsc::channel();
        inspect_commands
            .send(Command::Inspect { command, reply })
            .map_err(|error| error.to_string())?;
        result
            .recv_timeout(Duration::from_secs(10))
            .map_err(|error| error.to_string())?
    }));
    let all_frames_commands = commands.clone();
    backend.evaluate_in_all_frames_handler = Some(Arc::new(move |source| {
        let (reply, result) = mpsc::channel();
        all_frames_commands
            .send(Command::EvaluateInAllFrames { source, reply })
            .map_err(|error| error.to_string())?;
        result
            .recv_timeout(Duration::from_secs(10))
            .map_err(|error| error.to_string())?
    }));
    let file_input_commands = commands.clone();
    backend.file_input_files_handler = Some(Arc::new(move |request| {
        let (reply, result) = mpsc::channel();
        file_input_commands
            .send(Command::SetFileInputFiles { request, reply })
            .map_err(|error| error.to_string())?;
        result
            .recv_timeout(Duration::from_secs(10))
            .map_err(|error| error.to_string())?
    }));
    let wheel_commands = commands.clone();
    backend.wheel_handler = Some(Arc::new(move |wheel| {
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
        wheel_commands
            .send(Command::Wheel(sample))
            .map_err(|error| error.to_string())
    }));
    let mouse_commands = commands.clone();
    backend.mouse_handler = Some(Arc::new(move |mouse| {
        use interaction::input_events::Offset;
        use interaction::input_events::{InputEvent, MouseButton, MouseEvent, MouseEventType};
        let button = match mouse.button.as_str() {
            "none" => MouseButton::kNone,
            "left" => MouseButton::kPrimary,
            "right" => MouseButton::kSecondary,
            "middle" => MouseButton::kMiddle,
            _ => return Err("Unsupported mouse button".into()),
        };
        let kinds: &[MouseEventType] = match mouse.event_type.as_str() {
            "mouseMoved" => &[MouseEventType::kMove],
            "mousePressed" => &[MouseEventType::kDown],
            "mouseReleased" => &[MouseEventType::kUp],
            _ => return Err("Unsupported mouse event type".into()),
        };
        let queued_at = Instant::now();
        for &kind in kinds {
            mouse_commands
                .send(Command::QueuedInput {
                    input: InputEvent::Mouse(MouseEvent {
                        r#type: kind,
                        button: if kind == MouseEventType::kMove {
                            MouseButton::kNone
                        } else {
                            button
                        },
                        click_count: i32::try_from(mouse.click_count).unwrap_or(i32::MAX),
                        // CDP mouseMoved keeps `button` at none while
                        // `buttons` carries the currently depressed buttons.
                        // Preserve that distinction so headless input can
                        // exercise the native drag/selection path.
                        buttons: if matches!(kind, MouseEventType::kDown | MouseEventType::kMove) {
                            button.ButtonsMask()
                        } else {
                            0
                        },
                        // Both Page targets use local CSS coordinates. The
                        // native queue uses full-window CSS coordinates.
                        position: Offset {
                            x: mouse.x,
                            y: mouse.y
                                + target_top(*mouse_viewport.lock().unwrap(), mouse.target_id),
                        },
                        ..Default::default()
                    }),
                    queued_at,
                    samples: 1,
                })
                .map_err(|error| error.to_string())?;
        }
        Ok(())
    }));
    let touch_commands = commands.clone();
    backend.touch_handler = Some(Arc::new(move |touch| {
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
        let y_offset = target_top(*touch_viewport.lock().unwrap(), touch.target_id);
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
        touch_commands
            .send(Command::QueuedInput {
                input: InputEvent::Touch(TouchEvent {
                    r#type: kind,
                    points,
                    timestamp: Some(now),
                    touch_start_or_first_touch_move: kind == TouchEventType::kStart,
                    unique_touch_event_id: NEXT_ID
                        .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
                        .max(0x8000_0000),
                    ..Default::default()
                }),
                queued_at: now,
                samples: 1,
            })
            .map_err(|error| error.to_string())
    }));
    let text_commands = commands.clone();
    backend.insert_text_handler = Some(Arc::new(move |text| {
        use interaction::input_events::{InputEvent, TextInputEvent};
        text_commands
            .send(Command::QueuedInput {
                input: InputEvent::TextInput(TextInputEvent {
                    text,
                    ..Default::default()
                }),
                queued_at: Instant::now(),
                samples: 1,
            })
            .map_err(|error| error.to_string())
    }));
    let composition_commands = commands.clone();
    backend.ime_composition_handler = Some(Arc::new(move |composition| {
        use interaction::input_events::{CompositionEvent, CompositionEventType, InputEvent};

        // CDP already uses Blink's UTF-16 composition-selection contract.
        let selection = Some((composition.selection_start, composition.selection_end));
        composition_commands
            .send(Command::QueuedInput {
                input: InputEvent::Composition(CompositionEvent {
                    r#type: CompositionEventType::kUpdate,
                    data: composition.text,
                    selection,
                    ..Default::default()
                }),
                queued_at: Instant::now(),
                samples: 1,
            })
            .map_err(|error| error.to_string())
    }));
    let key_commands = commands.clone();
    backend.key_handler = Some(Arc::new(move |key| {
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
        key_commands
            .send(Command::QueuedInput {
                input: InputEvent::Key(input),
                queued_at,
                samples: 1,
            })
            .map_err(|error| error.to_string())?;
        if let Some(character) = character {
            key_commands
                .send(Command::QueuedInput {
                    input: InputEvent::Key(character),
                    queued_at,
                    samples: 1,
                })
                .map_err(|error| error.to_string())?;
        }
        Ok(())
    }));
}

fn edit(
    page: &mut browser::Page,
    node: dom::Node,
    edit: crate::inspection::dom::Edit,
) -> Result<(), String> {
    use crate::inspection::dom::Edit as Action;
    use dom::{
        dom_mutation::{DOMMutation, DOMMutationType as Change},
        DOMNodeType as Type,
    };
    let mut m = DOMMutation {
        target_node_id: node.Id(),
        ..Default::default()
    };
    {
        let owner = page.Document();
        let tree = owner.GetDocument();
        let i = node.Index(tree).ok_or("Stale node")?;
        let element = || {
            node.IsElementNode(tree)
                .then_some(())
                .ok_or("Expected an element")
        };
        match edit {
            Action::Attribute(mut name, value) => {
                element()?;
                if tree.Node(i).Namespace() == dom::DOMNamespace::kHTML && tree.IsInHTMLDocument(i)
                {
                    name.make_ascii_lowercase();
                }
                m.mutation_type = if value.is_some() {
                    Change::kSetAttribute
                } else {
                    Change::kRemoveAttribute
                };
                m.name = name;
                m.value = value.unwrap_or_default();
            }
            Action::Text(text) => {
                if !matches!(tree.Node(i).Type(), Type::kText | Type::kComment) {
                    return Err("Expected character data".into());
                }
                m.mutation_type = Change::kSetTextContent;
                m.value = text;
            }
            Action::OuterHtml(html) => {
                element()?;
                let parent = tree.Node(i).Parent().ok_or("Detached node")?;
                if tree.Node(parent).Type() == Type::kDocument {
                    return Err("Cannot replace document element".into());
                }
                m.mutation_type = Change::kSetOuterHTML;
                m.value = html;
            }
            Action::Remove => {
                let parent = tree.Node(i).Parent().ok_or("Detached node")?;
                m.mutation_type = Change::kRemoveChild;
                m.target_node_id = tree.Node(parent).Id();
                m.child_node_id = node.Id();
            }
        }
    }
    page.Apply(PageHostInput::DocumentMutation(m)).map_err(|e| e.to_string())?;
    Ok(())
}
