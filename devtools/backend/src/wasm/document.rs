//! Proxy the live document during one agent command. The document sequence
//! retains DOM and JS objects. Only IDs and the fields read by the agent move.
use super::call;
use crate::{css, dom, performance, runtime, DocumentAgent, DocumentCommand, Inspector};
use browser_inspection::wire::{self, Action, Decode, Handle, Primitive, Request};
use serde_json::Value;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Arc,
};

thread_local! {
    static BORROWED: Cell<bool> = const { Cell::new(false) };
    static AGENT:DocumentAgent<Handle,Rc<Lease>>=DocumentAgent::default();
    static TIMELINE:RefCell<Option<performance::Timeline>>=const{RefCell::new(None)};
    static RELEASE:RefCell<Vec<u64>>=const{RefCell::new(Vec::new())};
}

struct Lease(u64);
impl Drop for Lease {
    fn drop(&mut self) {
        RELEASE.with_borrow_mut(|ids| ids.push(self.0))
    }
}

fn action<T: Decode>(op: Action) -> Result<T, String> {
    BORROWED.set(true);
    call(Request::Document(op))
}
fn finish() {
    RELEASE.with_borrow_mut(|ids| {
        if !ids.is_empty() {
            let _ = action::<()>(Action::Release(std::mem::take(ids)));
        }
    });
    if BORROWED.replace(false) {
        let _ = call::<()>(Request::EndDocument);
    }
}
pub(super) fn dispatch(i: &Arc<Inspector>, cmd: DocumentCommand) -> Result<Value, String> {
    let result = AGENT.with(|a| a.dispatch(&mut Engines, i, cmd));
    finish();
    result
}
pub(super) fn after_task(i: &Arc<Inspector>) {
    AGENT.with(|a| {
        a.complete_promises(&Engines);
        a.update_metrics(&Engines, i)
    });
    finish();
}
pub(super) fn commit(i: &Inspector) {
    TIMELINE.set(None);
    AGENT.with(|a| a.document_updated(i))
}
pub(super) fn metric(f: impl FnOnce(&performance::Timeline)) {
    TIMELINE.with_borrow(|o| {
        if let Some(t) = o {
            f(t)
        }
    })
}

struct Engines;
struct Tree {
    arena: u64,
    root: usize,
    inserted: RefCell<Option<wire::Node>>,
}
impl Tree {
    fn read(&self, id: u64) -> Result<wire::Node, String> {
        if let Some(n) = self.inserted.take() {
            return Ok(n);
        }
        action(Action::Node((self.arena, id)))
    }
}
impl dom::DomTree for Tree {
    type Handle = Handle;
    fn root(&self) -> usize {
        self.root
    }
    fn handle(&self, index: usize) -> Handle {
        (self.arena, index as u64)
    }
    fn index(&self, h: Handle) -> Option<usize> {
        (h.0 == self.arena).then_some(h.1 as usize)
    }
    fn node(&self, index: usize) -> Result<dom::Node<'_>, String> {
        let n = self.read(index as u64)?;
        use wire::Kind::*;
        Ok(dom::Node {
            backend_id: n.id,
            kind: match n.kind {
                Element => dom::Kind::Element,
                Text => dom::Kind::Text,
                Comment => dom::Kind::Comment,
                Document => dom::Kind::Document,
                DocumentType => dom::Kind::DocumentType,
                Fragment => dom::Kind::Fragment,
                ProcessingInstruction => dom::Kind::ProcessingInstruction,
            },
            name: n.name.into(),
            html: n.html,
            value: n.value.into(),
            attributes: n.attributes.into_iter().map(Value::String).collect(),
            children: n
                .children
                .into_iter()
                .map(|v| v as usize)
                .collect::<Vec<_>>()
                .into(),
        })
    }
}
impl dom::DocumentTree for Tree {
    fn parent(&self, index: usize) -> Option<usize> {
        self.read(index as u64).ok()?.parent.map(|v| v as usize)
    }
    fn find(&self, id: u64) -> Option<usize> {
        self.read(id).ok().map(|_| id as usize)
    }
    fn element_id(&self, index: usize) -> Option<u64> {
        let n = self.read(index as u64).ok()?;
        matches!(n.kind, wire::Kind::Element).then_some(n.id)
    }
}
pub(super) fn mutation(i: &Inspector, h: Handle, change: wire::Change) {
    use dom::Mutation as M;
    use wire::Change::*;
    let tree = Tree {
        arena: h.0,
        root: 0,
        inserted: RefCell::default(),
    };
    let event = match change {
        Attribute(ref name, ref value) => M::Attribute(name, value.as_deref()),
        Inserted(n, previous) => {
            let child = n.id as usize;
            tree.inserted.replace(Some(*n));
            M::Inserted {
                child,
                previous: previous.map(|id| id as usize),
            }
        }
        Removed(id) => M::Removed(id as usize),
        Count(count) => M::ChildCount(count),
        Text(ref text) => M::CharacterData(text),
    };
    AGENT.with(|a| a.mutation(i, &tree, h.1 as usize, event))
}
impl dom::Access<Handle> for Engines {
    fn with_tree<R>(&self, read: impl FnOnce(&dyn dom::DocumentTree<Handle = Handle>) -> R) -> R {
        let (arena, id): Handle = action(Action::Root).unwrap_or_default();
        read(&Tree {
            arena,
            root: id as usize,
            inserted: RefCell::default(),
        })
    }
    fn hit_test(&self, x: f64, y: f64) -> Option<u64> {
        action(Action::Hit(x, y)).ok().flatten()
    }
    fn quads(&self, n: Handle) -> Result<[Vec<[f32; 8]>; 4], String> {
        action(Action::Quads(n))
    }
    fn query(&self, n: Handle, s: &str) -> Result<Vec<Handle>, String> {
        action(Action::Query(n, s.into()))
    }
    fn outer_html(&self, n: Handle) -> Result<String, String> {
        action(Action::Outer(n))
    }
    fn edit(&mut self, n: Handle, e: dom::Edit) -> Result<(), String> {
        action(Action::Edit(n, e))
    }
}
impl css::Access<Handle> for Engines {
    type Declaration = wire::Declaration;
    fn declaration(d: Self::Declaration) -> Self::Declaration {
        d
    }
    fn sheet_text(&self, id: u64) -> Result<String, String> {
        action(Action::Sheet(id))
    }
    fn set_style(
        &mut self,
        id: u64,
        r: [u32; 4],
        text: &str,
    ) -> Result<(Vec<Self::Declaration>, css::Source), String> {
        action(Action::Style(id, r, text.into()))
    }
    fn computed_style(&self, n: Handle) -> Result<Vec<(impl AsRef<str>, String)>, String> {
        action::<Vec<(String, String)>>(Action::Computed(n))
    }
    fn matched_styles(&self, n: Handle) -> Result<css::MatchedStyles<Self::Declaration>, String> {
        let (inline, rules): wire::Rules = action(Action::Matched(n))?;
        Ok(css::MatchedStyles { inline, rules })
    }
}
impl performance::Access for Engines {
    fn metrics(&self) -> (f64, f64, usize, usize) {
        action(Action::Metrics).unwrap_or_default()
    }
    fn trace_frame_tree(&self, id: u64) -> Result<(), String> {
        action(Action::TraceFrames(id))
    }
    fn observe_metrics(&self, o: Option<performance::Timeline>) -> bool {
        TIMELINE.set(o);
        true
    }
}

