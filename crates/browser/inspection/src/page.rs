use std::sync::Arc;

/// A completed display surface. The numeric IDs are also used by capture diagnostics.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(target_arch = "wasm32", derive(serde::Serialize, serde::Deserialize))]
pub enum ScreenshotTarget {
    Page = 1,
    Toolbar = 2,
    Root = 3,
}

/// CDP device metrics in CSS pixels. The browser embedding remains responsible
/// for converting them into its device-pixel viewport and chrome placement.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(target_arch = "wasm32", derive(serde::Serialize, serde::Deserialize))]
pub struct DeviceMetrics {
    pub width: u32,
    pub height: u32,
    pub device_scale_factor: f64,
}

/// Page.setInterceptFileChooserDialog's state (InspectorPageAgent::
/// setInterceptFileChooserDialog, inspector_page_agent.cc:1952-1959):
/// `enabled` is suppress_file_chooser_, `cancel` is cancel_file_chooser_
/// (only while enabled).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(target_arch = "wasm32", derive(serde::Serialize, serde::Deserialize))]
pub struct FileChooserInterception {
    pub enabled: bool,
    pub cancel: bool,
}
/// One Page.addScriptToEvaluateOnNewDocument entry
/// (InspectorPageAgent::addScriptToEvaluateOnNewDocument,
/// inspector_page_agent.cc: scripts_to_evaluate_on_load_,
/// worlds_to_evaluate_on_load_, include_command_line_api_for_scripts_to_
/// evaluate_on_load_, keyed by the identifier string).
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(target_arch = "wasm32", derive(serde::Serialize, serde::Deserialize))]
pub struct ScriptToEvaluateOnNewDocument {
    pub identifier: String,
    pub source: String,
    /// Empty for the main world. Rechrom has no isolated worlds: a named
    /// world's script runs in the main world (documented deviation).
    pub world_name: String,
    /// Accepted and stored; Rechrom has no Command Line API to expose.
    pub include_command_line_api: bool,
}
/// Rechrom extension (Chromium DevTools has no color chooser domain): how a
/// held color chooser answers its Page. `Some(color)` is ColorChooserClient::
/// DidChooseColor with an opaque SkColor (0xAARRGGBB); `end` closes the
/// chooser (WebContentsImpl::DidEndColorChooser). The sink posts to the
/// Page's document sequence.
pub type ColorChooserReplySink = Arc<dyn Fn(Option<u32>, bool) + Send + Sync>;
/// DOM.setFileInputFiles (InspectorDOMAgent::setFileInputFiles,
/// inspector_dom_agent.cc:1789-1811). The node is Rechrom's DOM node id of
/// the frame's current Document (what Page.fileChooserOpened reports as
/// backendNodeId), or, as a Rechrom extension, the `id` attribute of an
/// element of the main frame's Document.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(target_arch = "wasm32", derive(serde::Serialize, serde::Deserialize))]
pub struct FileInputFiles {
    pub files: Vec<String>,
    pub backend_node_id: Option<u64>,
    /// Rechrom extension: the frame token Page.fileChooserOpened reported
    /// ("1" is the main frame); None for the main frame.
    pub frame_id: Option<u64>,
    /// Rechrom extension: an element id attribute in the main frame.
    pub element_id: Option<String>,
}
#[derive(Clone)]
#[cfg_attr(target_arch = "wasm32", derive(serde::Serialize, serde::Deserialize))]
pub struct FrameInfo {
    pub id: u64,
    pub parent: Option<u64>,
    pub url: String,
    pub name: String,
    pub mime: String,
    pub origin: String,
    pub loader: String,
}

#[derive(Default)]
#[cfg_attr(target_arch = "wasm32", derive(serde::Serialize, serde::Deserialize))]
pub struct TraceOptions {
    pub included_categories: Vec<String>,
    pub excluded_categories: Vec<String>,
    pub buffer_kb: Option<u64>,
}

#[derive(Clone)]
#[cfg_attr(target_arch = "wasm32", derive(serde::Serialize, serde::Deserialize))]
pub struct ShiftSource {
    pub node: Option<u64>,
    pub previous: [f64; 4],
    pub current: [f64; 4],
}

/// PerformanceEntry observations keep the Page's millisecond time base.
#[derive(Clone)]
#[cfg_attr(target_arch = "wasm32", derive(serde::Serialize, serde::Deserialize))]
pub enum Metric<S = String, Sources = Vec<ShiftSource>> {
    Paint(f64, f64, u64, S, S, Option<u64>),
    Shift(f64, bool, f64, Sources),
    Event(u64, f64, f64, f64),
}

#[cfg(target_arch = "wasm32")]
impl<I: Iterator<Item = ShiftSource>> Metric<&str, I> {
    pub fn into_owned(self) -> Metric {
        match self {
            Self::Paint(r, l, z, url, id, n) => Metric::Paint(r, l, z, url.into(), id.into(), n),
            Self::Shift(v, r, t, sources) => Metric::Shift(v, r, t, sources.collect()),
            Self::Event(id, d, p, e) => Metric::Event(id, d, p, e),
        }
    }
}
