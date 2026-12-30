//! Local DevTools sessions. Chromium 6c1d401, content/browser/devtools/
//! devtools_agent_host_impl.cc:353-359 and protocol/tracing_handler.cc:856-861.
//! Both embedded and remote clients supply their own message sink.
use crate::{
    agents::{dispatch, tracing::TracingAgent},
    probes::Subscription,
    CDPBackend, Domain, Inspector, Report,
};
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    fmt,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Weak,
    },
    time::Duration,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CdpTarget {
    ActiveTab,
    Id(u64),
    Browser,
}

#[derive(Debug)]
pub enum CdpEvent {
    Attached(CdpTarget),
    Message(String),
    Closed,
}

#[derive(Debug)]
pub enum CdpError {
    Closed,
    NotReady,
    UnknownTarget,
    Full,
    TooLarge,
    Spawn(std::io::Error),
}
impl fmt::Display for CdpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "CDP: {self:?}")
    }
}
impl std::error::Error for CdpError {}

impl CdpError {
    /// Correlate a rejected local send with its caller, before the session
    /// thread can read the request.
    pub fn reply_for(&self, message: &str) -> String {
        let request = serde_json::from_str::<Value>(message).unwrap_or_default();
        let mut reply =
            json!({"id":request["id"],"error":{"code":-32000,"message":self.to_string()}});
        if let Some(session) = request["sessionId"].as_str() {
            reply["sessionId"] = session.into();
        }
        reply.to_string()
    }
}

#[derive(Clone)]
pub struct TargetInfo {
    pub id: u64,
    pub title: String,
    pub url: String,
}

/// Each attachment owns its command queue and callback. No global request IDs.
pub struct CdpChannel {
    commands: mpsc::SyncSender<String>,
    canceled: Arc<AtomicBool>,
}
impl CdpChannel {
    pub fn send(&self, message: String) -> Result<(), CdpError> {
        if message.len() > 1024 * 1024 {
            return Err(CdpError::TooLarge);
        }
        if self.canceled.load(Ordering::Acquire) {
            return Err(CdpError::Closed);
        }
        self.commands.try_send(message).map_err(|e| match e {
            mpsc::TrySendError::Full(_) => CdpError::Full,
            mpsc::TrySendError::Disconnected(_) => CdpError::Closed,
        })
    }
}
impl Drop for CdpChannel {
    fn drop(&mut self) {
        self.canceled.store(true, Ordering::Release);
    }
}

impl CDPBackend {
    pub fn attach(
        self,
        target: CdpTarget,
        inspector: Weak<Inspector>,
        current_page: impl Fn() -> Option<Arc<TargetInfo>> + Send + 'static,
        mut emit: impl FnMut(CdpEvent) + Send + 'static,
    ) -> Result<CdpChannel, CdpError> {
        let (tx, rx) = mpsc::sync_channel::<String>(64);
        let canceled = Arc::new(AtomicBool::new(false));
        let channel = CdpChannel {
            commands: tx,
            canceled: canceled.clone(),
        };
        std::thread::Builder::new()
            .name("cdp-session".into())
            .spawn(move || {
                let mut session = Session::default();
                emit(CdpEvent::Attached(target));
                while !canceled.load(Ordering::Acquire) {
                    let interval = if session.picker.is_some() { 16 } else { 100 };
                    let message = match rx.recv_timeout(Duration::from_millis(interval)) {
                        Ok(message) => Some(message),
                        Err(mpsc::RecvTimeoutError::Timeout) => None,
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    };
                    let Some(inspector) = inspector.upgrade() else {
                        break;
                    };
                    let Some(page) = current_page() else { break };
                    if canceled.load(Ordering::Acquire) {
                        break;
                    }
                    if let Some(message) = message {
                        session.process(
                            &self, &inspector, &page, target, &message, &mut emit, &canceled,
                        );
                    }
                    session.pick(&self, &page, &mut emit);
                    session.notifications(&mut emit);
                    session.tracing.usage(&mut emit);
                }
                session.detach_runtime(&self, 0);
                session.detach_runtime(&self, 1);
                drop(session);
                canceled.store(true, Ordering::Release);
                emit(CdpEvent::Closed);
            })
            .map_err(CdpError::Spawn)?;
        Ok(channel)
    }
}

