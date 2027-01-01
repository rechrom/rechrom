//! Execute a single inspection task on the live document sequence. No DOM,
//! script object or reference to an engine ever leaves its owner thread.
use super::{observations::Feed, DocumentCommand, Domain, Inspector};
use browser::Page;
use crate::DocumentTools;
use browser_inspection::wire::{
    self, encode, Action, Handle, Metric, Node, Primitive, Probe,
};
use browser::page::inspector::{InspectorChange, InspectorTree};
use dom::dom_mutation::DOMMutation;
use javascript::javascript_runtime::{HostValue, InspectorPromise, JavaScriptValue};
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
    pub fn document_updated(&self, i: &Inspector) {
        self.agents.values.borrow_mut().clear();
        self.agents.observing.set(false);
        i.push(Probe::Commit);
    }
    pub fn after_task(&self, page: &mut Page, i: &Arc<Inspector>) {
        self.agents.values
            .borrow_mut()
            .retain(|_, (owner, _)| owner.strong_count() > 0);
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
            let metric = if let Some(p) = e.LargestContentfulPaint() {
                Metric::Paint(
                    p.render_time,
                    p.load_time,
                    p.size,
                    p.url.clone(),
                    p.id.clone(),
                    p.element.as_ref().map(|n| n.id),
                )
            } else if let Some(s) = e.LayoutShift() {
                Metric::Shift(
                    s.value,
                    s.had_recent_input,
                    s.last_input_time,
                    s.sources
                        .iter()
                        .map(|s| {
                            let p = &s.previous_rect;
                            let c = &s.current_rect;
                            (
                                s.node.as_ref().map(|n| n.id),
                                [p.x, p.y, p.width, p.height],
                                [c.x, c.y, c.width, c.height],
                            )
                        })
                        .collect(),
                )
            } else if let Some(t) = e.EventTiming() {
                Metric::Event(
                    t.interaction_id,
                    e.duration(),
                    t.processing_start,
                    t.processing_end,
                )
            } else {
                return;
            };
            i.push(Probe::Metric(
                e.entryType().into(),
                e.name().into(),
                e.startTime(),
                metric,
            ));
        })));
        self.agents.observing.set(installed)
    }

    pub(crate) fn serve(&self, page: &mut Page, command: DocumentCommand) {
        let rx = command.lock().unwrap();
        while let Ok(call) = rx.recv_timeout(Duration::from_secs(2)) {
            if call
                .reply
                .send(self.apply(page, &call.owner, call.action))
                .is_err()
            {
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
            self.agents.values
                .borrow()
                .get(&id)
                .filter(|(o, _)| o.ptr_eq(owner))
                .map(|(_, v)| v.clone())
                .ok_or("Execution context was destroyed")
        };
        let resolve = |h: Handle| page.InspectTree(|tree| tree.resolve(h).map(|i| tree.handle(i)));
        let decl = |d: browser::page::inspector::CSSDeclaration| (d.property, d.value, d.important);
        Ok(match op {
            Action::Root => page.InspectTree(|tree| encode(&handle(tree.handle(tree.root())))),
            Action::Node(h) => page.InspectTree(|tree| {
                tree.resolve(h).map(|i| encode(&node(tree, i)))
            })?,
            Action::Hit(x, y) => encode(&page.InspectorHitTest(x, y)),
            Action::Quads(h) => encode(&page.InspectorQuads(resolve(h)?)?),
            Action::Query(h, s) => encode(
                &page
                    .InspectorQuery(resolve(h)?, &s)?
                    .into_iter()
                    .map(handle)
                    .collect::<Vec<_>>(),
            ),
            Action::Outer(h) => encode(&page.InspectorOuterHTML(resolve(h)?)?),
            Action::Edit(h, e) => {
                let n = resolve(h)?;
                crate::page::edit(page, n, e)?;
                vec![]
            }
            Action::Sheet(id) => encode(&page.InspectorSheetText(id)?),
            Action::Style(id, range, text) => {
                let (props, src) = page.InspectorSetStyle(id, range, &text)?;
                encode(&(props.into_iter().map(decl).collect::<Vec<_>>(), src))
            }
            Action::Computed(h) => encode(&page.InspectorComputedStyle(resolve(h)?)?),
            Action::Matched(h) => {
                let m = page.InspectorMatchedStyles(resolve(h)?)?;
                let result: wire::Rules = (
                    m.inline.into_iter().map(decl).collect(),
                    m.rules
                        .into_iter()
                        .map(|(s, d, r)| (s, d.into_iter().map(decl).collect(), r))
                        .collect(),
                );
                encode(&result)
            }
            Action::Metrics => encode(&page.InspectorMetrics()),
            Action::TraceFrames(id) => {
                if browser_tracing::active_recording_id() != id {
                    return Err("Recording has stopped".into());
                }
                page.TraceFrameTree();
                vec![]
            }
            Action::Evaluate(source, url, wait) => {
                let result = page
                    .EvaluateForInspector(&source, &url, wait)
                    .map_err(|e| e.to_string())?;
                encode(&match result.exception {
                    Some(e) => wire::Evaluation::Exception(
                        e.message,
                        e.line,
                        e.column,
                        e.source_name,
                        e.stack,
                    ),
                    None => wire::Evaluation::Value(bind(result.value)),
                })
            }
            Action::Value(id) => encode(&match page
                .InspectorValue(value(id)?)
                .map_err(|e| e.to_string())?
            {
                HostValue::Undefined(_) => Primitive::Undefined,
                HostValue::Null(_) => Primitive::Null,
                HostValue::String(s) => Primitive::String(s),
                HostValue::String16(s) => Primitive::String(String::from_utf16_lossy(&s)),
                HostValue::Number(n) => Primitive::Number(n),
                HostValue::Boolean(b) => Primitive::Boolean(b),
                HostValue::JavaScriptFunction(_) => Primitive::Function,
                _ => Primitive::Object,
            }),
            Action::Promise(id) => encode(&match page.InspectorPromise(&value(id)?)? {
                InspectorPromise::Pending => wire::Promise::Pending,
                InspectorPromise::Other => wire::Promise::Other,
                InspectorPromise::Settled { value, rejected } => {
                    wire::Promise::Settled(bind(value), rejected)
                }
            }),
            Action::Json(id) => encode(&page.InspectorJSON(&value(id)?)?),
            Action::Properties(id, limit) => {
                let p = page.InspectorProperties(&value(id)?, limit)?;
                let props: wire::Properties = (
                    p.array_length,
                    p.entries
                        .into_iter()
                        .map(|p| (p.name, p.value.map(bind), p.writable, p.configurable))
                        .collect(),
                );
                encode(&props)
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
    let mut attributes = Vec::new();
    for (prefix, name, value) in n.attributes() {
        attributes.push(if prefix.is_empty() { name.into() } else { format!("{prefix}:{name}") });
        attributes.push(value.into());
    }
    Node {
        id: n.id,
        parent: tree.parent(index).map(|i| tree.handle(i).Id()),
        kind: n.kind,
        name: n.name.into(),
        value: n.value.into(),
        attributes,
        html: n.html,
        children: n.children.iter().map(|&i| tree.handle(i).Id()).collect(),
    }
}

pub(crate) fn mutation(_tools: &DocumentTools, i: &Inspector, tree: InspectorTree<'_>, m: &DOMMutation) {
    use wire::Change;
    let Some((idx, event)) = tree.change(m) else { return };
    let change = match event {
        InspectorChange::Attribute(name, value) => Change::Attribute(name.into(), value.map(str::to_owned)),
        InspectorChange::Inserted { child, previous } => Change::Inserted(
            Box::new(node(tree, child)), previous.map(|j| tree.handle(j).Id()),
        ),
        InspectorChange::Removed(id) => Change::Removed(id),
        InspectorChange::Text(text) => Change::Text(text.into()),
        InspectorChange::Count(count) => Change::Count(count),
    };
    i.push(Probe::Mutation(handle(tree.handle(idx)), change))
}
