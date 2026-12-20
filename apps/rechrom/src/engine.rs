//! Public host protocol. Every document is executed by its own Page runtime;
//! the window host only connects Page handles to the display service.
use crate::begin_frame_source::BeginFrame;
use browser::page::{Page, PageClient};
#[cfg(test)]
use dom::dom_mutation::{DOMMutation, DOMMutationType};
#[cfg(test)]
use event_loop::{
    EventLoopEngine, EventLoopExecutor, EventLoopMutation, ExecutionContextId, ScheduledTask,
    TaskPriority, TaskToken, WakeRequest,
};
#[cfg(test)]
use foundation::begin_frame::{BeginFrameArgs, BeginFrameSource};
use interaction::input_events::*;
use layout::values::Size;
use std::{
    cell::RefCell,
    io,
    rc::Rc,
    sync::{mpsc, Arc, Mutex},
    time::{Duration, Instant},
};

#[cfg(test)]
use layout::result::FragmentPaintData;
#[cfg(test)]
use std::{
    cell::Cell,
    collections::VecDeque,
    sync::atomic::{AtomicBool, Ordering},
};

pub const TOOLBAR_HEIGHT: f64 = crate::chrome::HEIGHT;
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    pub width: u32,
    pub height: u32,
    pub scale: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct ResizeRequest {
    pub viewport: Viewport,
    /// Root browser viewport that owns this visual-properties update. A Page
    /// may receive a derived child viewport (toolbar or content), but the root
    /// value remains attached so its committed frame can acknowledge the
    /// exact browser geometry that produced it.
    pub root_viewport: Viewport,
    pub queued_at: Instant,
    pub samples: usize,
}
impl ResizeRequest {
    pub fn new(viewport: Viewport, queued_at: Instant) -> Self {
        Self {
            viewport,
            root_viewport: viewport,
            queued_at,
            samples: 1,
        }
    }
    pub fn with_viewport(self, viewport: Viewport) -> Self {
        Self { viewport, ..self }
    }
    pub fn merge(&mut self, next: Self) {
        self.viewport = next.viewport;
        self.root_viewport = next.root_viewport;
        self.queued_at = self.queued_at.min(next.queued_at);
        self.samples = self.samples.saturating_add(next.samples);
    }
    pub fn trace_id(self) -> u64 {
        browser_tracing::instant_id(self.queued_at)
    }
}
impl Viewport {
    pub fn toolbar_pixels(self) -> u32 {
        (TOOLBAR_HEIGHT * self.scale).round() as u32
    }
    pub fn logical_width(self) -> f64 {
        f64::from(self.width) / self.scale
    }
    pub fn content_height(self) -> f64 {
        f64::from(self.height.saturating_sub(self.toolbar_pixels()).max(1)) / self.scale
    }
    pub fn valid(self) -> bool {
        self.width > 0
            && self.height > self.toolbar_pixels()
            && self.scale.is_finite()
            && self.scale > 0.0
            && u64::from(self.width) * u64::from(self.height) <= 64 * 1024 * 1024
    }
}

pub(crate) fn memory_diagnostics_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("RECHROM_MEMORY_DIAGNOSTICS").is_some())
}
pub(crate) fn diagnostic_time_ns() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos())
}
/// Immutable RGBA readback used by screenshots and diagnostics. Presentation
/// has already completed before this value is created; it carries no renderer,
/// raster-engine or drawing-library capability.
pub struct CapturedSurface {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl CapturedSurface {
    pub fn from_pixels(width: u32, height: u32, pixels: Vec<u8>) -> io::Result<Self> {
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|length| length.checked_mul(4))
            .ok_or_else(|| io::Error::other("captured surface dimensions overflow"))?;
        if pixels.len() != expected {
            return Err(io::Error::other(
                "captured surface pixels do not match its dimensions",
            ));
        }
        Ok(Self {
            width,
            height,
            pixels,
        })
    }

    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }
}

