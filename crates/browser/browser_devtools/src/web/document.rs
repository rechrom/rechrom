//! Execute a single inspection task on the live document sequence. No DOM,
//! script object or reference to an engine ever leaves its owner thread.
use super::{observations::Feed, DocumentCommand, Domain};
use crate::{page::declaration, runtime, DocumentTools};
use browser::page::inspector::{InspectorChange, InspectorTree};
use browser::Page;
use browser_inspection::wire::{self, encode, Action, Handle, Node, Probe};
use javascript::javascript_runtime::JavaScriptValue;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc, Arc, Weak,
    },
    time::Duration,
};

pub(crate) struct Call {
    pub owner: Weak<Feed>,
    pub action: Action,
    pub reply: mpsc::Sender<Result<Vec<u8>, String>>,
}

#[derive(Default)]
pub(crate) struct Agents {
    values: RefCell<HashMap<u64, (Weak<Feed>, JavaScriptValue)>>,
    observing: Cell<bool>,
}
impl DocumentTools {
    pub(crate) fn document_updated(&self) {
        self.agents.values.borrow_mut().clear();
        self.agents.observing.set(false);
        self.inspector.push(Probe::Commit);
    }
    pub fn after_task(&self, page: &mut Page) {
        let i = &self.inspector;
        self.agents.values.borrow_mut().retain(|_, (owner, _)| owner.strong_count() > 0);
        let active = i.enabled(Domain::Metrics);
        if active == self.agents.observing.get() {
            return;
        }
        if !active {
            page.ObserveMetrics(None);
            self.agents.observing.set(false);
            return;
        }
        let target = Arc::downgrade(i);
        let installed = page.ObserveMetrics(Some(Rc::new(move |e| {
            let Some(i) = target.upgrade() else { return };
            let Some(metric) = crate::page::metric(e) else { return };
            i.push(Probe::Metric(e.entryType().into(), e.name().into(), e.startTime(), metric.into_owned()));
        })));
        self.agents.observing.set(installed)
    }

    pub(crate) fn serve(&self, page: &mut Page, command: DocumentCommand) {
        let rx = command.lock().unwrap();
        while let Ok(call) = rx.recv_timeout(Duration::from_secs(2)) {
            if call.reply.send(self.apply(page, &call.owner, call.action)).is_err() {
                break;
            }
        }
    }
    fn apply(&self, page: &mut Page, owner: &Weak<Feed>, op: Action) -> Result<Vec<u8>, String> {
        let bind = |value: JavaScriptValue| {
            static NEXT: AtomicU64 = AtomicU64::new(1);
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            self.agents.values.borrow_mut().insert(id, (owner.clone(), value));
            id
        };
        let value = |id: u64| {
            self.agents
                .values
                .borrow()
                .get(&id)
                .filter(|(o, _)| o.ptr_eq(owner))
                .map(|(_, v)| v.clone())
                .ok_or("Execution context was destroyed")
        };
        let resolve = |h: Handle| page.InspectTree(|tree| tree.resolve(h).map(|i| tree.handle(i)));
        Ok(match op {
            Action::Root => page.InspectTree(|tree| encode(&handle(tree.handle(tree.root())))),
            Action::Node(h) => page.InspectTree(|tree| tree.resolve(h).map(|i| encode(&node(tree, i))))?,
            Action::Hit(x, y) => encode(&page.InspectorHitTest(x, y)),
            Action::Quads(h) => encode(&page.InspectorQuads(resolve(h)?)?),
            Action::Query(h, s) => {
                encode(&page.InspectorQuery(resolve(h)?, &s)?.into_iter().map(handle).collect::<Vec<_>>())
            }
            Action::Outer(h) => encode(&page.InspectorOuterHTML(resolve(h)?)?),
            Action::Edit(h, e) => {
                let n = resolve(h)?;
                crate::page::edit(page, n, e)?;
                vec![]
            }
            Action::Sheet(id) => encode(&page.InspectorSheetText(id)?),
            Action::Style(id, range, text) => {
                let (props, src) = page.InspectorSetStyle(id, range, &text)?;
                encode(&(props.into_iter().map(declaration).collect::<Vec<_>>(), src))
            }
            Action::Computed(h) => encode(&page.InspectorComputedStyle(resolve(h)?)?),
            Action::Matched(h) => {
                let m = page.InspectorMatchedStyles(resolve(h)?)?;
                let result: wire::Rules = (
                    m.inline.into_iter().map(declaration).collect(),
                    m.rules
                        .into_iter()
                        .map(|(s, d, r)| (s, d.into_iter().map(declaration).collect(), r))
                        .collect(),
                );
                encode(&result)
            }
            Action::Metrics => encode(&page.InspectorMetrics()),
            Action::TraceFrames(id) => encode(&crate::page::trace_frame_tree(page, id)?),
            Action::Evaluate(source, url, wait) => {
                encode(&runtime::evaluate(page, &source, &url, wait, bind)?)
            }
            Action::Value(id) => encode(&runtime::value(page, value(id)?)?),
            Action::Promise(id) => encode(&runtime::promise(page, &value(id)?, bind)?),
            Action::Json(id) => encode(&page.InspectorJSON(&value(id)?)?),
            Action::Properties(id, limit) => {
                let props = runtime::properties(page, &value(id)?, limit, bind)?;
                encode(&browser_inspection::runtime::Properties {
                    array_length: props.array_length,
                    entries: props.entries.collect::<Vec<_>>(),
                })
            }
            Action::Release(ids) => {
                let mut values = self.agents.values.borrow_mut();
                for id in ids {
                    if values.get(&id).is_some_and(|(o, _)| o.ptr_eq(owner)) {
                        values.remove(&id);
                    }
                }
                vec![]
            }
        })
    }
}
fn handle(n: dom::Node) -> Handle {
    (n.ArenaId(), n.Id())
}
fn node(tree: InspectorTree<'_>, index: usize) -> Node {
    let n = tree.node(index);
    Node {
        id: n.id,
        parent: tree.parent(index).map(|i| tree.handle(i).Id()),
        kind: n.kind,
        name: n.name.into(),
        value: n.value.into(),
        attributes: browser_inspection::dom::attributes(n.attributes()),
        html: n.html,
        children: n.children.iter().map(|&i| tree.handle(i).Id()).collect(),
    }
}

pub(crate) fn mutation(
    tools: &DocumentTools,
    tree: InspectorTree<'_>,
    idx: usize,
    event: InspectorChange<'_>,
) {
    use wire::Change;
    let change = match event {
        InspectorChange::Attribute(name, value) => Change::Attribute(name.into(), value.map(str::to_owned)),
        InspectorChange::Inserted { child, previous } => {
            Change::Inserted(Box::new(node(tree, child)), previous.map(|j| tree.handle(j).Id()))
        }
        InspectorChange::Removed(id) => Change::Removed(id),
        InspectorChange::Text(text) => Change::Text(text.into()),
        InspectorChange::Count(count) => Change::Count(count),
    };
    tools.inspector.push(Probe::Mutation(handle(tree.handle(idx)), change))
}
