//! One bounded resource store per target, owned by the active Network subscriptions.
use crate::{Domain, Inspector};
use base64::Engine;
use serde_json::{json, Value};
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

pub(crate) fn timestamp() -> f64 {
    timestamp_at(Instant::now())
}
fn timestamp_at(at: Instant) -> f64 {
    static ORIGIN: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    at.saturating_duration_since(*ORIGIN.get_or_init(|| at))
        .as_secs_f64()
}
impl Inspector {
    pub fn load_event_fired(&self) {
        if self.enabled(Domain::Page) {
            self.notify(
                Domain::Page,
                "Page.loadEventFired",
                json!({"timestamp":timestamp()}),
            );
        }
    }
}
pub struct NetworkAgent<'a> {
    pub inspector: &'a Inspector,
    pub id: &'a str,
    pub kind: &'a str,
}
impl NetworkAgent<'_> {
    fn emit(&self, method: &'static str, mut params: Value) {
        params["requestId"] = json!(self.id);
        if params.get("timestamp").is_none() {
            params["timestamp"] = json!(timestamp());
        }
        self.inspector.notify(Domain::Network, method, params);
    }
    pub fn sent(
        &self,
        frame: u64,
        url: &str,
        method: &str,
        referrer: &str,
        headers: &[(String, String)],
        body: &[u8],
        encoded: bool,
    ) {
        self.sent_at(
            frame,
            url,
            method,
            referrer,
            headers,
            body,
            encoded,
            Instant::now(),
        )
    }
    pub(crate) fn sent_at(
        &self,
        frame: u64,
        url: &str,
        method: &str,
        referrer: &str,
        headers: &[(String, String)],
        body: &[u8],
        encoded: bool,
        started: Instant,
    ) {
        let loader = if self.kind == "Document" {
            self.id.to_owned()
        } else {
            self.inspector
                .frames
                .lock()
                .unwrap()
                .iter()
                .find(|(f, _)| f.id == frame)
                .map(|(f, _)| f.loader.clone())
                .unwrap_or_default()
        };
        let mut params = self.request(url, method, referrer, started);
        params["frameId"] = frame.to_string().into();
        params["loaderId"] = loader.clone().into();
        params["request"]["headers"] = header_map(headers);
        params["request"]["hasPostData"] = (!body.is_empty() || encoded).into();
        let store = self.inspector.network_store();
        let mut store = store.lock().unwrap();
        let post = (!body.is_empty() && body.len() <= MAX_POST).then(|| body.to_vec());
        if let Some(text) = post.as_ref().and_then(|p| std::str::from_utf8(p).ok()) {
            params["request"]["postData"] = text.into();
        }
        if store.0.len() >= 256 {
            store.0.pop_front();
        }
        store.0.push_back(Resource {
            id: self.id.into(),
            url: String::new(),
            kind: self.kind.into(),
            mime: String::new(),
            frame,
            loader,
            post,
            started,
            body: Some(Vec::new()),
            complete: false,
            text: false,
        });
        store.trim();
        drop(store);
        self.emit("Network.requestWillBeSent", params);
    }
    fn request(&self, url: &str, method: &str, referrer: &str, at: Instant) -> Value {
        json!({"documentURL":if self.kind=="Document"{url}else{referrer},
            "request":{"url":url,"method":method,"headers":{}},
            "timestamp":timestamp_at(at),
            "wallTime":SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().saturating_sub(at.elapsed()).as_secs_f64(),
            "initiator":{"type":if matches!(self.kind,"XHR" | "Fetch" | "EventSource") {"script"} else {"other"}},"type":self.kind})
    }
    pub fn redirect(
        &self,
        from: &str,
        status: i64,
        to: &str,
        method: &str,
        referrer: &str,
        at: Option<Instant>,
    ) {
        let started = at.unwrap_or_else(Instant::now);
        let mut p = self.request(to, method, referrer, started);
        p["redirectResponse"] = json!({"url":from,"status":status,"headers":{}});
        p["redirectHasExtraInfo"] = false.into();
        let store = self.inspector.network_store();
        let mut store = store.lock().unwrap();
        if let Some(r) = store.get(self.id) {
            r.started = started;
            p["frameId"] = r.frame.to_string().into();
            p["loaderId"] = r.loader.clone().into();
            if matches!(method, "GET" | "HEAD") {
                r.post = None;
            }
            self.emit("Network.requestWillBeSent", p);
        }
    }
    pub fn response(
        &self,
        url: &str,
        status: i64,
        mime: &str,
        headers: &[(String, String)],
        send: Option<Instant>,
        end: Option<Instant>,
        protocol: &str,
    ) {
        let store = self.inspector.network_store();
        let mut store = store.lock().unwrap();
        let Some(r) = store.get(self.id) else { return };
        r.url = url.into();
        r.mime = mime.into();
        r.text = mime.starts_with("text/")
            || ["json", "javascript", "xml", "svg"]
                .iter()
                .any(|s| mime.contains(s));
        let mut response =
            json!({"url":url,"status":status,"mimeType":mime,"headers":header_map(headers)});
        if !protocol.is_empty() {
            response["protocol"] = protocol.into();
        }
        if let Some(end) = end {
            let offset = |t: Instant| t.saturating_duration_since(r.started).as_secs_f64() * 1000.;
            response["timing"] = json!({"requestTime":timestamp_at(r.started),
                "sendStart":send.map(offset).unwrap_or(-1.),"receiveHeadersEnd":offset(end),
                "proxyStart":-1,"proxyEnd":-1,"dnsStart":-1,"dnsEnd":-1,"connectStart":-1,"connectEnd":-1,
                "sslStart":-1,"sslEnd":-1,"workerStart":-1,"workerReady":-1,"workerFetchStart":-1,
                "workerRespondWithSettled":-1,"sendEnd":-1,"pushStart":0,"pushEnd":0,"receiveHeadersStart":-1});
        }
        self.emit(
            "Network.responseReceived",
            json!({"timestamp":end.map(timestamp_at).unwrap_or_else(timestamp),"type":self.kind,"frameId":r.frame.to_string(),
            "loaderId":r.loader,"hasExtraInfo":false,"response":response}),
        );
    }
    pub fn received(&self, chunk: &[u8], at: Option<Instant>) {
        self.received_data(chunk, chunk.len(), at);
    }
    pub(crate) fn received_data(&self, chunk: &[u8], size: usize, at: Option<Instant>) {
        let store = self.inspector.network_store();
        let mut store = store.lock().unwrap();
        if let Some(r) = store.get(self.id) {
            if let Some(bytes) = &mut r.body {
                if chunk.len() == size && bytes.len() + size <= MAX_RESOURCE {
                    bytes.extend_from_slice(chunk)
                } else {
                    r.body = None;
                }
            }
            let at = at.map(timestamp_at).unwrap_or_else(timestamp);
            store.trim();
            self.emit(
                "Network.dataReceived",
                json!({"timestamp":at,"dataLength":size,"encodedDataLength":0}),
            );
        }
    }
    pub fn finished(&self, encoded: Option<u64>, at: Option<Instant>) {
        let store = self.inspector.network_store();
        if let Some(r) = store.lock().unwrap().get(self.id) {
            r.complete = true;
            self.emit(
                "Network.loadingFinished",
                json!({"timestamp":at.map(timestamp_at).unwrap_or_else(timestamp),
                    "encodedDataLength":encoded.unwrap_or(0)}),
            );
        };
    }
    pub fn failed(&self, error: &str, cancelled: bool) {
        let store = self.inspector.network_store();
        if let Some(r) = store.lock().unwrap().get(self.id) {
            r.body = None;
            self.emit(
                "Network.loadingFailed",
                json!({"type":self.kind,"errorText":error,"canceled":cancelled}),
            );
        };
    }
}
fn header_map(headers: &[(String, String)]) -> Value {
    let mut map = json!({});
    for (key, value) in headers {
        let field = &mut map[key];
        *field = if let Some(prev) = field.as_str() {
            format!("{prev}\n{value}").into()
        } else {
            value.as_str().into()
        };
    }
    map
}

