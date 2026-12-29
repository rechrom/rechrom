//! Page and Runtime use the same committed LocalFrame and navigation identities.
use super::network::timestamp;
use crate::{Domain, Inspector};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};

pub struct FrameInfo {
    pub id: u64,
    pub parent: Option<u64>,
    pub url: String,
    pub name: String,
    pub mime: String,
    pub origin: String,
    pub loader: String,
}

impl FrameInfo {
    fn describe(&self) -> Value {
        let (url, fragment) = self.url.split_once('#').unwrap_or((&self.url, ""));
        let mut v = json!({"id":self.id.to_string(),"loaderId":self.loader,"name":self.name,
            "url":url,"securityOrigin":self.origin,"mimeType":self.mime,"domainAndRegistry":""});
        if !fragment.is_empty() {
            v["urlFragment"] = format!("#{fragment}").into();
        }
        if let Some(parent) = self.parent {
            v["parentId"] = parent.to_string().into();
        }
        v
    }
    fn context(&self, id: u64) -> Value {
        json!({"context":{"id":id, "origin":self.origin,"name":"","uniqueId":id.to_string(),
            "auxData":{"isDefault":true,"type":"default","frameId":self.id.to_string()}}})
    }
}

impl Inspector {
    pub(super) fn frame_tree(&self, resources: bool) -> Result<Value, String> {
        fn branch(
            owner: &Inspector,
            resources: bool,
            all: &[(FrameInfo, u64)],
            f: &FrameInfo,
            depth: usize,
        ) -> Result<Value, String> {
            if depth > 48 {
                return Err("Frame tree too deep".into());
            }
            let mut entry = json!({"frame":f.describe()});
            if resources {
                entry["resources"] = owner.resources(f.id, &f.loader);
            }
            let children = all
                .iter()
                .filter(|(c, _)| c.parent == Some(f.id))
                .map(|(c, _)| branch(owner, resources, all, c, depth + 1))
                .collect::<Result<Vec<_>, _>>()?;
            if !children.is_empty() {
                entry["childFrames"] = Value::Array(children)
            }
            Ok(entry)
        }
        let all = self.frames.lock().unwrap();
        let (main, _) = all
            .iter()
            .find(|(f, _)| f.parent.is_none())
            .ok_or("No committed frame")?;
        let mut result = json!({});
        result["frameTree"] = branch(self, resources, &all, main, 0)?;
        Ok(result)
    }
    pub fn frame_committed(&self, mut frame: FrameInfo) {
        if frame.mime.is_empty() {
            frame.mime = self.resource_mime(&frame.loader).unwrap_or_default();
        }
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let mut all = self.frames.lock().unwrap();
        if let Some(parent) = frame.parent {
            if let Some(at) = all.iter().position(|(f, _)| f.id == frame.id) {
                let (_, old) = all.remove(at);
                self.notify(
                    Domain::Runtime,
                    "Runtime.executionContextDestroyed",
                    json!({"executionContextId":old,"executionContextUniqueId":old.to_string()}),
                );
            } else if self.enabled(Domain::Page) {
                self.notify(
                    Domain::Page,
                    "Page.frameAttached",
                    json!({"frameId":frame.id.to_string(),"parentFrameId":parent.to_string()}),
                );
            }
        } else {
            all.clear();
            self.clear(Domain::Runtime);
            self.clear(Domain::Log);
            self.notify(
                Domain::Runtime,
                "Runtime.executionContextsCleared",
                json!({}),
            );
        }
        if self.enabled(Domain::Page) {
            self.notify(
                Domain::Page,
                "Page.frameNavigated",
                json!({"frame":frame.describe(),"type":"Navigation"}),
            );
        }
        if self.enabled(Domain::Runtime) {
            self.notify(
                Domain::Runtime,
                "Runtime.executionContextCreated",
                frame.context(id),
            );
        }
        all.push((frame, id));
    }
    pub fn frame_removed(&self, frame: u64) {
        let mut all = self.frames.lock().unwrap();
        if let Some(at) = all
            .iter()
            .position(|(f, _)| f.id == frame && f.parent.is_some())
        {
            let (_, id) = all.remove(at);
            self.notify(
                Domain::Runtime,
                "Runtime.executionContextDestroyed",
                json!({"executionContextId":id,"executionContextUniqueId":id.to_string()}),
            );
            self.notify(
                Domain::Page,
                "Page.frameDetached",
                json!({"frameId":frame.to_string(),"reason":"remove"}),
            );
        }
    }
    pub fn within_document(&self, url: &str) {
        if let Some((frame, _)) = self.frames.lock().unwrap().first_mut() {
            frame.url = url.into();
            if self.enabled(Domain::Page) {
                self.notify(
                    Domain::Page,
                    "Page.navigatedWithinDocument",
                    json!({"frameId":frame.id.to_string(),"url":url}),
                );
            }
        }
    }
    pub fn dom_content_loaded(&self) {
        if self.enabled(Domain::Page) {
            self.notify(
                Domain::Page,
                "Page.domContentEventFired",
                json!({"timestamp":timestamp()}),
            );
        }
    }
    pub(crate) fn main_context(&self) -> Option<u64> {
        self.frames.lock().unwrap().first().map(|(_, id)| *id)
    }
    pub(crate) fn main_frame(&self) -> Option<String> {
        self.frames
            .lock()
            .unwrap()
            .first()
            .map(|(f, _)| f.id.to_string())
    }
    pub(crate) fn contexts(&self) -> Vec<Value> {
        self.frames
            .lock()
            .unwrap()
            .iter()
            .map(|(f, id)| f.context(*id))
            .collect()
    }
}
