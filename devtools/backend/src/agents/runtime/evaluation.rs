//! Runtime object ids and promise continuations belong to the document
//! sequence. Evaluation can re-enter the embedder and invalidate bindings.
use crate::runtime::{self, Command, Objects, RemoteValue as Remote};
use serde_json::{json, Value};
use std::cell::RefCell;

pub enum Promise<V> {
    Other,
    Pending,
    Settled { value: V, rejected: bool },
}

pub enum Evaluation<V> {
    Value(V),
    Exception {
        message: String,
        line: usize,
        column: usize,
        url: String,
        stack: String,
    },
}

pub struct Property<V> {
    pub name: String,
    pub value: Option<V>,
    pub writable: bool,
    pub configurable: bool,
}

pub struct Properties<I> {
    pub array_length: Option<u32>,
    pub entries: I,
}

// Kept: runtime embedder access, impl in browser_app. Return own properties
// without invoking accessors. Exception locations are one-based.
pub trait Access<V> {
    fn evaluate(
        &mut self,
        source: &str,
        url: &str,
        await_promise: bool,
    ) -> Result<Evaluation<V>, String>;
    fn value(&self, handle: &V) -> Result<Remote, String>;
    fn json(&self, handle: &V) -> Result<String, String>;
    fn promise(&self, handle: &V) -> Result<Promise<V>, String>;
    fn properties(
        &self,
        handle: &V,
        limit: usize,
    ) -> Result<Properties<impl ExactSizeIterator<Item = Property<V>>>, String>;
}

pub(crate) struct RuntimeAgent<V> {
    objects: RefCell<Objects<V>>,
    pending: RefCell<Vec<Pending<V>>>,
}
impl<V> Default for RuntimeAgent<V> {
    fn default() -> Self {
        Self {
            objects: RefCell::default(),
            pending: RefCell::default(),
        }
    }
}

struct Scope<'a, R, V> {
    page: &'a R,
    objects: &'a RefCell<Objects<V>>,
    session: u64,
    group: &'a str,
    preview: bool,
}
impl<R: Access<V>, V: Clone> Scope<'_, R, V> {
    fn wrap(&self, handle: V) -> Result<Value, String> {
        let value = self.page.value(&handle)?;
        let object = matches!(value, Remote::Object | Remote::Function);
        let mut result = value.encode();
        if !object {
            return Ok(result);
        }
        if self.preview {
            if let Ok(props) = self.page.properties(&handle, super::PREVIEW_LIMIT + 1) {
                let overflow = props.entries.len() > super::PREVIEW_LIMIT;
                let mut properties = Vec::new();
                for prop in props.entries.take(super::PREVIEW_LIMIT) {
                    let value = prop
                        .value
                        .map(|child| self.page.value(&child).map(Remote::encode))
                        .transpose()?;
                    let v = runtime::preview_property(prop.name, value);
                    properties.push(v);
                }
                runtime::attach_preview(&mut result, props.array_length, properties, overflow);
            }
        }
        result["objectId"] = self
            .objects
            .borrow_mut()
            .bind(self.session, self.group, handle)
            .into();
        Ok(result)
    }
}

struct Pending<V> {
    session: u64,
    value: V,
    group: String,
    preview: bool,
    by_value: bool,
    reply: runtime::Completion,
}

impl<R: Access<V>, V: Clone> Scope<'_, R, V> {
    fn result(&self, value: V, by_value: bool, rejected: bool) -> Result<Value, String> {
        if rejected {
            let reason = self.wrap(value)?;
            let mut details = runtime::exception_details("Uncaught (in promise)", 0, 0, "", "");
            details["text"] = "Uncaught (in promise)".into();
            details["exception"] = reason.clone();
            return Ok(json!({"result":reason,"exceptionDetails":details}));
        }
        if by_value && matches!(self.page.value(&value)?, Remote::Object | Remote::Function) {
            let serialized = self.page.json(&value)?;
            let value: Value = serde_json::from_str(&serialized).map_err(|e| e.to_string())?;
            let mut result = json!({"type":"object"});
            if value.is_array() {
                result["subtype"] = "array".into();
            }
            result["value"] = value;
            return Ok(json!({"result":result}));
        }
        Ok(json!({"result":self.wrap(value)?}))
    }
}