pub struct WindowFrame {
    pub provenance: Option<crate::page_presentation::FrameProvenance>,
    pub viewport: Viewport,
    pub toolbar: CapturedSurface,
    pub content: CapturedSurface,
}
pub type FrameMailbox = Arc<Mutex<Option<WindowFrame>>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CopyOutputTarget {
    Page,
    Toolbar,
    /// The completed BrowserView display root, including browser-owned
    /// backdrops and every embedded child Surface.
    Root,
}

#[derive(Debug)]
pub(crate) struct CopyOutputResult {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) pixels: Vec<u8>,
    pub(crate) provenance: Option<crate::page_presentation::FrameProvenance>,
}
#[derive(Debug)]
pub struct FatalError {
    pub source: &'static str,
    pub message: String,
}
impl FatalError {
    pub fn new(source: &'static str, error: impl std::fmt::Display) -> Self {
        Self {
            source,
            message: error.to_string(),
        }
    }
}
#[derive(Debug)]
pub enum UserEvent {
    StartSystemDrag(crate::native_drag::Start),
    OpenDevTools,
    CloseWindow,
    FrameReady,
    ChromeDragRegions {
        viewport: Viewport,
        frame_sequence: u64,
        regions: Vec<crate::chrome::DragRegion>,
    },
    /// Native swap completion. This acknowledges ownership transfer to the
    /// platform compositor; it is not physical display feedback.
    FrameSwapCompleted(Viewport),
    Location(String),
    Message(String),
    Fatal(FatalError),
    PageError(crate::page_error::PageError),
    CursorChanged(interaction::output::Cursor),
    CaretChanged(Option<browser::page::CaretRect>),
    TextInputStateChanged(Option<interaction::queries::TextInputState>),
}
/// Opaque application routing key carried by a generic event-loop wake.
/// The scheduler never interprets this value or learns which engine emitted it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EngineWakeToken(pub u64);

#[cfg(test)]
const OPEN_ENGINE_WAKE: EngineWakeToken = EngineWakeToken(1);