const MAX_POST: usize = 64 * 1024;
const MAX_RESOURCE: usize = 1024 * 1024;
const MAX_TOTAL: usize = 8 * MAX_RESOURCE;
struct Resource {
    url: String,
    kind: String,
    mime: String,
    id: String,
    frame: u64,
    loader: String,
    started: Instant,
    post: Option<Vec<u8>>,
    body: Option<Vec<u8>>,
    text: bool,
    complete: bool,
}
#[derive(Default)]
pub(crate) struct NetworkStore(VecDeque<Resource>);
impl NetworkStore {
    fn get(&mut self, id: &str) -> Option<&mut Resource> {
        self.0.iter_mut().rev().find(|r| r.id == id)
    }
    fn trim(&mut self) {
        let mut remaining = MAX_TOTAL;
        for r in self.0.iter_mut().rev() {
            for field in [&mut r.post, &mut r.body] {
                let size = field.as_ref().map_or(0, Vec::capacity);
                if size <= remaining {
                    remaining -= size
                } else {
                    *field = None;
                }
            }
        }
    }
}
impl Inspector {
    pub(crate) fn network_store(&self) -> Arc<Mutex<NetworkStore>> {
        let mut weak = self.network.lock().unwrap();
        if let Some(store) = weak.upgrade() {
            return store;
        }
        let store = Arc::new(Mutex::new(NetworkStore::default()));
        *weak = Arc::downgrade(&store);
        store
    }
    pub(super) fn resource_mime(&self, id: &str) -> Option<String> {
        let store = self.network.lock().unwrap().upgrade()?;
        let mut store = store.lock().unwrap();
        store.get(id).map(|r| r.mime.clone())
    }
    pub(super) fn resources(&self, frame: u64, loader: &str) -> Value {
        let store = self.network_store();
        let store = store.lock().unwrap();
        Value::Array(
            store
                .0
                .iter()
                .filter(|r| {
                    r.frame == frame
                        && r.loader == loader
                        && r.kind != "Document"
                        && !r.url.is_empty()
                })
                .map(|r| json!({"url":r.url,"type":r.kind,"mimeType":r.mime}))
                .collect(),
        )
    }
    pub(super) fn network_body(&self, id: &str, post: bool) -> Result<Value, String> {
        let store = self.network_store();
        let mut store = store.lock().unwrap();
        let r = store
            .get(id)
            .ok_or("No resource with given identifier found")?;
        if post {
            let text = r
                .post
                .as_ref()
                .and_then(|p| std::str::from_utf8(p).ok())
                .ok_or("No post data available")?;
            return Ok(json!({"postData":text}));
        }
        if !r.complete {
            return Err("Response is not complete".into());
        }
        let body = r.body.as_ref().ok_or("Response body evicted")?;
        if r.text {
            if let Ok(text) = std::str::from_utf8(body) {
                return Ok(json!({"body":text,"base64Encoded":false}));
            }
        }
        Ok(
            json!({"body":base64::engine::general_purpose::STANDARD.encode(body),"base64Encoded":true}),
        )
    }
}
