use crate::{CDPBackend, Inspector, MAX_BODY};
use base64::Engine;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Arc;
pub type ReloadHandler = Arc<dyn Fn() -> Result<(), String> + Send + Sync>;

/// `Page.startScreencast` parameters. With the Rechrom `path` extension
/// the host streams frames directly to a file.
pub struct ScreencastOptions {
    pub path: String,
    pub max_width: Option<u32>,
    pub max_height: Option<u32>,
    pub every_nth_frame: Option<u32>,
}
/// `Some` starts a screencast, `None` stops it and returns its summary.
pub type ScreencastHandler =
    Arc<dyn Fn(Option<ScreencastOptions>) -> Result<Value, String> + Send + Sync>;

/// Adapt native file capture to Page.startScreencast and Page.stopScreencast.
pub fn screencast_handler(
    start: fn(ScreencastOptions) -> Result<(), String>,
    stop: fn() -> Result<(String, u64, std::time::Duration), String>,
) -> ScreencastHandler {
    Arc::new(move |options| {
        if let Some(options) = options {
            start(options)?;
            return Ok(json!({}));
        }
        let (path, frames, duration) = stop()?;
        Ok(json!({"path":path, "frames":frames, "durationMs":duration.as_secs_f64() * 1000.0}))
    })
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

pub type NavigateHandler = Arc<dyn Fn(String) -> Result<(), String> + Send + Sync>;

/// Encoded PNG capture of an immutable target frame. Target 1 is the page and
/// target 2 is browser chrome, matching the tracing target registry.
pub type ScreenshotHandler = Arc<dyn Fn(u64) -> Result<Vec<u8>, String> + Send + Sync>;

/// CDP device metrics in CSS pixels. The browser embedding remains responsible
/// for converting them into its device-pixel viewport and chrome placement.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DeviceMetrics {
    pub width: u32,
    pub height: u32,
    pub device_scale_factor: f64,
}
pub type DeviceMetricsHandler = Arc<dyn Fn(DeviceMetrics) -> Result<(), String> + Send + Sync>;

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
pub(crate) struct FileChooserState {
    interception: FileChooserInterception,
    /// Page.fileChooserOpened events not yet taken by
    /// `Page.getPendingFileChooser`.
    opened: std::collections::VecDeque<Value>,
}
impl Inspector {
    /// Whether a FileInputType's chooser is intercepted now (read by the Page's
    /// probe::FileChooserOpened on its document sequence).
    pub fn file_chooser_interception(&self) -> FileChooserInterception {
        self.file_chooser_state.lock().unwrap().interception
    }
}
impl Inspector {
    /// InspectorPageAgent::FileChooserOpened (inspector_page_agent.cc:
    /// 1902-1916): while the dialog is intercepted, the Page.fileChooserOpened
    /// event {frameId, mode, backendNodeId}. The inspector queues it
    /// for `Page.getPendingFileChooser`. Returns the interception it applied.
    pub fn report_file_chooser_opened(
        &self,
        frame_id: &str,
        multiple: bool,
        backend_node_id: Option<u64>,
    ) -> FileChooserInterception {
        let mut state = self.file_chooser_state.lock().unwrap();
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
pub(crate) struct NewDocumentScripts {
    /// Identifier order: Chromium evaluates the stored scripts sorted by
    /// their numeric identifier (DidClearDocumentOfWindowObject).
    scripts: BTreeMap<u64, ScriptToEvaluateOnNewDocument>,
}
impl Inspector {
    /// The scripts every new Document's Window runs before any page script
    /// (InspectorPageAgent::DidClearDocumentOfWindowObject), in identifier
    /// order; read by the Page's probe on its document sequence.
    pub fn scripts_to_evaluate_on_new_document(&self) -> Vec<ScriptToEvaluateOnNewDocument> {
        self.new_document_scripts
            .lock()
            .unwrap()
            .scripts
            .values()
            .cloned()
            .collect()
    }
}
/// Page.addScriptToEvaluateOnNewDocument's runImmediately: evaluate `source`
/// now in every frame's existing main-world context
/// (InspectorPageAgent::EvaluateScriptOnNewDocument over inspected_frames_).
pub type EvaluateInAllFramesHandler = Arc<dyn Fn(String) -> Result<(), String> + Send + Sync>;

/// content/browser/permissions/permission_overrides.cc (PermissionOverrides,
/// the DevTools Browser.grantPermissions / setPermission / resetPermissions
/// state of PermissionControllerImpl): per origin, or for every origin
/// (`None`), the overridden status of each permission by its DevTools
/// PermissionType name. `true` is GRANTED; `false` is DENIED or ASK (a
/// headless browser shows no prompt).
#[derive(Default)]
pub(crate) struct PermissionOverrideState {
    overrides: std::collections::HashMap<Option<String>, std::collections::HashMap<String, bool>>,
}
/// The DevTools PermissionType names (protocol browser.pdl) the overrides
/// cover; GrantPermissions denies every one it does not list.
const DEVTOOLS_PERMISSION_TYPES: &[&str] = &[
    "ar",
    "audioCapture",
    "automaticFullscreen",
    "backgroundFetch",
    "backgroundSync",
    "cameraPanTiltZoom",
    "capturedSurfaceControl",
    "clipboardReadWrite",
    "clipboardSanitizedWrite",
    "displayCapture",
    "durableStorage",
    "geolocation",
    "handTracking",
    "idleDetection",
    "keyboardLock",
    "localFonts",
    "localNetworkAccess",
    "midi",
    "midiSysex",
    "nfc",
    "notifications",
    "paymentHandler",
    "periodicBackgroundSync",
    "pointerLock",
    "protectedMediaIdentifier",
    "sensors",
    "smartCard",
    "speakerSelection",
    "storageAccess",
    "topLevelStorageAccess",
    "videoCapture",
    "vr",
    "wakeLockScreen",
    "wakeLockSystem",
    "webAppInstallation",
    "webPrinting",
    "windowManagement",
];
fn permission_origin(backend: &CDPBackend, params: &Value) -> Result<Option<String>, String> {
    let Some(origin) = params.get("origin").and_then(Value::as_str) else {
        return Ok(None);
    };
    let parse = backend.parse_origin.ok_or("No origin parser")?;
    parse(origin)
        .map(Some)
        .ok_or_else(|| "Invalid permission origin".to_owned())
}
impl Inspector {
    /// PermissionOverrides::Get: the origin's override, else the one for every
    /// origin; None when the permission is not overridden.
    pub fn permission_override(&self, origin: &str, name: &str) -> Option<bool> {
        let state = self.permission_override_state.lock().unwrap();
        state
            .overrides
            .get(&Some(origin.to_owned()))
            .and_then(|map| map.get(name))
            .or_else(|| state.overrides.get(&None).and_then(|map| map.get(name)))
            .copied()
    }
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
pub(crate) struct ColorChooserState {
    intercept: bool,
    pending: std::collections::VecDeque<PendingColorChooser>,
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
    u32::from_str_radix(hex, 16)
        .ok()
        .map(|rgb| 0xFF00_0000 | rgb)
}
impl Inspector {
    /// Rechrom extension: a color input opened its color chooser (the browser's
    /// WebContentsDelegate::OpenColorChooser). While
    /// `Page.setInterceptColorChooserDialog` is enabled the chooser is held for
    /// `Page.getPendingColorChooser` / `Page.handleColorChooser` and true is
    /// returned; otherwise the host shows (or, headless, ends) the chooser
    /// itself.
    pub fn report_color_chooser_opened(
        &self,
        chooser_id: u64,
        frame_id: &str,
        backend_node_id: u64,
        color: u32,
        suggestions: &[(u32, String)],
        reply: ColorChooserReplySink,
    ) -> bool {
        let mut state = self.color_chooser_state.lock().unwrap();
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
}

pub(crate) fn dispatch(
    backend: &CDPBackend,
    inspector: &Inspector,
    method: &str,
    params: &Value,
) -> Result<Value, String> {
    match method {
        "Page.reload" => {
            let reload = backend.reload_handler.as_ref().ok_or("No browser target")?;
            reload()?;
            Ok(json!({}))
        }
        "Page.navigate" => {
            let url = params
                .get("url")
                .and_then(Value::as_str)
                .filter(|url| !url.is_empty() && url.len() <= MAX_BODY)
                .ok_or("url must be a non-empty string no larger than 64 KiB")?;
            let navigate = backend
                .navigate_handler
                .as_ref()
                .ok_or("No browser target")?;
            navigate(url.to_owned())?;
            // Navigation is asynchronous. The target registry and tracing
            // events expose commit/progress; this acknowledges queueing only.
            Ok(json!({"frameId":inspector.main_frame().unwrap_or_else(|| "1".into())}))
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
            let capture = backend
                .screenshot_handler
                .as_ref()
                .ok_or("No browser target")?;
            let png = capture(target_id)?;
            Ok(json!({"data":base64::engine::general_purpose::STANDARD.encode(png)}))
        }
        "Page.startScreencast" | "Page.stopScreencast" => {
            let screencast = backend
                .screencast_handler
                .as_ref()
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
            let profiler = backend
                .sampling_profiler_handler
                .as_ref()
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
            let mut state = inspector.file_chooser_state.lock().unwrap();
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
        // Rechrom extension for polling intercepted file choosers, oldest first.
        "Page.getPendingFileChooser" => {
            let events: Vec<Value> = inspector
                .file_chooser_state
                .lock()
                .unwrap()
                .opened
                .drain(..)
                .collect();
            Ok(json!({"events": events}))
        }
        // browser_handler.cc BrowserHandler::GrantPermissions: every listed
        // permission GRANTED and every other DENIED for the origin (or all
        // origins), replacing its previous overrides.
        "Browser.grantPermissions" => {
            let origin = permission_origin(backend, params)?;
            let permissions: Vec<String> = params
                .get("permissions")
                .and_then(Value::as_array)
                .ok_or("permissions must be an array")?
                .iter()
                .map(|value| {
                    value
                        .as_str()
                        .map(str::to_owned)
                        .ok_or("permissions must be strings")
                })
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
            inspector
                .permission_override_state
                .lock()
                .unwrap()
                .overrides
                .insert(origin, map);
            Ok(json!({}))
        }
        // BrowserHandler::SetPermission: one permission (descriptor name)
        // set to granted, denied or prompt for the origin (or all origins).
        "Browser.setPermission" => {
            let origin = permission_origin(backend, params)?;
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
            inspector
                .permission_override_state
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
            inspector
                .permission_override_state
                .lock()
                .unwrap()
                .overrides
                .clear();
            Ok(json!({}))
        }
        // Rechrom extension (no CDP equivalent: Chromium DevTools cannot
        // intercept the color chooser). While enabled, a color input's
        // chooser is held instead of shown; disabling ends every held
        // chooser without a color.
        "Page.setInterceptColorChooserDialog" => {
            let enabled = params
                .get("enabled")
                .and_then(Value::as_bool)
                .ok_or("enabled must be a boolean")?;
            let ended: Vec<ColorChooserReplySink> = {
                let mut state = inspector.color_chooser_state.lock().unwrap();
                state.intercept = enabled;
                if enabled {
                    Vec::new()
                } else {
                    state
                        .pending
                        .drain(..)
                        .map(|pending| pending.reply)
                        .collect()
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
            let choosers: Vec<Value> = inspector
                .color_chooser_state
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
                .map(|value| {
                    value
                        .as_u64()
                        .ok_or("chooserId must be an unsigned integer")
                })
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
                let mut state = inspector.color_chooser_state.lock().unwrap();
                let position = match chooser_id {
                    Some(id) => state
                        .pending
                        .iter()
                        .position(|pending| pending.chooser_id == id),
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
                .map(|value| {
                    value
                        .as_str()
                        .map(str::to_owned)
                        .ok_or("worldName must be a string")
                })
                .transpose()?
                .unwrap_or_default();
            let flag = |name: &str| -> Result<bool, String> {
                params
                    .get(name)
                    .map(|value| {
                        value
                            .as_bool()
                            .ok_or_else(|| format!("{name} must be a boolean"))
                    })
                    .transpose()
                    .map(|value| value.unwrap_or(false))
            };
            let include_command_line_api = flag("includeCommandLineAPI")?;
            let run_immediately = flag("runImmediately")?;
            let identifier = {
                let mut state = inspector.new_document_scripts.lock().unwrap();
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
                let evaluate = backend
                    .evaluate_in_all_frames_handler
                    .as_ref()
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
            let removed = identifier.parse::<u64>().ok().and_then(|id| {
                inspector
                    .new_document_scripts
                    .lock()
                    .unwrap()
                    .scripts
                    .remove(&id)
            });
            if removed.is_none() {
                return Err("Script not found".into());
            }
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
            let resize = backend
                .device_metrics_handler
                .as_ref()
                .ok_or("No browser target")?;
            resize(DeviceMetrics {
                width,
                height,
                device_scale_factor,
            })?;
            Ok(json!({}))
        }
        _ => Err(format!("Unknown method: {method}")),
    }
}
