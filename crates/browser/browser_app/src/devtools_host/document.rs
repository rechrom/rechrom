//! Short-lived loans of the active Page. No command parsing or CDP state here.
use crate::inspection::{
    css,
    dom::{self as access, DomTree, Kind, Mutation, Node},
    performance, Inspector,
};
use browser::Page;
use dom::{
    dom_mutation::{DOMMutation, DOMMutationType as Change},
    DOMNodeType as Type, Document,
};
use std::rc::Rc;

type DocumentAgent =
    crate::inspection::DocumentAgent<dom::Node, javascript::javascript_runtime::JavaScriptValue>;
pub(super) struct Engines<'a>(pub(super) &'a mut Page);

/// The frame and console probes can precede attachment. Allocate the live
/// document bindings only once a connection needs them.
#[derive(Default)]
pub(crate) struct DocumentTools(std::cell::OnceCell<DocumentAgent>);

impl DocumentTools {
    #[cfg_attr(target_arch = "wasm32", inline(never))]
    pub fn dispatch_cdp_document(
        &self,
        page: &mut Page,
        inspector: &std::sync::Arc<Inspector>,
        command: crate::inspection::DocumentCommand,
    ) -> Result<serde_json::Value, String> {
        self.0
            .get_or_init(Default::default)
            .dispatch(&mut Engines(page), inspector, command)
    }

    pub fn document_updated(&self, inspector: &Inspector) {
        if self.0.get().is_some() || inspector.enabled(crate::inspection::Domain::Dom) {
            self.0
                .get_or_init(Default::default)
                .document_updated(inspector);
        } else {
            inspector.clear_metrics();
        }
    }

    pub fn after_task(
        &self,
        page: &mut Page,
        inspector: &std::sync::Arc<Inspector>,
        content: bool,
    ) {
        if self.0.get().is_none() && !(content && inspector.observing_metrics()) {
            return;
        }
        let agents = self.0.get_or_init(Default::default);
        let engines = Engines(page);
        agents.complete_promises(&engines);
        if content {
            agents.update_metrics(&engines, inspector);
        }
    }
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
    fn node(&self, index: usize) -> Result<Node<'_>, String> {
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
        let attributes = if matches!(kind, Kind::Element) {
            access::attributes(
                n.Attributes()
                    .iter()
                    .map(|a| (a.prefix.as_str(), a.local_name.as_str(), a.value.as_str())),
            )
        } else {
            Vec::new()
        };
        Ok(Node {
            backend_id: n.Id(),
            kind,
            name: n.Name().into(),
            value: n.Data().into(),
            children: n.Children().into(),
            attributes,
            html: n.Type() == Type::kElement
                && n.Namespace() == dom::DOMNamespace::kHTML
                && self.0.IsInHTMLDocument(index),
        })
    }
}

impl access::DocumentTree for Tree<'_> {
    fn parent(&self, index: usize) -> Option<usize> {
        self.0.Node(index).Parent()
    }
    fn find(&self, id: u64) -> Option<usize> {
        self.0.FindNodeById(id)
    }
    fn element_id(&self, index: usize) -> Option<u64> {
        let n = self.0.Node(index);
        (n.Type() == Type::kElement).then(|| n.Id())
    }
}

impl access::Access<dom::Node> for Engines<'_> {
    fn with_tree<R>(
        &self,
        read: impl FnOnce(&dyn access::DocumentTree<Handle = dom::Node>) -> R,
    ) -> R {
        read(&Tree(self.0.Document().GetDocument()))
    }
    fn hit_test(&self, x: f64, y: f64) -> Option<u64> {
        self.0.InspectorHitTest(x, y)
    }
    fn quads(&self, node: dom::Node) -> Result<[Vec<[f32; 8]>; 4], String> {
        self.0.InspectorQuads(node)
    }
    fn query(&self, root: dom::Node, selector: &str) -> Result<Vec<dom::Node>, String> {
        self.0.InspectorQuery(root, selector)
    }
    fn outer_html(&self, node: dom::Node) -> Result<String, String> {
        self.0.InspectorOuterHTML(node)
    }
    fn edit(&mut self, node: dom::Node, edit: access::Edit) -> Result<(), String> {
        super::edit(self.0, node, edit)
    }
}

