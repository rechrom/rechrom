//! InspectorDOMAgent on the document sequence. Only opaque handles survive a
//! query. Navigation invalidates all bindings, even if a node number is reused.
use crate::{Domain, Inspector};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    hash::Hash,
    sync::atomic::{AtomicU64, Ordering},
};

// Kept: embedder DOM access, impl in browser_app. Access is scoped to a
// document borrow. No Page, engine or live tree crosses the CDP queue.
pub trait DomTree {
    type Handle: Copy + Eq + Hash;
    fn root(&self) -> usize;
    fn handle(&self, index: usize) -> Self::Handle;
    fn index(&self, handle: Self::Handle) -> Option<usize>;
    fn node(&self, index: usize) -> Node<'_>;
}

// Kept: live document lookup for the DOM agent, impl in browser_app.
pub trait DocumentTree: DomTree {
    fn parent(&self, index: usize) -> Option<usize>;
    fn find(&self, backend_id: u64) -> Option<usize>;
    fn element_id(&self, index: usize) -> Option<u64>;
}

// Kept: page DOM and layout operations, impl in browser_app.
pub trait Access<N> {
    fn with_tree<R>(&self, read: impl FnOnce(&dyn DocumentTree<Handle = N>) -> R) -> R;
    fn hit_test(&self, x: f64, y: f64) -> Option<u64>;
    fn quads(&self, node: N) -> Result<[Vec<[f32; 8]>; 4], String>;
    fn query(&self, root: N, selector: &str) -> Result<Vec<N>, String>;
    fn outer_html(&self, node: N) -> Result<String, String>;
    fn edit(&mut self, node: N, edit: Edit) -> Result<(), String>;
}

#[derive(Clone)]
pub enum Edit {
    Attribute(String, Option<String>),
    Text(String),
    OuterHtml(String),
    Remove,
}

pub enum Kind {
    Element,
    Text,
    Comment,
    Document,
    DocumentType,
    Fragment,
    ProcessingInstruction,
}

pub struct Node<'a> {
    pub backend_id: u64,
    pub kind: Kind,
    pub name: &'a str,
    pub html: bool,
    pub value: &'a str,
    /// Alternating name and value, moved into the response.
    pub attributes: Vec<Value>,
    pub children: &'a [usize],
}

/// Encode the alternating qualified name and value list used by DOM.Node.
pub fn attributes<'a>(attributes: impl Iterator<Item = (&'a str, &'a str, &'a str)>) -> Vec<Value> {
    let mut values = Vec::with_capacity(attributes.size_hint().0 * 2);
    for (prefix, name, value) in attributes {
        let name = if prefix.is_empty() {
            name.to_owned()
        } else {
            format!("{prefix}:{name}")
        };
        values.push(Value::String(name));
        values.push(value.into());
    }
    values
}

pub enum Mutation<'a> {
    Attribute(&'a str, Option<&'a str>),
    Inserted {
        child: usize,
        previous: Option<usize>,
    },
    Removed(usize),
    CharacterData(&'a str),
    ChildCount(usize),
}

pub struct DomAgent<H> {
    ids: HashMap<H, u64>,
    handles: HashMap<u64, H>,
}
impl<H> Default for DomAgent<H> {
    fn default() -> Self {
        Self {
            ids: HashMap::new(),
            handles: HashMap::new(),
        }
    }
}

impl<H: Copy + Eq + Hash> DomAgent<H> {
    pub fn bind(&mut self, handle: H) -> u64 {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        *self.ids.entry(handle).or_insert_with(|| {
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            self.handles.insert(id, handle);
            id
        })
    }

    pub fn resolve(&self, id: u64) -> Result<H, String> {
        self.handles
            .get(&id)
            .copied()
            .ok_or_else(|| "Unknown nodeId".into())
    }

