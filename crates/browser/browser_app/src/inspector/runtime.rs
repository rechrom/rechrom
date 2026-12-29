//! The document thread owns every QuickJS handle, including child properties.
use browser::Page;
use devtools_backend::runtime::{self, Command, RemoteValue as Remote};
use javascript::javascript_runtime::{HostValue, JavaScriptValue};
use serde_json::{json, Value};
use std::cell::RefCell;
pub(super) type Objects = runtime::Objects<JavaScriptValue>;

fn remote(page: &Page, value: &JavaScriptValue) -> Result<Remote, String> {
    Ok(
        match page
            .InspectorValue(value.clone())
            .map_err(|e| e.to_string())?
        {
            HostValue::Undefined(_) => Remote::Undefined,
            HostValue::Null(_) => Remote::Null,
            HostValue::String(s) => Remote::String(s),
            HostValue::String16(s) => Remote::String(String::from_utf16_lossy(&s)),
            HostValue::Boolean(b) => Remote::Boolean(b),
            HostValue::Number(n) => Remote::Number(n),
            HostValue::JavaScriptFunction(_) => Remote::Function,
            _ => Remote::Object,
        },
    )
}

struct Scope<'a> {
    page: &'a Page,
    objects: &'a RefCell<Objects>,
    session: u64,
    group: &'a str,
    preview: bool,
}
impl Scope<'_> {
    fn wrap(&self, handle: JavaScriptValue) -> Result<Value, String> {
        let value = remote(self.page, &handle)?;
        let object = matches!(value, Remote::Object | Remote::Function);
        let mut result = value.encode();
        if !object {
            return Ok(result);
        }
        if self.preview {
            if let Ok(props) = self.page.InspectorProperties(&handle, 6) {
                let overflow = props.len() > 5;
                let mut properties = Vec::new();
                for prop in props.into_iter().take(5) {
                    let value = prop
                        .value
                        .map(|child| remote(self.page, &child).map(Remote::encode))
                        .transpose()?;
                    let v = runtime::preview_property(prop.name, value);
                    properties.push(v);
                }
                result["preview"] = json!({"type":result["type"],"description":result["description"],"overflow":overflow,"properties":properties});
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

pub(super) struct Pending {
    session: u64,
    value: JavaScriptValue,
    group: String,
    preview: bool,
    by_value: bool,
    reply: runtime::Completion,
}

impl Scope<'_> {
    fn result(
        &self,
        value: JavaScriptValue,
        by_value: bool,
        rejected: bool,
    ) -> Result<Value, String> {
        if rejected {
            let reason = self.wrap(value)?;
            let mut details = runtime::exception_details("Uncaught (in promise)", 0, 0, "", "");
            details["text"] = "Uncaught (in promise)".into();
            details["exception"] = reason.clone();
            return Ok(json!({"result":reason,"exceptionDetails":details}));
        }
        if by_value
            && matches!(
                remote(self.page, &value)?,
                Remote::Object | Remote::Function
            )
        {
            let serialized = self.page.InspectorJSON(&value)?;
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

impl Pending {
    fn poll(
        &self,
        page: &Page,
        objects: &RefCell<Objects>,
        strict: bool,
    ) -> Result<Option<Value>, String> {
        use javascript::javascript_runtime::InspectorPromise::*;
        let (value, rejected) = match page.InspectorPromise(&self.value)? {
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
pub(super) fn complete(page: &Page, objects: &RefCell<Objects>, pending: &RefCell<Vec<Pending>>) {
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

pub(super) fn dispatch(
    page: &mut Page,
    objects: &RefCell<Objects>,
    pending: &RefCell<Vec<Pending>>,
    session: u64,
    command: Command,
) -> Result<Value, String> {
    let wait_for = |page: &Page, item: Pending, strict| {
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
            let c = page
                .EvaluateForInspector(&expression, "devtools:Runtime.evaluate", wait.is_some())
                .map_err(|e| e.to_string())?;
            if let Some(e) = c.exception {
                let details = runtime::exception_details(
                    &e.message,
                    e.line.saturating_sub(1),
                    e.column.saturating_sub(1),
                    &e.source_name,
                    &e.stack,
                );
                return Ok(json!({"result":details["exception"],"exceptionDetails":details}));
            }
            if let Some(reply) = wait {
                return wait_for(
                    page,
                    Pending {
                        session,
                        value: c.value,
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
            .result(c.value, by_value, false)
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
            let props = page.InspectorProperties(&handle, 513)?;
            if props.len() > 512 {
                return Err("Too many properties".into());
            }
            let mut result = Vec::new();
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
