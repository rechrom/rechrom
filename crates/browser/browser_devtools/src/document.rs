//! Short-lived loans of the active Page. No command parsing or CDP state here.
use crate::inspection::{
    css,
    dom::{self as access, DomTree, Mutation, Node},
    performance, Inspector,
};
use browser::Page;
use crate::DocumentTools;
use browser::page::inspector::{InspectorChange, InspectorTree};
use std::rc::Rc;

type DocumentAgent =
    crate::inspection::DocumentAgent<dom::Node, javascript::javascript_runtime::JavaScriptValue>;
pub(super) struct Engines<'a>(pub(super) &'a mut Page);

/// The frame and console probes can precede attachment. Allocate the live
/// document bindings only once a connection needs them.
pub(crate) type Agents = std::cell::OnceCell<DocumentAgent>;

impl DocumentTools {
    #[cfg_attr(target_arch = "wasm32", inline(never))]
    pub(crate) fn dispatch_cdp_document(
        &self,
        page: &mut Page,
        inspector: &std::sync::Arc<Inspector>,
        command: crate::inspection::DocumentCommand,
    ) -> Result<serde_json::Value, String> {
        self.agents
            .get_or_init(Default::default)
            .dispatch(&mut Engines(page), inspector, command)
    }

    pub fn document_updated(&self, inspector: &Inspector) {
        if self.agents.get().is_some() || inspector.enabled(crate::inspection::Domain::Dom) {
            self.agents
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
    ) {
        if self.agents.get().is_none() && !inspector.observing_metrics() {
            return;
        }
        let agents = self.agents.get_or_init(Default::default);
        let engines = Engines(page);
        agents.complete_promises(&engines);
        agents.update_metrics(&engines, inspector);
    }
}

struct Tree<'a>(InspectorTree<'a>);
impl DomTree for Tree<'_> {
    type Handle = dom::Node;
    fn root(&self) -> usize { self.0.root() }
    fn index(&self, handle: dom::Node) -> Option<usize> { self.0.index(handle) }
    fn handle(&self, index: usize) -> dom::Node { self.0.handle(index) }
    fn node(&self, index: usize) -> Result<Node<'_>, String> {
        let n = self.0.node(index);
        Ok(Node {
            backend_id: n.id,
            kind: n.kind,
            name: n.name.into(),
            value: n.value.into(),
            children: n.children.into(),
            attributes: access::attributes(n.attributes()),
            html: n.html,
        })
    }
}

impl access::DocumentTree for Tree<'_> {
    fn parent(&self, index: usize) -> Option<usize> { self.0.parent(index) }
    fn find(&self, id: u64) -> Option<usize> { self.0.find(id) }
    fn element_id(&self, index: usize) -> Option<u64> { self.0.element_id(index) }
}

impl access::Access<dom::Node> for Engines<'_> {
    fn with_tree<R>(
        &self,
        read: impl FnOnce(&dyn access::DocumentTree<Handle = dom::Node>) -> R,
    ) -> R {
        self.0.InspectTree(|tree| read(&Tree(tree)))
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
        crate::page::edit(self.0, node, edit)
    }
}

impl css::Access<dom::Node> for Engines<'_> {
    type Declaration = browser::page::inspector::CSSDeclaration;
    fn declaration(d: Self::Declaration) -> (String, String, bool) {
        crate::page::declaration(d)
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
        crate::page::trace_frame_tree(self.0, recording_id)
    }
    fn observe_metrics(&self, observer: Option<performance::Timeline>) -> bool {
        let Some(observer) = observer else {
            return self.0.ObserveMetrics(None);
        };
        self.0.ObserveMetrics(Some(Rc::new(move |e| {
            if let Some(metric) = crate::page::metric(e) {
                observer.record(e.entryType(), e.name(), e.startTime(), metric);
            }
        })))
    }
}

pub(crate) fn mutation(
    tools: &DocumentTools,
    inspector: &Inspector,
    doc: InspectorTree<'_>,
    index: usize,
    event: InspectorChange<'_>,
) {
    let Some(agent) = tools.agents.get() else { return };
    let event = match event {
        InspectorChange::Attribute(name, value) => Mutation::Attribute(name, value),
        InspectorChange::Inserted { child, previous } => Mutation::Inserted { child, previous },
        InspectorChange::Removed(id) => {
            let Some(child) = doc.find(id) else { return };
            Mutation::Removed(child)
        }
        InspectorChange::Text(text) => Mutation::CharacterData(text),
        InspectorChange::Count(count) => Mutation::ChildCount(count),
    };
    agent.mutation(inspector, &Tree(doc), index, event);
}
