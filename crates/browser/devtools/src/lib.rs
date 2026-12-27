//! Local Performance UI and a small JSON control endpoint for browser tracing.
use base64::Engine;
use browser_tracing::{Snapshot, StartOptions};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use std::time::Duration;

mod smoothness;

const UI: &str = include_str!("performance.html");
const MAX_HEADER: usize = 16 * 1024;
const MAX_BODY: usize = 64 * 1024;
const MAX_CLIENTS: usize = 8;

type ReloadHandler = Arc<dyn Fn() -> Result<(), String> + Send + Sync>;
fn reload_handler() -> &'static std::sync::Mutex<Option<ReloadHandler>> {
    static HANDLER: std::sync::OnceLock<std::sync::Mutex<Option<ReloadHandler>>> =
        std::sync::OnceLock::new();
    HANDLER.get_or_init(|| std::sync::Mutex::new(None))
}
pub fn set_reload_handler(handler: ReloadHandler) {
    *reload_handler().lock().unwrap() = Some(handler);
}

/// `Page.startScreencast` parameters. `path` is a Rechrom extension: the HTTP
/// transport has no `Page.screencastFrame` events, so the host streams the
/// frames to this file instead.
pub struct ScreencastOptions {
    pub path: String,
    pub max_width: Option<u32>,
    pub max_height: Option<u32>,
    pub every_nth_frame: Option<u32>,
}
/// `Some` starts a screencast, `None` stops it and returns its summary.
pub type ScreencastHandler =
    Arc<dyn Fn(Option<ScreencastOptions>) -> Result<Value, String> + Send + Sync>;
fn screencast_handler() -> &'static std::sync::Mutex<Option<ScreencastHandler>> {
    static HANDLER: std::sync::OnceLock<std::sync::Mutex<Option<ScreencastHandler>>> =
        std::sync::OnceLock::new();
    HANDLER.get_or_init(|| std::sync::Mutex::new(None))
}
pub fn set_screencast_handler(handler: ScreencastHandler) {
    *screencast_handler().lock().unwrap() = Some(handler);
}

/// `Profiler.startSampling` parameters. A Rechrom extension: the embedding's
/// native sampling CPU profiler, which suspends the named threads at a fixed
/// interval and records their native call stacks (unlike CDP's JavaScript
/// `Profiler.start`, it sees every Rust frame of the engine).
pub struct SamplingOptions {
    /// Sampling period in microseconds.
    pub interval_us: u64,
    /// Thread-name patterns; `*` matches any run of characters.
    pub threads: Vec<String>,
    /// Include the collapsed-stack (flamegraph) text in the report.
    pub folded: bool,
    /// Keep samples of threads that consumed no CPU since the last sample.
    pub include_idle: bool,
}
/// `Some` starts sampling, `None` stops it and returns the report.
pub type SamplingProfilerHandler =
    Arc<dyn Fn(Option<SamplingOptions>) -> Result<Value, String> + Send + Sync>;
fn sampling_profiler_handler() -> &'static std::sync::Mutex<Option<SamplingProfilerHandler>> {
    static HANDLER: std::sync::OnceLock<std::sync::Mutex<Option<SamplingProfilerHandler>>> =
        std::sync::OnceLock::new();
    HANDLER.get_or_init(|| std::sync::Mutex::new(None))
}
pub fn set_sampling_profiler_handler(handler: SamplingProfilerHandler) {
    *sampling_profiler_handler().lock().unwrap() = Some(handler);
}

pub type NavigateHandler = Arc<dyn Fn(String) -> Result<(), String> + Send + Sync>;
fn navigate_handler() -> &'static std::sync::Mutex<Option<NavigateHandler>> {
    static HANDLER: std::sync::OnceLock<std::sync::Mutex<Option<NavigateHandler>>> =
        std::sync::OnceLock::new();
    HANDLER.get_or_init(|| std::sync::Mutex::new(None))
}
pub fn set_navigate_handler(handler: NavigateHandler) {
    *navigate_handler().lock().unwrap() = Some(handler);
}

/// Evaluate JavaScript in the active page. This is intentionally a control
/// operation: callers that need a value can serialize it into a thrown error
/// until the protocol grows remote-object handles.
pub type EvaluateHandler = Arc<dyn Fn(String) -> Result<(), String> + Send + Sync>;
fn evaluate_handler() -> &'static std::sync::Mutex<Option<EvaluateHandler>> {
    static HANDLER: std::sync::OnceLock<std::sync::Mutex<Option<EvaluateHandler>>> =
        std::sync::OnceLock::new();
    HANDLER.get_or_init(|| std::sync::Mutex::new(None))
}
pub fn set_evaluate_handler(handler: EvaluateHandler) {
    *evaluate_handler().lock().unwrap() = Some(handler);
}

/// Encoded PNG capture of an immutable target frame. Target 1 is the page and
/// target 2 is browser chrome, matching the tracing target registry.
pub type ScreenshotHandler = Arc<dyn Fn(u64) -> Result<Vec<u8>, String> + Send + Sync>;
fn screenshot_handler() -> &'static std::sync::Mutex<Option<ScreenshotHandler>> {
    static HANDLER: std::sync::OnceLock<std::sync::Mutex<Option<ScreenshotHandler>>> =
        std::sync::OnceLock::new();
    HANDLER.get_or_init(|| std::sync::Mutex::new(None))
}
pub fn set_screenshot_handler(handler: ScreenshotHandler) {
    *screenshot_handler().lock().unwrap() = Some(handler);
}

/// CDP device metrics in CSS pixels. The browser embedding remains responsible
/// for converting them into its device-pixel viewport and chrome placement.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DeviceMetrics {
    pub width: u32,
    pub height: u32,
    pub device_scale_factor: f64,
}
pub type DeviceMetricsHandler = Arc<dyn Fn(DeviceMetrics) -> Result<(), String> + Send + Sync>;
fn device_metrics_handler() -> &'static std::sync::Mutex<Option<DeviceMetricsHandler>> {
    static HANDLER: std::sync::OnceLock<std::sync::Mutex<Option<DeviceMetricsHandler>>> =
        std::sync::OnceLock::new();
    HANDLER.get_or_init(|| std::sync::Mutex::new(None))
}
pub fn set_device_metrics_handler(handler: DeviceMetricsHandler) {
    *device_metrics_handler().lock().unwrap() = Some(handler);
}

/// Synthetic wheel input in window CSS coordinates, including the toolbar.
/// Deltas are CSS pixels with the same sign as the dispatched DOM wheel event.
#[derive(Clone, Debug, PartialEq)]
pub struct WheelInjection {
    pub x: f64,
    pub y: f64,
    pub delta_x: f64,
    pub delta_y: f64,
    pub phase: String,
    pub precise: bool,
    pub timestamp_seconds: Option<f64>,
    pub platform_phase: Option<u64>,
    pub momentum_phase: Option<u64>,
    pub scale_factor: Option<f64>,
}
pub type WheelHandler = Arc<dyn Fn(WheelInjection) -> Result<(), String> + Send + Sync>;
fn wheel_handler() -> &'static std::sync::Mutex<Option<WheelHandler>> {
    static HANDLER: std::sync::OnceLock<std::sync::Mutex<Option<WheelHandler>>> =
        std::sync::OnceLock::new();
    HANDLER.get_or_init(|| std::sync::Mutex::new(None))
}
pub fn set_wheel_handler(handler: WheelHandler) {
    *wheel_handler().lock().unwrap() = Some(handler);
}

/// CDP-shaped page-coordinate mouse input. The embedding maps it onto the
/// same typed input queue used by the native window.
#[derive(Clone, Debug, PartialEq)]
pub struct MouseInjection {
    pub target_id: u64,
    pub event_type: String,
    pub x: f64,
    pub y: f64,
    pub button: String,
    pub click_count: u32,
}
pub type MouseHandler = Arc<dyn Fn(MouseInjection) -> Result<(), String> + Send + Sync>;
fn mouse_handler() -> &'static std::sync::Mutex<Option<MouseHandler>> {
    static HANDLER: std::sync::OnceLock<std::sync::Mutex<Option<MouseHandler>>> =
        std::sync::OnceLock::new();
    HANDLER.get_or_init(|| std::sync::Mutex::new(None))
}
pub fn set_mouse_handler(handler: MouseHandler) {
    *mouse_handler().lock().unwrap() = Some(handler);
}

pub type InsertTextHandler = Arc<dyn Fn(String) -> Result<(), String> + Send + Sync>;
fn insert_text_handler() -> &'static std::sync::Mutex<Option<InsertTextHandler>> {
    static HANDLER: std::sync::OnceLock<std::sync::Mutex<Option<InsertTextHandler>>> =
        std::sync::OnceLock::new();
    HANDLER.get_or_init(|| std::sync::Mutex::new(None))
}
pub fn set_insert_text_handler(handler: InsertTextHandler) {
    *insert_text_handler().lock().unwrap() = Some(handler);
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImeCompositionInjection {
    pub text: String,
    /// UTF-16 code-unit offsets, matching CDP Input.imeSetComposition.
    pub selection_start: usize,
    pub selection_end: usize,
}
pub type ImeCompositionHandler =
    Arc<dyn Fn(ImeCompositionInjection) -> Result<(), String> + Send + Sync>;
fn ime_composition_handler() -> &'static std::sync::Mutex<Option<ImeCompositionHandler>> {
    static HANDLER: std::sync::OnceLock<std::sync::Mutex<Option<ImeCompositionHandler>>> =
        std::sync::OnceLock::new();
    HANDLER.get_or_init(|| std::sync::Mutex::new(None))
}
pub fn set_ime_composition_handler(handler: ImeCompositionHandler) {
    *ime_composition_handler().lock().unwrap() = Some(handler);
}

