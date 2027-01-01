//! Commands and probes restricted to the inspected Page's owner sequence.
use crate::{document, inspection, Command, FileInputFiles, Inspector, Reply, TabTarget};
use browser::page::{
    inspector::{CSSDeclaration, DocumentObserver, InspectorTree, PerformanceEntry},
    FileChooserOpenedProbe, RunColorChooserRequest, ScriptToEvaluateOnNewDocument,
};
use interaction::embedder::file_chooser::FileChooserProbe;
use javascript::javascript_runtime::JavaScriptException;
use inspection::{Metric, ShiftSource};
use std::{
    sync::{mpsc, Arc},
    time::Duration,
};

impl TabTarget {
    fn request<R>(&self, make: impl FnOnce(Reply<R>) -> Inspection) -> Result<R, String> {
        let (reply, result) = mpsc::channel();
        self.send(Command::Inspect(make(reply)))?;
        result.recv_timeout(Duration::from_secs(10)).map_err(|e| e.to_string())?
    }

    pub(super) fn document(&self, command: inspection::DocumentCommand) -> Result<DocumentReply, String> {
        self.request(|reply| Inspection(Request::Document(command, reply)))
    }

    pub(super) fn evaluate(&self, source: String) -> Result<(), String> {
        self.request(|reply| Inspection(Request::EvaluateInAllFrames(source, reply)))
    }

    pub(super) fn files(&self, files: FileInputFiles) -> Result<(), String> {
        self.request(|reply| Inspection::files(files, reply))
    }
}

#[cfg(not(target_arch = "wasm32"))]
type DocumentReply = serde_json::Value;
#[cfg(target_arch = "wasm32")]
type DocumentReply = ();

enum Request {
    Document(inspection::DocumentCommand, Reply<DocumentReply>),
    EvaluateInAllFrames(String, Reply<()>),
    SetFileInputFiles(FileInputFiles, Reply<()>),
}

/// A Page request can be rejected by the queue without exposing either
/// the native agent's command or the Web provider's call channel.
pub struct Inspection(Request);

impl Inspection {
    pub fn files(request: FileInputFiles, reply: Reply<()>) -> Self {
        Self(Request::SetFileInputFiles(request, reply))
    }

    pub fn reject(self, error: String) {
        match self.0 {
            Request::Document(_, reply) => {
                let _ = reply.send(Err(error));
            }
            Request::EvaluateInAllFrames(_, reply) | Request::SetFileInputFiles(_, reply) => {
                let _ = reply.send(Err(error));
            }
        }
    }

    pub fn run(
        self,
        page: &mut browser::Page,
        tools: Option<&DocumentTools>,
        set_files: impl FnOnce(&mut browser::Page, FileInputFiles) -> Result<(), String>,
    ) {
        match self.0 {
            Request::Document(command, reply) => {
                let Some(tools) = tools else {
                    let _ = reply.send(Err("Page has no inspector".into()));
                    return;
                };
                #[cfg(not(target_arch = "wasm32"))]
                let _ = reply.send(tools.dispatch_cdp_document(page, command));
                #[cfg(target_arch = "wasm32")]
                if reply.send(Ok(())).is_ok() {
                    tools.serve(page, command);
                }
            }
            Request::EvaluateInAllFrames(source, reply) => {
                let _task = browser_tracing::span("owner_task", "Page.EvaluateInAllFrames");
                let _ = reply.send(page.EvaluateInAllFramesForInspector(&source).map_err(|e| e.to_string()));
            }
            Request::SetFileInputFiles(request, reply) => {
                let _task = browser_tracing::span("owner_task", "Page.SetFileInputFiles");
                let _ = reply.send(set_files(page, request));
            }
        }
    }
}

/// Per-document inspection agents, shared by the Page client and its task loop.
pub struct DocumentTools {
    pub(crate) inspector: Arc<Inspector>,
    pub(crate) agents: document::Agents,
}

impl DocumentTools {
    pub fn new(inspector: Arc<Inspector>) -> Self {
        Self { inspector, agents: Default::default() }
    }

    // IdentifiersFactory::FrameId uses "1" for the root and the frame token for a child.
    fn frame_id(main: bool, frame: u64) -> String {
        (if main { 1 } else { frame }).to_string()
    }

    pub fn color_chooser(
        &self, request: &RunColorChooserRequest, suggestions: &[(u32, String)],
        reply: inspection::ColorChooserReplySink,
    ) -> bool {
        self.inspector.report_color_chooser_opened(
            request.chooser_id, &Self::frame_id(request.is_main_frame, request.frame),
            request.input, request.color, suggestions, reply,
        )
    }

