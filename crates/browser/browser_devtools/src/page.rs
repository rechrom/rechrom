//! Commands and probes restricted to the inspected Page's owner sequence.
use crate::{document, inspection, Command, FileInputFiles, Inspector, Reply, TabTarget};
use browser::page::inspector::{CSSDeclaration, PerformanceEntry};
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
        tools: &DocumentTools,
        inspector: Option<&Arc<Inspector>>,
        set_files: impl FnOnce(&mut browser::Page, FileInputFiles) -> Result<(), String>,
    ) {
        #[cfg(target_arch = "wasm32")]
        let _ = inspector;
        match self.0 {
            Request::Document(command, reply) => {
                #[cfg(not(target_arch = "wasm32"))]
                let Some(inspector) = inspector
                else {
                    let _ = reply.send(Err("Page has no inspector".into()));
                    return;
                };
                #[cfg(not(target_arch = "wasm32"))]
                let _ = reply.send(tools.dispatch_cdp_document(page, inspector, command));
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
#[derive(Default)]
pub struct DocumentTools {
    pub(crate) agents: document::Agents,
}

impl DocumentTools {
    pub fn mutation(
        &self,
        inspector: &Inspector,
        tree: browser::page::inspector::InspectorTree<'_>,
        change: &dom::dom_mutation::DOMMutation,
    ) {
        if inspector.enabled(inspection::Domain::Dom) {
            if let Some((index, event)) = tree.change(change) {
                document::mutation(self, inspector, tree, index, event);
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