#[derive(Clone)]
pub enum Command {
    Navigate(String),
    Resize(ResizeRequest),
    VSyncDisplayChanged(u32),
    WidgetScreenOrigin {
        x_dip: i32,
        y_dip: i32,
        scale: f64,
    },
    Redraw,
    TargetDrag(crate::native_drag::Target),
    Input(InputEvent),
    Wheel(crate::input::WheelSample),
    QueuedInput {
        input: InputEvent,
        queued_at: Instant,
        samples: usize,
    },
    FocusAddress,
    SetActive(bool),
    Reload,
    Evaluate {
        source: String,
        reply: mpsc::Sender<Result<(), String>>,
    },
    /// DevTools Page.addScriptToEvaluateOnNewDocument runImmediately: run
    /// `source` in every frame of the active Page.
    EvaluateInAllFrames {
        source: String,
        reply: mpsc::Sender<Result<(), String>>,
    },
    /// DevTools DOM.setFileInputFiles on the active Page.
    SetFileInputFiles {
        request: devtools::FileInputFiles,
        reply: mpsc::Sender<Result<(), String>>,
    },
    /// Viz CopyOutputRequest equivalent for the last completed display frame.
    /// The browser host only routes the request; Display owns the render target
    /// and performs the RGBA readback on its presentation sequence.
    CopyOutput {
        expected_viewport: Viewport,
        target: CopyOutputTarget,
        reply: mpsc::Sender<Result<CopyOutputResult, String>>,
    },
    NewTab,
    CloseActiveTab,
    CycleTab(isize),
    Back,
    Forward,
    Stop,
    Wake(EngineWakeToken),
    BeginFrame(BeginFrame),
}
#[cfg(test)]
impl Command {
    fn diagnostic_name(&self) -> &'static str {
        match self {
            Self::Navigate(_) => "Host.Navigate",
            Self::Resize(_) => "Host.Resize",
            Self::VSyncDisplayChanged(_) => "Host.VSyncDisplayChanged",
            Self::WidgetScreenOrigin { .. } => "Host.WidgetScreenOrigin",
            Self::Redraw => "Host.Redraw",
            Self::TargetDrag(_) => "Host.TargetDrag",
            Self::Input(_) | Self::QueuedInput { .. } | Self::Wheel(_) => "Host.Input",
            Self::FocusAddress => "Host.FocusAddress",
            Self::SetActive(_) => "Host.SetActive",
            Self::Reload => "Host.Reload",
            Self::Evaluate { .. } => "Host.Evaluate",
            Self::EvaluateInAllFrames { .. } => "Host.EvaluateInAllFrames",
            Self::SetFileInputFiles { .. } => "Host.SetFileInputFiles",
            Self::CopyOutput { .. } => "Host.CopyOutput",
            Self::NewTab => "Host.NewTab",
            Self::CloseActiveTab => "Host.CloseActiveTab",
            Self::CycleTab(_) => "Host.CycleTab",
            Self::Back => "Host.Back",
            Self::Forward => "Host.Forward",
            Self::Stop => "Host.Stop",
            Self::Wake(_) => "Host.Wake",
            Self::BeginFrame(_) => "Host.BeginFrame",
        }
    }
    fn input(&self) -> Option<&InputEvent> {
        match self {
            Self::Input(input) | Self::QueuedInput { input, .. } => Some(input),
            _ => None,
        }
    }
    fn input_mut(&mut self) -> Option<&mut InputEvent> {
        match self {
            Self::Input(input) | Self::QueuedInput { input, .. } => Some(input),
            _ => None,
        }
    }
    fn merge_input_timing(&mut self, next: &Self) {
        if let Self::QueuedInput {
            queued_at, samples, ..
        } = self
        {
            if let Self::QueuedInput {
                queued_at: next_at,
                samples: next_samples,
                ..
            } = next
            {
                *queued_at = (*queued_at).min(*next_at);
                *samples += next_samples;
            } else {
                *samples += 1;
            }
        }
    }
}
#[derive(Clone)]
pub struct Output {
    pub mailbox: FrameMailbox,
    pub notify: Arc<dyn Fn(UserEvent) + Send + Sync>,
}
impl Output {
    pub(crate) fn publish(&self, frame: WindowFrame) {
        let mut trace = browser_tracing::span("present", "Display.PublishReadback");
        let waiting = Instant::now();
        let mut mailbox = self.mailbox.lock().unwrap();
        trace.set("lock_wait_ms", waiting.elapsed().as_secs_f64() * 1000.0);
        let wake = mailbox.is_none();
        *mailbox = Some(frame);
        drop(mailbox);
        if wake {
            (self.notify)(UserEvent::FrameReady);
        }
    }
    #[cfg(test)]
    fn message(&self, error: impl std::fmt::Display) {
        (self.notify)(UserEvent::Message(error.to_string()));
    }
}
// MainThreadSchedulerImpl keeps a presentation ThreadType lease on its page
// thread. PlatformThreadApple maps that type to USER_INTERACTIVE; an ordinary
// std::thread otherwise inherits default QoS, even while composing a window.
// Windows and Linux map ThreadType::kPresentation as well:
// base/threading/platform_thread_win.cc:386-387 (THREAD_PRIORITY_ABOVE_NORMAL)
// and platform_thread_linux.cc:296-298 (nice -8, which an unprivileged
// process may be refused; Chromium only logs that failure).
pub(crate) fn set_presentation_thread_priority() {
    #[cfg(target_os = "windows")]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentThread() -> *mut std::ffi::c_void;
            fn SetThreadPriority(thread: *mut std::ffi::c_void, priority: i32) -> i32;
        }
        const THREAD_PRIORITY_ABOVE_NORMAL: i32 = 1;
        if unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL) } == 0 {
            eprintln!("page-thread-priority: {}", io::Error::last_os_error());
        }
    }
    #[cfg(target_os = "linux")]
    {
        unsafe extern "C" {
            fn setpriority(which: i32, who: u32, prio: i32) -> i32;
        }
        const PRIO_PROCESS: i32 = 0;
        const PRESENTATION_NICE_VALUE: i32 = -8;
        // `who == 0` names the calling thread: the nice value is per-thread
        // under NPTL. Lacking CAP_SYS_NICE is expected and left at default.
        let _ = unsafe { setpriority(PRIO_PROCESS, 0, PRESENTATION_NICE_VALUE) };
    }
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn pthread_set_qos_class_self_np(qos_class: u32, relative_priority: i32) -> i32;
        }
        const QOS_CLASS_USER_INTERACTIVE: u32 = 0x21;
        // Call only on workers that deliver or consume the presentation
        // deadline. This changes scheduling class, never realtime policy.
        let result = unsafe { pthread_set_qos_class_self_np(QOS_CLASS_USER_INTERACTIVE, 0) };
        if result != 0 {
            eprintln!(
                "page-thread-priority: {}",
                io::Error::from_raw_os_error(result)
            );
        }
    }
}

