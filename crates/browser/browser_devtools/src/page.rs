//! Commands and probes restricted to the inspected Page's owner sequence.
use crate::{
    document, inspection, network, runtime, Command, FileInputFiles, Inspector, Reply, TabTarget,
};
use std::{
    sync::{mpsc, Arc},
    time::Duration,
};

impl TabTarget {
    fn request<R>(&self, make: impl FnOnce(Reply<R>) -> Inspection) -> Result<R, String> {
        let (reply, result) = mpsc::channel();
        self.send(Command::Inspect(make(reply)))?;
        result
            .recv_timeout(Duration::from_secs(10))
            .map_err(|e| e.to_string())?
    }

    pub(super) fn document(
        &self,
        command: inspection::DocumentCommand,
    ) -> Result<DocumentReply, String> {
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
                let _ = reply.send(
                    page.EvaluateInAllFramesForInspector(&source)
                        .map_err(|e| e.to_string()),
                );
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
            document::mutation(self, inspector, tree, change);
        }
    }
}

pub fn resource_observer(
    inspector: &Arc<Inspector>,
) -> std::rc::Rc<dyn browser::browser_context::ResourceObserver> {
    std::rc::Rc::new(network::Observer(inspector.clone()))
}

pub fn console(inspector: &Arc<Inspector>) -> javascript::javascript_runtime::ConsoleSink {
    runtime::console(inspector)
}

pub(crate) fn edit(
    page: &mut browser::Page,
    node: dom::Node,
    edit: crate::inspection::dom::Edit,
) -> Result<(), String> {
    page.Apply(browser::page::PageHostInput::InspectorEdit(node, edit))
        .map_err(|error| error.to_string())
}
