//! One browser per shared WASM memory. UI exports run on the UI worker.
//! Each optional inspection worker exchanges bytes with its own reactor.
#![cfg(all(target_arch = "wasm32", target_os = "wasi"))]
use browser_app::{layout::BrowserLayout, Application, BrowserMessage, MainThreadPolicy, Options, UserEvent};
use platform::{host::window::WindowEvent, pointer_device::PointerDevices};
use platform_web::{CanvasWindow, Fetch, TouchSample};
use std::{
    cell::RefCell,
    ffi::CString,
    io,
    rc::Rc,
    sync::{mpsc, Arc},
};

#[cfg(feature = "scroll_probe")]
mod scroll_probe;
#[cfg(feature = "devtools")]
mod devtools;
#[cfg(feature = "memory-panel")]
mod memory_panel;
mod wasi_heap;

// The WASI workers share this static with the UI worker. Keep the system
// backend so direct libc allocations still use the same underlying arena.
#[global_allocator]
static HEAP: memory_allocator::GlobalHeap<std::alloc::System> =
    memory_allocator::GlobalHeap::new(std::alloc::System);

// Select each codec before constructing a trait object. This keeps disabled
// host imports and the built-in encoder out of the Web binary.
const DECODE_IMAGES: bool = match option_env!("RECHROM_WEB_IMAGES") {
    Some(flag) => matches!(flag.as_bytes(), b"1"),
    None => option_env!("RECHROM_MINIMAL_WEB_API").is_none(),
};

struct ProfileImages;

impl browser_app::ImageProvider for ProfileImages {
    fn create_decoder(&self) -> Option<Rc<RefCell<dyn browser_app::image_decoder::ImageDecoder>>> {
        if !DECODE_IMAGES {
            return None;
        }
        if option_env!("RECHROM_BUILTIN_AVIF").is_some() {
            return browser_app::DefaultImageProvider.create_decoder();
        }
        platform_web::WebImageProvider.create_decoder()
    }

    fn create_encoder(&self) -> Option<Rc<dyn browser_app::ImageEncoder>> {
        if !foundation::WEB_MODULES.api.canvas_encoding {
            return None;
        }
        platform_web::WebImageProvider.create_encoder()
    }
}

struct Browser {
    app: Application,
    window: CanvasWindow,
    messages: mpsc::Receiver<UserEvent>,
    fetch: Fetch,
    sockets: platform_web::WebSockets,
    #[cfg(feature = "memory-panel")]
    memory_panel: Option<(u32, browser_app::MountedPage)>,
}

thread_local! {
 static BROWSER:RefCell<Option<Browser>>=const{RefCell::new(None)};
 static INPUT:RefCell<Vec<u8>>=const{RefCell::new(Vec::new())};
}

// The JS host writes the next event into this worker-local staging buffer.
// Host pointers never cross an event or a thread boundary.
#[no_mangle]
pub extern "C" fn input(len: usize) -> *mut u8 {
    INPUT.with_borrow_mut(|v| {
        v.resize(len, 0);
        v.as_mut_ptr()
    })
}

#[link(wasm_import_module = "rechrom")]
extern "C" {
    fn browser_message(kind: *const u8, len: usize, payload: *const u8, size: usize);
}

// The worker copies both UTF-8 strings synchronously. Lengths preserve NULs.
fn notify_host(_: &Application, message: BrowserMessage) {
    unsafe {
        browser_message(
            message.kind.as_ptr(), message.kind.len(),
            message.payload.as_ptr(), message.payload.len(),
        );
    }
}

#[no_mangle]
pub extern "C" fn send_browser_message(kind_len: usize) -> bool {
    INPUT.with_borrow(|data| {
        let Some((kind, payload)) = data.split_at_checked(kind_len) else {
            return false;
        };
        let message = BrowserMessage {
            kind: String::from_utf8_lossy(kind).into_owned(),
            payload: String::from_utf8_lossy(payload).into_owned(),
        };
        BROWSER.with_borrow(|b| {
            b.as_ref().is_some_and(|b| b.app.send_browser_message(message).is_ok())
        })
    })
}