pub fn spawn(
    viewport: Viewport,
    address: String,
    output: Output,
    window_target: crate::window_surface::DisplayTarget,
    fallback_interval: Duration,
    display_id: Option<u32>,
    presentation_config: crate::presentation_runtime::Config,
    prefers_reduced_motion: bool,
) -> io::Result<mpsc::Sender<Command>> {
    crate::browser_host::spawn(
        viewport,
        address,
        output,
        window_target,
        fallback_interval,
        display_id,
        presentation_config,
        prefers_reduced_motion,
    )
}

/// The web scrollbar theme Blink selects on this platform
/// (ScrollbarTheme::NativeTheme, scrollbar_theme_aura.cc:109-120).
///
/// Windows and Linux: IsFluentScrollbarEnabled() is true
/// (native_theme_features.cc:68-75) and kOverlayScrollbar is disabled by
/// default there (native_theme_features.cc:19-26, 81-89), so the theme is a
/// classic, non-overlay ScrollbarThemeFluent whose scrollbars take layout
/// space: thickness = the Fluent track part width, kScrollbarThickness 15
/// (scrollbar_theme_fluent.cc:55-60, native_theme_fluent.h:35), times
/// Proportion 2/3 for `scrollbar-width: thin` (scrollbar_theme_aura.cc:61-62,
/// 448-454); MinimumThumbLength is the thumb part length, 17
/// (scrollbar_theme_aura.cc:192-204, native_theme_fluent.cc:79-81); it has
/// arrow buttons and is not a solid-color theme.
/// The colors are the default light/dark Fluent ColorProvider values
/// (ScrollbarColors::FluentLight/FluentDark: fluent_ui_color_mixer.cc:16-37,
/// color_provider_utils.cc:527-542).
/// ScrollbarThemeFluent's own geometry: scrollbar_button_length_ is the
/// kPartScrollbarUpArrow height, kScrollbarButtonSideLength 18, and
/// scrollbar_thumb_thickness_ the kPartScrollbarVerticalThumb width, 9
/// (scrollbar_theme_fluent.cc:26-40, native_theme_fluent.h:35-39,
/// native_theme_fluent.cc:75-81).
/// The arrow icon typeface is NativeThemeFluent::GetArrowIconTypeface's
/// "Segoe Fluent Icons" match (native_theme_fluent.cc:339-345), found through
/// the platform font service; without it (Linux, older Windows) arrows are
/// the triangle branch (lines 256-259).
/// TODO: the forced-colors ColorProvider is not connected.
///
/// macOS keeps the established ScrollbarThemeMac metrics.
fn configure_platform_scrollbar_theme(metrics: &mut layout::values::ScrollbarThemeMetrics) {
    #[cfg(not(target_os = "macos"))]
    {
        const FLUENT_SCROLLBAR_THICKNESS: i32 = 15;
        *metrics = layout::values::ScrollbarThemeMetrics {
            auto_thickness: FLUENT_SCROLLBAR_THICKNESS,
            thin_thickness: (FLUENT_SCROLLBAR_THICKNESS as f32 * 2.0 / 3.0).round() as i32,
            minimum_thumb_length: 17,
            has_buttons: true,
            uses_overlay_scrollbars: false,
            is_solid_color: false,
            uses_macos_painted_scrollbars: false,
            uses_fluent_scrollbars: true,
            fluent_thumb_thickness: 9,
            fluent_button_length: 18,
            arrow_icon_typeface: FluentArrowIconTypeface(),
            ..layout::values::ScrollbarThemeMetrics::default()
        };
    }
    #[cfg(target_os = "macos")]
    let _ = metrics;
}

