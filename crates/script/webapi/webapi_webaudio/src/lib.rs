//! WebAPI Web Audio area (Blink third_party/blink/renderer/modules/webaudio
//! at 6c1d401f): the script-facing half of BaseAudioContext, AudioContext,
//! OfflineAudioContext, the AudioNodes, AudioParam, AudioBuffer,
//! PeriodicWave and AudioListener over the `webaudio` engine.
//!
//! - [`BOOTSTRAP_SOURCE`] (`web_audio.js`): the interface objects, their IDL
//!   argument conversions, AudioBuffer's Float32Array channels, events
//!   (statechange, ended, complete) and promises. It is an installer
//!   expression taking (global, native) and calls the Window's `__webaudio`
//!   native for every engine operation.
//! - [`WindowWebAudio`]: the Window's audio contexts (one per
//!   ExecutionContext, as BaseAudioContext is an ExecutionContextLifecycle
//!   Observer) and the native's operations. Render-thread results arrive on
//!   the Window's [`webaudio::NotificationQueue`]; the facade registers it as
//!   a cross-thread task source and runs each notification as a task
//!   ([`WindowWebAudio::RunNotification`]), which calls the bootstrap's
//!   dispatcher with the events to fire and the promises to settle.
//!
//! The native's errors cross as a record `{__webAudioError: name, message}`
//! the bootstrap rethrows as the named DOMException (or TypeError /
//! RangeError). Sample data crosses as ArrayBuffers of f32 (f64 for IIR
//! coefficients) in the platform's (little-endian) byte order.
//!
//! Dependencies: `javascript` (HostValue / HostResult) and `webaudio`;
//! never `webapi` or another `webapi_*` area (crates/script/webapi/README.md,
//! `tools/crate_ladder`).
#![allow(non_snake_case)]

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use javascript::javascript_runtime::{HostResult, HostValue, JavaScriptFunction};
use webaudio::platform::{AudioDeviceFactory, NullAudioDeviceFactory};
use webaudio::{
    AudioBufferContents, AutomationRate, BaseAudioContext, BiquadFilterType, ChannelCountMode, ChannelInterpretation,
    ContextEvent, DistanceModel, NodeInfo, NodeKind, NodeOptions, NodeProperty, Notification, NotificationQueue,
    OscillatorType, OverSampleType, PanningModel, ParamCall, PeriodicWaveData, Wake, WebAudioError,
};
use webaudio::platform::MediaElementAudioSourceProvider;
use webaudio::MediaElementSource;

/// Resolves a MediaElementAudioSourceOptions.mediaElement argument to the
/// element's audio source provider (HTMLMediaElement::GetAudioSourceProvider),
/// bound by the facade over the Window's media elements.
pub type MediaElementSourceResolver = Rc<dyn Fn(&HostValue) -> Option<Arc<dyn MediaElementAudioSourceProvider>>>;

/// The Window bootstrap's Web Audio installer: `(global, native) => void`.
pub const BOOTSTRAP_SOURCE: &str = include_str!("web_audio.js");

/// The realm global's native the bootstrap captures and removes.
pub const WEB_AUDIO_NATIVE: &str = "__webaudio";

struct State {
    devices: Arc<dyn AudioDeviceFactory>,
    contexts: HashMap<u64, BaseAudioContext>,
    next_context: u64,
    dispatcher: Option<JavaScriptFunction>,
    /// decodeAudioData requests: request -> promise.
    decodes: HashMap<u64, u64>,
    next_request: u64,
}

/// The Window's Web Audio state.
pub struct WindowWebAudio {
    decoder: Option<Arc<dyn webaudio::decode::AudioDecoderProvider>>,
    state: RefCell<State>,
    notifications: Arc<NotificationQueue>,
    /// Posts one notification as a task on the Window's task runner (bound
    /// by the facade).
    poster: RefCell<Option<Rc<dyn Fn(Notification)>>>,
    /// The Window's media elements' audio source providers.
    media_elements: RefCell<Option<MediaElementSourceResolver>>,
}

