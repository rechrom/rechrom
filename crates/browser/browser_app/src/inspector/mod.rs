//! Rechrom adapters. A Page lends its engines for the duration of one
//! command or probe on the document sequence.
pub(crate) mod network;
mod runtime;
pub(crate) mod tracing;

use browser::Page;
use devtools_backend::{
    css,
    dom::{DomAgent, DomTree, Kind, Mutation, Node},
    DocumentCommand, Inspector,
};
use dom::{
    dom_mutation::{DOMMutation, DOMMutationType as Change},
    DOMNodeType as Type, Document,
};
use serde_json::Value;
use std::cell::RefCell;

#[derive(Default)]
pub(crate) struct Agents {
    nodes: RefCell<DomAgent<dom::Node>>,
    objects: RefCell<runtime::Objects>,
    promises: RefCell<Vec<runtime::Pending>>,
    observing: std::cell::Cell<bool>,
}

fn report_metric(
    inspector: &Inspector,
    origin: f64,
    entry: &browser::page::inspector::PerformanceEntry,
) {
    use devtools_backend::Domain;
    use serde_json::json;
    // EventTiming is an opt-in Rechrom extension. Ignore ungrouped
    // dispatches before allocating a protocol event.
    let interaction = entry.EventTiming();
    if let Some(timing) = interaction {
        if timing.interaction_id == 0 || !inspector.enabled(Domain::EventTiming) {
            return;
        }
    }
    let time = |ms: f64| if ms == 0. { 0. } else { origin + ms / 1000. };
    let mut event =
        json!({"type":entry.entryType(),"name":entry.name(),"time":time(entry.startTime())});
    let domain = if let Some(lcp) = entry.LargestContentfulPaint() {
        let mut details = json!({"renderTime":time(lcp.render_time),"loadTime":time(lcp.load_time),"size":lcp.size});
        if !lcp.url.is_empty() {
            details["url"] = json!(lcp.url);
        }
        if !lcp.id.is_empty() {
            details["elementId"] = json!(lcp.id);
        }
        if let Some(node) = &lcp.element {
            details["nodeId"] = node.id.into();
        }
        event["lcpDetails"] = details;
        Domain::LargestPaint
    } else if let Some(shift) = entry.LayoutShift() {
        let sources = shift
            .sources
            .iter()
            .map(|s| {
                let mut source = json!({});
                for (key, r) in [
                    ("previousRect", &s.previous_rect),
                    ("currentRect", &s.current_rect),
                ] {
                    source[key] = json!({"x":r.x,"y":r.y,"width":r.width,"height":r.height});
                }
                if let Some(node) = &s.node {
                    source["nodeId"] = node.id.into();
                }
                source
            })
            .collect::<Vec<_>>();
        event["layoutShiftDetails"] = json!({"value":shift.value,"hadRecentInput":shift.had_recent_input,
            "lastInputTime":time(shift.last_input_time),"sources":sources});
        Domain::LayoutShift
    } else if let Some(timing) = interaction {
        event["duration"] = json!(entry.duration() / 1000.);
        event["eventTimingDetails"] = json!({
            "interactionId":timing.interaction_id,
            "processingStart":time(timing.processing_start),
            "processingEnd":time(timing.processing_end),
        });
        Domain::EventTiming
    } else {
        return;
    };
    inspector.timeline_event(domain, event);
}

struct Tree<'a>(&'a Document);
impl DomTree for Tree<'_> {
    type Handle = dom::Node;
    fn root(&self) -> usize {
        self.0.Root()
    }
    fn index(&self, handle: dom::Node) -> Option<usize> {
        handle.Index(self.0)
    }
    fn handle(&self, index: usize) -> dom::Node {
        self.0.NodeHandle(index)
    }
    fn node(&self, index: usize) -> Node<'_> {
        let n = self.0.Node(index);
        let kind = match n.Type() {
            Type::kElement => Kind::Element,
            Type::kText => Kind::Text,
            Type::kComment => Kind::Comment,
            Type::kDocument => Kind::Document,
            Type::kDocumentType => Kind::DocumentType,
            Type::kDocumentFragment => Kind::Fragment,
            Type::kProcessingInstruction => Kind::ProcessingInstruction,
        };
        let mut attributes = Vec::new();
        if n.Type() == Type::kElement {
            for attr in n.Attributes() {
                let name = if attr.prefix.is_empty() {
                    attr.local_name.clone()
                } else {
                    format!("{}:{}", attr.prefix, attr.local_name)
                };
                attributes.push(Value::String(name));
                attributes.push(Value::String(attr.value.clone()));
            }
        }
        Node {
            backend_id: n.Id(),
            kind,
            name: n.Name(),
            value: n.Data(),
            children: n.Children(),
            attributes,
            html: n.Type() == Type::kElement
                && n.Namespace() == dom::DOMNamespace::kHTML
                && self.0.IsInHTMLDocument(index),
        }
    }
}