/// CDP-shaped key input, dispatched to the currently focused host Page.
/// The local transport preserves separate rawKeyDown/char/keyUp delivery.
#[derive(Clone, Debug, PartialEq)]
pub struct KeyInjection {
    /// Input.pdl:139, platform editing commands associated with this key.
    pub commands: Vec<String>,
    pub event_type: String,
    pub key: String,
    pub code: String,
    pub text: String,
    pub unmodified_text: String,
    pub native_virtual_key_code: i32,
    pub is_system_key: bool,
    pub windows_virtual_key_code: u32,
    pub location: u32,
    pub modifiers: u8,
    pub repeat: bool,
}
pub type KeyHandler = Arc<dyn Fn(KeyInjection) -> Result<(), String> + Send + Sync>;
fn key_handler() -> &'static std::sync::Mutex<Option<KeyHandler>> {
    static HANDLER: std::sync::OnceLock<std::sync::Mutex<Option<KeyHandler>>> =
        std::sync::OnceLock::new();
    HANDLER.get_or_init(|| std::sync::Mutex::new(None))
}
pub fn set_key_handler(handler: KeyHandler) {
    *key_handler().lock().unwrap() = Some(handler);
}

fn last_page_error() -> &'static std::sync::Mutex<Option<Value>> {
    static LAST_PAGE_ERROR: std::sync::OnceLock<std::sync::Mutex<Option<Value>>> =
        std::sync::OnceLock::new();
    LAST_PAGE_ERROR.get_or_init(|| std::sync::Mutex::new(None))
}

/// Retain the most recent terminal Page producer failure for local diagnostics.
///
/// PageError delivery remains owned by the embedding. The DevTools transport
/// only keeps the already-serialized value so a failure that predates tracing
/// is still inspectable through `Performance.status`.
pub fn report_page_error(error: Value) {
    *last_page_error().lock().unwrap() = Some(error);
}

/// Page.setInterceptFileChooserDialog's state (InspectorPageAgent::
/// setInterceptFileChooserDialog, inspector_page_agent.cc:1952-1959):
/// `enabled` is suppress_file_chooser_, `cancel` is cancel_file_chooser_
/// (only while enabled).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FileChooserInterception {
    pub enabled: bool,
    pub cancel: bool,
}
#[derive(Default)]
struct FileChooserState {
    interception: FileChooserInterception,
    /// Page.fileChooserOpened events not yet taken by
    /// `Page.getPendingFileChooser` (the HTTP transport has no event stream).
    opened: std::collections::VecDeque<Value>,
}
fn file_chooser_state() -> &'static std::sync::Mutex<FileChooserState> {
    static STATE: std::sync::OnceLock<std::sync::Mutex<FileChooserState>> =
        std::sync::OnceLock::new();
    STATE.get_or_init(Default::default)
}
/// Whether a FileInputType's chooser is intercepted now (read by the Page's
/// probe::FileChooserOpened on its document sequence).
pub fn file_chooser_interception() -> FileChooserInterception {
    file_chooser_state().lock().unwrap().interception
}
/// InspectorPageAgent::FileChooserOpened (inspector_page_agent.cc:
/// 1902-1916): while the dialog is intercepted, the Page.fileChooserOpened
/// event {frameId, mode, backendNodeId}. The local HTTP transport queues it
/// for `Page.getPendingFileChooser`. Returns the interception it applied.
pub fn report_file_chooser_opened(
    frame_id: &str,
    multiple: bool,
    backend_node_id: Option<u64>,
) -> FileChooserInterception {
    let mut state = file_chooser_state().lock().unwrap();
    let interception = state.interception;
    if interception.enabled {
        let mut event = json!({
            "frameId": frame_id,
            "mode": if multiple { "selectMultiple" } else { "selectSingle" },
        });
        if let Some(node) = backend_node_id {
            event["backendNodeId"] = json!(node);
        }
        // A test that never takes the events must not grow the queue.
        if state.opened.len() >= 64 {
            state.opened.pop_front();
        }
        state.opened.push_back(event);
    }
    interception
}

/// One Page.addScriptToEvaluateOnNewDocument entry
/// (InspectorPageAgent::addScriptToEvaluateOnNewDocument,
/// inspector_page_agent.cc: scripts_to_evaluate_on_load_,
/// worlds_to_evaluate_on_load_, include_command_line_api_for_scripts_to_
/// evaluate_on_load_, keyed by the identifier string).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScriptToEvaluateOnNewDocument {
    pub identifier: String,
    pub source: String,
    /// Empty for the main world. Rechrom has no isolated worlds: a named
    /// world's script runs in the main world (documented deviation).
    pub world_name: String,
    /// Accepted and stored; Rechrom has no Command Line API to expose.
    pub include_command_line_api: bool,
}
#[derive(Default)]
struct NewDocumentScripts {
    /// Identifier order: Chromium evaluates the stored scripts sorted by
    /// their numeric identifier (DidClearDocumentOfWindowObject).
    scripts: BTreeMap<u64, ScriptToEvaluateOnNewDocument>,
}
fn new_document_scripts() -> &'static std::sync::Mutex<NewDocumentScripts> {
    static STATE: std::sync::OnceLock<std::sync::Mutex<NewDocumentScripts>> =
        std::sync::OnceLock::new();
    STATE.get_or_init(Default::default)
}
/// The scripts every new Document's Window runs before any page script
/// (InspectorPageAgent::DidClearDocumentOfWindowObject), in identifier
/// order; read by the Page's probe on its document sequence.
pub fn scripts_to_evaluate_on_new_document() -> Vec<ScriptToEvaluateOnNewDocument> {
    new_document_scripts()
        .lock()
        .unwrap()
        .scripts
        .values()
        .cloned()
        .collect()
}
/// Page.addScriptToEvaluateOnNewDocument's runImmediately: evaluate `source`
/// now in every frame's existing main-world context
/// (InspectorPageAgent::EvaluateScriptOnNewDocument over inspected_frames_).
pub type EvaluateInAllFramesHandler = Arc<dyn Fn(String) -> Result<(), String> + Send + Sync>;
fn evaluate_in_all_frames_handler() -> &'static std::sync::Mutex<Option<EvaluateInAllFramesHandler>>
{
    static HANDLER: std::sync::OnceLock<std::sync::Mutex<Option<EvaluateInAllFramesHandler>>> =
        std::sync::OnceLock::new();
    HANDLER.get_or_init(|| std::sync::Mutex::new(None))
}
pub fn set_evaluate_in_all_frames_handler(handler: EvaluateInAllFramesHandler) {
    *evaluate_in_all_frames_handler().lock().unwrap() = Some(handler);
}

/// DOM.setFileInputFiles (InspectorDOMAgent::setFileInputFiles,
/// inspector_dom_agent.cc:1789-1811). The node is Rechrom's DOM node id of
/// the frame's current Document (what Page.fileChooserOpened reports as
/// backendNodeId), or, as a Rechrom extension, the `id` attribute of an
/// element of the main frame's Document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileInputFiles {
    pub files: Vec<String>,
    pub backend_node_id: Option<u64>,
    /// Rechrom extension: the frame token Page.fileChooserOpened reported
    /// ("1" is the main frame); None for the main frame.
    pub frame_id: Option<u64>,
    /// Rechrom extension: an element id attribute in the main frame.
    pub element_id: Option<String>,
}
pub type FileInputFilesHandler =
    Arc<dyn Fn(FileInputFiles) -> Result<(), String> + Send + Sync>;
fn file_input_files_handler() -> &'static std::sync::Mutex<Option<FileInputFilesHandler>> {
    static HANDLER: std::sync::OnceLock<std::sync::Mutex<Option<FileInputFilesHandler>>> =
        std::sync::OnceLock::new();
    HANDLER.get_or_init(|| std::sync::Mutex::new(None))
}
pub fn set_file_input_files_handler(handler: FileInputFilesHandler) {
    *file_input_files_handler().lock().unwrap() = Some(handler);
}

