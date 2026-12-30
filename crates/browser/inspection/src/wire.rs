//! Private binary engine calls and observations for a WASI provider. Each
//! side owns its heap. No Rust pointers, object layouts or vtables cross it.
use super::*;
use dom::{Edit, Highlight, Pick};
use serde::{Deserialize, Serialize};
use std::time::Duration;

pub use serde::{de::DeserializeOwned as Decode, Serialize as Encode};
pub fn encode(value: &impl Encode) -> Vec<u8> {
    bincode::serialize(value).expect("inspection value")
}
pub fn decode<T: Decode>(bytes: &[u8]) -> Result<T, String> {
    bincode::deserialize(bytes).map_err(|e| e.to_string())
}

#[derive(Serialize, Deserialize)]
pub enum Request {
    Poll(bool),
    Emit(String),
    Origin(String),
    Reload,
    Navigate(String),
    Screenshot(u64),
    Device(DeviceMetrics),
    Mouse(MouseInjection),
    Wheel(WheelInjection),
    Key(KeyInjection),
    Touch(TouchInjection),
    Text(String),
    Composition(ImeCompositionInjection),
    AllFrames(String),
    Files(FileInputFiles),
    Highlight(Option<Highlight>),
    Pick(bool),
    Observe(Watch),
    ClearHistory { log: bool },
    Color(u64, Option<u32>, bool),
    Start(TraceOptions),
    Stop(u64),
    Usage(u64),
    Status,
    Collect(u64),
    NextBatch,
    Document(Action),
    EndDocument,
}

#[derive(Serialize, Deserialize, Default, PartialEq, Clone)]
pub struct Watch {
    pub network: bool,
    pub dom: bool,
    pub metrics: bool,
    pub files: FileChooserInterception,
    pub colors: bool,
    pub scripts: Vec<ScriptToEvaluateOnNewDocument>,
    pub permissions:
        std::collections::HashMap<Option<String>, std::collections::HashMap<String, bool>>,
}

#[derive(Serialize, Deserialize)]
pub struct Turn {
    pub target: CdpTarget,
    pub page: TargetInfo,
    pub message: Option<String>,
    pub observations: Vec<(Duration, Probe)>,
    pub pick: Option<Pick>,
}

// Node identity is local to its document arena. Value tokens belong to one
// document sequence and are explicitly released by the provider.
pub type Handle = (u64, u64);
pub type Declaration = (String, String, bool);
pub type Source = Option<(u64, [u32; 4], String)>;
pub type Rules = (Vec<Declaration>, Vec<(String, Vec<Declaration>, Source)>);
pub type Properties = (Option<u32>, Vec<(String, Option<u64>, bool, bool)>);
pub type Headers = Vec<(String, String)>;
#[derive(Serialize, Deserialize)]
pub enum Action {
    Root,
    Node(Handle),
    Hit(f64, f64),
    Quads(Handle),
    Query(Handle, String),
    Outer(Handle),
    Edit(Handle, Edit),
    Sheet(u64),
    Style(u64, [u32; 4], String),
    Computed(Handle),
    Matched(Handle),
    Metrics,
    TraceFrames(u64),
    Evaluate(String, String, bool),
    Value(u64),
    Json(u64),
    Promise(u64),
    Properties(u64, usize),
    Release(Vec<u64>),
}

#[derive(Serialize, Deserialize)]
pub enum Evaluation {
    Value(u64),
    Exception(String, usize, usize, String, String),
}
#[derive(Serialize, Deserialize)]
pub enum Promise {
    Other,
    Pending,
    Settled(u64, bool),
}
#[derive(Serialize, Deserialize, Clone)]
pub enum Primitive {
    Undefined,
    Null,
    Boolean(bool),
    Number(f64),
    String(String),
    Function,
    Object,
    Preview(Option<u32>, Vec<(String, Option<Primitive>)>),
}

#[derive(Serialize, Deserialize, Clone)]
pub enum Kind {
    Element,
    Text,
    Comment,
    Document,
    DocumentType,
    Fragment,
    ProcessingInstruction,
}
#[derive(Serialize, Deserialize, Clone)]
pub struct Node {
    pub id: u64,
    pub parent: Option<u64>,
    pub kind: Kind,
    pub name: String,
    pub html: bool,
    pub value: String,
    pub attributes: Vec<String>,
    pub children: Vec<u64>,
}
#[derive(Serialize, Deserialize, Clone)]
pub enum Change {
    Attribute(String, Option<String>),
    Inserted(Box<Node>, Option<u64>),
    Removed(u64),
    Text(String),
    Count(usize),
}

#[derive(Serialize, Deserialize, Clone)]
pub enum Resource {
    Sent(u64, String, String, String, Headers, Vec<u8>, bool),
    Redirect(String, i64, String, String, String, Option<Duration>),
    Response(
        String,
        i64,
        String,
        Headers,
        Option<Duration>,
        Option<Duration>,
        String,
    ),
    Received(Vec<u8>, usize, Option<Duration>),
    Finished(Option<u64>, Option<Duration>),
    Failed(String, bool),
}
#[derive(Serialize, Deserialize, Clone)]
pub enum Metric {
    Paint(f64, f64, u64, String, String, Option<u64>),
    Shift(f64, bool, f64, Vec<(Option<u64>, [f64; 4], [f64; 4])>),
    Event(u64, f64, f64, f64),
}
#[derive(Serialize, Deserialize, Clone)]
pub enum Probe {
    Commit,
    Frame(FrameInfo),
    Removed(u64),
    Location(String),
    Loaded,
    DomReady,
    Console(String, Vec<Primitive>, Option<(String, usize, usize)>),
    Log(String, String, String),
    Error(String, String, usize, usize, String),
    PageError(String),
    Resource(String, String, Resource),
    Mutation(Handle, Change),
    Metric(String, String, f64, Metric),
    File(String, bool, Option<u64>),
    Color(u64, String, u64, u32, Vec<(u32, String)>),
}
