//! Engine services for an injected provider. The window and its document
//! sequence do not parse protocol requests or own protocol sessions.
pub(crate) mod document;
pub(crate) mod network;
mod observations;
pub(crate) mod runtime;
pub use browser_inspection::*;
pub(crate) use observations::Domain;
pub use observations::Inspector;
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Weak,
    },
    time::Duration,
};
use wire::{decode, encode, Request, Turn};
use crate::TabTarget;

pub(crate) type DocumentCommand = Arc<std::sync::Mutex<mpsc::Receiver<document::Call>>>;
pub type Exchange = Box<dyn FnMut(&[u8]) -> Vec<u8>>;

pub struct InspectionHost {
    run: fn(Exchange),
}

impl InspectionHost {
    pub fn new(run: fn(Exchange)) -> Self {
        Self { run }
    }

    pub(super) fn attach(
        self,
        services: TabTarget,
        target: CdpTarget,
        inspector: Weak<Inspector>,
        current: impl Fn() -> Option<Arc<TargetInfo>> + Send + 'static,
        mut emit: impl FnMut(CdpEvent) + Send + 'static,
    ) -> Result<CdpChannel, CdpError> {
        let (channel, commands, canceled) = CdpChannel::pair();
        let feed = inspector.upgrade().ok_or(CdpError::Closed)?.subscribe();
        std::thread::Builder::new()
            .name("cdp-session".into())
            .spawn(move || {
                emit(CdpEvent::Attached(target));
                let run = self.run;
                let mut binding = Binding {
                    services,
                    inspector,
                    feed,
                    commands,
                    canceled: canceled.clone(),
                    current: Box::new(current),
                    emit: Box::new(emit),
                    target,
                    picker: None,
                    document: None,
                    events: None,
                    recording: None,
                };
                run(Box::new(move |bytes| {
                    match decode(bytes).and_then(|op| binding.handle(op)) {
                        Ok(mut data) => {
                            data.insert(0, 0);
                            data
                        }
                        Err(message) => {
                            let mut bytes = message.into_bytes();
                            bytes.insert(0, 1);
                            bytes
                        }
                    }
                }));
                canceled.store(true, Ordering::Release);
            })
            .map_err(CdpError::Spawn)?;
        Ok(channel)
    }
}

struct Binding {
    services: TabTarget,
    inspector: Weak<Inspector>,
    target: CdpTarget,
    current: Box<dyn Fn() -> Option<Arc<TargetInfo>>>,
    emit: Box<dyn FnMut(CdpEvent)>,
    commands: mpsc::Receiver<String>,
    canceled: Arc<AtomicBool>,
    feed: Arc<observations::Feed>,
    picker: Option<Arc<dom::Picker>>,
    document: Option<mpsc::Sender<document::Call>>,
    events: Option<Box<dyn Iterator<Item = serde_json::Value>>>,
    recording: Option<u64>,
}

impl Drop for Binding {
    fn drop(&mut self) {
        self.document = None;
        if let Some(id) = self.recording.take() {
            let _ = browser_tracing::stop_recording(id);
        }
        (self.emit)(CdpEvent::Closed);
    }
}
impl Binding {
    fn poll(&self, picking: bool) -> Option<Turn> {
        if self.canceled.load(Ordering::Acquire) {
            return None;
        }
        let message = match self
            .commands
            .recv_timeout(Duration::from_millis(if picking { 16 } else { 50 }))
        {
            Ok(command) => Some(command),
            Err(mpsc::RecvTimeoutError::Timeout) => None,
            Err(mpsc::RecvTimeoutError::Disconnected) => return None,
        };
        let page = (*((self.current)()?)).clone();
        if self.inspector.strong_count() == 0 || self.canceled.load(Ordering::Acquire) {
            return None;
        }
        Some(Turn {
            page,
            target: self.target,
            message,
            observations: self.feed.drain(),
            pick: self.picker.as_ref().and_then(|p| p.take()),
        })
    }