impl WindowWebAudio {
    /// `devices`: the embedder's output (None: the null device).
    pub fn new(
        devices: Option<Arc<dyn AudioDeviceFactory>>,
        decoder: Option<Arc<dyn webaudio::decode::AudioDecoderProvider>>,
    ) -> Rc<Self> {
        Rc::new(Self {
            decoder,
            state: RefCell::new(State {
                devices: devices.unwrap_or_else(|| Arc::new(NullAudioDeviceFactory)),
                contexts: HashMap::new(),
                next_context: 1,
                dispatcher: None,
                decodes: HashMap::new(),
                next_request: 1,
            }),
            notifications: NotificationQueue::new(),
            poster: RefCell::new(None),
            media_elements: RefCell::new(None),
        })
    }

    /// The Window's media elements (createMediaElementSource's element
    /// argument), bound by the facade.
    pub fn SetMediaElementSourceResolver(&self, resolver: MediaElementSourceResolver) {
        *self.media_elements.borrow_mut() = Some(resolver);
    }

    /// The Window task runner's poster for this state's notifications.
    pub fn SetPoster(&self, poster: Rc<dyn Fn(Notification)>) {
        *self.poster.borrow_mut() = Some(poster);
    }

    /// The cross-thread source's take: every posted notification becomes
    /// one task (`RunNotification` runs in it).
    pub fn PostTakenNotifications(&self) {
        let poster = self.poster.borrow().clone();
        let Some(poster) = poster else {
            return;
        };
        for notification in self.TakeNotifications() {
            poster(notification);
        }
    }

    /// The document thread's current wake, read at each native call (the
    /// embedding may bind it after the Window was created).
    pub fn SetWake(&self, wake: Option<Wake>) {
        self.notifications.SetWake(wake);
    }

    /// Whether a render or decoder thread posted a notification.
    pub fn HasPostedNotifications(&self) -> bool {
        self.notifications.HasPosted()
    }

    /// The posted notifications, each to run as its own task.
    pub fn TakeNotifications(&self) -> Vec<Notification> {
        self.notifications.Take()
    }

    /// LocalDOMWindow destruction (ExecutionContext::ContextDestroyed):
    /// every context stops rendering.
    pub fn ContextDestroyed(&self) {
        self.poster.borrow_mut().take();
        let contexts: Vec<BaseAudioContext> = {
            let mut state = self.state.borrow_mut();
            state.dispatcher = None;
            state.decodes.clear();
            state.contexts.drain().map(|(_, context)| context).collect()
        };
        for mut context in contexts {
            let _ = context.Shutdown("Audio context is going away");
        }
    }

    /// The task of one notification: the dispatcher and the argument lists
    /// to call it with, in order.
    pub fn RunNotification(&self, notification: Notification) -> Option<(JavaScriptFunction, Vec<Vec<HostValue>>)> {
        let mut state = self.state.borrow_mut();
        let dispatcher = state.dispatcher.clone()?;
        let calls = match notification {
            Notification::DecodeComplete { request, result } => {
                let promise = state.decodes.remove(&request)?;
                match result {
                    Ok(decoded) => {
                        let mut call = vec![
                            HostValue::String("decoded".into()),
                            HostValue::Number(promise as f64),
                            HostValue::Number(decoded.sample_rate as f64),
                            HostValue::Number(decoded.length as f64),
                        ];
                        call.extend(decoded.channels.iter().map(|channel| F32Bytes(channel)));
                        vec![call]
                    }
                    Err(message) => vec![RejectCall(promise, "EncodingError", &message)],
                }
            }
            Notification::SourceEnded { context, .. }
            | Notification::RenderingStarted { context }
            | Notification::StateChange { context }
            | Notification::OfflineSuspended { context, .. }
            | Notification::OfflineComplete { context, .. } => {
                let audio_context = state.contexts.get_mut(&context)?;
                let events = audio_context.HandleNotification(notification);
                EventCalls(context, events)
            }
        };
        Some((dispatcher, calls))
    }

    /// The `__webaudio` native: `arguments[0]` names the operation.
    pub fn Invoke(&self, arguments: &[HostValue]) -> HostResult {
        let operation = Text(arguments, 0).unwrap_or_default();
        let result = self.Dispatch(&operation, &arguments[arguments.len().min(1)..]);
        match result {
            Ok(value) => HostResult {
                value,
                ..Default::default()
            },
            Err(error) => HostResult {
                value: HostValue::Record(vec![
                    ("__webAudioError".to_owned(), HostValue::String(error.name.into())),
                    ("message".to_owned(), HostValue::String(error.message)),
                ]),
                ..Default::default()
            },
        }
    }

