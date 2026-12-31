//! Execute a single inspection task on the live document sequence. No DOM,
//! script object or reference to an engine ever leaves its owner thread.
use super::{observations::Feed, DocumentCommand, Domain, Inspector};
use browser::Page;
use browser_inspection::wire::{
    self, encode, Action, Handle, Kind, Metric, Node, Primitive, Probe,
};
use dom::{
    dom_mutation::{DOMMutation, DOMMutationType as Mutation},
    DOMNodeType as Type, Document,
};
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
pub(crate) struct DocumentTools {
    values: RefCell<HashMap<u64, (Weak<Feed>, JavaScriptValue)>>,
    observing: Cell<bool>,
}
impl DocumentTools {
    pub fn document_updated(&self, i: &Inspector) {
        self.values.borrow_mut().clear();
        self.observing.set(false);
        i.push(Probe::Commit);
    }
    pub fn after_task(&self, page: &mut Page, i: &Arc<Inspector>, content: bool) {
        if !content {
            return;
        }
        self.values
            .borrow_mut()
            .retain(|_, (owner, _)| owner.strong_count() > 0);
        let active = i.enabled(Domain::Metrics);
        if active == self.observing.get() {
            return;
        }
        if !active {
            page.ObserveMetrics(None);
            self.observing.set(false);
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
        self.observing.set(installed)
    }

    pub fn serve(&self, page: &mut Page, command: DocumentCommand) {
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
            self.values.borrow_mut().insert(id, (owner.clone(), value));
            id
        };
        let value = |id: u64| {
            self.values
                .borrow()
                .get(&id)
                .filter(|(o, _)| o.ptr_eq(owner))
                .map(|(_, v)| v.clone())
                .ok_or("Execution context was destroyed")
        };
        let resolve = |h: Handle| {
            let document = page.Document();
            let doc = document.GetDocument();
            index(doc, h).map(|i| doc.NodeHandle(i))
        };
        let decl = |d: browser::page::inspector::CSSDeclaration| (d.property, d.value, d.important);
        Ok(match op {
            Action::Root => {
                let doc = page.Document();
                let d = doc.GetDocument();
                encode(&handle(d.NodeHandle(d.Root())))
            }
            Action::Node(h) => {
                let doc = page.Document();
                let d = doc.GetDocument();
                encode(&node(d, index(d, h)?))
            }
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
                super::super::edit(page, n, e)?;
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
                let mut values = self.values.borrow_mut();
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
fn index(doc: &Document, (arena, id): Handle) -> Result<usize, String> {
    doc.FindNodeById(id)
        .filter(|_| doc.ArenaId() == arena)
        .ok_or_else(|| "Stale node".into())
}
fn node(doc: &Document, index: usize) -> Node {
    let n = doc.Node(index);
    let kind = match n.Type() {
        Type::kElement => Kind::Element,
        Type::kText => Kind::Text,
        Type::kDocument => Kind::Document,
        Type::kComment => Kind::Comment,
        Type::kDocumentType => Kind::DocumentType,
        Type::kDocumentFragment => Kind::Fragment,
        Type::kProcessingInstruction => Kind::ProcessingInstruction,
    };
    let mut attributes = Vec::new();
    if matches!(kind, Kind::Element) {
        for a in n.Attributes() {
            attributes.push(if a.prefix.is_empty() {
                a.local_name.to_string()
            } else {
                format!("{}:{}", a.prefix, a.local_name)
            });
            attributes.push(a.value.to_string());
        }
    }
    Node {
        id: n.Id(),
        parent: n.Parent().map(|i| doc.Node(i).Id()),
        kind,
        name: n.Name().into(),
        value: n.Data().into(),
        attributes,
        html: n.Type() == Type::kElement
            && n.Namespace() == dom::DOMNamespace::kHTML
            && doc.IsInHTMLDocument(index),
        children: n.Children().iter().map(|&i| doc.Node(i).Id()).collect(),
    }
}

pub(crate) fn mutation(_tools: &DocumentTools, i: &Inspector, doc: &Document, m: &DOMMutation) {
    use wire::Change;
    let Some(idx) = doc.FindNodeById(m.target_node_id) else {
        return;
    };
    let n = doc.Node(idx);
    let change = match m.mutation_type {
        Mutation::kSetAttribute | Mutation::kRemoveAttribute => Change::Attribute(
            m.name.clone(),
            n.FindAttribute(&m.name).map(|a| a.value.to_string()),
        ),
        Mutation::kAppendChild | Mutation::kInsertBefore => {
            let Some(child) = doc.FindNodeById(m.child_node_id) else {
                return;
            };
            let Some(pos) = n.Children().iter().position(|&j| j == child) else {
                return;
            };
            Change::Inserted(
                Box::new(node(doc, child)),
                pos.checked_sub(1).map(|j| doc.Node(n.Children()[j]).Id()),
            )
        }
        Mutation::kRemoveChild => Change::Removed(m.child_node_id),
        Mutation::kReplaceCharacterData | Mutation::kSetTextContent if n.Type() == Type::kText => {
            Change::Text(n.Data().into())
        }
        Mutation::kSetTextContent | Mutation::kSetInnerHTML | Mutation::kReplaceChild => {
            Change::Count(n.Children().len())
        }
        _ => return,
    };
    i.push(Probe::Mutation(handle(doc.NodeHandle(idx)), change))
}
