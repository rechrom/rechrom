pub mod css;
mod document;
pub use document::DocumentAgent;
pub mod dom;
mod frames;
pub use frames::FrameInfo;
mod input;
mod network;
mod page;
pub mod performance;
pub mod runtime;
pub(crate) mod tracing;

use crate::{CDPBackend, Inspector};
pub use input::*;
pub use network::*;
pub use page::*;
use serde_json::{json, Value};
use std::sync::Arc;
pub use tracing::{Report, ReportHandler, TraceBackend, TraceOptions, TraceOutput};

/// One door to the document owner. The agent receives a validated command,
/// and engine objects never cross threads.
#[derive(Clone)]
pub enum DocumentCommand {
    ObserveMetrics,
    Metrics {
        timestamp: f64,
    },
    TraceFrameTree {
        recording_id: u64,
    },
    GetDocument {
        depth: usize,
    },
    DescribeNode {
        node_id: u64,
        depth: usize,
    },
    HitTest {
        x: f64,
        y: f64,
        frame: String,
    },
    PushNodes(Vec<u64>),
    Geometry {
        node_id: u64,
        content_only: bool,
    },
    Edit {
        node_id: u64,
        edit: dom::Edit,
    },
    OuterHtml(u64),
    Query {
        node_id: u64,
        selector: String,
        all: bool,
    },
    SheetText(u64),
    SetStyle {
        sheet: u64,
        range: [u32; 4],
        text: String,
    },
    ComputedStyle {
        node_id: u64,
    },
    MatchedStyles {
        node_id: u64,
    },
    Runtime {
        session: u64,
        command: runtime::Command,
    },
}
pub type InspectHandler = Arc<dyn Fn(DocumentCommand) -> Result<Value, String> + Send + Sync>;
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
pub type FileInputFilesHandler = Arc<dyn Fn(FileInputFiles) -> Result<(), String> + Send + Sync>;
pub(crate) fn dispatch(
    backend: &CDPBackend,
    inspector: &Inspector,
    method: &str,
    params: &Value,
) -> Result<Value, String> {
    let inspect = |cmd| backend.inspect.as_ref().ok_or("No browser target")?(cmd);
    let node_id = || {
        params["nodeId"]
            .as_u64()
            .filter(|id| *id > 0)
            .ok_or("Expected a positive nodeId")
    };
    let depth = || match params.get("depth") {
        None => Ok(1),
        Some(value) => match value.as_i64() {
            Some(-1) => Ok(usize::MAX),
            Some(n @ 0..=48) => Ok(n as usize),
            _ => Err("Expected depth from 0 to 48 or -1"),
        },
    };
    match method {
        "Network.getResponseBody" | "Network.getRequestPostData" => inspector.network_body(
            params["requestId"].as_str().ok_or("Expected requestId")?,
            method == "Network.getRequestPostData",
        ),
        "Page.getFrameTree" | "Page.getResourceTree" => {
            inspector.frame_tree(method == "Page.getResourceTree")
        }
        "Log.clear" | "Runtime.discardConsoleEntries" => {
            inspector.clear(if method == "Log.clear" {
                crate::Domain::Log
            } else {
                crate::Domain::Runtime
            });
            Ok(json!({}))
        }
        "DOM.getDocument" => inspect(DocumentCommand::GetDocument { depth: depth()? }),
        "Performance.getMetrics" => inspect(DocumentCommand::Metrics {
            timestamp: network::timestamp(),
        }),
        "DOM.getNodeForLocation" => inspect(DocumentCommand::HitTest {
            x: params["x"].as_i64().ok_or("Expected x")? as f64,
            y: params["y"].as_i64().ok_or("Expected y")? as f64,
            frame: inspector.main_frame().ok_or("No main frame")?,
        }),
        "DOM.pushNodesByBackendIdsToFrontend" => inspect(DocumentCommand::PushNodes(
            params["backendNodeIds"]
                .as_array()
                .ok_or("Expected backendNodeIds")?
                .iter()
                .map(|n| n.as_u64().ok_or("Expected backendNodeId"))
                .collect::<Result<_, _>>()?,
        )),
        "DOM.getContentQuads" | "DOM.getBoxModel" => inspect(DocumentCommand::Geometry {
            node_id: node_id()?,
            content_only: method == "DOM.getContentQuads",
        }),
        "DOM.querySelector" | "DOM.querySelectorAll" => inspect(DocumentCommand::Query {
            node_id: node_id()?,
            selector: params["selector"]
                .as_str()
                .ok_or("Expected selector")?
                .into(),
            all: method == "DOM.querySelectorAll",
        }),
        "DOM.getAttributes" => {
            let mut node = inspect(DocumentCommand::DescribeNode {
                node_id: node_id()?,
                depth: 0,
            })?;
            let attrs = node["node"]["attributes"].take();
            if attrs.is_null() {
                return Err("Expected an element".into());
            }
            Ok(json!({"attributes":attrs}))
        }
        "DOM.getOuterHTML" => inspect(DocumentCommand::OuterHtml(node_id()?)),
        "DOM.setAttributeValue"
        | "DOM.removeAttribute"
        | "DOM.setNodeValue"
        | "DOM.setOuterHTML"
        | "DOM.removeNode" => {
            let text = |key: &str| {
                params[key]
                    .as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| format!("Expected {key}"))
            };
            let edit = match method {
                "DOM.removeNode" => dom::Edit::Remove,
                "DOM.setOuterHTML" => dom::Edit::OuterHtml(text("outerHTML")?),
                "DOM.setNodeValue" => dom::Edit::Text(text("value")?),
                _ => dom::Edit::Attribute(
                    text("name")?,
                    (method == "DOM.setAttributeValue")
                        .then(|| text("value"))
                        .transpose()?,
                ),
            };
            inspect(DocumentCommand::Edit {
                node_id: node_id()?,
                edit,
            })
        }
        "DOM.requestChildNodes" if depth()? == 0 => Err("Expected a positive depth or -1".into()),
        "DOM.requestChildNodes" | "DOM.describeNode" => inspect(DocumentCommand::DescribeNode {
            node_id: node_id()?,
            depth: depth()?,
        }),
        "CSS.getStyleSheetText" => inspect(DocumentCommand::SheetText(css::sheet(params)?)),
        "CSS.setStyleTexts" => {
            let result = inspect(css::edit(params)?)?;
            inspector.notify(
                crate::Domain::Css,
                "CSS.styleSheetChanged",
                json!({"styleSheetId":params["edits"][0]["styleSheetId"]}),
            );
            Ok(result)
        }
        "CSS.getComputedStyleForNode" => inspect(DocumentCommand::ComputedStyle {
            node_id: node_id()?,
        }),
        "CSS.getMatchedStylesForNode" => inspect(DocumentCommand::MatchedStyles {
            node_id: node_id()?,
        }),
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
                .map(|value| {
                    value
                        .as_str()
                        .map(str::to_owned)
                        .ok_or("elementId must be a string")
                })
                .transpose()?;
            if backend_node_id.is_none() && element_id.is_none() {
                return Err("Either backendNodeId, nodeId or elementId must be specified".into());
            }
            let set_files = backend
                .file_input_files_handler
                .as_ref()
                .ok_or("No browser target")?;
            set_files(FileInputFiles {
                files,
                backend_node_id,
                frame_id,
                element_id,
            })?;
            Ok(json!({}))
        }
        m if m.starts_with("Input.") => input::dispatch(backend, inspector, m, params),
        m if m.starts_with("Page.")
            || m.starts_with("Browser.")
            || m.starts_with("Emulation.")
            || m.starts_with("Profiler.") =>
        {
            page::dispatch(backend, inspector, m, params)
        }
        _ => Err(format!("Unknown method: {method}")),
    }
}