    fn Dispatch(&self, operation: &str, a: &[HostValue]) -> Result<HostValue, WebAudioError> {
        let mut state = self.state.borrow_mut();
        let state = &mut *state;
        let undefined = HostValue::default();
        match operation {
            "install" => {
                if let Some(HostValue::JavaScriptFunction(function)) = a.first() {
                    state.dispatcher = Some(function.clone());
                }
                Ok(undefined)
            }
            "audioContext" => {
                let id = state.next_context;
                let context = BaseAudioContext::CreateRealtime(
                    id,
                    Number(a, 0).map(|rate| rate as f32),
                    Number(a, 1).unwrap_or(0.0),
                    Bool(a, 2),
                    &*state.devices,
                    self.notifications.clone(),
                )?;
                state.next_context += 1;
                let info = vec![
                    HostValue::Number(id as f64),
                    HostValue::Number(context.SampleRate() as f64),
                    HostValue::Number(context.BaseLatency()),
                    HostValue::Number(context.OutputLatency()),
                    HostValue::Number(context.MaxChannelCount() as f64),
                    NodeInfoValue(&context.DestinationNode()),
                    NodeInfoValue(&context.ListenerNode()),
                ];
                state.contexts.insert(id, context);
                Ok(HostValue::Array(info))
            }
            "offlineContext" => {
                let id = state.next_context;
                let context = BaseAudioContext::CreateOffline(
                    id,
                    Number(a, 0).unwrap_or(0.0) as u32,
                    Number(a, 1).unwrap_or(0.0) as u32,
                    Number(a, 2).unwrap_or(0.0) as f32,
                    self.notifications.clone(),
                )?;
                state.next_context += 1;
                let info = vec![
                    HostValue::Number(id as f64),
                    HostValue::Number(context.SampleRate() as f64),
                    HostValue::Number(context.Length() as f64),
                    HostValue::Number(context.MaxChannelCount() as f64),
                    NodeInfoValue(&context.DestinationNode()),
                    NodeInfoValue(&context.ListenerNode()),
                ];
                state.contexts.insert(id, context);
                Ok(HostValue::Array(info))
            }
            "decode" => {
                let context = Context(state, a, 0)?;
                let sample_rate = context.SampleRate();
                let bytes = Bytes(a, 1).map(|bytes| bytes.to_vec()).unwrap_or_default();
                let promise = Number(a, 2).unwrap_or(0.0) as u64;
                let request = state.next_request;
                state.next_request += 1;
                state.decodes.insert(request, promise);
                webaudio::decode::DecodeAudioData(self.decoder.clone(), bytes, sample_rate, request, self.notifications.clone());
                Ok(undefined)
            }
            _ => {
                let id = Number(a, 0).unwrap_or(0.0) as u64;
                // createNode's MediaElementAudioSourceOptions.mediaElement
                // (the 13th argument after the operation).
                let media_element = if operation == "createNode" {
                    let resolver = self.media_elements.borrow().clone();
                    match (resolver, a.get(12)) {
                        (Some(resolver), Some(element)) => resolver(element).map(MediaElementSource),
                        _ => None,
                    }
                } else {
                    None
                };
                let context = Context(state, a, 0)?;
                Self::ContextOperation(id, context, operation, &a[1.min(a.len())..], media_element)
            }
        }
    }