    fn handle(&mut self, request: Request) -> Result<Vec<u8>, String> {
        use Request::*;
        let host = &self.services;
        Ok(match request {
            Poll(picking) => encode(&self.poll(picking)),
            Emit(text) => {
                (self.emit)(CdpEvent::Message(text));
                vec![]
            }
            Origin(s) => encode(&host.parse_origin(&s)),
            Reload => encode(&host.dispatch(TargetAction::Reload)?),
            Navigate(v) => encode(&host.dispatch(TargetAction::Navigate(v))?),
            Screenshot(v) => {
                let frame = host.read_frame(v)?;
                let _encode = browser_tracing::span("devtools", "Screenshot.Encode");
                encode(&frame.into_png()?)
            }
            Mouse(v) => encode(&host.dispatch(TargetAction::Mouse(v))?),
            Wheel(v) => encode(&host.dispatch(TargetAction::Wheel(v))?),
            Device(v) => encode(&host.dispatch(TargetAction::Device(v))?),
            Touch(v) => encode(&host.dispatch(TargetAction::Touch(v))?),
            Text(v) => encode(&host.dispatch(TargetAction::Text(v))?),
            Composition(v) => encode(&host.dispatch(TargetAction::Composition(v))?),
            Key(v) => encode(&host.dispatch(TargetAction::Key(v))?),
            AllFrames(v) => encode(&host.dispatch(TargetAction::AllFrames(v))?),
            Files(v) => encode(&host.dispatch(TargetAction::Files(v))?),
            Highlight(v) => encode(&host.dispatch(TargetAction::Highlight(v))?),
            Pick(enable) => {
                self.picker = enable.then(Default::default);
                if let Some(p) = &self.picker {
                    host.dispatch(TargetAction::Pick(Arc::downgrade(p)))?;
                }
                vec![]
            }
            ClearHistory { log } => {
                if let Some(target) = self.inspector.upgrade() {
                    target.clear_history(log);
                }
                vec![]
            }
            Observe(watch) => {
                self.feed.observe(watch);
                vec![]
            }
            Color(id, color, end) => {
                self.feed.color(id, color, end);
                vec![]
            }
            Start(opts) => {
                let id = super::tracing::start(crate::CONTENT_TRACE_TARGET, opts)?;
                self.recording = Some(id);
                encode(&id)
            }
            Stop(id) => {
                if self.recording != Some(id) {
                    return Err("Recording belongs to another attachment".into());
                }
                browser_tracing::stop_recording(id)?;
                self.recording = None;
                vec![]
            }
            Usage(id) => encode(&browser_tracing::buffer_usage(id)),
            Status => encode(&browser_tracing::status().to_string()),
            Collect(id) => {
                let snapshot = browser_tracing::snapshot(Some(id))?;
                let lost = snapshot.dropped_events != 0;
                self.events = Some(Box::new(browser_tracing::into_chrome_events(snapshot)));
                encode(&lost)
            }
            NextBatch => {
                let events = self.events.as_mut().ok_or("Missing recording")?;
                let batch = if self.canceled.load(Ordering::Acquire) {
                    Vec::new()
                } else {
                    events.take(256).collect::<Vec<_>>()
                };
                if batch.is_empty() {
                    self.events = None;
                    vec![]
                } else {
                    serde_json::to_vec(&batch).map_err(|e| e.to_string())?
                }
            }
            Document(action) => {
                // One document task per agent operation, including all reads
                // of a DOM subtree. EndDocument releases the borrow.
                if self.document.is_none() {
                    let (tx, rx) = mpsc::channel();
                    host.document(Arc::new(std::sync::Mutex::new(rx)))?;
                    self.document = Some(tx);
                }
                let (reply, rx) = mpsc::channel();
                self.document
                    .as_ref()
                    .unwrap()
                    .send(document::Call {
                        owner: Arc::downgrade(&self.feed),
                        action,
                        reply,
                    })
                    .map_err(|_| "Document closed")?;
                rx.recv_timeout(Duration::from_secs(10))
                    .map_err(|e| e.to_string())??
            }
            EndDocument => {
                self.document = None;
                vec![]
            }
        })
    }
}