#[derive(Default)]
struct Session {
    subscriptions: Vec<Subscription>,
    awaits: Vec<(i64, Option<String>, mpsc::Receiver<Result<Value, String>>)>,
    runtimes: [Option<u64>; 2],
    tracing: TracingAgent,
    child: Option<String>,
    screencast: Option<Capture>,
    profiler: Option<Capture>,
    overlay: Option<Capture>,
    picker: Option<InspectMode>,
}
struct InspectMode {
    owner: Option<String>,
    input: Arc<crate::dom::Picker>,
    config: Value,
    hovered: Option<u64>,
}
// File captures and the native sampler are exclusive host resources.
// Only the session that successfully started one may release it.
struct Capture {
    session: Option<String>,
    stop: Option<Box<dyn FnOnce()>>,
}
impl Drop for Capture {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            stop();
        }
    }
}

/// Encode a typed reply directly, including large diagnostic snapshots.
#[derive(Clone, Copy)]
pub struct Reply<'a> {
    pub id: i64,
    pub session_id: Option<&'a str>,
}
impl Reply<'_> {
    pub fn success(self, result: impl Serialize) -> String {
        #[derive(Serialize)]
        struct Response<'a, T> {
            id: i64,
            #[serde(rename = "sessionId", skip_serializing_if = "Option::is_none")]
            session_id: Option<&'a str>,
            result: T,
        }
        serde_json::to_string(&Response {
            id: self.id,
            session_id: self.session_id,
            result,
        })
        .unwrap()
    }
}
pub(crate) fn event(method: &str, params: &Value, session_id: Option<&str>) -> CdpEvent {
    // Serialize the shared payload directly, including large trace batches.
    #[derive(Serialize)]
    struct Notification<'a> {
        method: &'a str,
        params: &'a Value,
        #[serde(rename = "sessionId", skip_serializing_if = "Option::is_none")]
        session_id: Option<&'a str>,
    }
    CdpEvent::Message(
        serde_json::to_string(&Notification {
            method,
            params,
            session_id,
        })
        .unwrap(),
    )
}

impl Session {
    fn show(
        &mut self,
        backend: &CDPBackend,
        params: &Value,
        session: Option<String>,
    ) -> Result<(), String> {
        let show = backend
            .highlight
            .as_ref()
            .ok_or("Highlighting unavailable")?;
        let h = crate::dom::highlight(backend, params)?;
        show(Some(h))?;
        if let Some(mut previous) = self.overlay.take() {
            previous.stop = None;
        }
        let stop = show.clone();
        self.overlay = Some(Capture {
            session,
            stop: Some(Box::new(move || {
                let _ = stop(None);
            })),
        });
        Ok(())
    }

    fn pick(&mut self, backend: &CDPBackend, page: &TargetInfo, emit: &mut impl FnMut(CdpEvent)) {
        use crate::dom::Pick;
        let Some(mode) = self.picker.as_mut() else {
            return;
        };
        let Some(input) = mode.input.take() else {
            return;
        };
        let owner = mode.owner.clone();
        let hit = match input {
            Pick::Hover(x, y) | Pick::Select(x, y) => {
                backend.inspect.as_ref().and_then(|inspect| {
                    inspect(crate::DocumentCommand::HitTest {
                        x,
                        y,
                        frame: page.id.to_string(),
                    })
                    .ok()
                })
            }
            _ => None,
        };
        if matches!(input, Pick::Hover(..) | Pick::Leave) {
            let node = hit.as_ref().and_then(|h| h["nodeId"].as_u64());
            if node == mode.hovered {
                return;
            }
            mode.hovered = node;
            let params = json!({"nodeId":node,"highlightConfig":mode.config});
            if node.is_none() || self.show(backend, &params, owner.clone()).is_err() {
                if self.overlay.as_ref().is_some_and(|o| o.session == owner) {
                    self.overlay = None;
                }
            }
            return;
        }
        self.picker = None;
        if self.overlay.as_ref().is_some_and(|o| o.session == owner) {
            self.overlay = None;
        }
        if let Some(hit) = hit {
            emit(event(
                "Overlay.inspectNodeRequested",
                &json!({"backendNodeId":hit["backendNodeId"]}),
                owner.as_deref(),
            ));
        } else {
            emit(event(
                "Overlay.inspectModeCanceled",
                &json!({}),
                owner.as_deref(),
            ));
        }
    }

