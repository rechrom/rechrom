//! RemoteObject encoding shared by Runtime.evaluate and console notifications.
use serde_json::{json, Value};
mod evaluation;
pub(crate) use evaluation::RuntimeAgent;
pub use evaluation::{Access, Evaluation, Promise, Properties, Property};

const PREVIEW_LIMIT: usize = 5;

/// The embedder supplies primitive values or already captured console entries.
/// Encoding and truncating nested previews are Runtime agent responsibilities.
pub enum ConsoleArgument<T> {
    Value(RemoteValue),
    Preview {
        length: Option<u32>,
        entries: Vec<(String, Option<T>)>,
    },
}

fn encode_console<T>(arg: T, project: fn(T) -> ConsoleArgument<T>) -> Value {
    match project(arg) {
        ConsoleArgument::Value(value) => value.encode(),
        ConsoleArgument::Preview { length, entries } => {
            let overflow = entries.len() > PREVIEW_LIMIT;
            let properties = entries
                .into_iter()
                .take(PREVIEW_LIMIT)
                .map(|(name, value)| {
                    preview_property(name, value.map(|item| encode_console(item, project)))
                })
                .collect();
            let mut value = RemoteValue::Object.encode();
            attach_preview(&mut value, length, properties, overflow);
            value
        }
    }
}

impl crate::Inspector {
    /// Console source lines are one-based, source columns are zero-based.
    pub fn console<T>(
        &self,
        method: &str,
        args: Vec<T>,
        source: Option<(&str, usize, usize)>,
        project: fn(T) -> ConsoleArgument<T>,
    ) {
        let args = args
            .into_iter()
            .map(|arg| encode_console(arg, project))
            .collect();
        let source = source.map(|(url, line, column)| (url, line.saturating_sub(1), column));
        self.report_console(method, args, source);
    }
}

pub enum RemoteValue {
    Undefined,
    Null,
    Boolean(bool),
    Number(f64),
    String(String),
    Object,
    Function,
}
impl RemoteValue {
    pub fn encode(self) -> Value {
        match self {
            Self::Undefined => json!({"type":"undefined"}),
            Self::Null => json!({"type":"object","subtype":"null","value":null}),
            Self::Boolean(v) => json!({"type":"boolean","value":v}),
            Self::Number(n) => remote_number(n),
            Self::String(s) => json!({"type":"string","value":s}),
            Self::Object => json!({"type":"object","description":"Object"}),
            Self::Function => json!({"type":"function","description":"Function"}),
        }
    }
    pub fn result(self) -> Value {
        json!({"result":self.encode()})
    }
}
/// The console delegate and Runtime.evaluate expose the same CDP ObjectPreview.
pub fn attach_preview(
    object: &mut Value,
    array_length: Option<u32>,
    properties: Vec<Value>,
    overflow: bool,
) {
    if let Some(length) = array_length {
        object["subtype"] = "array".into();
        object["className"] = "Array".into();
        object["description"] = format!("Array({length})").into();
    }
    let mut preview = json!({
        "type": object["type"], "description": object["description"],
        "properties": properties, "overflow": overflow
    });
    if let Some(subtype) = object.get("subtype") {
        preview["subtype"] = subtype.clone();
    }
    object["preview"] = preview;
}

pub fn preview_property(name: String, value: Option<Value>) -> Value {
    let Some(mut v) = value else {
        return json!({"name":name,"type":"accessor"});
    };
    let mut property = json!({"name":name,"type":v["type"]});
    if let Some(subtype) = v.get("subtype") {
        property["subtype"] = subtype.clone();
    }
    if let Some(text) = v
        .get("value")
        .or_else(|| v.get("unserializableValue"))
        .or_else(|| v.get("description"))
    {
        property["value"] = text
            .as_str()
            .map(|s| s.chars().take(100).collect::<String>())
            .unwrap_or_else(|| match text.as_f64() {
                Some(number) => number.to_string(),
                None => text.to_string(),
            })
            .into();
    }
    if let Some(preview) = v.get_mut("preview") {
        property["valuePreview"] = preview.take();
    }
    property
}
pub fn exception_details(
    message: &str,
    line: usize,
    column: usize,
    url: &str,
    stack: &str,
) -> Value {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let frames:Vec<_>=stack.lines().take(48).filter_map(|entry|{
        let entry=entry.trim().strip_prefix("at ")?.trim_end_matches(')');
        let (name,location)=entry.rsplit_once(" (").unwrap_or(("",entry));
        let mut parts=location.rsplitn(3,':');
        let column=parts.next()?.parse::<usize>().ok()?.saturating_sub(1);
        let line=parts.next()?.parse::<usize>().ok()?.saturating_sub(1);
        Some(json!({"functionName":name,"scriptId":"0","url":parts.next()?,"lineNumber":line,"columnNumber":column}))
    }).collect();
    let mut details = json!({"exceptionId":NEXT.fetch_add(1, Ordering::Relaxed),"text":"Uncaught",
        "exception":{"type":"object","subtype":"error","description":message},
        "url":url,"lineNumber":line,"columnNumber":column});
    if !frames.is_empty() {
        details["stackTrace"] = json!({"callFrames":frames});
    }
    details
}
fn remote_number(n: f64) -> serde_json::Value {
    if n.is_finite() && n.to_bits() != (-0.0f64).to_bits() {
        return json!({"type":"number","value":n});
    }
    let text = if n.is_nan() {
        "NaN"
    } else if n == 0.0 {
        "-0"
    } else if n.is_sign_negative() {
        "-Infinity"
    } else {
        "Infinity"
    };
    json!({"type":"number","unserializableValue":text,"description":text})
}