pub(super) fn remote(p: Primitive) -> runtime::RemoteValue {
    use runtime::RemoteValue as R;
    use Primitive::*;
    match p {
        Undefined => R::Undefined,
        Null => R::Null,
        Number(n) => R::Number(n),
        Boolean(b) => R::Boolean(b),
        String(s) => R::String(s),
        Function => R::Function,
        Object | Preview(..) => R::Object,
    }
}
fn lease(id: u64) -> Rc<Lease> {
    Rc::new(Lease(id))
}
impl runtime::Access<Rc<Lease>> for Engines {
    fn evaluate(
        &mut self,
        source: &str,
        url: &str,
        wait: bool,
    ) -> Result<runtime::Evaluation<Rc<Lease>>, String> {
        Ok(
            match action(Action::Evaluate(source.into(), url.into(), wait))? {
                wire::Evaluation::Value(id) => runtime::Evaluation::Value(lease(id)),
                wire::Evaluation::Exception(message, line, column, url, stack) => {
                    runtime::Evaluation::Exception {
                        message,
                        line,
                        column,
                        url,
                        stack,
                    }
                }
            },
        )
    }
    fn value(&self, h: &Rc<Lease>) -> Result<runtime::RemoteValue, String> {
        action(Action::Value(h.0)).map(remote)
    }
    fn json(&self, h: &Rc<Lease>) -> Result<String, String> {
        action(Action::Json(h.0))
    }
    fn promise(&self, h: &Rc<Lease>) -> Result<runtime::Promise<Rc<Lease>>, String> {
        Ok(match action(Action::Promise(h.0))? {
            wire::Promise::Settled(id, rejected) => runtime::Promise::Settled {
                value: lease(id),
                rejected,
            },
            wire::Promise::Pending => runtime::Promise::Pending,
            wire::Promise::Other => runtime::Promise::Other,
        })
    }
    fn properties(
        &self,
        h: &Rc<Lease>,
        limit: usize,
    ) -> Result<
        runtime::Properties<impl ExactSizeIterator<Item = runtime::Property<Rc<Lease>>>>,
        String,
    > {
        let (array_length, entries): wire::Properties = action(Action::Properties(h.0, limit))?;
        Ok(runtime::Properties {
            array_length,
            entries: entries
                .into_iter()
                .map(|(name, id, writable, configurable)| runtime::Property {
                    name,
                    value: id.map(lease),
                    writable,
                    configurable,
                }),
        })
    }
}