    fn ContextOperation(
        id: u64,
        context: &mut BaseAudioContext,
        operation: &str,
        a: &[HostValue],
        media_element: Option<MediaElementSource>,
    ) -> Result<HostValue, WebAudioError> {
        let undefined = HostValue::default();
        let node = || Number(a, 0).unwrap_or(0.0) as u64;
        let param = || Number(a, 1).unwrap_or(0.0) as u32;
        match operation {
            "state" => Ok(HostValue::String(context.State().Name().into())),
            "currentTime" => Ok(HostValue::Number(context.CurrentTime())),
            "resume" => {
                let events = context.Resume(Number(a, 0).unwrap_or(0.0) as u64, Bool(a, 1));
                Ok(EventsValue(id, events))
            }
            "suspend" => Ok(EventsValue(id, context.Suspend(Number(a, 0).unwrap_or(0.0) as u64))),
            "suspendAt" => {
                let events = context.SuspendOfflineAt(Number(a, 0).unwrap_or(-1.0), Number(a, 1).unwrap_or(0.0) as u64);
                Ok(EventsValue(id, events))
            }
            "close" => Ok(EventsValue(id, context.Close(Number(a, 0).unwrap_or(0.0) as u64))),
            "startRendering" => {
                context.StartOfflineRendering(Number(a, 0).unwrap_or(0.0) as u64)?;
                Ok(undefined)
            }
            "createNode" => {
                let kind_name = Text(a, 0).unwrap_or_default();
                let kind = NodeKind::Parse(&kind_name)
                    .ok_or_else(|| WebAudioError::new("NotSupportedError", format!("{kind_name} is not supported")))?;
                let mut options = NodeOptions::new(kind);
                options.channel_count = Number(a, 1).map(|count| count as u32);
                options.channel_count_mode = match Text(a, 2) {
                    Some(mode) => Some(ChannelCountMode::Parse(&mode).ok_or_else(|| EnumError(&mode, "ChannelCountMode"))?),
                    None => None,
                };
                options.channel_interpretation = match Text(a, 3) {
                    Some(value) => {
                        Some(ChannelInterpretation::Parse(&value).ok_or_else(|| EnumError(&value, "ChannelInterpretation"))?)
                    }
                    None => None,
                };
                if let Some(max_delay) = Number(a, 4) {
                    options.max_delay_time = max_delay;
                }
                if let Some(ports) = Number(a, 5) {
                    options.number_of_ports = ports as u32;
                }
                if let Some(bytes) = Bytes(a, 6) {
                    options.feedforward = F64s(&bytes);
                }
                if let Some(bytes) = Bytes(a, 7) {
                    options.feedback = F64s(&bytes);
                }
                if let Some(size) = Number(a, 8) {
                    options.buffer_size = size as u32;
                }
                if let Some(inputs) = Number(a, 9) {
                    options.script_inputs = inputs as u32;
                }
                if let Some(outputs) = Number(a, 10) {
                    options.script_outputs = outputs as u32;
                }
                options.media_element = media_element;
                let info = context.CreateNode(options)?;
                Ok(NodeInfoValue(&info))
            }
            "connect" => {
                let output = Number(a, 1).unwrap_or(0.0) as u32;
                let destination = Number(a, 2).unwrap_or(0.0) as u64;
                let input = Number(a, 3).unwrap_or(0.0) as u32;
                context.Connect(node(), output, destination, input)?;
                Ok(undefined)
            }
            "connectParam" => {
                let output = Number(a, 1).unwrap_or(0.0) as u32;
                let target = Number(a, 2).unwrap_or(0.0) as u64;
                let index = Number(a, 3).unwrap_or(0.0) as u32;
                context.ConnectParam(node(), output, target, index)?;
                Ok(undefined)
            }
            "disconnect" => {
                context.Disconnect(
                    node(),
                    Number(a, 1).map(|output| output as u32),
                    Number(a, 2).map(|target| target as u64),
                    Number(a, 3).map(|input| input as u32),
                    Number(a, 4).map(|param| param as u32),
                )?;
                Ok(undefined)
            }
            "channel" => {
                let which = Text(a, 1).unwrap_or_default();
                let value = a.get(2).filter(|value| !matches!(value, HostValue::Undefined(_)));
                match (which.as_str(), value) {
                    ("count", None) => Ok(HostValue::Number(context.ChannelCount(node())? as f64)),
                    ("count", Some(_)) => {
                        context.SetChannelCount(node(), Number(a, 2).unwrap_or(0.0) as u32)?;
                        Ok(undefined)
                    }
                    ("mode", None) => Ok(HostValue::String(context.ChannelCountMode(node())?.Name().into())),
                    ("mode", Some(_)) => {
                        let text = Text(a, 2).unwrap_or_default();
                        // An invalid enumeration value is ignored (IDL enum
                        // attribute assignment).
                        if let Some(mode) = ChannelCountMode::Parse(&text) {
                            context.SetChannelCountMode(node(), mode)?;
                        }
                        Ok(undefined)
                    }
                    ("interpretation", None) => {
                        Ok(HostValue::String(context.ChannelInterpretation(node())?.Name().into()))
                    }
                    ("interpretation", Some(_)) => {
                        let text = Text(a, 2).unwrap_or_default();
                        if let Some(interpretation) = ChannelInterpretation::Parse(&text) {
                            context.SetChannelInterpretation(node(), interpretation)?;
                        }
                        Ok(undefined)
                    }
                    _ => Ok(undefined),
                }
            }
            "paramValue" => Ok(HostValue::Number(context.ParamValue(node(), param())? as f64)),
            "setParamValue" => {
                context.SetParamValue(node(), param(), Number(a, 2).unwrap_or(0.0) as f32)?;
                Ok(undefined)
            }
            "automationRate" => match Text(a, 2) {
                None => Ok(HostValue::String(context.AutomationRate(node(), param())?.Name().into())),
                Some(text) => {
                    if let Some(rate) = AutomationRate::Parse(&text) {
                        context.SetAutomationRate(node(), param(), rate)?;
                    }
                    Ok(undefined)
                }
            },
            "automate" => {
                let method = Text(a, 2).unwrap_or_default();
                let number = |index: usize| Number(a, index).unwrap_or(0.0);
                let call = match method.as_str() {
                    "setValueAtTime" => ParamCall::SetValueAtTime {
                        value: number(3) as f32,
                        time: number(4),
                    },
                    "linearRampToValueAtTime" => ParamCall::LinearRampToValueAtTime {
                        value: number(3) as f32,
                        time: number(4),
                    },
                    "exponentialRampToValueAtTime" => ParamCall::ExponentialRampToValueAtTime {
                        value: number(3) as f32,
                        time: number(4),
                    },
                    "setTargetAtTime" => ParamCall::SetTargetAtTime {
                        target: number(3) as f32,
                        time: number(4),
                        time_constant: number(5),
                    },
                    "setValueCurveAtTime" => ParamCall::SetValueCurveAtTime {
                        curve: Bytes(a, 3).map(|bytes| F32s(&bytes)).unwrap_or_default().into(),
                        time: number(4),
                        duration: number(5),
                    },
                    "cancelScheduledValues" => ParamCall::CancelScheduledValues { time: number(3) },
                    "cancelAndHoldAtTime" => ParamCall::CancelAndHoldAtTime { time: number(3) },
                    _ => return Err(WebAudioError::new("TypeError", format!("unknown automation {method}"))),
                };
                context.ParamAutomation(node(), param(), call)?;
                Ok(undefined)
            }
            "property" => {
                let name = Text(a, 1).unwrap_or_default();
                let text = || Text(a, 2).unwrap_or_default();
                let number = || Number(a, 2).unwrap_or(0.0);
                let property = match name.as_str() {
                    "oscillatorType" => match OscillatorType::Parse(&text()) {
                        Some(kind) => NodeProperty::OscillatorType(kind),
                        None => return Ok(undefined),
                    },
                    "periodicWave" => NodeProperty::PeriodicWave(Arc::new(PeriodicWaveData {
                        real: Bytes(a, 2).map(|bytes| F32s(&bytes)).unwrap_or_default(),
                        imag: Bytes(a, 3).map(|bytes| F32s(&bytes)).unwrap_or_default(),
                        disable_normalization: Bool(a, 4),
                    })),
                    "buffer" => NodeProperty::Buffer(BufferArgument(a, 2)),
                    "convolverBuffer" => NodeProperty::ConvolverBuffer(BufferArgument(a, 2)),
                    "loop" => NodeProperty::Loop(Bool(a, 2)),
                    "loopStart" => NodeProperty::LoopStart(number()),
                    "loopEnd" => NodeProperty::LoopEnd(number()),
                    "biquadType" => match BiquadFilterType::Parse(&text()) {
                        Some(kind) => NodeProperty::BiquadType(kind),
                        None => return Ok(undefined),
                    },
                    "curve" => NodeProperty::Curve(Bytes(a, 2).map(|bytes| F32s(&bytes).into())),
                    "oversample" => match OverSampleType::Parse(&text()) {
                        Some(kind) => NodeProperty::Oversample(kind),
                        None => return Ok(undefined),
                    },
                    "normalize" => NodeProperty::Normalize(Bool(a, 2)),
                    "panningModel" => match PanningModel::Parse(&text()) {
                        Some(model) => NodeProperty::PanningModel(model),
                        None => return Ok(undefined),
                    },
                    "distanceModel" => match DistanceModel::Parse(&text()) {
                        Some(model) => NodeProperty::DistanceModel(model),
                        None => return Ok(undefined),
                    },
                    "refDistance" => NodeProperty::RefDistance(number()),
                    "maxDistance" => NodeProperty::MaxDistance(number()),
                    "rolloffFactor" => NodeProperty::RolloffFactor(number()),
                    "coneInnerAngle" => NodeProperty::ConeInnerAngle(number()),
                    "coneOuterAngle" => NodeProperty::ConeOuterAngle(number()),
                    "coneOuterGain" => NodeProperty::ConeOuterGain(number()),
                    _ => return Err(WebAudioError::new("TypeError", format!("unknown property {name}"))),
                };
                context.SetNodeProperty(node(), property)?;
                Ok(undefined)
            }
            "analyser" => {
                let decibels = match (Number(a, 2), Number(a, 3)) {
                    (Some(min), Some(max)) => Some((min, max)),
                    _ => None,
                };
                context.SetAnalyser(node(), Number(a, 1).map(|size| size as u32), decibels, Number(a, 4))?;
                Ok(undefined)
            }
            "analyserData" => {
                let analyser = context.Analyser(node())?;
                let length = Number(a, 2).unwrap_or(0.0).max(0.0) as usize;
                Ok(match Text(a, 1).unwrap_or_default().as_str() {
                    "floatFrequency" => F32Bytes(&analyser.FloatFrequencyData(length)),
                    "byteFrequency" => HostValue::Bytes(Arc::from(analyser.ByteFrequencyData(length))),
                    "floatTimeDomain" => F32Bytes(&analyser.FloatTimeDomainData(length)),
                    "byteTimeDomain" => HostValue::Bytes(Arc::from(analyser.ByteTimeDomainData(length))),
                    _ => undefined,
                })
            }
            "reduction" => Ok(HostValue::Number(context.CompressorReduction(node())? as f64)),
            "frequencyResponse" => {
                let frequencies = Bytes(a, 1).map(|bytes| F32s(&bytes)).unwrap_or_default();
                let (magnitude, phase) = context.FrequencyResponse(node(), &frequencies)?;
                Ok(HostValue::Array(vec![F32Bytes(&magnitude), F32Bytes(&phase)]))
            }
            "start" => {
                context.Start(node(), Number(a, 1).unwrap_or(0.0), Number(a, 2), Number(a, 3), Bool(a, 4))?;
                Ok(undefined)
            }
            "stop" => {
                context.Stop(node(), Number(a, 1).unwrap_or(0.0))?;
                Ok(undefined)
            }
            "release" => {
                context.Release(node());
                Ok(undefined)
            }
            _ => Err(WebAudioError::new("TypeError", format!("unknown Web Audio operation {operation}"))),
        }
    }
}