pub type Completion = std::sync::mpsc::Sender<Result<Value, String>>;
#[derive(Clone)]
pub enum Command {
    Evaluate {
        expression: String,
        group: String,
        preview: bool,
        by_value: bool,
        wait: Option<Completion>,
    },
    Await {
        id: u64,
        preview: bool,
        by_value: bool,
        wait: Completion,
    },
    Properties {
        id: u64,
        preview: bool,
    },
    Release(u64),
    ReleaseGroup(String),
    Detach,
}
/// Only the document owner ever sees H. Handles cannot be reused across
/// sessions, navigation, or eviction, even if a VM reuses an address.
pub struct Objects<H>(std::collections::VecDeque<(u64, u64, String, H)>);
impl<H> Default for Objects<H> {
    fn default() -> Self {
        Self(Default::default())
    }
}
impl<H: Clone> Objects<H> {
    pub fn bind(&mut self, session: u64, group: &str, handle: H) -> String {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        if self.0.len() >= 1024 {
            self.0.pop_front();
        }
        self.0.push_back((session, id, group.into(), handle));
        id.to_string()
    }
    pub fn resolve(&self, session: u64, id: u64) -> Result<(String, H), String> {
        self.0
            .iter()
            .find(|(s, i, _, _)| (*s, *i) == (session, id))
            .map(|(_, _, g, h)| (g.clone(), h.clone()))
            .ok_or_else(|| "Could not find object with given id".into())
    }
    pub fn release(&mut self, session: u64, command: &Command) {
        self.0.retain(|(s, i, g, _)| {
            *s != session
                || match command {
                    Command::Release(id) => i != id,
                    Command::ReleaseGroup(group) => g != group,
                    Command::Detach => false,
                    _ => true,
                }
        });
    }
}
pub(crate) fn parse(
    method: &str,
    params: &Value,
    wait: Option<Completion>,
) -> Result<Command, String> {
    let id = || {
        params["objectId"]
            .as_str()
            .and_then(|v| v.parse().ok())
            .ok_or("Expected objectId")
    };
    let preview = params["generatePreview"] == true;
    let group = || {
        params["objectGroup"]
            .as_str()
            .filter(|s| s.len() <= 256)
            .ok_or("Expected objectGroup")
    };
    Ok(match method {
        "Runtime.evaluate" => Command::Evaluate {
            expression: params["expression"]
                .as_str()
                .ok_or("Expected expression")?
                .into(),
            group: if params.get("objectGroup").is_some() {
                group()?.into()
            } else {
                String::new()
            },
            preview,
            by_value: params["returnByValue"] == true,
            wait,
        },
        "Runtime.awaitPromise" => Command::Await {
            id: params["promiseObjectId"]
                .as_str()
                .and_then(|s| s.parse().ok())
                .ok_or("Expected promiseObjectId")?,
            preview,
            by_value: params["returnByValue"] == true,
            wait: wait.ok_or("Missing continuation")?,
        },
        "Runtime.getProperties" => Command::Properties { id: id()?, preview },
        "Runtime.releaseObject" => Command::Release(id()?),
        "Runtime.releaseObjectGroup" => Command::ReleaseGroup(group()?.into()),
        _ => return Err(format!("Unknown method: {method}")),
    })
}