/// NativeThemeFluent::GetArrowIconTypeface (native_theme_fluent.cc:339-345):
/// matched once and kept for the process, as the NativeTheme singleton keeps
/// typeface_, with the glyphs of the kCodePointMap code points PaintArrowButton
/// draws (lines 236-241).
#[cfg(not(target_os = "macos"))]
#[allow(non_snake_case)]
fn FluentArrowIconTypeface() -> Option<&'static layout::values::ScrollbarArrowIconTypeface> {
    use layout::values::{ScrollbarArrowIconTypeface, ScrollbarArrowPart};
    static TYPEFACE: std::sync::OnceLock<Option<ScrollbarArrowIconTypeface>> =
        std::sync::OnceLock::new();
    TYPEFACE
        .get_or_init(|| {
            let face =
                platform::system_font_provider::MatchFamilyStyle(ScrollbarArrowIconTypeface::kFamily)?;
            // Indexed by ScrollbarArrowPart, as ScrollbarArrowIconTypeface::glyphs.
            let characters = [
                ScrollbarArrowPart::kScrollbarDownArrow,
                ScrollbarArrowPart::kScrollbarLeftArrow,
                ScrollbarArrowPart::kScrollbarRightArrow,
                ScrollbarArrowPart::kScrollbarUpArrow,
            ]
            .map(ScrollbarArrowIconTypeface::CodePoint);
            let glyphs =
                platform::system_font_provider::CharactersToGlyphs(&face, &characters)?;
            Some(ScrollbarArrowIconTypeface {
                face,
                glyphs: [glyphs[0], glyphs[1], glyphs[2], glyphs[3]],
            })
        })
        .as_ref()
}

fn configure_scrollbar_mode(
    metrics: &mut layout::values::ScrollbarThemeMetrics,
    mode: Option<&str>,
) -> io::Result<()> {
    match mode {
        None => {}
        Some("classic") => metrics.uses_overlay_scrollbars = false,
        Some("overlay") => metrics.uses_overlay_scrollbars = true,
        Some(_) => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "RECHROM_SCROLLBAR_MODE must be classic or overlay",
            ))
        }
    }
    Ok(())
}

