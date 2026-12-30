//! Document-side agents run on the page's sequence. Only DocumentCommand and
//! its reply cross the queue. A call borrows the engines, never stores them.
use super::{css, dom, performance, runtime, DocumentCommand};
use crate::Inspector;
use serde_json::{json, Value};
use std::{cell::RefCell, hash::Hash, sync::Arc};

/// N and V are the embedder's node and JavaScript handles. Shared borrows
/// permit synchronous mutation and navigation callbacks during evaluation.
pub struct DocumentAgent<N, V> {
    nodes: RefCell<dom::DomAgent<N>>,
    runtime: runtime::RuntimeAgent<V>,
    performance: performance::PerformanceAgent,
}

impl<N, V> Default for DocumentAgent<N, V> {
    fn default() -> Self {
        Self {
            nodes: RefCell::new(dom::DomAgent::default()),
            runtime: runtime::RuntimeAgent::default(),
            performance: performance::PerformanceAgent::default(),
        }
    }
}

impl<N: Copy + Eq + Hash, V: Clone> DocumentAgent<N, V> {
    pub fn dispatch<P>(
        &self,
        page: &mut P,
        inspector: &Arc<Inspector>,
        command: DocumentCommand,
    ) -> Result<Value, String>
    where
        P: dom::Access<N> + css::Access<N> + runtime::Access<V> + performance::Access,
    {
        use DocumentCommand::*;
        match command {
            ObserveMetrics => {
                self.update_metrics(page, inspector);
                Ok(json!({}))
            }
            Metrics { timestamp } => Ok(performance::metrics(page, timestamp)),
            TraceFrameTree { recording_id } => {
                page.trace_frame_tree(recording_id)?;
                Ok(Value::Null)
            }
            GetDocument { depth } => {
                page.with_tree(|tree| self.nodes.borrow_mut().get_document(tree, depth))
            }
            DescribeNode { depth, node_id } => page.with_tree(|tree| {
                let mut nodes = self.nodes.borrow_mut();
                let mut result = nodes.describe_node(tree, node_id, depth)?;
                if let Some(parent) = tree
                    .index(nodes.resolve(node_id)?)
                    .and_then(|i| tree.parent(i))
                {
                    result["node"]["parentId"] = nodes.bind(tree.handle(parent)).into();
                }
                Ok(result)
            }),
            HitTest { x, y, frame } => {
                let id = page.hit_test(x, y).ok_or("No node at given location")?;
                page.with_tree(|tree| {
                    // The picker reveals the enclosing element even for a glyph hit.
                    let mut i = tree.find(id).ok_or("Missing hit node")?;
                    let element = loop {
                        if let Some(id) = tree.element_id(i) {
                            break id;
                        }
                        i = tree.parent(i).ok_or("No element at this location")?;
                    };
                    let node = self.nodes.borrow_mut().bind(tree.handle(i));
                    Ok(json!({"backendNodeId":element,"nodeId":node,"frameId":frame}))
                })
            }
            PushNodes(ids) => page.with_tree(|tree| {
                let mut nodes = self.nodes.borrow_mut();
                let ids: Vec<_> = ids
                    .into_iter()
                    .map(|id| tree.find(id).map_or(0, |i| nodes.bind(tree.handle(i))))
                    .collect();
                Ok(json!({"nodeIds":ids}))
            }),
            Geometry {
                node_id,
                content_only,
            } => {
                let node = self.nodes.borrow().resolve(node_id)?;
                dom::geometry(page.quads(node)?, content_only)
            }
            Query {
                node_id,
                selector,
                all,
            } => {
                let root = self.nodes.borrow().resolve(node_id)?;
                let found = page.query(root, &selector)?;
                let mut nodes = self.nodes.borrow_mut();
                if all {
                    let ids: Vec<_> = found.into_iter().map(|node| nodes.bind(node)).collect();
                    Ok(json!({"nodeIds":ids}))
                } else {
                    Ok(json!({"nodeId":found.first().map_or(0,|n|nodes.bind(*n))}))
                }
            }
            OuterHtml(id) => {
                let node = self.nodes.borrow().resolve(id)?;
                Ok(json!({"outerHTML":page.outer_html(node)?}))
            }
            Edit { node_id, edit } => {
                let node = self.nodes.borrow().resolve(node_id)?;
                if let dom::Edit::Attribute(name, _) = &edit {
                    if name.is_empty()
                        || name
                            .chars()
                            .any(|c| c.is_ascii_whitespace() || matches!(c, '\0' | '/' | '>' | '='))
                    {
                        return Err("Invalid attribute name".into());
                    }
                }
                // No borrow of the bindings or tree may survive ApplyDOMMutation.
                page.edit(node, edit)?;
                Ok(json!({}))
            }
            SheetText(id) => Ok(json!({"text":page.sheet_text(id)?})),
            SetStyle { sheet, range, text } => {
                let (props, source) = page.set_style(sheet, range, &text)?;
                Ok(json!({"styles":[css::style(props,source,P::declaration)]}))
            }
            ComputedStyle { node_id } => {
                let node = self.nodes.borrow().resolve(node_id)?;
                Ok(css::computed(page.computed_style(node)?))
            }
            MatchedStyles { node_id } => {
                let node = self.nodes.borrow().resolve(node_id)?;
                let matched = page.matched_styles(node)?;
                Ok(css::matched(matched.inline, matched.rules, P::declaration))
            }
            Runtime { session, command } => self.runtime.dispatch(page, session, command),
        }
    }

    pub fn update_metrics(&self, page: &impl performance::Access, inspector: &Arc<Inspector>) {
        self.performance.update(page, inspector);
    }

    pub fn complete_promises(&self, page: &impl runtime::Access<V>) {
        self.runtime.complete(page);
    }

    pub fn document_updated(&self, inspector: &Inspector) {
        self.runtime.clear();
        self.performance.clear(inspector);
        self.nodes.borrow_mut().document_updated(inspector);
    }

    pub fn mutation(
        &self,
        inspector: &Inspector,
        tree: &dyn dom::DomTree<Handle = N>,
        index: usize,
        change: dom::Mutation<'_>,
    ) {
        self.nodes
            .borrow_mut()
            .mutation(inspector, tree, index, change);
    }
}