/// content/browser/permissions/permission_overrides.cc (PermissionOverrides,
/// the DevTools Browser.grantPermissions / setPermission / resetPermissions
/// state of PermissionControllerImpl): per origin, or for every origin
/// (`None`), the overridden status of each permission by its DevTools
/// PermissionType name. `true` is GRANTED; `false` is DENIED or ASK (a
/// headless browser shows no prompt).
#[derive(Default)]
struct PermissionOverrideState {
    overrides: std::collections::HashMap<Option<String>, std::collections::HashMap<String, bool>>,
}
fn permission_override_state() -> &'static std::sync::Mutex<PermissionOverrideState> {
    static STATE: std::sync::OnceLock<std::sync::Mutex<PermissionOverrideState>> =
        std::sync::OnceLock::new();
    STATE.get_or_init(Default::default)
}
/// The DevTools PermissionType names (protocol browser.pdl) the overrides
/// cover; GrantPermissions denies every one it does not list.
const DEVTOOLS_PERMISSION_TYPES: &[&str] = &[
    "ar", "audioCapture", "automaticFullscreen", "backgroundFetch", "backgroundSync",
    "cameraPanTiltZoom", "capturedSurfaceControl", "clipboardReadWrite",
    "clipboardSanitizedWrite", "displayCapture", "durableStorage", "geolocation",
    "handTracking", "idleDetection", "keyboardLock", "localFonts", "localNetworkAccess",
    "midi", "midiSysex", "nfc", "notifications", "paymentHandler", "periodicBackgroundSync",
    "pointerLock", "protectedMediaIdentifier", "sensors", "smartCard", "speakerSelection",
    "storageAccess", "topLevelStorageAccess", "videoCapture", "vr", "wakeLockScreen",
    "wakeLockSystem", "webAppInstallation", "webPrinting", "windowManagement",
];
/// The origin key of a request's optional `origin` (url::Origin of it).
fn permission_origin(params: &Value) -> Result<Option<String>, String> {
    match params.get("origin").and_then(Value::as_str) {
        None => Ok(None),
        Some(origin) => url::Url::parse(origin)
            .map(|url| Some(url.origin().ascii_serialization()))
            .map_err(|_| "Permission can't be granted to opaque origins.".to_owned()),
    }
}
/// PermissionOverrides::Get: the origin's override, else the one for every
/// origin; None when the permission is not overridden.
pub fn permission_override(origin: &str, name: &str) -> Option<bool> {
    let state = permission_override_state().lock().unwrap();
    state
        .overrides
        .get(&Some(origin.to_owned()))
        .and_then(|map| map.get(name))
        .or_else(|| state.overrides.get(&None).and_then(|map| map.get(name)))
        .copied()
}

/// Rechrom extension (Chromium DevTools has no color chooser domain): how a
/// held color chooser answers its Page. `Some(color)` is ColorChooserClient::
/// DidChooseColor with an opaque SkColor (0xAARRGGBB); `end` closes the
/// chooser (WebContentsImpl::DidEndColorChooser). The sink posts to the
/// Page's document sequence.
pub type ColorChooserReplySink = Arc<dyn Fn(Option<u32>, bool) + Send + Sync>;
/// One color chooser opened while `Page.setInterceptColorChooserDialog` is
/// enabled, held until `Page.handleColorChooser` answers it.
struct PendingColorChooser {
    chooser_id: u64,
    /// The `Page.getPendingColorChooser` entry.
    entry: Value,
    reply: ColorChooserReplySink,
}
#[derive(Default)]
struct ColorChooserState {
    intercept: bool,
    pending: std::collections::VecDeque<PendingColorChooser>,
}
fn color_chooser_state() -> &'static std::sync::Mutex<ColorChooserState> {
    static STATE: std::sync::OnceLock<std::sync::Mutex<ColorChooserState>> =
        std::sync::OnceLock::new();
    STATE.get_or_init(Default::default)
}
/// `#rrggbb` of an SkColor (its RGB; alpha is not shown by the chooser).
fn sk_color_to_hex(color: u32) -> String {
    format!("#{:06x}", color & 0x00FF_FFFF)
}
/// The opaque SkColor of a `#rrggbb` string.
fn hex_to_sk_color(value: &str) -> Option<u32> {
    let hex = value.strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(hex, 16).ok().map(|rgb| 0xFF00_0000 | rgb)
}
/// Rechrom extension: a color input opened its color chooser (the browser's
/// WebContentsDelegate::OpenColorChooser). While
/// `Page.setInterceptColorChooserDialog` is enabled the chooser is held for
/// `Page.getPendingColorChooser` / `Page.handleColorChooser` and true is
/// returned; otherwise the host shows (or, headless, ends) the chooser
/// itself.
pub fn report_color_chooser_opened(
    chooser_id: u64,
    frame_id: &str,
    backend_node_id: u64,
    color: u32,
    suggestions: &[(u32, String)],
    reply: ColorChooserReplySink,
) -> bool {
    let mut state = color_chooser_state().lock().unwrap();
    if !state.intercept {
        return false;
    }
    let suggestions: Vec<Value> = suggestions
        .iter()
        .map(|(color, label)| json!({"color": sk_color_to_hex(*color), "label": label}))
        .collect();
    let entry = json!({
        "chooserId": chooser_id,
        "frameId": frame_id,
        "backendNodeId": backend_node_id,
        "color": sk_color_to_hex(color),
        "suggestions": suggestions,
    });
    state.pending.push_back(PendingColorChooser {
        chooser_id,
        entry,
        reply,
    });
    true
}