    pub fn get_document(
        &mut self,
        doc: &dyn DomTree<Handle = H>,
        depth: usize,
    ) -> Result<Value, String> {
        self.query(doc, doc.root(), depth, "root")
    }
    pub fn describe_node(
        &mut self,
        doc: &dyn DomTree<Handle = H>,
        id: u64,
        depth: usize,
    ) -> Result<Value, String> {
        let index = doc.index(self.resolve(id)?).ok_or("Stale nodeId")?;
        self.query(doc, index, depth, "node")
    }
    fn query(
        &mut self,
        doc: &dyn DomTree<Handle = H>,
        index: usize,
        depth: usize,
        field: &str,
    ) -> Result<Value, String> {
        let mut result = json!({});
        result[field] = self.describe(doc, index, depth, &mut 4096, 0)?;
        Ok(result)
    }
    fn describe(
        &mut self,
        doc: &dyn DomTree<Handle = H>,
        index: usize,
        depth: usize,
        remaining: &mut usize,
        level: usize,
    ) -> Result<Value, String> {
        if *remaining == 0 || level > 48 {
            return Err("DOM response too large, request a shallower depth".into());
        }
        *remaining -= 1;
        let n = doc.node(index);
        let id = self.bind(doc.handle(index));
        let (kind, name, local) = match n.kind {
            Kind::Element => (
                1,
                if n.html {
                    n.name.to_ascii_uppercase()
                } else {
                    n.name.to_owned()
                },
                n.name,
            ),
            Kind::Text => (3, "#text".into(), ""),
            Kind::Comment => (8, "#comment".into(), ""),
            Kind::Document => (9, "#document".into(), ""),
            Kind::DocumentType => (10, n.name.to_owned(), ""),
            Kind::Fragment => (11, "#document-fragment".into(), ""),
            Kind::ProcessingInstruction => (7, n.name.to_owned(), ""),
        };
        let mut node = json!({"nodeId":id,"backendNodeId":n.backend_id,"nodeType":kind,
            "nodeName":name,"localName":local,"nodeValue":n.value});
        if matches!(n.kind, Kind::Element) {
            node["attributes"] = Value::Array(n.attributes);
        }
        if matches!(n.kind, Kind::Element | Kind::Document | Kind::Fragment) {
            node["childNodeCount"] = json!(n.children.len());
            if depth > 0 {
                let mut children = Vec::new();
                for &child in n.children {
                    let mut child = self.describe(doc, child, depth - 1, remaining, level + 1)?;
                    child["parentId"] = id.into();
                    children.push(child);
                }
                node["children"] = Value::Array(children);
            }
        }
        Ok(node)
    }
    pub fn document_updated(&mut self, inspector: &Inspector) {
        *self = Self::default();
        if inspector.enabled(Domain::Dom) {
            inspector.notify(Domain::Dom, "DOM.documentUpdated", json!({}));
        }
    }
    pub fn mutation(
        &mut self,
        inspector: &Inspector,
        doc: &dyn DomTree<Handle = H>,
        index: usize,
        change: Mutation<'_>,
    ) {
        let Some(&id) = self.ids.get(&doc.handle(index)) else {
            return;
        };
        let (method, params) = match change {
            Mutation::Attribute(name, Some(value)) => (
                "DOM.attributeModified",
                json!({"nodeId":id,"name":name,"value":value}),
            ),
            Mutation::Attribute(name, None) => {
                ("DOM.attributeRemoved", json!({"nodeId":id,"name":name}))
            }
            Mutation::Inserted { child, previous } => {
                let previous = previous.map_or(0, |i| self.bind(doc.handle(i)));
                let Ok(mut value) = self.describe(doc, child, 0, &mut 1, 0) else {
                    return;
                };
                value["parentId"] = id.into();
                (
                    "DOM.childNodeInserted",
                    json!({"parentNodeId":id,"previousNodeId":previous,"node":value}),
                )
            }
            Mutation::Removed(child) => {
                let Some(child_id) = self.ids.get(&doc.handle(child)) else {
                    return;
                };
                (
                    "DOM.childNodeRemoved",
                    json!({"parentNodeId":id,"nodeId":child_id}),
                )
            }
            Mutation::CharacterData(text) => (
                "DOM.characterDataModified",
                json!({"nodeId":id,"characterData":text}),
            ),
            Mutation::ChildCount(count) => (
                "DOM.childNodeCountUpdated",
                json!({"nodeId":id,"childNodeCount":count}),
            ),
        };
        inspector.notify(Domain::Dom, method, params);
    }
}

pub fn geometry(
    [content, padding, border, margin]: [Vec<[f32; 8]>; 4],
    content_only: bool,
) -> Result<Value, String> {
    if content_only {
        return Ok(json!({"quads":content}));
    }
    let b = border.first().ok_or("Could not compute box model")?;
    let distance = |i: usize| (b[i] - b[0]).hypot(b[i + 1] - b[1]).round() as i64;
    Ok(
        json!({"model":{"content":content.first().ok_or("No content quad")?,
        "padding":padding.first().ok_or("No padding quad")?, "border":b,
        "margin":margin.first().ok_or("No margin quad")?, "width":distance(2),"height":distance(6)}}),
    )
}

/// The window coalesces motion. Only the session may issue document
/// commands, and a press or cancellation always wins over the next move.
#[derive(Clone, Copy)]
pub enum Pick {
    Hover(f64, f64),
    Select(f64, f64),
    Leave,
    Cancel,
}
#[derive(Default)]
pub struct Picker(std::sync::Mutex<Option<Pick>>);
impl Picker {
    pub fn input(&self, input: Pick) {
        let mut slot = self.0.lock().unwrap();
        if !matches!(*slot, Some(Pick::Select(..) | Pick::Cancel)) {
            *slot = Some(input);
        }
    }
    pub(crate) fn take(&self) -> Option<Pick> {
        self.0.lock().unwrap().take()
    }
}
pub type PickerHandler =
    std::sync::Arc<dyn Fn(std::sync::Weak<Picker>) -> Result<(), String> + Send + Sync>;

/// The embedder paints this non-interactive quad in browser chrome.
#[derive(Clone, Copy)]
pub struct Highlight {
    pub quad: [f32; 8],
    pub rgba: [u8; 4],
}
pub type HighlightHandler =
    std::sync::Arc<dyn Fn(Option<Highlight>) -> Result<(), String> + Send + Sync>;
pub(crate) fn highlight(backend: &crate::CDPBackend, params: &Value) -> Result<Highlight, String> {
    let node_id = params["nodeId"]
        .as_u64()
        .filter(|id| *id > 0)
        .ok_or("Expected nodeId")?;
    let inspect = backend.inspect.as_ref().ok_or("No browser target")?;
    let mut geometry = inspect(crate::DocumentCommand::Geometry {
        node_id,
        content_only: false,
    })?;
    let quad = serde_json::from_value(geometry["model"]["content"].take())
        .map_err(|_| "No content quad")?;
    let color = &params["highlightConfig"]["contentColor"];
    let rgba = if color.is_null() {
        [111, 168, 220, 96]
    } else {
        let channel = |name: &str| {
            color[name]
                .as_u64()
                .and_then(|n| u8::try_from(n).ok())
                .ok_or("Invalid highlight color")
        };
        let alpha = color["a"].as_f64().unwrap_or(1.).clamp(0., 1.);
        [
            channel("r")?,
            channel("g")?,
            channel("b")?,
            (alpha * 255.).round() as u8,
        ]
    };
    Ok(Highlight { quad, rgba })
}