impl Agents {
    pub fn dispatch(
        &self,
        page: &mut Page,
        inspector: &std::sync::Arc<Inspector>,
        command: DocumentCommand,
    ) -> Result<Value, String> {
        use DocumentCommand::*;
        match command {
            ObserveMetrics => {
                self.update_metrics(page, inspector);
                Ok(serde_json::json!({}))
            }
            Metrics { timestamp } => {
                let (origin, elapsed, nodes, frames) = page.InspectorMetrics();
                Ok(serde_json::json!({"metrics":[
                    {"name":"Timestamp","value":timestamp},
                    {"name":"NavigationStart","value":timestamp-elapsed},
                    {"name":"TimeOrigin","value":origin},
                    {"name":"Nodes","value":nodes},
                    {"name":"Frames","value":frames}
                ]}))
            }
            TraceFrameTree { recording_id } => {
                if browser_tracing::active_recording_id() != recording_id {
                    return Err("Recording has stopped".into());
                }
                page.TraceFrameTree();
                Ok(Value::Null)
            }
            GetDocument { depth } => self
                .nodes
                .borrow_mut()
                .get_document(&Tree(page.Document().GetDocument()), depth),
            DescribeNode { depth, node_id } => {
                let owner = page.Document();
                let doc = owner.GetDocument();
                let mut nodes = self.nodes.borrow_mut();
                let mut result = nodes.describe_node(&Tree(doc), node_id, depth)?;
                if let Some(parent) = nodes
                    .resolve(node_id)?
                    .Index(doc)
                    .and_then(|i| doc.Node(i).Parent())
                {
                    result["node"]["parentId"] = nodes.bind(doc.NodeHandle(parent)).into();
                }
                Ok(result)
            }
            HitTest { x, y, frame } => {
                let id = page
                    .InspectorHitTest(x, y)
                    .ok_or("No node at given location")?;
                let owner = page.Document();
                let doc = owner.GetDocument();
                // A glyph can hit a text node. The picker highlights and
                // reveals the enclosing element in the Elements tree.
                let mut i = doc.FindNodeById(id).ok_or("Missing hit node")?;
                while doc.Node(i).Type() != Type::kElement {
                    i = doc.Node(i).Parent().ok_or("No element at this location")?;
                }
                let id = doc.Node(i).Id();
                let node = self.nodes.borrow_mut().bind(doc.NodeHandle(i));
                Ok(serde_json::json!({"backendNodeId":id,"nodeId":node,"frameId":frame}))
            }
            PushNodes(ids) => {
                let owner = page.Document();
                let doc = owner.GetDocument();
                let mut nodes = self.nodes.borrow_mut();
                let result: Vec<_> = ids
                    .into_iter()
                    .map(|id| {
                        doc.FindNodeById(id)
                            .map_or(0, |i| nodes.bind(doc.NodeHandle(i)))
                    })
                    .collect();
                Ok(serde_json::json!({"nodeIds":result}))
            }
            Geometry {
                node_id,
                content_only,
            } => {
                let node = self.nodes.borrow().resolve(node_id)?;
                devtools_backend::dom::geometry(page.InspectorQuads(node)?, content_only)
            }
            Query {
                node_id,
                selector,
                all,
            } => {
                let root = self.nodes.borrow().resolve(node_id)?;
                let found = page.InspectorQuery(root, &selector)?;
                let mut agent = self.nodes.borrow_mut();
                if all {
                    let ids: Vec<_> = found.into_iter().map(|node| agent.bind(node)).collect();
                    Ok(serde_json::json!({"nodeIds":ids}))
                } else {
                    Ok(serde_json::json!({"nodeId":found.first().map_or(0,|n|agent.bind(*n))}))
                }
            }
            OuterHtml(id) => {
                let node = self.nodes.borrow().resolve(id)?;
                Ok(serde_json::json!({"outerHTML":page.InspectorOuterHTML(node)?}))
            }
            Edit { node_id, edit } => {
                use devtools_backend::dom::Edit as Action;
                let node = self.nodes.borrow().resolve(node_id)?;
                let mut m = DOMMutation {
                    target_node_id: node.Id(),
                    ..Default::default()
                };
                {
                    let owner = page.Document();
                    let tree = owner.GetDocument();
                    let i = node.Index(tree).ok_or("Stale node")?;
                    let element = || {
                        node.IsElementNode(tree)
                            .then_some(())
                            .ok_or("Expected an element")
                    };
                    match edit {
                        Action::Attribute(mut name, value) => {
                            element()?;
                            if name.is_empty()
                                || name.chars().any(|c| {
                                    c.is_ascii_whitespace() || matches!(c, '\0' | '/' | '>' | '=')
                                })
                            {
                                return Err("Invalid attribute name".into());
                            }
                            if tree.Node(i).Namespace() == dom::DOMNamespace::kHTML
                                && tree.IsInHTMLDocument(i)
                            {
                                name.make_ascii_lowercase();
                            }
                            m.mutation_type = if value.is_some() {
                                Change::kSetAttribute
                            } else {
                                Change::kRemoveAttribute
                            };
                            m.name = name;
                            m.value = value.unwrap_or_default();
                        }
                        Action::Text(text) => {
                            if !matches!(tree.Node(i).Type(), Type::kText | Type::kComment) {
                                return Err("Expected character data".into());
                            }
                            m.mutation_type = Change::kSetTextContent;
                            m.value = text;
                        }
                        Action::OuterHtml(html) => {
                            element()?;
                            let parent = tree.Node(i).Parent().ok_or("Detached node")?;
                            if tree.Node(parent).Type() == Type::kDocument {
                                return Err("Cannot replace document element".into());
                            }
                            m.mutation_type = Change::kSetOuterHTML;
                            m.value = html;
                        }
                        Action::Remove => {
                            let parent = tree.Node(i).Parent().ok_or("Detached node")?;
                            m.mutation_type = Change::kRemoveChild;
                            m.target_node_id = tree.Node(parent).Id();
                            m.child_node_id = node.Id();
                        }
                    }
                }
                page.ApplyDOMMutation(m).map_err(|e| e.to_string())?;
                Ok(serde_json::json!({}))
            }
            SheetText(id) => Ok(serde_json::json!({"text":page.InspectorSheetText(id)?})),
            SetStyle { sheet, range, text } => {
                let (props, source) = page.InspectorSetStyle(sheet, range, &text)?;
                Ok(
                    serde_json::json!({"styles":[css::style(props,source,|d|(d.property,d.value,d.important))]}),
                )
            }
            ComputedStyle { node_id } => {
                let node = self.nodes.borrow().resolve(node_id)?;
                Ok(css::computed(page.InspectorComputedStyle(node)?))
            }
            MatchedStyles { node_id } => {
                let node = self.nodes.borrow().resolve(node_id)?;
                let matched = page.InspectorMatchedStyles(node)?;
                Ok(css::matched(matched.inline, matched.rules, |d| {
                    (d.property, d.value, d.important)
                }))
            }
            Runtime { session, command } => {
                runtime::dispatch(page, &self.objects, &self.promises, session, command)
            }
        }
    }
    pub fn update_metrics(&self, page: &Page, inspector: &std::sync::Arc<Inspector>) {
        let active = inspector.observing_metrics();
        if self.observing.get() == active {
            return;
        }
        if active {
            let (origin, ..) = page.InspectorMetrics();
            let target = std::sync::Arc::downgrade(inspector);
            if !page.ObserveMetrics(Some(std::rc::Rc::new(move |entry| {
                if let Some(target) = target.upgrade() {
                    report_metric(&target, origin, entry);
                }
            }))) {
                return;
            }
        } else {
            page.ObserveMetrics(None);
            inspector.clear_metrics();
        }
        self.observing.set(active);
    }