pub(crate) fn create_document(
    width: f64,
    height: f64,
    scale: f64,
    scripting: bool,
    prefers_reduced_motion: bool,
    text_settings: &crate::interaction_text_settings::InteractionTextSettings,
    font_backend_factory: browser::BrowserFontBackendFactory,
    cookie_store: std::sync::Arc<loader::network::cookies::CookieMonster>,
    client: Rc<RefCell<dyn PageClient>>,
    threads: browser::page::PageThreads,
    document_wake: loader::network::URLWakeCallback,
) -> io::Result<Page> {
    let mut options = loader::network::DefaultURLLoaderOptions::default();
    // One cookie store per profile: StoragePartitionImpl's NetworkContext
    // owns the URLRequestContext whose cookie_store every renderer's
    // RestrictedCookieManager and every URLLoader of that partition use
    // (services/network/network_context.cc). A navigation's new Page reads
    // and writes the same store as the Page it replaces.
    options.cookie_store = Some(cookie_store);
    // Keep the process-wide admission window bounded. Letting every discovered
    // subresource enter one HTTP/2 connection at once can exhaust the peer's
    // active stream window: late critical resources receive headers but never
    // make body progress. The scheduler partitions these slots by priority, so
    // fonts and render-blocking CSS still bypass ordinary scripts and media.
    options.max_parallel_requests = 32;
    options.trace_requests = std::env::var_os("BROWSER_APP_TRACE_NETWORK").is_some();
    // embedder_support::GetUserAgentInternal (user_agent_utils.cc:216-220):
    // `if (HasSwitch(kHeadless)) product.insert(0, "Headless");`. The same
    // string reaches the loader, XHR and navigator.userAgent below.
    if crate::options::has_headless_switch() {
        options.user_agent = options.user_agent.replacen(" Chrome/", " HeadlessChrome/", 1);
    }
    // ContentBrowserClient::GetUserAgentMetadata (embedder_support::
    // GetUserAgentMetadata): the network service's Sec-CH-UA headers and the
    // Window's navigator.userAgentData read the same metadata.
    options.user_agent_metadata = Some(crate::user_agent_metadata::GetUserAgentMetadata());
    let loader = Rc::new(RefCell::new(loader::network::DefaultURLLoader::new(
        options.clone(),
    )?));
    let images = Rc::new(RefCell::new(
        image_decoders::skia_image_decoder::SkiaImageDecoder,
    ));
    let registry = browser::CreateLayoutRegistry();
    let mut host = browser::CreatePageHostEnvironmentWithFontBackendFactory(
        width.ceil() as u32,
        height.ceil() as u32,
        font_backend_factory,
    );
    // The host selects a theme; pure layout receives only immutable metrics.
    // The platform's web theme first, then an explicit overlay override.
    configure_platform_scrollbar_theme(
        host.environment
            .scrollbar_theme
            .as_mut()
            .expect("browser scrollbar metrics"),
    );
    let scrollbar_mode = std::env::var("RECHROM_SCROLLBAR_MODE")
        .map(Some)
        .or_else(|error| match error {
            std::env::VarError::NotPresent => Ok(None),
            _ => Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid RECHROM_SCROLLBAR_MODE",
            )),
        })?;
    configure_scrollbar_mode(
        host.environment
            .scrollbar_theme
            .as_mut()
            .expect("browser scrollbar metrics"),
        scrollbar_mode.as_deref(),
    )?;
    // The web NativeTheme's overlay bit follows the same preference.
    browser::UpdateWebNativeThemeScrollbarPartSizes(&mut host.environment);
    host.layout_size = Size { width, height };
    host.environment.device_pixel_ratio = scale;
    host.environment.prefers_reduced_motion = prefers_reduced_motion;
    // Source: WebFrameWidgetImpl::SetZoomInternal. Chromium's layout zoom is
    // the hardware device scale multiplied by browser/CSS zoom. The layout
    // input projection enlarges the CSS viewport by this factor and DOM
    // geometry divides it back out; PaintArtifactToDeviceScale then removes
    // the same factor before raster. Keeping DSF in this source path preserves
    // LayoutUnit precision at high DPI instead of scaling a DPR-1 layout.
    host.environment.layout_zoom_factor = scale;
    let document_images = Rc::new(RefCell::new(browser::CreateSVGImageDecoderWithEnvironment(
        &registry,
        &host,
    )));
    // Dedicated workers' backing threads, runtimes and transports (the
    // renderer's Platform::CreateThread and the worker's URLLoaderFactory
    // over the same network options).
    let mut threads = threads;
    if scripting {
        threads.workers = Some(crate::worker_threads::WorkerThreads::new(
            options.clone(),
            document_wake,
        ));
    }
    let environment = if scripting {
        Some(browser::page::ScriptEnvironment {
            // This embedding owns a 16 MiB thread. The unoptimized translated
            // VM uses about 87 KiB per call; retain 8 MiB for host/layout frames.
            // The OS default time zone reaches ECMA-402 as a typed value.
            runtime: Box::new(
                javascript::quickjs_javascript_runtime::QuickJsJavaScriptRuntime::with_max_stack_size(8 * 1024 * 1024)
                    .with_intl_environment(javascript::quickjs_javascript_runtime::IntlEnvironment {
                        default_time_zone: crate::host_time_zone::current(),
                    }),
            ),
            xhr: loader::fetch::xhr_transport::CreateHTTPXMLHttpRequestTransport(&options)?,
            user_agent_metadata: options.user_agent_metadata.clone().unwrap_or_default(),
            user_agent: options.user_agent,
        })
    } else {
        None
    };
    let mut page = Page::CreateWithThreads(
        loader,
        images,
        document_images,
        host,
        environment,
        Some(client),
        threads,
    );
    page.Apply(browser::page::PageHostInput::NativeFileReader(crate::native_file::create()?)).expect("page host input");
    page.Apply(browser::page::PageHostInput::InteractionTextSettings {
        editing_behavior: text_settings.editing_behavior,
        ui_locale: text_settings.ui_locale.clone(),
        smart_insert_delete_enabled: text_settings.smart_insert_delete_enabled,
    })?;
    if let Some(locale) = &text_settings.temporal_locale {
        page.Apply(browser::page::PageHostInput::TemporalInputLocale(locale.clone())).expect("page host input");
    }
    page.Apply(browser::page::PageHostInput::KillRing(Rc::new(crate::native_kill_ring::NativeKillRing))).expect("page host input");
    page.Apply(browser::page::PageHostInput::ScrollAnimatorEnabled(
        crate::options::scroll_animator_enabled(),
    ))
    .expect("page host input");
    if scripting && std::env::var("RECHROM_DIAGNOSTIC_READ_AHEAD").as_deref() == Ok("1") {
        page.EnableDiagnosticReadAhead(scripting);
    }
    Ok(page)
}
pub(crate) fn data_url(html: &str) -> String {
    let mut url = String::from("data:text/html;charset=utf-8,");
    for byte in html.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            url.push(byte as char);
        } else {
            use std::fmt::Write;
            write!(&mut url, "%{byte:02X}").unwrap();
        }
    }
    url
}
fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