    /// InspectorPageAgent::FileChooserOpened (inspector_page_agent.cc:1902-1916).
    pub fn file_chooser(&self, probe: FileChooserOpenedProbe) -> FileChooserProbe {
        let frame = Self::frame_id(probe.is_main_frame, probe.frame);
        let interception = self.inspector.report_file_chooser_opened(&frame, probe.multiple, Some(probe.input));
        FileChooserProbe { suppressed: interception.enabled, canceled: interception.cancel }
    }

    pub fn scripts(&self) -> Vec<ScriptToEvaluateOnNewDocument> {
        self.inspector.scripts_to_evaluate_on_new_document().into_iter()
            .map(|script| ScriptToEvaluateOnNewDocument {
                identifier: script.identifier,
                source: script.source,
                world_name: script.world_name,
            })
            .collect()
    }

    /// PermissionControllerImpl overrides the gesture default for sanitized writes.
    pub fn clipboard_permission(&self, origin: &str, write: bool, gesture: bool) -> bool {
        self.inspector.permission_override(origin, "clipboardReadWrite") == Some(true)
            || (write && self.inspector.permission_override(origin, "clipboardSanitizedWrite").unwrap_or(gesture))
    }

    pub fn network_error(&self, url: &str, message: &str) {
        self.inspector.report_log("network", message, url);
    }

    pub fn exception(&self, error: &JavaScriptException) {
        self.inspector.report_exception(
            &error.message, &error.source_name, error.line.saturating_sub(1),
            error.column.saturating_sub(1), &error.stack,
        );
    }
}

impl DocumentObserver for DocumentTools {
    fn frame_installed(
        &self, id: u64, parent: Option<u64>, url: &str, name: &[u16], mime: String,
        navigation: Option<std::time::Instant>,
    ) {
        // DidCreateNewDocument also runs on JavaScript URL replacement
        // (render_frame_impl.cc:4201–4219). Retire old handles before publishing the frame.
        if parent.is_none() {
            self.document_updated();
        }
        self.inspector.frame_committed(inspection::FrameInfo {
            id, parent, url: url.into(), name: String::from_utf16_lossy(name), mime,
            loader: navigation.map(|at| browser_tracing::timeline::navigation_id(id, at)).unwrap_or_default(),
            origin: url::Url::parse(url).map(|u| u.origin().ascii_serialization()).unwrap_or_default(),
        });
    }

    fn frame_removed(&self, id: u64) {
        self.inspector.frame_removed(id);
    }

    fn within_document(&self, url: &str) {
        self.inspector.within_document(url);
    }

    fn dom_content_loaded(&self) {
        self.inspector.dom_content_loaded();
    }

    fn load_finished(&self) {
        self.inspector.load_event_fired();
    }

    fn mutation(&self, tree: InspectorTree<'_>, change: &dom::dom_mutation::DOMMutation) {
        if self.inspector.enabled(inspection::Domain::Dom) {
            if let Some((index, event)) = tree.change(change) {
                document::mutation(self, tree, index, event);
            }
        }
    }
}

pub(super) fn metric(e: &PerformanceEntry) -> Option<Metric<&str, impl Iterator<Item = ShiftSource> + '_>> {
    if let Some(p) = e.LargestContentfulPaint() {
        Some(Metric::Paint(
            p.render_time,
            p.load_time,
            p.size,
            &p.url,
            &p.id,
            p.element.as_ref().map(|n| n.id),
        ))
    } else if let Some(s) = e.LayoutShift() {
        let sources = s.sources.iter().map(|source| {
            let p = &source.previous_rect;
            let c = &source.current_rect;
            ShiftSource {
                node: source.node.as_ref().map(|n| n.id),
                previous: [p.x, p.y, p.width, p.height],
                current: [c.x, c.y, c.width, c.height],
            }
        });
        Some(Metric::Shift(s.value, s.had_recent_input, s.last_input_time, sources))
    } else {
        e.EventTiming()
            .map(|t| Metric::Event(t.interaction_id, e.duration(), t.processing_start, t.processing_end))
    }
}

pub(super) fn trace_frame_tree(page: &browser::Page, recording: u64) -> Result<(), String> {
    if browser_tracing::active_recording_id() != recording {
        return Err("Recording has stopped".into());
    }
    page.TraceFrameTree();
    Ok(())
}

pub(super) fn declaration(d: CSSDeclaration) -> (String, String, bool) {
    (d.property, d.value, d.important)
}

pub(crate) fn edit(
    page: &mut browser::Page,
    node: dom::Node,
    edit: crate::inspection::dom::Edit,
) -> Result<(), String> {
    page.Apply(browser::page::PageHostInput::InspectorEdit(node, edit)).map_err(|error| error.to_string())
}