fn event_strings() -> Vec<String> {
    INPUT.with_borrow(|v| {
        v.split(|b| *b == 0)
            .map(|s| String::from_utf8_lossy(s).into_owned())
            .collect()
    })
}
impl Browser {
    fn new(
        width: u32,
        height: u32,
        scale: f64,
        cores: usize,
        pointers: PointerDevices,
        maximum_pages: u32,
    ) -> io::Result<Self> {
        let args = event_strings();
        let [address, origin, language, zone, navigator, host_intl, transport, optional @ ..] = args.as_slice() else {
            return Err(io::ErrorKind::InvalidInput.into());
        };
        // Each Web instance has its own shared memory and global counter.
        let allocator = browser_app::MemoryAllocator::with_heap_capture("Browser", || HEAP.usage());
        // Native processes can host unrelated Browsers. Here all workers and
        // the lookup tables share exactly this instance's linear memory.
        // A table initialized earlier keeps its original owner.
        let _ = foundation::atomic_string::set_table_allocator(allocator.child("AtomicStrings"));
        let _ = webapi::dom_bindings::set_binding_table_allocator(allocator.child("WebIDLRegistry"));
        let fetch = Fetch::new(allocator.child("Fetch"));
        let output_allocator = allocator.child("Canvas");
        let wire = Arc::new(fetch.clone());
        let sockets = platform_web::WebSockets::default();
        let (transport, enable_sockets) = match transport.strip_suffix("+ws") {
            Some(http) => (http, true),
            None => (transport.as_str(), false),
        };
        let mut http = match transport {
            "fetch" => platform::NetworkTransport::same_origin(origin, wire)?,
            "http" => platform::NetworkTransport::http(wire),
            _ => return Err(io::ErrorKind::InvalidInput.into()),
        };
        if enable_sockets {
            http = http.with_websocket(Arc::new(sockets.clone()));
        }
        let mut context_options = platform_web::options(http, cores, navigator, pointers, maximum_pages);
        // The standard Web build keeps the selected IDL families, including
        // HTML media. The full preset additionally installs guest services.
        let host_script = option_env!("RECHROM_HOST_SCRIPT").is_some();
        let quickjs = !host_script && option_env!("RECHROM_NO_SCRIPT").is_none();
        let minimal = option_env!("RECHROM_MINIMAL_WEB_API").is_some();
        let full = quickjs && !minimal && option_env!("RECHROM_FULL_WEB_API").is_some();
        let features: fn(Option<&std::path::Path>) -> browser_app::WebFeatures = if full {
            browser_app::web_modules::full
        } else {
            browser_app::web_modules::selected
        };
        // Guest execution is independent of the outer WebAssembly host.
        let wasm = quickjs && match option_env!("RECHROM_GUEST_WASM") {
            Some("1") => true,
            Some("0") => false,
            _ => full,
        };
        let crypto = quickjs && match option_env!("RECHROM_WEB_CRYPTO") {
            Some("1") => true,
            Some("0") => false,
            _ => full,
        };
        let intl = if cfg!(feature = "full_intl") {
            Some(browser_app::IntlProvider::full())
        } else if cfg!(feature = "host_intl") && host_intl == "1" {
            Some(platform_web::intl())
        } else {
            None
        };
        // Older hosts omit trailing settings. A missing provider keeps
        // only live task/draw references. The Web host opts in per instance.
        if optional.len() > 3 {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let mode = optional.first().map_or("", String::as_str);
        let user_agent = optional.get(1).filter(|agent| !agent.is_empty()).cloned();
        let discardable_memory = match optional.get(2).map(String::as_str) {
            None | Some("0") => None,
            Some("auto") => Some(browser_app::DiscardableMemoryAllocator::for_system_memory(
                (context_options.memory)().physical_bytes,
            )),
            Some(size) => {
                let bytes = size.parse::<usize>().ok()
                    .and_then(|mib| mib.checked_mul(1024 * 1024))
                    .filter(|&bytes| bytes != 0 && bytes / 65536 <= maximum_pages as usize)
                    .ok_or(io::ErrorKind::InvalidInput)?;
                Some(browser_app::DiscardableMemoryAllocator::new(bytes))
            }
        };
        // A host-script document owns its Worker and host JS microtasks.
        let main_thread_policy = match mode {
            "" if host_script => MainThreadPolicy::Dedicated,
            "" => MainThreadPolicy::Shared,
            "dedicated" => MainThreadPolicy::Dedicated,
            "shared" if !host_script => MainThreadPolicy::Shared,
            count if !host_script => MainThreadPolicy::FixedPool(
                count.parse().map_err(|_| io::ErrorKind::InvalidInput)?,
            ),
            _ => return Err(io::ErrorKind::InvalidInput.into()),
        };
        let mut options = Options {
            memory_allocator: allocator,
            discardable_memory,
            main_thread_policy,
            layout: Some(BrowserLayout::DESKTOP),
            fonts: Some(Arc::new(platform_web::WebFontProvider)),
            address: address.clone(),
            user_agent,
            width: (width as f64 / scale).round() as u32,
            height: (height as f64 / scale).round() as u32,
            device_scale_factor: scale,
            wasm: wasm.then(browser_app::Wasm::default),
            ..if quickjs {
                Options::with_features(intl, features)
            } else {
                Options::without_script(intl)
            }
        };
        if host_script {
            options.features = features;
            options.script = Some(Arc::new(platform_web::WebScriptRuntimeProvider));
        }
        // Construct the trait object only on the enabled path. A conditional
        // struct field can retain the backend vtable even for a null Arc.
        if crypto {
            options.crypto = Some(Arc::new(browser_app::DefaultCryptoProvider));
        }
        if DECODE_IMAGES || foundation::WEB_MODULES.api.canvas_encoding {
            options.images = Some(Arc::new(ProfileImages));
        }
        let (audio, video) = match option_env!("RECHROM_WEB_MEDIA") {
            Some("audio") => (true, false),
            Some("video") => (false, true),
            Some("none") => (false, false),
            None if minimal => (false, false),
            _ => (true, true),
        };
        if video {
            context_options.media.video = Some(Arc::new(platform_web::WebVideoDecoderService));
        }
        if audio || video {
            options.media = Some(Arc::new(platform_web::WebMediaProvider {
                audio: if audio { Some(Arc::new(platform_web::WebAudioDecoders)) } else { None },
            }));
        }
        // Web Audio can render a graph even without HTML media decoders.
        if audio || full {
            context_options.media.audio = Some(Arc::new(platform_web::WebAudioDeviceFactory));
        }
        let (tx, messages) = mpsc::channel();
        let mut app = Application::new(
            options,
            context_options,
            Arc::new(move |event| {
                if tx.send(event).is_ok() {
                    platform_web::notify()
                }
            }),
        )?;
        app.on_browser_message(notify_host);
        let window = CanvasWindow::new_in(width, height, scale, output_allocator);
        let binding = window.binding(CString::new(language.as_str())?, zone.clone());
        app.handle_event(&window, WindowEvent::Attached(binding));
        #[cfg(feature = "devtools")]
        app.set_cdp_backend(None).map_err(io::Error::other)?;
        window.arm_deadline();
        Ok(Self {
            app,
            window,
            messages,
            fetch,
            sockets,
            #[cfg(feature = "memory-panel")]
            memory_panel: None,
        })
    }
    fn send(&mut self, event: WindowEvent<UserEvent>) {
        self.app.handle_event(&self.window, event);
        self.window.arm_deadline()
    }
}

#[no_mangle]
pub extern "C" fn start(
    width: u32,
    height: u32,
    scale: f64,
    cores: usize,
    pointer_types: i32,
    hover_types: i32,
    primary_pointer: i32,
    primary_hover: i32,
    max_touch_points: i32,
    initial_heap_bytes: usize,
    maximum_pages: u32,
) -> bool {
    // WASI's allocator gets its arena from memory.grow, above the initial
    // imported memory. Grow once before the rendering and document workers
    // start. Concurrent growth during startup has caused bulk copies and
    // fills in other workers to trap in Chromium. Do not touch the pages or
    // retain the allocation. A smaller heap can still grow on demand.
    if initial_heap_bytes != 0 {
        let mut arena = Vec::<u8>::new();
        if arena.try_reserve_exact(initial_heap_bytes).is_ok() {
            drop(std::hint::black_box(arena));
        }
    }
    // A temporary address-space reservation is not a workload peak. Keep
    // every live allocation, including those made before start().
    HEAP.reset_peak();
    let pointers = PointerDevices {
        pointer_types,
        hover_types,
        primary_pointer,
        primary_hover,
        max_touch_points,
    };
    match Browser::new(width, height, scale, cores, pointers, maximum_pages) {
        Ok(b) => {
            BROWSER.set(Some(b));
            true
        }
        Err(e) => {
            eprintln!("Rechrom startup failed: {e}");
            false
        }
    }
}

/// Drop the UI thread's ownership of the application. Window shutdown
/// alone leaves the renderer schedulers and the browser context alive.
#[no_mangle]
pub extern "C" fn shutdown() {
    if let Some(mut browser) = BROWSER.take() {
        browser.app.handle_event(&browser.window, WindowEvent::Exiting);
    }
}

// The UI worker copies the report before the next input event. Like the
// scroll probe, pack length:address in an i64 without exporting a Rust layout.
#[no_mangle]
pub extern "C" fn memory_stats() -> u64 {
    let usable = (wasi_heap::usable_bytes(), platform_web::skia_net_usable_bytes());
    let Some(report) = BROWSER.with_borrow(|b| b.as_ref().map(|b| b.app.memory_report())) else {
        return 0;
    };
    // Preserve the SDK tuple layout without sampling or serializing twice.
    let mut stats = report.view();
    let captured = stats.captured_heap.take();
    INPUT.with_borrow_mut(|bytes| {
        bytes.clear();
        if serde_json::to_writer(&mut *bytes, &(captured, stats, usable)).is_err() {
            return 0;
        }
        ((bytes.len() as u64) << 32) | (bytes.as_ptr() as u64)
    })
}

fn dispatch(f: impl FnOnce(&mut Browser)) {
    BROWSER.with_borrow_mut(|b| {
        if let Some(b) = b {
            f(b)
        }
    })
}
#[no_mangle]
pub extern "C" fn pump() {
    dispatch(|b| {
        for _ in 0..64 {
            let Ok(event) = b.messages.try_recv() else {
                return;
            };
            b.send(WindowEvent::Message(event))
        }
        platform_web::notify()
    })
}
#[no_mangle]
pub extern "C" fn presented(id: u32, shown: bool) {
    dispatch(|b| b.window.presented(id, shown))
}
#[no_mangle]
pub extern "C" fn frame(t: f64, interval: f64) {
    dispatch(|b| b.window.tick(t, interval))
}
#[no_mangle]
pub extern "C" fn redraw() {
    dispatch(|b| b.send(WindowEvent::Redraw))
}
#[no_mangle]
pub extern "C" fn resize(width: u32, height: u32, scale: f64) {
    dispatch(|b| b.send(WindowEvent::Resized(b.window.resize(width, height, scale))))
}
#[no_mangle]
pub extern "C" fn focus(active: bool) {
    dispatch(|b| b.send(WindowEvent::Focused(active)))
}
#[no_mangle]
pub extern "C" fn timer() {
    dispatch(|b| b.send(WindowEvent::Deadline))
}
#[no_mangle]
pub extern "C" fn mouse(
    kind: u32,
    x: f64,
    y: f64,
    button: i32,
    buttons: u16,
    count: i32,
    flags: u8,
    screen_x: f64,
    screen_y: f64,
    time: f64,
) {
    dispatch(|b| b.send(b.window.mouse(
        kind, x, y, button, buttons, count, flags, screen_x, screen_y, time,
    )))
}
#[no_mangle]
pub extern "C" fn touch(
    kind: u32,
    id: i32,
    x: f64,
    y: f64,
    radius_x: f32,
    radius_y: f32,
    pressure: f32,
    flags: u8,
    time: f64,
    delivered_at: f64,
    refresh_rate: f64,
    history_bytes: usize,
    text_input_request: u32,
) {
    dispatch(|b| {
        let sample = TouchSample {
            x,
            y,
            radius_x,
            radius_y,
            pressure,
            time,
        };
        let event = INPUT.with_borrow(|data| {
            // canvas.js touchHistory packs six doubles per sample. The shared
            // byte buffer has no alignment guarantee and may hold another input
            // when this dispatch has no history.
            let (values, _) = data[..history_bytes].as_chunks::<8>();
            let (rows, _) = values.as_chunks::<6>();
            let history = rows.iter().map(|row| {
                let [x, y, radius_x, radius_y, pressure, time] = row.map(f64::from_le_bytes);
                TouchSample {
                    x,
                    y,
                    radius_x: radius_x as f32,
                    radius_y: radius_y as f32,
                    pressure: pressure as f32,
                    time,
                }
            });
            b.window.touch(
                kind, id, sample, history, flags, delivered_at, refresh_rate,
                text_input_request,
            )
        });
        if let Some(event) = event {
            b.send(event);
        }
    })
}
#[no_mangle]
pub extern "C" fn wheel(
    x: f64,
    y: f64,
    dx: f64,
    dy: f64,
    precise: bool,
    flags: u8,
    time: f64,
    momentum: bool,
) {
    dispatch(|b| {
        let event = b.window.wheel(x, y, dx, dy, precise, flags, time, momentum);
        #[cfg(feature = "scroll_probe")]
        if let WindowEvent::Wheel(sample) = &event {
            scroll_probe::wheel_received(sample.observed_at);
        }
        b.send(event);
    })
}
#[no_mangle]
pub extern "C" fn key(down: bool, key_code: u32, location: u32, flags: u8, repeat: bool) {
    let args = event_strings();
    if let [key, code] = args.as_slice() {
        dispatch(|b| {
            b.send(b.window.key(
                down,
                key.clone(),
                code.clone(),
                key_code,
                location,
                flags,
                repeat,
            ))
        })
    }
}
#[no_mangle]
pub extern "C" fn ime(editor: u32, sequence: u32, kind: u8, start: usize, end: usize, count: usize) {
    use platform::text_input::ImeCommand;
    // worker.js prefixes the UTF-8 string with fixed-size TextFormat records.
    // A separate count keeps embedded NULs and arbitrary text intact.
    let Some((text, spans)) = INPUT.with_borrow(|bytes| {
        let (formats, text) = bytes.split_at_checked(count.checked_mul(10)?)?;
        let text = String::from_utf8_lossy(text).into_owned();
        let spans = platform_web::composition_spans(formats, &text);
        Some((text, spans))
    }) else {
        return;
    };
    let command = match kind {
        0 => ImeCommand::CommitText(text),
        1 => ImeCommand::SetComposition {
            text,
            selection: Some(start..end),
            spans,
        },
        2 => ImeCommand::FinishComposition,
        3 => ImeCommand::SetSelection(start..end),
        4 => ImeCommand::ReplaceText { range: start..end, text },
        _ => return,
    };
    dispatch(|b| b.window.ime(editor, sequence, command))
}
#[no_mangle]
pub extern "C" fn socket_event(id: u32, kind: u32, code: u32) {
    dispatch(|b| INPUT.with_borrow(|data| b.sockets.receive(id, kind, code, data)))
}
#[no_mangle]
pub extern "C" fn resource(id: u32, kind: u32, len: usize) {
    dispatch(|b| b.fetch.receive(id, kind, len))
}
#[no_mangle]
pub extern "C" fn navigate() {
    let address = event_strings();
    dispatch(|b| b.send(WindowEvent::OpenUrls(address)))
}