fn performance_status() -> Value {
    let mut status = browser_tracing::status();
    if let Some(error) = last_page_error().lock().unwrap().clone() {
        if let Some(status) = status.as_object_mut() {
            status.insert("last_page_error".into(), error);
        }
    }
    status
}
impl KeyInjection {
    fn from_params(params: &Value) -> Result<Self, String> {
        let event_type = params
            .get("type")
            .and_then(Value::as_str)
            .filter(|t| matches!(*t, "rawKeyDown" | "keyDown" | "char" | "keyUp"))
            .ok_or("type must be rawKeyDown, keyDown, char or keyUp")?;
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
        let commands = params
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
        Ok(Self {
            commands,
            event_type: event_type.into(),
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

impl WheelInjection {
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
        let phase = match params.get("phase") {
            None => "changed",
            Some(value) => value.as_str().ok_or("phase must be a string")?,
        };
        if !matches!(phase, "began" | "changed" | "ended" | "cancelled" | "none") {
            return Err("phase must be began, changed, ended, cancelled or none".into());
        }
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
        Ok(Self {
            x: number("x", 0.0)?,
            y: number("y", 0.0)?,
            delta_x: number("delta_x", -1_000_000.0)?,
            delta_y: number("delta_y", -1_000_000.0)?,
            phase: phase.into(),
            precise,
            timestamp_seconds: optional_number("timestamp_seconds")?,
            platform_phase: optional_u64("platform_phase")?,
            momentum_phase: optional_u64("momentum_phase")?,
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

    fn event(&self, delta_x: f64, delta_y: f64, phase: &str) -> WheelInjection {
        WheelInjection {
            x: self.x,
            y: self.y,
            delta_x,
            delta_y,
            phase: phase.into(),
            precise: true,
            timestamp_seconds: None,
            platform_phase: None,
            momentum_phase: None,
            scale_factor: None,
        }
    }

    fn run(&self, wheel: &WheelHandler) -> Result<(), String> {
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
                let phase = if needs_scroll_begin { "began" } else { "changed" };
                wheel(self.event(unit_x * delta, unit_y * delta, phase))?;
                needs_scroll_begin = false;
                sent = progress;
            }
        }
        wheel(self.event(0.0, 0.0, "ended"))
    }
}

impl MouseInjection {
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
        let event_type = params
            .get("type")
            .and_then(Value::as_str)
            .ok_or("type must be a string")?;
        if !matches!(event_type, "mouseMoved" | "mousePressed" | "mouseReleased") {
            return Err("type must be mouseMoved, mousePressed or mouseReleased".into());
        }
        let button =
            params
                .get("button")
                .and_then(Value::as_str)
                .unwrap_or(if event_type == "mouseMoved" {
                    "none"
                } else {
                    "left"
                });
        if !matches!(button, "none" | "left" | "right" | "middle") {
            return Err("button must be none, left, right or middle".into());
        }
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
            event_type: event_type.into(),
            x: number("x")?,
            y: number("y")?,
            button: button.into(),
            click_count: click_count as u32,
        })
    }
}

/// One touch point of a CDP `Input.dispatchTouchEvent` packet, in page CSS
/// coordinates. `id` is the protocol's TouchPoint.id.
#[derive(Clone, Debug, PartialEq)]
pub struct TouchPointInjection {
    pub id: u64,
    pub x: f64,
    pub y: f64,
    pub radius_x: f64,
    pub radius_y: f64,
    pub rotation_angle: f64,
    /// NaN when the protocol leaves `force` unset.
    pub force: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TouchInjectionType {
    Start,
    Move,
    End,
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TouchInjectionPointState {
    Pressed,
    Moved,
    Stationary,
    Released,
    Cancelled,
}

/// One synthetic WebTouchEvent: every active point with its state, as
/// SyntheticWebTouchEvent carries them.
#[derive(Clone, Debug, PartialEq)]
pub struct TouchInjection {
    pub target_id: u64,
    pub event_type: TouchInjectionType,
    pub points: Vec<(TouchInjectionPointState, TouchPointInjection)>,
}

pub type TouchHandler = Arc<dyn Fn(TouchInjection) -> Result<(), String> + Send + Sync>;
fn touch_handler() -> &'static std::sync::Mutex<Option<TouchHandler>> {
    static HANDLER: std::sync::OnceLock<std::sync::Mutex<Option<TouchHandler>>> =
        std::sync::OnceLock::new();
    HANDLER.get_or_init(|| std::sync::Mutex::new(None))
}
pub fn set_touch_handler(handler: TouchHandler) {
    *touch_handler().lock().unwrap() = Some(handler);
}

/// InputHandler::touch_points_ (content/browser/devtools/protocol/
/// input_handler.h): the points pressed by earlier dispatchTouchEvent calls.
fn active_touch_points() -> &'static std::sync::Mutex<Vec<TouchPointInjection>> {
    static POINTS: std::sync::OnceLock<std::sync::Mutex<Vec<TouchPointInjection>>> =
        std::sync::OnceLock::new();
    POINTS.get_or_init(|| std::sync::Mutex::new(Vec::new()))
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
    if !matches!(kind, "touchStart" | "touchMove" | "touchEnd" | "touchCancel") {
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
        active
            .iter()
            .map(|p| (state_of(p.id), p.clone()))
            .collect()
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
    while let Some(index) = active.iter().position(|p| !points.iter().any(|n| n.id == p.id)) {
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

/// Start a detached server on IPv4 localhost. Port zero chooses a free port.
pub fn serve(port: u16) -> io::Result<String> {
    serve_with_thread_start(port, || {})
}

/// Like [`serve`], running `thread_start` first on every server thread.
/// Chromium dispatches DevTools input (InputHandler) on the browser UI thread,
/// a kPresentation thread; the embedding passes its platform thread-type hook
/// so injected input is not starved behind the page it drives.
pub fn serve_with_thread_start(port: u16, thread_start: impl Fn() + Send + Clone + 'static) -> io::Result<String> {
    let listener = TcpListener::bind(("127.0.0.1", port))?;
    let port = listener.local_addr()?.port();
    let clients = Arc::new(AtomicUsize::new(0));
    std::thread::Builder::new()
        .name("devtools-http".into())
        .spawn(move || {
            thread_start();
            for connection in listener.incoming() {
                let Ok(mut stream) = connection else {
                    continue;
                };
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
                if clients.fetch_add(1, Ordering::Relaxed) >= MAX_CLIENTS {
                    clients.fetch_sub(1, Ordering::Relaxed);
                    let _ = respond(
                        &mut stream,
                        "503 Service Unavailable",
                        "application/json",
                        br#"{"error":"Too many connections"}"#,
                    );
                    continue;
                }
                let guard = ClientGuard(clients.clone());
                let thread_start = thread_start.clone();
                let _ = std::thread::Builder::new()
                    .name("devtools-request".into())
                    .spawn(move || {
                        thread_start();
                        let _guard = guard;
                        handle_connection(&mut stream, port);
                    });
            }
        })?;
    Ok(format!("http://127.0.0.1:{port}/"))
}

struct ClientGuard(Arc<AtomicUsize>);
impl Drop for ClientGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

struct Request {
    method: String,
    path: String,
    headers: BTreeMap<String, String>,
    body: Vec<u8>,
}

fn read_request(reader: &mut impl Read) -> Result<Request, String> {
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 1024];
    let header_end = loop {
        let count = reader.read(&mut chunk).map_err(|e| e.to_string())?;
        if count == 0 {
            return Err("Incomplete request headers".into());
        }
        bytes.extend_from_slice(&chunk[..count]);
        if let Some(index) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
            if index + 4 > MAX_HEADER {
                return Err("Request headers too large".into());
            }
            break index + 4;
        }
        if bytes.len() >= MAX_HEADER {
            return Err("Request headers too large".into());
        }
    };
    let text = std::str::from_utf8(&bytes[..header_end]).map_err(|_| "Invalid request headers")?;
    let mut lines = text.split("\r\n");
    let mut first = lines.next().unwrap_or_default().split_ascii_whitespace();
    let method = first.next().ok_or("Missing HTTP method")?.to_owned();
    let path = first.next().ok_or("Missing request path")?.to_owned();
    let version = first.next().ok_or("Missing HTTP version")?;
    if first.next().is_some() || !matches!(version, "HTTP/1.0" | "HTTP/1.1") {
        return Err("Invalid request line".into());
    }
    let mut headers = BTreeMap::new();
    for line in lines.filter(|line| !line.is_empty()) {
        let (name, value) = line.split_once(':').ok_or("Invalid HTTP header")?;
        let name = name.to_ascii_lowercase();
        if name.is_empty()
            || name
                .bytes()
                .any(|b| !b.is_ascii_alphanumeric() && b != b'-')
        {
            return Err("Invalid HTTP header name".into());
        }
        if headers.insert(name, value.trim().to_owned()).is_some() {
            return Err("Duplicate HTTP header".into());
        }
    }
    if headers.contains_key("transfer-encoding") {
        return Err("Transfer-Encoding is unsupported; use Content-Length".into());
    }
    let length = match headers.get("content-length") {
        Some(length) => length
            .parse::<usize>()
            .map_err(|_| "Invalid Content-Length")?,
        None if method == "POST" => return Err("Content-Length required".into()),
        None => 0,
    };
    if length > MAX_BODY {
        return Err("Request body exceeds 64 KiB".into());
    }
    let available = bytes.len() - header_end;
    let mut body = bytes[header_end..header_end + available.min(length)].to_vec();
    if body.len() < length {
        let have = body.len();
        body.resize(length, 0);
        reader
            .read_exact(&mut body[have..])
            .map_err(|e| e.to_string())?;
    }
    Ok(Request {
        method,
        path,
        headers,
        body,
    })
}

fn local_host(host: &str, port: u16) -> bool {
    host == format!("127.0.0.1:{port}") || host == format!("localhost:{port}")
}

fn handle_connection(stream: &mut TcpStream, port: u16) {
    let request = match read_request(stream) {
        Ok(request) => request,
        Err(error) => {
            let _ = respond_json(stream, "400 Bad Request", json!({"error":error}));
            return;
        }
    };
    if !request
        .headers
        .get("host")
        .is_some_and(|host| local_host(host, port))
    {
        let _ = respond_json(
            stream,
            "403 Forbidden",
            json!({"error":"Local Host header required"}),
        );
        return;
    }
    if request.method == "GET" && request.path == "/" {
        let _ = respond(stream, "200 OK", "text/html; charset=utf-8", UI.as_bytes());
        return;
    }
    if request.path != "/api" {
        let _ = respond_json(stream, "404 Not Found", json!({"error":"Not found"}));
        return;
    }
    if request.method != "POST" {
        let _ = respond_json(
            stream,
            "405 Method Not Allowed",
            json!({"error":"POST required"}),
        );
        return;
    }
    // JSON content type and same-origin checks prevent unrelated websites from
    // controlling a local recording. CLI clients may omit Origin.
    if !request
        .headers
        .get("content-type")
        .is_some_and(|content_type| {
            content_type
                .split(';')
                .next()
                .unwrap_or_default()
                .trim()
                .eq_ignore_ascii_case("application/json")
        })
        || request.headers.get("origin").is_some_and(|origin| {
            origin
                .strip_prefix("http://")
                .is_none_or(|host| !local_host(host, port))
        })
    {
        let _ = respond_json(
            stream,
            "403 Forbidden",
            json!({"error":"Same-origin application/json required"}),
        );
        return;
    }
    let response = serde_json::from_slice::<Value>(&request.body)
        .map_err(|error| format!("Invalid JSON: {error}"))
        .and_then(dispatch);
    match response {
        Ok(result) => {
            let _ = respond_json(stream, "200 OK", SuccessResponse { result });
        }
        Err(error) => {
            let _ = respond_json(stream, "200 OK", json!({"error":error}));
        }
    }
}

#[derive(Serialize)]
struct SuccessResponse {
    result: ApiResult,
}

#[derive(Serialize)]
#[serde(untagged)]
enum ApiResult {
    Json(Value),
    Performance(PerformanceSnapshot),
}

// Serialize the recorded typed output directly. Materializing a second JSON
// object tree for every span multiplies memory while the inspected Page runs.
// Flattening preserves the existing Performance.snapshot wire format.
#[derive(Serialize)]
struct PerformanceSnapshot {
    #[serde(flatten)]
    snapshot: Snapshot,
    summary: Value,
}

fn respond_json(stream: &mut TcpStream, status: &str, value: impl Serialize) -> io::Result<()> {
    let bytes = serde_json::to_vec(&value).map_err(io::Error::other)?;
    respond(stream, status, "application/json; charset=utf-8", &bytes)
}

fn respond(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &[u8],
) -> io::Result<()> {
    write!(stream, "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nContent-Security-Policy: default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; connect-src 'self'; img-src 'self' blob:; frame-ancestors 'none'\r\n\r\n", body.len())?;
    stream.write_all(body)
}

fn recording_id(params: &Value) -> Result<Option<u64>, String> {
    match params.get("recording_id").or_else(|| params.get("id")) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_u64()
            .map(Some)
            .ok_or_else(|| "recording_id must be an unsigned integer".into()),
    }
}

fn dispatch(request: Value) -> Result<ApiResult, String> {
    let method = request
        .get("method")
        .and_then(Value::as_str)
        .ok_or("method is required")?;
    let params = request.get("params").cloned().unwrap_or_else(|| json!({}));
    if !params.is_object() {
        return Err("params must be an object".into());
    }
    if method == "Performance.snapshot" {
        let collect_started = std::time::Instant::now();
        let snapshot = browser_tracing::snapshot(recording_id(&params)?)?;
        let collection_ms = collect_started.elapsed().as_secs_f64() * 1000.;
        let analysis_started = std::time::Instant::now();
        let mut summary = analyze_snapshot(&snapshot);
        let analysis_ms = analysis_started.elapsed().as_secs_f64() * 1000.;
        summary["measurement_overhead"] = json!({"collection_ms":collection_ms,"analysis_ms":analysis_ms,"producer_overhead":"not calibrated","serialization_ms":null});
        return Ok(ApiResult::Performance(PerformanceSnapshot {
            snapshot,
            summary,
        }));
    }
    let result = match method {
        "Input.dispatchWheel" => {
            let input = WheelInjection::from_params(&params)?;
            let wheel = wheel_handler()
                .lock()
                .unwrap()
                .clone()
                .ok_or("No browser target")?;
            wheel(input)?;
            // This acknowledges queueing, not completion or presentation.
            Ok(json!({}))
        }
        "Input.synthesizeScrollGesture" => {
            let gesture = ScrollGesture::from_params(&params)?;
            let wheel = wheel_handler()
                .lock()
                .unwrap()
                .clone()
                .ok_or("No browser target")?;
            // Like CDP, respond once every event of the gesture has been queued.
            gesture.run(&wheel)?;
            Ok(json!({}))
        }
        "Input.dispatchMouseEvent" => {
            let input = MouseInjection::from_params(&params)?;
            let mouse = mouse_handler()
                .lock()
                .unwrap()
                .clone()
                .ok_or("No browser target")?;
            mouse(input)?;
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
            let points = parse_touch_points(&params)?;
            let touch = touch_handler()
                .lock()
                .unwrap()
                .clone()
                .ok_or("No browser target")?;
            let packets = {
                let mut active = active_touch_points().lock().unwrap();
                touch_packets(target_id, kind, points, &mut active)?
            };
            for packet in packets {
                touch(packet)?;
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
            let insert = insert_text_handler()
                .lock()
                .unwrap()
                .clone()
                .ok_or("No browser target")?;
            insert(text.to_owned())?;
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
            let compose = ime_composition_handler()
                .lock()
                .unwrap()
                .clone()
                .ok_or("No browser target")?;
            compose(input)?;
            Ok(json!({}))
        }
        "Input.dispatchKeyEvent" => {
            let input = KeyInjection::from_params(&params)?;
            let key = key_handler()
                .lock()
                .unwrap()
                .clone()
                .ok_or("No browser target")?;
            key(input)?;
            // This acknowledges queueing, not dispatch or navigation completion.
            Ok(json!({}))
        }
        "Page.reload" => {
            let reload = reload_handler()
                .lock()
                .unwrap()
                .clone()
                .ok_or("No browser target")?;
            reload()?;
            Ok(json!({}))
        }
        "Page.navigate" => {
            let url = params
                .get("url")
                .and_then(Value::as_str)
                .filter(|url| !url.is_empty() && url.len() <= MAX_BODY)
                .ok_or("url must be a non-empty string no larger than 64 KiB")?;
            let navigate = navigate_handler()
                .lock()
                .unwrap()
                .clone()
                .ok_or("No browser target")?;
            navigate(url.to_owned())?;
            // Navigation is asynchronous. The target registry and tracing
            // events expose commit/progress; this acknowledges queueing only.
            Ok(json!({"frameId":"1"}))
        }
        "Runtime.evaluate" => {
            let source = params
                .get("expression")
                .and_then(Value::as_str)
                .ok_or("expression must be a string")?
                .to_owned();
            let evaluate = evaluate_handler()
                .lock()
                .unwrap()
                .clone()
                .ok_or("No browser target")?;
            evaluate(source)?;
            Ok(json!({}))
        }
        "Page.captureScreenshot" => {
            let target_id = params
                .get("target_id")
                .map(|value| {
                    value
                        .as_u64()
                        .ok_or("target_id must be an unsigned integer")
                })
                .transpose()?
                .unwrap_or(1);
            let capture = screenshot_handler()
                .lock()
                .unwrap()
                .clone()
                .ok_or("No browser target")?;
            let png = capture(target_id)?;
            Ok(json!({"data":base64::engine::general_purpose::STANDARD.encode(png)}))
        }
        "Page.startScreencast" | "Page.stopScreencast" => {
            let screencast = screencast_handler()
                .lock()
                .unwrap()
                .clone()
                .ok_or("Screencast requires the displayless host")?;
            if method == "Page.stopScreencast" {
                screencast(None)
            } else {
                let size = |name: &str| -> Result<Option<u32>, String> {
                    params
                        .get(name)
                        .map(|value| {
                            value
                                .as_u64()
                                .and_then(|value| u32::try_from(value).ok())
                                .filter(|value| *value > 0)
                                .ok_or_else(|| format!("{name} must be a positive integer"))
                        })
                        .transpose()
                };
                let path = params
                    .get("path")
                    .and_then(Value::as_str)
                    .filter(|path| !path.is_empty())
                    .ok_or("path must be a non-empty string")?
                    .to_owned();
                screencast(Some(ScreencastOptions {
                    path,
                    max_width: size("maxWidth")?,
                    max_height: size("maxHeight")?,
                    every_nth_frame: size("everyNthFrame")?,
                }))
            }
        }
        "Profiler.startSampling" | "Profiler.stopSampling" => {
            let profiler = sampling_profiler_handler()
                .lock()
                .unwrap()
                .clone()
                .ok_or("Sampling profiler is not available in this host")?;
            if method == "Profiler.stopSampling" {
                profiler(None)
            } else {
                let interval_us = match params.get("interval_us") {
                    None | Some(Value::Null) => 1000,
                    Some(value) => value
                        .as_u64()
                        .filter(|value| (100..=1_000_000).contains(value))
                        .ok_or("interval_us must be an integer in 100..=1000000")?,
                };
                let threads = match params.get("threads") {
                    None | Some(Value::Null) => vec!["page-document*".to_owned()],
                    Some(Value::Array(items)) => items
                        .iter()
                        .map(|item| {
                            item.as_str()
                                .filter(|name| !name.is_empty() && name.len() <= 256)
                                .map(str::to_owned)
                                .ok_or("threads must be non-empty strings")
                        })
                        .collect::<Result<Vec<_>, _>>()?,
                    Some(_) => return Err("threads must be an array of strings".into()),
                };
                if threads.is_empty() || threads.len() > 64 {
                    return Err("threads must name 1..=64 patterns".into());
                }
                let flag = |name: &str, default: bool| -> Result<bool, String> {
                    match params.get(name) {
                        None | Some(Value::Null) => Ok(default),
                        Some(value) => value
                            .as_bool()
                            .ok_or_else(|| format!("{name} must be a boolean")),
                    }
                };
                profiler(Some(SamplingOptions {
                    interval_us,
                    threads,
                    folded: flag("folded", true)?,
                    include_idle: flag("include_idle", false)?,
                }))
            }
        }
        // InspectorPageAgent::setInterceptFileChooserDialog
        // (inspector_page_agent.cc:1952-1959).
        "Page.setInterceptFileChooserDialog" => {
            let enabled = params
                .get("enabled")
                .and_then(Value::as_bool)
                .ok_or("enabled must be a boolean")?;
            let cancel = params
                .get("cancel")
                .map(|value| value.as_bool().ok_or("cancel must be a boolean"))
                .transpose()?
                .unwrap_or(false);
            let mut state = file_chooser_state().lock().unwrap();
            state.interception = FileChooserInterception {
                enabled,
                // Cancel file chooser only if interception is enabled.
                cancel: enabled && cancel,
            };
            if !enabled {
                state.opened.clear();
            }
            Ok(json!({}))
        }
        // Rechrom extension: the HTTP transport has no event stream, so the
        // Page.fileChooserOpened events an intercepted chooser produced are
        // taken here, oldest first.
        "Page.getPendingFileChooser" => {
            let events: Vec<Value> = file_chooser_state().lock().unwrap().opened.drain(..).collect();
            Ok(json!({"events": events}))
        }
        // Rechrom extension (no CDP equivalent: Chromium DevTools cannot
        // intercept the color chooser). While enabled, a color input's
        // chooser is held instead of shown; disabling ends every held
        // chooser without a color.
        // browser_handler.cc BrowserHandler::GrantPermissions: every listed
        // permission GRANTED and every other DENIED for the origin (or all
        // origins), replacing its previous overrides.
        "Browser.grantPermissions" => {
            let origin = permission_origin(&params)?;
            let permissions: Vec<String> = params
                .get("permissions")
                .and_then(Value::as_array)
                .ok_or("permissions must be an array")?
                .iter()
                .map(|value| value.as_str().map(str::to_owned).ok_or("permissions must be strings"))
                .collect::<Result<_, _>>()?;
            if let Some(unknown) = permissions
                .iter()
                .find(|name| !DEVTOOLS_PERMISSION_TYPES.contains(&name.as_str()))
            {
                return Err(format!("Unknown permission type: {unknown}"));
            }
            let map = DEVTOOLS_PERMISSION_TYPES
                .iter()
                .map(|name| ((*name).to_owned(), permissions.iter().any(|p| p == name)))
                .collect();
            permission_override_state().lock().unwrap().overrides.insert(origin, map);
            Ok(json!({}))
        }
        // BrowserHandler::SetPermission: one permission (descriptor name)
        // set to granted, denied or prompt for the origin (or all origins).
        "Browser.setPermission" => {
            let origin = permission_origin(&params)?;
            let name = params
                .get("permission")
                .and_then(|permission| permission.get("name"))
                .and_then(Value::as_str)
                .ok_or("permission.name must be a string")?;
            let granted = match params.get("setting").and_then(Value::as_str) {
                Some("granted") => true,
                Some("denied") | Some("prompt") => false,
                _ => return Err("Invalid permission setting".into()),
            };
            // PermissionDescriptor names map to their PermissionType.
            let name = match name {
                "clipboard-read" => "clipboardReadWrite",
                "clipboard-write" => "clipboardSanitizedWrite",
                other => other,
            };
            permission_override_state()
                .lock()
                .unwrap()
                .overrides
                .entry(origin)
                .or_default()
                .insert(name.to_owned(), granted);
            Ok(json!({}))
        }
        // BrowserHandler::ResetPermissions.
        "Browser.resetPermissions" => {
            permission_override_state().lock().unwrap().overrides.clear();
            Ok(json!({}))
        }
        "Page.setInterceptColorChooserDialog" => {
            let enabled = params
                .get("enabled")
                .and_then(Value::as_bool)
                .ok_or("enabled must be a boolean")?;
            let ended: Vec<ColorChooserReplySink> = {
                let mut state = color_chooser_state().lock().unwrap();
                state.intercept = enabled;
                if enabled {
                    Vec::new()
                } else {
                    state.pending.drain(..).map(|pending| pending.reply).collect()
                }
            };
            for reply in ended {
                reply(None, true);
            }
            Ok(json!({}))
        }
        // Rechrom extension: the held color choosers, oldest first, as
        // {chooserId, frameId, backendNodeId, color: "#rrggbb",
        // suggestions: [{color, label}]}. They stay held until handled.
        "Page.getPendingColorChooser" => {
            let choosers: Vec<Value> = color_chooser_state()
                .lock()
                .unwrap()
                .pending
                .iter()
                .map(|pending| pending.entry.clone())
                .collect();
            Ok(json!({"choosers": choosers}))
        }
        // Rechrom extension: answers the held chooser `chooserId` (the
        // oldest when omitted). `color` ("#rrggbb") is picked
        // (ColorChooserClient::DidChooseColor: the value and an `input`
        // event); the chooser then closes (DidEndChooser: `change` when the
        // value changed) unless `keepOpen` is true. `cancel: true`, or no
        // color, closes it without a pick.
        "Page.handleColorChooser" => {
            let chooser_id = params
                .get("chooserId")
                .map(|value| value.as_u64().ok_or("chooserId must be an unsigned integer"))
                .transpose()?;
            let cancel = params
                .get("cancel")
                .map(|value| value.as_bool().ok_or("cancel must be a boolean"))
                .transpose()?
                .unwrap_or(false);
            let keep_open = params
                .get("keepOpen")
                .map(|value| value.as_bool().ok_or("keepOpen must be a boolean"))
                .transpose()?
                .unwrap_or(false);
            let color = if cancel {
                None
            } else {
                params
                    .get("color")
                    .map(|value| {
                        value
                            .as_str()
                            .and_then(hex_to_sk_color)
                            .ok_or("color must be a #rrggbb string")
                    })
                    .transpose()?
            };
            let end = color.is_none() || !keep_open;
            let reply = {
                let mut state = color_chooser_state().lock().unwrap();
                let position = match chooser_id {
                    Some(id) => state.pending.iter().position(|pending| pending.chooser_id == id),
                    None => (!state.pending.is_empty()).then_some(0),
                }
                .ok_or("No pending color chooser")?;
                if end {
                    state.pending.remove(position).map(|pending| pending.reply)
                } else {
                    let pending = &mut state.pending[position];
                    if let Some(color) = color {
                        pending.entry["color"] = json!(sk_color_to_hex(color));
                    }
                    Some(pending.reply.clone())
                }
            };
            if let Some(reply) = reply {
                reply(color, end);
            }
            Ok(json!({}))
        }
        // InspectorPageAgent::addScriptToEvaluateOnNewDocument
        // (inspector_page_agent.cc): the identifier is one past the largest
        // stored identifier; with runImmediately the script also runs now in
        // every inspected frame (EvaluateScriptOnNewDocument).
        "Page.addScriptToEvaluateOnNewDocument" => {
            let source = params
                .get("source")
                .and_then(Value::as_str)
                .ok_or("source must be a string")?
                .to_owned();
            let world_name = params
                .get("worldName")
                .map(|value| value.as_str().map(str::to_owned).ok_or("worldName must be a string"))
                .transpose()?
                .unwrap_or_default();
            let flag = |name: &str| -> Result<bool, String> {
                params
                    .get(name)
                    .map(|value| value.as_bool().ok_or_else(|| format!("{name} must be a boolean")))
                    .transpose()
                    .map(|value| value.unwrap_or(false))
            };
            let include_command_line_api = flag("includeCommandLineAPI")?;
            let run_immediately = flag("runImmediately")?;
            let identifier = {
                let mut state = new_document_scripts().lock().unwrap();
                let id = state.scripts.keys().next_back().map_or(1, |last| last + 1);
                let identifier = id.to_string();
                state.scripts.insert(
                    id,
                    ScriptToEvaluateOnNewDocument {
                        identifier: identifier.clone(),
                        source: source.clone(),
                        world_name,
                        include_command_line_api,
                    },
                );
                identifier
            };
            if run_immediately {
                let evaluate = evaluate_in_all_frames_handler()
                    .lock()
                    .unwrap()
                    .clone()
                    .ok_or("No browser target")?;
                // An exception of the script is reported by the page, not
                // returned (EvaluateScriptOnNewDocument ignores the result).
                if let Err(error) = evaluate(source) {
                    eprintln!("devtools: addScriptToEvaluateOnNewDocument runImmediately: {error}");
                }
            }
            Ok(json!({"identifier": identifier}))
        }
        // InspectorPageAgent::removeScriptToEvaluateOnNewDocument.
        "Page.removeScriptToEvaluateOnNewDocument" => {
            let identifier = params
                .get("identifier")
                .and_then(Value::as_str)
                .ok_or("identifier must be a string")?;
            let removed = identifier
                .parse::<u64>()
                .ok()
                .and_then(|id| new_document_scripts().lock().unwrap().scripts.remove(&id));
            if removed.is_none() {
                return Err("Script not found".into());
            }
            Ok(json!({}))
        }
        "DOM.setFileInputFiles" => {
            let files = params
                .get("files")
                .and_then(Value::as_array)
                .ok_or("files must be an array of strings")?
                .iter()
                .map(|file| {
                    file.as_str()
                        .map(str::to_owned)
                        .ok_or("files must be an array of strings")
                })
                .collect::<Result<Vec<_>, _>>()?;
            if params.get("objectId").is_some() {
                return Err("objectId is not supported: use backendNodeId or elementId".into());
            }
            let node = |name: &str| -> Result<Option<u64>, String> {
                params
                    .get(name)
                    .map(|value| {
                        value
                            .as_u64()
                            .ok_or_else(|| format!("{name} must be an unsigned integer"))
                    })
                    .transpose()
            };
            let backend_node_id = node("backendNodeId")?.or(node("nodeId")?);
            let frame_id = params
                .get("frameId")
                .map(|value| {
                    value
                        .as_str()
                        .and_then(|value| value.parse::<u64>().ok())
                        .ok_or("frameId must be a frame id string")
                })
                .transpose()?
                .filter(|frame| *frame != 1);
            let element_id = params
                .get("elementId")
                .map(|value| value.as_str().map(str::to_owned).ok_or("elementId must be a string"))
                .transpose()?;
            if backend_node_id.is_none() && element_id.is_none() {
                return Err("Either backendNodeId, nodeId or elementId must be specified".into());
            }
            let set_files = file_input_files_handler()
                .lock()
                .unwrap()
                .clone()
                .ok_or("No browser target")?;
            set_files(FileInputFiles {
                files,
                backend_node_id,
                frame_id,
                element_id,
            })?;
            Ok(json!({}))
        }
        "Emulation.setDeviceMetricsOverride" => {
            let width = params
                .get("width")
                .and_then(Value::as_u64)
                .filter(|value| *value > 0 && *value <= u32::MAX as u64)
                .ok_or("width must be a positive integer")? as u32;
            let height = params
                .get("height")
                .and_then(Value::as_u64)
                .filter(|value| *value > 0 && *value <= u32::MAX as u64)
                .ok_or("height must be a positive integer")? as u32;
            let device_scale_factor = params
                .get("deviceScaleFactor")
                .and_then(Value::as_f64)
                .filter(|value| value.is_finite() && *value > 0.0 && *value <= 4.0)
                .ok_or("deviceScaleFactor must be finite and in (0, 4]")?;
            let resize = device_metrics_handler()
                .lock()
                .unwrap()
                .clone()
                .ok_or("No browser target")?;
            resize(DeviceMetrics {
                width,
                height,
                device_scale_factor,
            })?;
            Ok(json!({}))
        }
        "Tracing.start" => {
            let options: StartOptions =
                serde_json::from_value(params).map_err(|e| e.to_string())?;
            Ok(json!({"recording_id":browser_tracing::start(options)?}))
        }
        "Tracing.end" => Ok(json!({"recording_id":browser_tracing::stop()?})),
        "Performance.status" => Ok(performance_status()),
        "Performance.smoothness" => Ok(smoothness::analyze(&browser_tracing::snapshot(
            recording_id(&params)?,
        )?)),
        "Performance.summary" => Ok(analyze_snapshot(&browser_tracing::snapshot(recording_id(
            &params,
        )?)?)),
        "Performance.export" => Ok(browser_tracing::chrome_trace(&browser_tracing::snapshot(
            recording_id(&params)?,
        )?)),
        _ => Err(format!("Unknown method: {method}")),
    };
    result.map(ApiResult::Json)
}

/// Stage durations are inclusive; nested categories must not be added together.
/// Active/incomplete spans are reported separately and excluded from percentiles.
fn performance_owner<'a>(name: &'a str, category: &'a str) -> &'a str {
    let Some((prefix, _)) = name.split_once('.') else {
        return category;
    };
    if matches!(
        prefix,
        "layout_invalidation" | "layout_reuse" | "layout_fragment" | "layout_commit"
    ) || prefix.strip_prefix("layout_algo_").is_some_and(|suffix| {
        !suffix.is_empty()
            && suffix
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte == b'_')
    }) {
        prefix
    } else {
        category
    }
}

pub fn analyze_snapshot(snapshot: &Snapshot) -> Value {
    let mut groups: BTreeMap<(String, String), Vec<u64>> = BTreeMap::new();
    let mut category_self_times: BTreeMap<String, Vec<u64>> = BTreeMap::new();
    let mut owner_self_times: BTreeMap<String, Vec<u64>> = BTreeMap::new();
    let mut incomplete = 0usize;
    let mut frames: BTreeMap<(u64, u64, u64), (bool, bool, bool)> = BTreeMap::new();
    let mut resize_transactions = BTreeMap::<u64, (u64, usize)>::new();
    for span in &snapshot.spans {
        if span.context.frame_id != 0 {
            let frame = frames
                .entry((
                    span.context.target_id,
                    span.context.source_id,
                    span.context.frame_id,
                ))
                .or_default();
            frame.0 |= span.fields.get("raster_tasks") == Some(&0.0)
                && span
                    .fields
                    .get("reused_tiles")
                    .is_some_and(|&count| count > 0.0);
            frame.1 |= matches!(
                span.name.as_str(),
                "LayoutEngine.Layout"
                    | "LayoutEngine.RunLayout"
                    | "LayoutEngine.Layout"
                    | "LayoutEngine.RunLayoutWithoutPublication"
                    | "LayoutEngine.PublishPaintData"
                    | "Paint.RecordPaint"
                    | "PaintLayerPainter.Paint"
                    | "PaintEngine.Paint"
            );
            frame.2 |= (span.name == "Page.UpdateFrameIfNeeded"
                && span.fields.get("scroll_records_reused") == Some(&1.0))
                || (matches!(
                    span.name.as_str(),
                    "Page.ApplyPendingScrollUpdates"
                        | "PaintEngine.TryUpdateScrollProperties"
                        | "PaintEngine.DirectlyUpdateCompositorScrollOffsets"
                ) && span.fields.get("records_reused") == Some(&1.0));
        }
        if span.incomplete {
            incomplete += 1;
            continue;
        }
        if span.name == "ResizeToPresentationComplete" {
            let id = if span.context.task_id == 0 {
                span.id
            } else {
                span.context.task_id
            };
            let samples = span.fields.get("samples").copied().unwrap_or(1.0).max(0.0) as usize;
            resize_transactions
                .entry(id)
                .and_modify(|transaction| {
                    if span.duration_ns < transaction.0 {
                        *transaction = (span.duration_ns, samples);
                    }
                })
                .or_insert((span.duration_ns, samples));
        }
        groups
            .entry((span.category.to_string(), span.name.to_string()))
            .or_default()
            .push(span.duration_ns);
    }
    // Attribute synchronous wall time to the innermost recorded package span.
    // Subtract only direct children: their inclusive intervals already contain
    // every deeper descendant, and each child contributes its own self time to
    // the category that owns it. This makes category totals additive without
    // double-counting nested spans from the same package.
    let complete = snapshot
        .spans
        .iter()
        .filter(|span| !span.incomplete)
        .map(|span| (span.id, span))
        .collect::<HashMap<_, _>>();
    let mut child_intervals = HashMap::<u64, Vec<(u64, u64)>>::new();
    for child in complete.values() {
        let Some(parent) = complete.get(&child.parent_id) else {
            continue;
        };
        if child.thread_id != parent.thread_id {
            continue;
        }
        let parent_end = parent.start_ns.saturating_add(parent.duration_ns);
        let child_start = child.start_ns.max(parent.start_ns);
        let child_end = child
            .start_ns
            .saturating_add(child.duration_ns)
            .min(parent_end);
        if child_start < child_end {
            child_intervals
                .entry(parent.id)
                .or_default()
                .push((child_start, child_end));
        }
    }
    for span in complete.values() {
        let mut intervals = child_intervals.remove(&span.id).unwrap_or_default();
        intervals.sort_unstable();
        let mut covered_ns = 0u64;
        let mut covered_until = 0u64;
        for (start, end) in intervals {
            let uncovered_start = start.max(covered_until);
            if uncovered_start < end {
                covered_ns = covered_ns.saturating_add(end - uncovered_start);
                covered_until = end;
            }
        }
        category_self_times
            .entry(span.category.clone())
            .or_default()
            .push(span.duration_ns.saturating_sub(covered_ns));
        owner_self_times
            .entry(performance_owner(&span.name, &span.category).to_string())
            .or_default()
            .push(span.duration_ns.saturating_sub(covered_ns));
    }
    let mut stages: Vec<Value> = groups
        .into_iter()
        .map(|((category, name), durations)| {
            let mut stage = duration_statistics(durations);
            let owner = performance_owner(&name, &category).to_string();
            stage["category"] = json!(category);
            stage["name"] = json!(name);
            stage["owner"] = json!(owner);
            stage
        })
        .collect();
    stages.sort_by(|a, b| {
        b["total_ms"]
            .as_f64()
            .unwrap_or(0.0)
            .total_cmp(&a["total_ms"].as_f64().unwrap_or(0.0))
    });
    let mut categories = category_self_times
        .into_iter()
        .map(|(category, durations)| {
            let mut stats = duration_statistics(durations);
            stats["category"] = json!(category);
            stats
        })
        .collect::<Vec<_>>();
    categories.sort_by(|a, b| {
        b["total_ms"]
            .as_f64()
            .unwrap_or(0.0)
            .total_cmp(&a["total_ms"].as_f64().unwrap_or(0.0))
    });
    let mut owners = owner_self_times
        .into_iter()
        .map(|(owner, durations)| {
            let mut stats = duration_statistics(durations);
            stats["owner"] = json!(owner);
            stats
        })
        .collect::<Vec<_>>();
    owners.sort_by(|a, b| {
        b["total_ms"]
            .as_f64()
            .unwrap_or(0.0)
            .total_cmp(&a["total_ms"].as_f64().unwrap_or(0.0))
    });
    let resize_durations = resize_transactions
        .values()
        .map(|transaction| transaction.0)
        .collect::<Vec<_>>();
    let resize_samples = resize_transactions
        .values()
        .map(|transaction| transaction.1)
        .sum::<usize>();
    let resize_transaction_count = resize_transactions.len();
    let mut resize = duration_statistics(resize_durations);
    resize["measurement"] = json!("ingress_to_presentation_complete");
    resize["samples"] = json!(resize_samples);
    resize["coalesced_samples"] = json!(resize_samples.saturating_sub(resize_transaction_count));
    json!({"recording_id":snapshot.recording_id,"active":snapshot.active,
        "duration_ms":snapshot.duration_ns as f64 / 1_000_000.0,
        "dropped_events":snapshot.dropped_events,"incomplete_spans":incomplete,
        "cache_hit_frames":frames.values().filter(|frame| frame.0).count(),
        "pure_cached_scroll_frames":frames.values().filter(|frame| frame.0 && !frame.1 && frame.2).count(),
        "duration_kind":"inclusive","category_duration_kind":"exclusive",
        "owner_duration_kind":"exclusive","percentile_method":"nearest_rank",
        "resize":resize,
        "stages":stages,"categories":categories,"owners":owners,
        "smoothness":smoothness::analyze(snapshot)})
}

fn duration_statistics(mut durations: Vec<u64>) -> Value {
    durations.sort_unstable();
    let count = durations.len();
    let percentile = |numerator: usize| -> f64 {
        if count == 0 {
            return 0.0;
        }
        let rank = (count * numerator).div_ceil(100);
        durations[rank.saturating_sub(1)] as f64 / 1_000_000.0
    };
    let total_ms = durations
        .iter()
        .map(|&ns| ns as f64 / 1_000_000.0)
        .sum::<f64>();
    json!({"count":count,"p50_ms":percentile(50),"p95_ms":percentile(95),
        "p99_ms":percentile(99),"max_ms":durations.last().copied().unwrap_or(0) as f64 / 1_000_000.0,
        "over_16ms":durations.iter().filter(|&&ns| ns > 16_000_000).count(),"total_ms":total_ms})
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
        assert_eq!(wheel.phase, "changed");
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
    fn percentiles_use_nearest_rank_and_strict_frame_threshold() {
        let result = duration_statistics(vec![1_000_000, 16_000_000, 17_000_000, 100_000_000]);
        assert_eq!(result["count"], 4);
        assert_eq!(result["p50_ms"], 16.0);
        assert_eq!(result["p95_ms"], 100.0);
        assert_eq!(result["p99_ms"], 100.0);
        assert_eq!(result["over_16ms"], 2);
        assert_eq!(result["total_ms"], 134.0);
        assert_eq!(duration_statistics(vec![])["max_ms"], 0.0);
    }

    #[test]
    fn resize_summary_counts_the_first_presented_frame_per_transaction() {
        let resize_span = |id, task_id, duration_ns, samples| {
            let mut fields = BTreeMap::new();
            fields.insert("samples".into(), samples);
            browser_tracing::RecordedSpan {
                id,
                parent_id: 0,
                thread_id: 1,
                category: "resize".into(),
                name: "ResizeToPresentationComplete".into(),
                start_ns: 0,
                duration_ns,
                incomplete: false,
                context: browser_tracing::Context {
                    task_id,
                    ..Default::default()
                },
                fields,
                text: None,
            }
        };
        let summary = analyze_snapshot(&Snapshot {
            version: 1,
            recording_id: 1,
            active: false,
            duration_ns: 100_000_000,
            dropped_events: 0,
            spans: vec![
                resize_span(1, 10, 12_000_000, 3.0),
                resize_span(2, 10, 25_000_000, 3.0),
                resize_span(3, 20, 20_000_000, 1.0),
            ],
            instants: vec![],
        });
        assert_eq!(summary["resize"]["count"], 2);
        assert_eq!(summary["resize"]["samples"], 4);
        assert_eq!(summary["resize"]["coalesced_samples"], 2);
        assert_eq!(summary["resize"]["p50_ms"], 12.0);
        assert_eq!(summary["resize"]["p95_ms"], 20.0);
    }

    #[test]
    fn category_totals_use_exclusive_nested_time() {
        let span =
            |id, parent_id, category: &str, start_ns, duration_ns| browser_tracing::RecordedSpan {
                id,
                parent_id,
                thread_id: 1,
                category: category.into(),
                name: format!("{category}.{id}"),
                start_ns,
                duration_ns,
                incomplete: false,
                context: Default::default(),
                fields: Default::default(),
                text: None,
            };
        let summary = analyze_snapshot(&Snapshot {
            version: 1,
            recording_id: 1,
            active: false,
            duration_ns: 100_000_000,
            dropped_events: 0,
            spans: vec![
                span(1, 0, "style", 0, 100_000_000),
                span(2, 1, "style_resolve", 20_000_000, 60_000_000),
                span(3, 2, "style_match", 30_000_000, 20_000_000),
            ],
            instants: vec![],
        });
        let categories = summary["categories"].as_array().unwrap();
        let total = |category: &str| {
            categories
                .iter()
                .find(|value| value["category"] == category)
                .unwrap()["total_ms"]
                .as_f64()
                .unwrap()
        };
        assert_eq!(total("style"), 40.0);
        assert_eq!(total("style_resolve"), 40.0);
        assert_eq!(total("style_match"), 20.0);
        assert_eq!(summary["category_duration_kind"], "exclusive");
    }

    #[test]
    fn layout_package_prefix_owns_stage_and_self_time_statistics() {
        assert_eq!(
            performance_owner("layout_algo_grid.Layout", "layout"),
            "layout_algo_grid"
        );
        assert_eq!(performance_owner("LayoutEngine.Layout", "layout"), "layout");
        let summary = analyze_snapshot(&Snapshot {
            version: 1,
            recording_id: 1,
            active: false,
            duration_ns: 5_000_000,
            dropped_events: 0,
            spans: vec![browser_tracing::RecordedSpan {
                id: 1,
                parent_id: 0,
                thread_id: 1,
                category: "layout".into(),
                name: "layout_reuse.PassSummary".into(),
                start_ns: 0,
                duration_ns: 5_000_000,
                incomplete: false,
                context: Default::default(),
                fields: Default::default(),
                text: None,
            }],
            instants: vec![],
        });
        assert_eq!(summary["stages"][0]["owner"], "layout_reuse");
        assert_eq!(summary["owners"][0]["owner"], "layout_reuse");
        assert_eq!(summary["owners"][0]["total_ms"], 5.0);
        assert_eq!(summary["owner_duration_kind"], "exclusive");
    }
    #[test]
    fn http_request_limits_and_partial_reads() {
        let mut request =
            &b"POST /api HTTP/1.1\r\nHost: localhost:9000\r\nContent-Length: 2\r\n\r\n{}"[..];
        assert_eq!(read_request(&mut request).unwrap().body, b"{}");
        let mut oversized = &b"POST /api HTTP/1.1\r\nContent-Length: 65537\r\n\r\n"[..];
        assert!(read_request(&mut oversized).is_err());
        let mut ambiguous =
            &b"POST /api HTTP/1.1\r\nContent-Length: 2\r\ncontent-length: 3\r\n\r\n{}"[..];
        assert!(read_request(&mut ambiguous).is_err());
        let mut chunked = &b"POST /api HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n"[..];
        assert!(read_request(&mut chunked).is_err());
        let mut missing_length = &b"POST /api HTTP/1.1\r\nHost: localhost:9000\r\n\r\n"[..];
        assert!(read_request(&mut missing_length).is_err());
    }
    #[test]
    fn local_control_and_recording_ids_are_exact() {
        assert!(local_host("127.0.0.1:9000", 9000));
        assert!(!local_host("localhost.evil:9000", 9000));
        assert!(!local_host("localhost:9001", 9000));
        assert_eq!(recording_id(&json!({"recording_id":7})).unwrap(), Some(7));
        assert!(recording_id(&json!({"recording_id":-1})).is_err());
        assert!(dispatch(json!({"method":"Missing"})).is_err());
        let snapshot = Snapshot {
            version: 1,
            recording_id: 7,
            active: false,
            duration_ns: 100,
            dropped_events: 0,
            spans: vec![],
            instants: vec![],
        };
        let summary = json!({"duration_ms": 0.0001, "nested": {"count": 0}});
        let mut expected = serde_json::to_value(&snapshot).unwrap();
        expected["summary"] = summary.clone();
        let response = SuccessResponse {
            result: ApiResult::Performance(PerformanceSnapshot { snapshot, summary }),
        };
        let wire: Value = serde_json::from_slice(&serde_json::to_vec(&response).unwrap()).unwrap();
        assert_eq!(wire, json!({"result": expected}));
        let key = KeyInjection::from_params(&json!({"type":"rawKeyDown", "key":"Enter"})).unwrap();
        assert_eq!(key.key, "Enter");
        assert_eq!(key.modifiers, 0);
        let character = KeyInjection::from_params(&json!({"type":"char", "text":"a", "unmodifiedText":"a", "nativeVirtualKeyCode":0, "isSystemKey":false})).unwrap();
        assert_eq!(character.event_type, "char");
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
    #[test]
    fn cached_frames_require_proven_scroll_and_exclude_actual_layout_paint() {
        fn event(
            category: &str,
            name: &str,
            frame: u64,
            source: u64,
            fields: BTreeMap<String, f64>,
        ) -> browser_tracing::RecordedSpan {
            browser_tracing::RecordedSpan {
                text: None,
                id: frame,
                parent_id: 0,
                thread_id: 1,
                category: category.into(),
                name: name.into(),
                start_ns: 0,
                duration_ns: 1_000_000,
                incomplete: false,
                context: browser_tracing::Context {
                    target_id: 1,
                    frame_id: frame,
                    source_id: source,
                    input_id: 5,
                    ..Default::default()
                },
                fields,
            }
        }
        let cache =
            || BTreeMap::from([("raster_tasks".into(), 0.0), ("reused_tiles".into(), 12.0)]);
        let scroll = || BTreeMap::from([("scroll_records_reused".into(), 1.0)]);
        let snapshot = Snapshot {
            version: 1,
            recording_id: 1,
            active: false,
            duration_ns: 5_000_000,
            dropped_events: 0,
            instants: vec![],
            spans: vec![
                event("render", "LayerTilePaint", 1, 10, cache()),
                event("lifecycle", "Page.UpdateFrameIfNeeded", 1, 10, scroll()),
                event(
                    "layout",
                    "LayoutEngine.UpdateScrollLayout",
                    1,
                    10,
                    BTreeMap::new(),
                ),
                event(
                    "paint",
                    "PaintEngine.TryUpdateScrollProperties",
                    1,
                    10,
                    BTreeMap::from([("records_reused".into(), 1.0)]),
                ),
                event("layout", "LayoutEngine.Layout", 1, 11, BTreeMap::new()),
                event("render", "LayerTilePaint", 2, 10, cache()),
                event("lifecycle", "Page.UpdateFrameIfNeeded", 2, 10, scroll()),
                event("paint", "Paint.RecordPaint", 2, 10, BTreeMap::new()),
                event(
                    "render",
                    "LayerTilePaint",
                    3,
                    10,
                    BTreeMap::from([("raster_tasks".into(), 0.0), ("reused_tiles".into(), 0.0)]),
                ),
                event("render", "LayerTilePaint", 4, 10, cache()), // Mouse input alone proves no scroll.
                event("render", "LayerTilePaint", 5, 10, cache()),
                event("lifecycle", "Page.UpdateFrameIfNeeded", 5, 10, scroll()),
                event("layout", "LayoutEngine.Layout", 5, 10, BTreeMap::new()),
            ],
        };
        let summary = analyze_snapshot(&snapshot);
        assert_eq!(summary["cache_hit_frames"], 4);
        assert_eq!(summary["pure_cached_scroll_frames"], 1);
    }
}