    fn detach_runtime(&mut self, backend: &CDPBackend, index: usize) {
        if let (Some(handle), Some(session)) = (&backend.inspect, self.runtimes[index].take()) {
            let _ = handle(crate::DocumentCommand::Runtime {
                session,
                command: crate::runtime::Command::Detach,
            });
        }
    }
    fn notifications(&mut self, emit: &mut impl FnMut(CdpEvent)) {
        self.awaits.retain(|(id, sid, receiver)| {
            let result = match receiver.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return true,
                Err(_) => Err("Execution context was destroyed".into()),
                Ok(result) => result,
            };
            let reply = Reply {
                id: *id,
                session_id: sid.as_deref(),
            };
            emit(CdpEvent::Message(match result {
                Ok(value) => reply.success(value),
                Err(message) => {
                    let mut packet = json!({"id":id,"error":{"code":-32000,"message":message}});
                    if let Some(sid) = sid {
                        packet["sessionId"] = sid.as_str().into();
                    }
                    packet.to_string()
                }
            }));
            false
        });
        for sub in &mut self.subscriptions {
            for (method, message) in sub.drain() {
                emit(event(method, &message, sub.session.as_deref()));
            }
        }
    }

    fn subscribe(
        &mut self,
        inspector: &Inspector,
        domain: Domain,
        session: &Option<String>,
        enabled: bool,
    ) {
        let matches = |sub: &Subscription| &sub.session == session && sub.domain == domain;
        if !enabled {
            self.subscriptions.retain(|sub| !matches(sub));
        } else if !self.subscriptions.iter().any(matches) {
            self.subscriptions
                .push(inspector.subscribe(domain, session.clone()));
        }
    }

    fn process(
        &mut self,
        backend: &CDPBackend,
        inspector: &Inspector,
        page: &TargetInfo,
        target: CdpTarget,
        message: &str,
        emit: &mut impl FnMut(CdpEvent),
        canceled: &AtomicBool,
    ) {
        let parsed = serde_json::from_str::<Value>(message);
        let request = match parsed {
            Ok(v) => v,
            Err(_) => {
                emit(CdpEvent::Message(
                    json!({"error":{"code":-32700,"message":"Invalid JSON"}}).to_string(),
                ));
                return;
            }
        };
        let session = request
            .get("sessionId")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let sid = session.as_deref();
        let error = |code: i32, text: &str| {
            let mut response = json!({"error":{"code":code,"message":text}});
            if let Some(id) = request.get("id").and_then(Value::as_i64) {
                response["id"] = json!(id);
            }
            if let Some(sid) = sid {
                response["sessionId"] = json!(sid);
            }
            CdpEvent::Message(response.to_string())
        };
        let (Some(id), Some(method)) = (request["id"].as_i64(), request["method"].as_str()) else {
            emit(error(-32600, "Expected integer id and string method"));
            return;
        };
        if request.get("sessionId").is_some() && (sid.is_none() || sid != self.child.as_deref()) {
            emit(error(-32001, "Unknown session"));
            return;
        }
        if request.get("params").is_some_and(|p| !p.is_object()) {
            emit(error(-32602, "Expected object params"));
            return;
        }
        let reply = Reply {
            id,
            session_id: sid,
        };
        let mut finished = None;
        let mut attached = None;
        let info = || json!({"type":"page","targetId":page.id.to_string(),"title":page.title,"url":page.url,"attached":true,"canAccessOpener":false});
        let result = (|| -> Result<String, String> {
            let params = &request["params"];
            let value = match method {
                "Overlay.setInspectMode" => {
                    match params["mode"].as_str() {
                        Some("searchForNode") => {
                            let arm = backend.pick.as_ref().ok_or("Inspect mode unavailable")?;
                            let input = Arc::new(crate::dom::Picker::default());
                            arm(Arc::downgrade(&input))?;
                            self.picker = Some(InspectMode {
                                owner: session.clone(),
                                input,
                                config: params["highlightConfig"].clone(),
                                hovered: None,
                            });
                        }
                        Some("none") => {
                            if self.picker.as_ref().is_some_and(|m| m.owner == session) {
                                self.picker = None;
                            }
                            if self.overlay.as_ref().is_some_and(|o| o.session == session) {
                                self.overlay = None;
                            }
                        }
                        _ => return Err("Unsupported inspect mode".into()),
                    }
                    json!({})
                }
                "Overlay.enable"
                | "Overlay.disable"
                | "Overlay.hideHighlight"
                | "Overlay.highlightNode" => {
                    if method == "Overlay.highlightNode" {
                        self.show(backend, params, session.clone())?;
                    } else if method != "Overlay.enable" {
                        if method == "Overlay.disable"
                            && self.picker.as_ref().is_some_and(|m| m.owner == session)
                        {
                            self.picker = None;
                        }
                        if self.overlay.as_ref().is_some_and(|o| o.session == session) {
                            self.overlay = None;
                        }
                    }
                    json!({})
                }
                "PerformanceTimeline.enable" => {
                    let inspect = backend.inspect.as_ref().ok_or("No browser target")?;
                    let types = params["eventTypes"]
                        .as_array()
                        .ok_or("Expected eventTypes")?;
                    if !types.iter().all(|t| {
                        matches!(
                            t.as_str(),
                            Some("largest-contentful-paint" | "layout-shift" | "event")
                        )
                    }) {
                        return Err("Unknown or unsupported entry type".into());
                    }
                    for (kind, domain) in [
                        ("largest-contentful-paint", Domain::LargestPaint),
                        ("layout-shift", Domain::LayoutShift),
                        ("event", Domain::EventTiming),
                    ] {
                        self.subscribe(
                            inspector,
                            domain,
                            &session,
                            types.iter().any(|v| v == kind),
                        );
                    }
                    // Wake an idle document to bind (or unbind) its timeline.
                    inspect(crate::DocumentCommand::ObserveMetrics)?;
                    json!({})
                }
                name if name.ends_with(".enable") || name.ends_with(".disable") => {
                    let (domain, action) = name.rsplit_once('.').unwrap();
                    let domain =
                        Domain::parse(domain).ok_or_else(|| format!("Unknown method: {name}"))?;
                    let first = action == "enable"
                        && domain == Domain::Runtime
                        && !self
                            .subscriptions
                            .iter()
                            .any(|s| s.session == session && s.domain == domain);
                    self.subscribe(inspector, domain, &session, action == "enable");
                    if first {
                        for context in inspector.contexts() {
                            emit(event("Runtime.executionContextCreated", &context, sid));
                        }
                    }
                    json!({})
                }
                "Runtime.evaluate"
                | "Runtime.awaitPromise"
                | "Runtime.getProperties"
                | "Runtime.releaseObject"
                | "Runtime.releaseObjectGroup" => {
                    if params
                        .get("contextId")
                        .is_some_and(|v| v.as_u64() != inspector.main_context())
                    {
                        return Err("Cannot find main execution context with given id".into());
                    }
                    let inspect = backend.inspect.as_ref().ok_or("No browser target")?;
                    static NEXT: std::sync::atomic::AtomicU64 =
                        std::sync::atomic::AtomicU64::new(1);
                    let session = *self.runtimes[usize::from(sid.is_some())]
                        .get_or_insert_with(|| NEXT.fetch_add(1, Ordering::Relaxed));
                    let waiting = method == "Runtime.awaitPromise"
                        || (method == "Runtime.evaluate" && params["awaitPromise"] == true);
                    if waiting && self.awaits.len() >= 64 {
                        return Err("Too many pending promises".into());
                    }
                    let (tx, rx) = if waiting {
                        let (tx, rx) = mpsc::channel();
                        (Some(tx), Some(rx))
                    } else {
                        (None, None)
                    };
                    let result = inspect(crate::DocumentCommand::Runtime {
                        session,
                        command: crate::runtime::parse(method, params, tx)?,
                    })?;
                    if let Some(rx) = rx.filter(|_| result.is_null()) {
                        self.awaits.push((id, sid.map(str::to_owned), rx));
                        return Ok(String::new());
                    }
                    result
                }
                "Target.getTargets" => json!({"targetInfos":[info()]}),
                "Target.getTargetInfo" => {
                    if params
                        .get("targetId")
                        .is_some_and(|id| *id != page.id.to_string())
                    {
                        return Err("Unknown target".into());
                    }
                    json!({"targetInfo":info()})
                }
                "Target.attachToTarget" if target == CdpTarget::Browser && sid.is_none() => {
                    if params["targetId"] != page.id.to_string()
                        || params["flatten"] != true
                        || self.child.is_some()
                    {
                        return Err(
                            "Expected current page, flatten=true and no existing attachment".into(),
                        );
                    }
                    static NEXT: std::sync::atomic::AtomicU64 =
                        std::sync::atomic::AtomicU64::new(1);
                    let child = NEXT.fetch_add(1, Ordering::Relaxed).to_string();
                    attached = Some(event(
                        "Target.attachedToTarget",
                        &json!({"sessionId":child,"targetInfo":info(),"waitingForDebugger":false}),
                        None,
                    ));
                    self.child = Some(child.clone());
                    json!({"sessionId":child})
                }
                "Target.detachFromTarget"
                    if sid.is_none()
                        && self.child.is_some()
                        && params["sessionId"].as_str() == self.child.as_deref() =>
                {
                    self.detach_runtime(backend, 1);
                    self.awaits.retain(|(_, sid, _)| *sid != self.child);
                    self.tracing.detach(self.child.as_deref());
                    if self.picker.as_ref().is_some_and(|m| m.owner == self.child) {
                        self.picker = None;
                    }
                    self.subscriptions.retain(|sub| sub.session != self.child);
                    for capture in [&mut self.screencast, &mut self.profiler, &mut self.overlay] {
                        if capture.as_ref().is_some_and(|c| c.session == self.child) {
                            *capture = None;
                        }
                    }
                    attached = Some(event(
                        "Target.detachedFromTarget",
                        &json!({"sessionId":self.child.take()}),
                        None,
                    ));
                    json!({})
                }

                "Performance.status" => {
                    let tracing = backend
                        .tracing
                        .as_deref()
                        .ok_or("Unknown method: Performance.status")?;
                    let mut status = self.tracing.status(tracing);
                    if let Some(error) = inspector.last_page_error.lock().unwrap().as_ref() {
                        status["last_page_error"] = error.clone();
                    }
                    status
                }
                "Tracing.start" => {
                    self.tracing.start(backend, params, sid)?;
                    json!({})
                }
                "Tracing.end" => {
                    finished = Some(self.tracing.end(sid)?);
                    json!({})
                }
                "Performance.snapshot"
                | "Performance.export"
                | "Performance.smoothness"
                | "Performance.summary" => {
                    let report = backend
                        .report
                        .ok_or_else(|| format!("Unknown method: {method}"))?;
                    let kind = match method {
                        "Performance.snapshot" => Report::Snapshot,
                        "Performance.export" => Report::Export,
                        "Performance.smoothness" => Report::Smoothness,
                        _ => Report::Summary,
                    };
                    return report(kind, self.tracing.recording(params)?, reply);
                }
                _ => {
                    let stopping = match method {
                        "Page.stopScreencast" => Some(&mut self.screencast),
                        "Profiler.stopSampling" => Some(&mut self.profiler),
                        _ => None,
                    };
                    if let Some(capture) = stopping {
                        if !capture.as_ref().is_some_and(|c| c.session == session) {
                            return Err("Capture not owned by this session".into());
                        }
                        // The host takes the resource before finalizing the file/report.
                        if let Some(mut capture) = capture.take() {
                            capture.stop = None;
                        }
                    }
                    let mut result = dispatch(backend, inspector, method, params)?;
                    if method == "DOM.requestChildNodes" {
                        let mut payload = json!({"parentId":params["nodeId"]});
                        payload["nodes"] = result["node"]["children"].take();
                        if payload["nodes"].is_null() {
                            payload["nodes"] = json!([]);
                        }
                        emit(event("DOM.setChildNodes", &payload, sid));
                        result = json!({});
                    }
                    if method == "DOM.getDocument" {
                        self.subscribe(inspector, Domain::Dom, &session, true);
                    }
                    match method {
                        "Page.startScreencast" => {
                            let stop = backend.screencast_handler.clone().unwrap();
                            self.screencast = Some(Capture {
                                session: session.clone(),
                                stop: Some(Box::new(move || {
                                    let _ = stop(None);
                                })),
                            });
                        }
                        "Profiler.startSampling" => {
                            let stop = backend.sampling_profiler_handler.clone().unwrap();
                            self.profiler = Some(Capture {
                                session: session.clone(),
                                stop: Some(Box::new(move || {
                                    let _ = stop(None);
                                })),
                            });
                        }
                        _ => {}
                    }
                    result
                }
            };
            Ok(reply.success(value))
        })();
        match result {
            Ok(message) if message.is_empty() => (),
            Ok(message) => emit(CdpEvent::Message(message)),
            Err(text) => {
                let code = if text.starts_with("Unknown method:") {
                    -32601
                } else {
                    -32000
                };
                let mut response = json!({"id":id,"error":{"code":code,"message":text}});
                if let Some(sid) = sid {
                    response["sessionId"] = json!(sid);
                }
                emit(CdpEvent::Message(response.to_string()));
            }
        }
        if let Some(notification) = attached {
            emit(notification)
        }

        if let Some(id) = finished {
            // Tracing.end has been acknowledged before the first event batch.
            TracingAgent::deliver(backend.tracing.as_deref().unwrap(), id, sid, canceled, emit);
        }
    }
}