pub(crate) const HOME: &str = r#"<!doctype html><html><head><title>New Tab</title><style>
*{box-sizing:border-box}html,body{margin:0;width:100%;height:100%}
body{display:flex;align-items:center;justify-content:center;background:#fdfefe;color:#062142;font:14px Arial,sans-serif}
main{width:560px;margin:0}
.brand{display:flex;align-items:center;justify-content:center;gap:12px;margin-bottom:42px}
.brand svg{width:48px;height:42px}
h1{margin:0;font-size:30px;line-height:1;font-weight:700;letter-spacing:-1.1px}
form{position:relative;width:100%}
.search-icon{position:absolute;left:17px;top:15px;width:17px;height:17px;color:#687d99;pointer-events:none}
input{display:block;width:100%;height:48px;padding:0 18px 0 48px;border:1px solid #cbd7e1;border-radius:8px;background:#fff;color:#062142;font:15px Arial,sans-serif;outline:none}
input:focus{border-color:#15919d}
.favorites{margin-top:66px}
.favorites h2{display:none}
.sites{display:flex;justify-content:center;gap:18px}
.site{display:flex;flex-direction:column;align-items:center;gap:10px;width:88px;padding:10px 4px;border-radius:8px;color:#062142;text-decoration:none}
.site:hover{background:#eef7f8}
.icon{display:flex;align-items:center;justify-content:center;width:38px;height:38px;border:1px solid #d7e2e8;border-radius:8px;background:#fff;color:#15919d}
.icon svg{width:24px;height:22px}
.github svg{width:21px;height:21px;fill:#181717}
.google svg{width:22px;height:22px}
.label{font-size:13px}
</style></head><body><main><header class="brand"><svg viewBox="0 0 220 190" aria-hidden="true"><g transform="translate(-111.5 -66.5) scale(.35)"><path fill='#15919d' d="M519 324V282C519 244 551 211 590 216L849 259C883 265 910 290 910 326V545C910 584 880 609 844 602L790 594V538L830 545C849 549 861 538 861 521V354C861 337 850 327 834 325L597 283C580 280 568 290 568 306V331Z"/><path fill='#062142' d="M355 388C355 347 386 320 427 327L728 376C757 381 775 403 775 432V476C760 454 745 446 717 441L441 392C422 388 409 399 409 419V575C409 591 418 602 434 605L701 648C714 651 722 645 722 631V461C750 467 775 486 775 512V651C775 692 747 716 710 709L410 660C377 654 355 630 355 595Z"/></g></svg><h1>Rechrom</h1></header><form action="https://www.google.com/search" method="get"><svg class="search-icon" viewBox="0 0 20 20" aria-hidden="true"><circle cx="8.5" cy="8.5" r="5.5" fill="none" stroke="currentColor" stroke-width="1.7"/><path d="M12.5 12.5L17 17" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"/></svg><input name="q" placeholder="Search the web" autofocus></form><section class="favorites"><h2>Favorites</h2><nav class="sites"><a class="site" href="https://rechrom.dev"><span class="icon"><svg viewBox="0 0 220 190" aria-hidden="true"><g transform="translate(-111.5 -66.5) scale(.35)"><path fill='#15919d' d="M519 324V282C519 244 551 211 590 216L849 259C883 265 910 290 910 326V545C910 584 880 609 844 602L790 594V538L830 545C849 549 861 538 861 521V354C861 337 850 327 834 325L597 283C580 280 568 290 568 306V331Z"/><path fill='#062142' d="M355 388C355 347 386 320 427 327L728 376C757 381 775 403 775 432V476C760 454 745 446 717 441L441 392C422 388 409 399 409 419V575C409 591 418 602 434 605L701 648C714 651 722 645 722 631V461C750 467 775 486 775 512V651C775 692 747 716 710 709L410 660C377 654 355 630 355 595Z"/></g></svg></span><span class="label">Rechrom</span></a><a class="site" href="https://www.google.com"><span class="icon google"><svg viewBox="0 0 48 48" aria-hidden="true"><path fill='#ffc107' d="M43.6 20H24v8h11.3C33.7 32.7 29.2 36 24 36c-6.6 0-12-5.4-12-12s5.4-12 12-12c3.1 0 5.8 1.2 8 3.1l5.7-5.7C34.1 6.1 29.3 4 24 4 13 4 4 13 4 24s9 20 20 20 20-9 20-20c0-1.3-.1-2.7-.4-4Z"/><path fill='#ff3d00' d="M6.3 14.7l6.6 4.8C14.7 15.1 19 12 24 12c3.1 0 5.8 1.2 8 3.1l5.7-5.7C34.1 6.1 29.3 4 24 4c-7.7 0-14.3 4.3-17.7 10.7Z"/><path fill='#4caf50' d="M24 44c5.2 0 9.9-2 13.4-5.2l-6.2-5.2C29.1 35.1 26.7 36 24 36c-5.2 0-9.6-3.3-11.3-7.9l-6.5 5C9.6 39.5 16.3 44 24 44Z"/><path fill='#1976d2' d="M43.6 20H24v8h11.3c-.8 2.3-2.3 4.2-4.2 5.6l6.2 5.2C41 35.5 44 30.2 44 24c0-1.3-.1-2.7-.4-4Z"/></svg></span><span class="label">Google</span></a><a class="site" href="https://github.com/rechrom/rechrom"><span class="icon github"><svg viewBox="0 0 24 24" aria-hidden="true"><path d="M12 .7C5.6.7.4 5.9.4 12.3c0 5.1 3.3 9.4 7.8 10.9.6.1.8-.3.8-.6v-2.2c-3.2.7-3.9-1.4-3.9-1.4-.5-1.4-1.3-1.7-1.3-1.7-1.1-.7.1-.7.1-.7 1.2.1 1.8 1.2 1.8 1.2 1.1 1.8 2.8 1.3 3.5 1 .1-.8.4-1.3.7-1.6-2.5-.3-5.2-1.3-5.2-5.7 0-1.3.4-2.3 1.2-3.1-.1-.3-.5-1.5.1-3.1 0 0 1-.3 3.2 1.2.9-.3 1.9-.4 2.9-.4s2 .1 2.9.4c2.2-1.5 3.2-1.2 3.2-1.2.6 1.6.2 2.8.1 3.1.8.9 1.2 1.9 1.2 3.1 0 4.4-2.7 5.4-5.2 5.7.4.3.8 1 .8 2v3c0 .4.2.7.8.6 4.5-1.5 7.8-5.8 7.8-10.9C23.6 5.9 18.4.7 12 .7Z"/></svg></span><span class="label">GitHub</span></a></nav></section></main></body></html>"#;