impl<V: Clone> Pending<V> {
    fn poll(
        &self,
        page: &impl Access<V>,
        objects: &RefCell<Objects<V>>,
        strict: bool,
    ) -> Result<Option<Value>, String> {
        use Promise::*;
        let (value, rejected) = match page.promise(&self.value)? {
            Pending => return Ok(None),
            Other if strict => return Err("Could not find promise with given id".into()),
            Other => (self.value.clone(), false),
            Settled { value, rejected } => (value, rejected),
        };
        let scope = Scope {
            page,
            objects,
            session: self.session,
            group: &self.group,
            preview: self.preview,
        };
        scope.result(value, self.by_value, rejected).map(Some)
    }
}

// Settle on the document sequence after a task. Waiting does not hold up
// the session thread, post timer tasks, or keep a detached realm alive.
impl<V: Clone> RuntimeAgent<V> {
    pub(crate) fn clear(&self) {
        self.pending.borrow_mut().clear();
        self.objects.replace(Default::default());
    }
    pub(crate) fn complete(&self, page: &impl Access<V>) {
        let Self { objects, pending } = self;
        if pending.borrow().is_empty() {
            return;
        }
        let work = std::mem::take(&mut *pending.borrow_mut());
        for item in work {
            match item.poll(page, objects, true).transpose() {
                Some(result) => {
                    let _ = item.reply.send(result);
                }
                None => pending.borrow_mut().push(item),
            }
        }
    }

    pub(crate) fn dispatch<R: Access<V>>(
        &self,
        page: &mut R,
        session: u64,
        command: Command,
    ) -> Result<Value, String> {
        let Self { objects, pending } = self;
        let wait_for = |page: &R, item: Pending<V>, strict| {
            if let Some(response) = item.poll(page, objects, strict)? {
                return Ok(response);
            }
            pending.borrow_mut().push(item);
            Ok(Value::Null)
        };
        match command {
            Command::Await {
                id,
                preview,
                by_value,
                wait,
            } => {
                let (group, value) = objects.borrow().resolve(session, id)?;
                wait_for(
                    page,
                    Pending {
                        session,
                        value,
                        group,
                        preview,
                        by_value,
                        reply: wait,
                    },
                    true,
                )
            }
            Command::Evaluate {
                expression,
                group,
                preview,
                by_value,
                wait,
            } => {
                let value = match page.evaluate(
                    &expression,
                    "devtools:Runtime.evaluate",
                    wait.is_some(),
                )? {
                    Evaluation::Value(value) => value,
                    Evaluation::Exception {
                        message,
                        line,
                        column,
                        url,
                        stack,
                    } => {
                        let details = runtime::exception_details(
                            &message,
                            line.saturating_sub(1),
                            column.saturating_sub(1),
                            &url,
                            &stack,
                        );
                        return Ok(
                            json!({"result":details["exception"],"exceptionDetails":details}),
                        );
                    }
                };
                if let Some(reply) = wait {
                    return wait_for(
                        page,
                        Pending {
                            session,
                            value,
                            group,
                            preview,
                            by_value,
                            reply,
                        },
                        false,
                    );
                }
                Scope {
                    page,
                    objects,
                    session,
                    group: &group,
                    preview,
                }
                .result(value, by_value, false)
            }
            Command::Properties { id, preview } => {
                let (group, handle) = objects.borrow().resolve(session, id)?;
                let scope = Scope {
                    page,
                    objects,
                    session,
                    group: &group,
                    preview,
                };
                let props = page.properties(&handle, 513)?.entries;
                if props.len() > 512 {
                    return Err("Too many properties".into());
                }
                let mut result = Vec::with_capacity(props.len());
                for p in props {
                    let mut entry = json!({"name":p.name,"enumerable":true,"configurable":p.configurable,"isOwn":true});
                    if let Some(value) = p.value {
                        entry["value"] = scope.wrap(value)?;
                        entry["writable"] = p.writable.into();
                    }
                    result.push(entry);
                }
                Ok(json!({"result":result}))
            }
            _ => {
                if matches!(command, Command::Detach) {
                    pending.borrow_mut().retain(|item| item.session != session);
                }
                objects.borrow_mut().release(session, &command);
                Ok(json!({}))
            }
        }
    }
}