fn Context<'a>(state: &'a mut State, a: &[HostValue], index: usize) -> Result<&'a mut BaseAudioContext, WebAudioError> {
    let id = Number(a, index).unwrap_or(0.0) as u64;
    state
        .contexts
        .get_mut(&id)
        .ok_or_else(|| WebAudioError::new("InvalidStateError", "The AudioContext is no longer available."))
}

fn EnumError(value: &str, name: &str) -> WebAudioError {
    WebAudioError::new(
        "TypeError",
        format!("The provided value '{value}' is not a valid enum value of type {name}."),
    )
}

fn Number(a: &[HostValue], index: usize) -> Option<f64> {
    match a.get(index)? {
        HostValue::Number(number) => Some(*number),
        HostValue::Boolean(flag) => Some(if *flag { 1.0 } else { 0.0 }),
        _ => None,
    }
}

fn Bool(a: &[HostValue], index: usize) -> bool {
    match a.get(index) {
        Some(HostValue::Boolean(flag)) => *flag,
        Some(HostValue::Number(number)) => *number != 0.0,
        _ => false,
    }
}

fn Text(a: &[HostValue], index: usize) -> Option<String> {
    match a.get(index)? {
        HostValue::String(text) => Some(text.clone()),
        HostValue::String16(units) => Some(String::from_utf16_lossy(units)),
        _ => None,
    }
}

