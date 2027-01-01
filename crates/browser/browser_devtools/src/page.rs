//! Commands and probes restricted to the inspected Page's owner sequence.
use crate::{
    document, drag::DragController, inspection, network, runtime, Command, FileInputFiles,
    Inspector, Reply, TabTarget,
};
use interaction::{embedder::drag::SystemDragRequest, input_events::InputEvent};
use std::{
    sync::{mpsc, Arc},
    time::{Duration, Instant},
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

/// Kept by the Page client and its turn loop. Only a host without native
/// drag support needs to emulate protocol-driven drags on this document.
pub struct DocumentTools {
    pub(crate) agents: document::Agents,
    drag: Option<DragController>,
}

impl DocumentTools {
    pub fn new(emulate_drag: bool) -> Self {
        Self {
            agents: Default::default(),
            drag: emulate_drag.then(DragController::default),
        }
    }

    pub fn intercept_drag(&self, request: SystemDragRequest) -> bool {
        self.drag
            .as_ref()
            .is_some_and(|drag| drag.Intercept(request))
    }

    pub fn before_task(&self, page: &mut browser::Page) -> std::io::Result<()> {
        if let Some(drag) = &self.drag {
            drag.StartInterceptedDrag(page)?;
        }
        Ok(())
    }

    pub fn handle_input(
        &self,
        page: &mut browser::Page,
        input: &InputEvent,
        at: Instant,
    ) -> std::io::Result<bool> {
        match (&self.drag, input) {
            (Some(drag), InputEvent::Mouse(event)) => drag.HandleMouseEvent(page, event, at),
            _ => Ok(false),
        }
    }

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