impl css::Access<dom::Node> for Engines<'_> {
    type Declaration = browser::page::inspector::CSSDeclaration;
    fn declaration(d: Self::Declaration) -> (String, String, bool) {
        (d.property, d.value, d.important)
    }
    fn sheet_text(&self, id: u64) -> Result<String, String> {
        self.0.InspectorSheetText(id)
    }
    fn set_style(
        &mut self,
        sheet: u64,
        range: [u32; 4],
        text: &str,
    ) -> Result<(Vec<Self::Declaration>, css::Source), String> {
        self.0.InspectorSetStyle(sheet, range, text)
    }
    fn computed_style(&self, node: dom::Node) -> Result<Vec<(impl AsRef<str>, String)>, String> {
        self.0.InspectorComputedStyle(node)
    }
    fn matched_styles(
        &self,
        node: dom::Node,
    ) -> Result<css::MatchedStyles<Self::Declaration>, String> {
        let matched = self.0.InspectorMatchedStyles(node)?;
        Ok(css::MatchedStyles {
            inline: matched.inline,
            rules: matched.rules,
        })
    }
}

impl performance::Access for Engines<'_> {
    fn metrics(&self) -> (f64, f64, usize, usize) {
        self.0.InspectorMetrics()
    }
    fn trace_frame_tree(&self, recording_id: u64) -> Result<(), String> {
        if browser_tracing::active_recording_id() != recording_id {
            return Err("Recording has stopped".into());
        }
        self.0.TraceFrameTree();
        Ok(())
    }
    fn observe_metrics(&self, observer: Option<performance::Timeline>) -> bool {
        let Some(observer) = observer else {
            return self.0.ObserveMetrics(None);
        };
        self.0.ObserveMetrics(Some(Rc::new(move |e| {
            let Some(event) = observer.entry(e.entryType(), e.name(), e.startTime()) else {
                return;
            };
            if let Some(lcp) = e.LargestContentfulPaint() {
                event.largest_paint(
                    lcp.render_time,
                    lcp.load_time,
                    lcp.size,
                    &lcp.url,
                    &lcp.id,
                    lcp.element.as_ref().map(|n| n.id),
                );
            } else if let Some(shift) = e.LayoutShift() {
                event.layout_shift(
                    shift.value,
                    shift.had_recent_input,
                    shift.last_input_time,
                    shift.sources.iter().map(|s| {
                        let p = &s.previous_rect;
                        let c = &s.current_rect;
                        performance::ShiftSource {
                            node: s.node.as_ref().map(|n| n.id),
                            previous: [p.x, p.y, p.width, p.height],
                            current: [c.x, c.y, c.width, c.height],
                        }
                    }),
                );
            } else if let Some(t) = e.EventTiming() {
                event.event_timing(
                    t.interaction_id,
                    e.duration(),
                    t.processing_start,
                    t.processing_end,
                );
            }
        })))
    }
}

pub(crate) fn mutation(
    tools: &DocumentTools,
    inspector: &Inspector,
    doc: &Document,
    change: &DOMMutation,
) {
    let Some(agent) = tools.0.get() else { return };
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
        Change::kReplaceCharacterData | Change::kSetTextContent if target.Type() == Type::kText => {
            Mutation::CharacterData(target.Data())
        }
        Change::kSetTextContent | Change::kSetInnerHTML | Change::kReplaceChild => {
            Mutation::ChildCount(target.Children().len())
        }
        _ => return,
    };
    agent.mutation(inspector, &Tree(doc), index, event);
}