fn Bytes(a: &[HostValue], index: usize) -> Option<Arc<[u8]>> {
    match a.get(index)? {
        HostValue::Bytes(bytes) => Some(bytes.clone()),
        _ => None,
    }
}

fn F32s(bytes: &[u8]) -> Vec<f32> {
    bytes
        .chunks_exact(4)
        .map(|chunk| f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
        .collect()
}

fn F64s(bytes: &[u8]) -> Vec<f64> {
    bytes
        .chunks_exact(8)
        .map(|chunk| f64::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3], chunk[4], chunk[5], chunk[6], chunk[7]]))
        .collect()
}

fn F32Bytes(values: &[f32]) -> HostValue {
    let mut bytes = Vec::with_capacity(values.len() * 4);
    for value in values {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    HostValue::Bytes(Arc::from(bytes))
}

// An AudioBuffer's contents: (sampleRate, channel ArrayBuffers...), or null.
fn BufferArgument(a: &[HostValue], index: usize) -> Option<Arc<webaudio::AudioBufferData>> {
    let sample_rate = Number(a, index)? as f32;
    let channels: Vec<Vec<f32>> = a[index + 1..]
        .iter()
        .filter_map(|value| match value {
            HostValue::Bytes(bytes) => Some(F32s(bytes)),
            _ => None,
        })
        .collect();
    if channels.is_empty() {
        return None;
    }
    Some(AudioBufferContents(sample_rate, channels))
}

fn NodeInfoValue(info: &NodeInfo) -> HostValue {
    HostValue::Array(vec![
        HostValue::Number(info.id as f64),
        HostValue::Number(info.inputs as f64),
        HostValue::Number(info.outputs as f64),
        HostValue::Number(info.channel_count as f64),
        HostValue::String(info.mode.Name().into()),
        HostValue::String(info.interpretation.Name().into()),
        HostValue::Array(
            info.params
                .iter()
                .map(|param| {
                    HostValue::Array(vec![
                        HostValue::String(param.name.into()),
                        HostValue::Number(param.default_value as f64),
                        HostValue::Number(param.min_value as f64),
                        HostValue::Number(param.max_value as f64),
                        HostValue::String(param.rate.Name().into()),
                    ])
                })
                .collect(),
        ),
    ])
}

fn RejectCall(promise: u64, name: &str, message: &str) -> Vec<HostValue> {
    vec![
        HostValue::String("reject".into()),
        HostValue::Number(promise as f64),
        HostValue::String(name.into()),
        HostValue::String(message.into()),
    ]
}

// The dispatcher's argument lists for a context's events.
fn EventCalls(context: u64, events: Vec<ContextEvent>) -> Vec<Vec<HostValue>> {
    events
        .into_iter()
        .map(|event| match event {
            ContextEvent::ResolvePromise(promise) => {
                vec![HostValue::String("resolve".into()), HostValue::Number(promise as f64)]
            }
            ContextEvent::RejectPromise { promise, name, message } => RejectCall(promise, name, &message),
            ContextEvent::StateChange => vec![HostValue::String("statechange".into()), HostValue::Number(context as f64)],
            ContextEvent::Ended(node) => vec![
                HostValue::String("ended".into()),
                HostValue::Number(context as f64),
                HostValue::Number(node as f64),
            ],
            ContextEvent::Complete {
                promise,
                sample_rate,
                rendered,
            } => {
                let length = rendered.first().map_or(0, Vec::len);
                let mut call = vec![
                    HostValue::String("complete".into()),
                    HostValue::Number(context as f64),
                    HostValue::Number(promise as f64),
                    HostValue::Number(sample_rate as f64),
                    HostValue::Number(length as f64),
                ];
                call.extend(rendered.iter().map(|channel| F32Bytes(channel)));
                call
            }
        })
        .collect()
}

// Immediate events returned to the calling script (settled at once, as
// Blink's resolver->Resolve() in the method).
fn EventsValue(context: u64, events: Vec<ContextEvent>) -> HostValue {
    HostValue::Array(EventCalls(context, events).into_iter().map(HostValue::Array).collect())
}