    pub fn complete_promises(&self, page: &Page) {
        if !self.promises.borrow().is_empty() {
            runtime::complete(page, &self.objects, &self.promises);
        }
    }
    pub fn document_updated(&self, inspector: &Inspector) {
        self.promises.borrow_mut().clear();
        self.observing.set(false);
        inspector.clear_metrics();
        self.objects.replace(Default::default());
        self.nodes.borrow_mut().document_updated(inspector);
    }
    pub fn mutation(&self, inspector: &Inspector, doc: &Document, change: &DOMMutation) {
        let Some(index) = doc.FindNodeById(change.target_node_id) else {
            return;
        };
        let target = doc.Node(index);
        let child = || doc.FindNodeById(change.child_node_id);
        let event = match change.mutation_type {
            Change::kSetAttribute | Change::kRemoveAttribute => Mutation::Attribute(
                &change.name,
                target.FindAttribute(&change.name).map(|a| a.value.as_str()),
            ),
            Change::kAppendChild | Change::kInsertBefore => {
                let Some(child) = child() else { return };
                let siblings = target.Children();
                let Some(at) = siblings.iter().position(|&s| s == child) else {
                    return;
                };
                Mutation::Inserted {
                    child,
                    previous: at.checked_sub(1).map(|i| siblings[i]),
                }
            }
            Change::kRemoveChild => {
                let Some(child) = child() else { return };
                Mutation::Removed(child)
            }
            Change::kReplaceCharacterData | Change::kSetTextContent
                if target.Type() == Type::kText =>
            {
                Mutation::CharacterData(target.Data())
            }
            Change::kSetTextContent | Change::kSetInnerHTML | Change::kReplaceChild => {
                Mutation::ChildCount(target.Children().len())
            }
            _ => return,
        };
        self.nodes
            .borrow_mut()
            .mutation(inspector, &Tree(doc), index, event);
    }
}
