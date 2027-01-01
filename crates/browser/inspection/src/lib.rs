//! Transport and engine value types shared by embedders and inspection
//! providers. Protocol sessions, commands and event encoding live in the provider.
use serde_json::{json, Value};
use std::{
    fmt,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
};
#[cfg(feature = "capture")]
pub mod capture;
pub mod dom;
pub mod input;
pub mod page;
pub mod runtime;
pub use input::*;
pub use page::*;

/// Window operations have a single queueing result. Document replies and
/// pixel readback have their own value types. A Picker never crosses the wire.
#[cfg_attr(target_arch = "wasm32", derive(serde::Serialize, serde::Deserialize))]
pub enum TargetAction {
    Reload,
    Navigate(String),
    Device(DeviceMetrics),
    Mouse(MouseInjection),
    Wheel(WheelInjection),
    Key(KeyInjection),
    Touch(TouchInjection),
    Text(String),
    Composition(ImeCompositionInjection),
    AllFrames(String),
    Files(FileInputFiles),
    Highlight(Option<dom::Highlight>),
    #[cfg_attr(target_arch = "wasm32", serde(skip))]
    Pick(std::sync::Weak<dom::Picker>),
}

#[cfg(target_arch = "wasm32")]
pub mod wire;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(target_arch = "wasm32", derive(serde::Serialize, serde::Deserialize))]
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
#[cfg_attr(target_arch = "wasm32", derive(serde::Serialize, serde::Deserialize))]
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
    pub fn pair() -> (Self, mpsc::Receiver<String>, Arc<AtomicBool>) {
        let (commands, messages) = mpsc::sync_channel(64);
        let canceled = Arc::new(AtomicBool::new(false));
        (
            Self {
                commands,
                canceled: canceled.clone(),
            },
            messages,
            canceled,
        )
    }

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
