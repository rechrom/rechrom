//! The control-thread side of BaseAudioContext / AudioContext /
//! OfflineAudioContext (modules/webaudio/base_audio_context.cc,
//! audio_context.cc, offline_audio_context.cc) and of each AudioNode /
//! AudioParam (audio_node.cc, audio_param.cc): state, autoplay policy,
//! validation, and the graph changes handed to the render thread.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use crate::audio_bus::{ChannelCountMode, ChannelInterpretation, IsValidAudioBufferSampleRate, MAX_NUMBER_OF_CHANNELS, RENDER_QUANTUM_FRAMES};
use crate::graph::{Connection, ConnectionTarget, GraphCommand, RenderGraph, DESTINATION_NODE, LISTENER_NODE};
use crate::nodes::filters::{BiquadCoefficientsFor, BiquadFrequencyResponse, IIRFrequencyResponse};
use crate::nodes::{
    AnalyserShared, AudioBufferData, BiquadFilterType, NodeKind, NodeOptions, NodeProperty, NodeShape, NodeSharedState,
    ScheduleCall,
};
use crate::param::{AutomationRate, ParamCall, ParamDescriptor, ParamTimeline};
use crate::periodic_wave::OscillatorType;
use crate::platform::{AudioDevice, AudioDeviceFactory, AudioDeviceParams};
use crate::renderer::{ContextShared, Notification, NotificationQueue, RealtimeRenderer, StartOfflineRendering};

/// A DOMException (or ECMAScript error) the bindings throw or reject with:
/// `name` is the DOMException name, or "TypeError" / "RangeError".
#[derive(Clone, Debug)]
pub struct WebAudioError {
    pub name: &'static str,
    pub message: String,
}

impl WebAudioError {
    pub fn new(name: &'static str, message: impl Into<String>) -> Self {
        Self {
            name,
            message: message.into(),
        }
    }
}

type Result<T> = std::result::Result<T, WebAudioError>;

/// AudioContextState.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContextState {
    Suspended,
    Running,
    Closed,
}

impl ContextState {
    pub fn Name(self) -> &'static str {
        match self {
            Self::Suspended => "suspended",
            Self::Running => "running",
            Self::Closed => "closed",
        }
    }
}

/// What a control-thread task does in script when a notification is
/// handled (promise settlements and events, in order).
#[derive(Debug)]
pub enum ContextEvent {
    ResolvePromise(u64),
    RejectPromise { promise: u64, name: &'static str, message: String },
    /// Dispatch `statechange` at the context.
    StateChange,
    /// Dispatch `ended` at the source node.
    Ended(u64),
    /// OfflineAudioContext's `complete` event and startRendering's
    /// resolution with the rendered buffer.
    Complete { promise: u64, sample_rate: f32, rendered: Vec<Vec<f32>> },
}

/// An AudioParam the bindings expose.
#[derive(Clone, Debug)]
pub struct ParamInfo {
    pub name: &'static str,
    pub default_value: f32,
    pub min_value: f32,
    pub max_value: f32,
    pub rate: AutomationRate,
}

/// A created node, as the bindings describe it.
#[derive(Clone, Debug)]
pub struct NodeInfo {
    pub id: u64,
    pub inputs: u32,
    pub outputs: u32,
    pub channel_count: u32,
    pub mode: ChannelCountMode,
    pub interpretation: ChannelInterpretation,
    pub params: Vec<ParamInfo>,
}

struct ParamRecord {
    descriptor: ParamDescriptor,
    value: f32,
    rate: AutomationRate,
    timeline: ParamTimeline,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SourceState {
    Unscheduled,
    Scheduled,
    Finished,
}

struct NodeRecord {
    kind: NodeKind,
    inputs: u32,
    outputs: u32,
    channel_count: u32,
    mode: ChannelCountMode,
    interpretation: ChannelInterpretation,
    params: Vec<ParamRecord>,
    /// The node's outgoing connections (AudioNodeOutput's inputs / params).
    connections: Vec<Connection>,
    source: SourceState,
    buffer_set: bool,
    biquad_type: BiquadFilterType,
    iir: Option<(Vec<f64>, Vec<f64>)>,
    analyser: Option<Arc<AnalyserShared>>,
    reduction: Option<Arc<AtomicU32>>,
    /// ScriptProcessorNode's fixed channel count.
    fixed_channel_count: Option<u32>,
}

enum Rendering {
    Realtime {
        device: Box<dyn AudioDevice>,
        rendering: bool,
    },
    Offline {
        length: u64,
        graph: Option<RenderGraph>,
        started: bool,
        render_promise: Option<u64>,
    },
}

/// BaseAudioContext on the control thread.
pub struct BaseAudioContext {
    id: u64,
    shared: Arc<ContextShared>,
    rendering: Rendering,
    state: ContextState,
    sample_rate: f32,
    max_channel_count: u32,
    base_latency: f64,
    output_latency: f64,
    nodes: HashMap<u64, NodeRecord>,
    next_node: u64,
    // AudioContext's autoplay state (UpdateAutoplayRequirement).
    user_gesture_required: bool,
    suspended_by_user: bool,
    pending_resumes: Vec<u64>,
    /// OfflineAudioContext.suspend promises by frame.
    offline_suspends: HashMap<u64, u64>,
}

fn ChannelCountError(count: u32) -> WebAudioError {
    WebAudioError::new(
        "NotSupportedError",
        format!("The channel count provided ({count}) is outside the range [1, {MAX_NUMBER_OF_CHANNELS}]."),
    )
}

impl BaseAudioContext {
    fn New(
        id: u64,
        shared: Arc<ContextShared>,
        rendering: Rendering,
        sample_rate: f32,
        destination_channels: u32,
        max_channel_count: u32,
        base_latency: f64,
        output_latency: f64,
    ) -> Self {
        let mut nodes = HashMap::new();
        let destination_shape = NodeShape::For(&NodeOptions::new(NodeKind::Destination), destination_channels);
        nodes.insert(
            DESTINATION_NODE,
            NodeRecord::New(NodeKind::Destination, destination_shape, Vec::new()),
        );
        let listener = NodeKind::Listener.Params(sample_rate);
        nodes.insert(
            LISTENER_NODE,
            NodeRecord::New(NodeKind::Listener, NodeShape::For(&NodeOptions::new(NodeKind::Listener), 2), listener),
        );
        Self {
            id,
            shared,
            rendering,
            state: ContextState::Suspended,
            sample_rate,
            max_channel_count,
            base_latency,
            output_latency,
            nodes,
            next_node: 3,
            user_gesture_required: false,
            suspended_by_user: false,
            pending_resumes: Vec::new(),
            offline_suspends: HashMap::new(),
        }
    }

    /// AudioContext::Create: opens the device; the context starts rendering
    /// at once only when autoplay allows it (kDocumentUserActivationRequired:
    /// the document has sticky user activation).
    pub fn CreateRealtime(
        id: u64,
        sample_rate: Option<f32>,
        latency_hint: f64,
        user_activation: bool,
        devices: &dyn AudioDeviceFactory,
        notifications: Arc<NotificationQueue>,
    ) -> Result<Self> {
        if let Some(rate) = sample_rate {
            if !IsValidAudioBufferSampleRate(rate) {
                return Err(WebAudioError::new(
                    "NotSupportedError",
                    format!("The hardware sample rate provided ({rate}) is outside the range [3000, 768000]."),
                ));
            }
        }
        let shared = ContextShared::new(id, sample_rate.unwrap_or(0.0), 2, notifications);
        let renderer = RealtimeRenderer::new(shared.clone());
        let device = devices.CreateAudioDevice(
            &AudioDeviceParams {
                sample_rate,
                latency_hint,
            },
            Box::new(renderer),
        );
        let info = device.Info();
        let rate = sample_rate.unwrap_or(info.sample_rate);
        shared.sample_rate.store(rate.to_bits(), Ordering::Release);
        let max_channels = info.channels.clamp(1, MAX_NUMBER_OF_CHANNELS);
        let destination_channels = max_channels.min(2);
        shared.destination_channels.store(destination_channels, Ordering::Release);
        let frames = info.frames_per_buffer.max(RENDER_QUANTUM_FRAMES as u32) as f64;
        let mut context = Self::New(
            id,
            shared,
            Rendering::Realtime {
                device,
                rendering: false,
            },
            rate,
            destination_channels,
            max_channels,
            frames / rate as f64,
            info.frames_per_buffer as f64 / rate as f64,
        );
        // UpdateAutoplayRequirement + MaybeAllowAutoplayWithUnlockType
        // (kContextConstructor).
        context.user_gesture_required = !user_activation;
        if context.IsAllowedToStart() {
            context.StartRendering();
            // ScheduleInitialTransitionToRunning with the
            // AudioContextAsyncStateTransitions feature off (experimental at
            // the pinned revision): running at once.
            context.SetContextState(ContextState::Running);
        }
        Ok(context)
    }

    /// OfflineAudioContext::Create.
    pub fn CreateOffline(
        id: u64,
        number_of_channels: u32,
        length: u32,
        sample_rate: f32,
        notifications: Arc<NotificationQueue>,
    ) -> Result<Self> {
        if number_of_channels == 0 || number_of_channels > MAX_NUMBER_OF_CHANNELS {
            return Err(WebAudioError::new(
                "NotSupportedError",
                format!("The number of channels provided ({number_of_channels}) is outside the range [1, {MAX_NUMBER_OF_CHANNELS}]."),
            ));
        }
        if length == 0 {
            return Err(WebAudioError::new(
                "NotSupportedError",
                "The number of frames provided (0) is less than the minimum bound (1).",
            ));
        }
        if !IsValidAudioBufferSampleRate(sample_rate) {
            return Err(WebAudioError::new(
                "NotSupportedError",
                format!("The sampleRate provided ({sample_rate}) is outside the range [3000, 768000]."),
            ));
        }
        let shared = ContextShared::new(id, sample_rate, number_of_channels, notifications);
        let graph = RenderGraph::new(sample_rate, number_of_channels);
        Ok(Self::New(
            id,
            shared,
            Rendering::Offline {
                length: length as u64,
                graph: Some(graph),
                started: false,
                render_promise: None,
            },
            sample_rate,
            number_of_channels,
            number_of_channels,
            0.0,
            0.0,
        ))
    }

    pub fn Id(&self) -> u64 {
        self.id
    }
    pub fn SampleRate(&self) -> f32 {
        self.sample_rate
    }
    /// BaseAudioContext::currentTime.
    pub fn CurrentTime(&self) -> f64 {
        self.shared.current_frame.load(Ordering::Acquire) as f64 / self.sample_rate as f64
    }
    pub fn State(&self) -> ContextState {
        self.state
    }
    pub fn BaseLatency(&self) -> f64 {
        self.base_latency
    }
    pub fn OutputLatency(&self) -> f64 {
        self.output_latency
    }
    /// AudioDestinationNode.maxChannelCount.
    pub fn MaxChannelCount(&self) -> u32 {
        self.max_channel_count
    }
    pub fn IsOffline(&self) -> bool {
        matches!(self.rendering, Rendering::Offline { .. })
    }
    /// OfflineAudioContext.length.
    pub fn Length(&self) -> u64 {
        match self.rendering {
            Rendering::Offline { length, .. } => length,
            Rendering::Realtime { .. } => 0,
        }
    }

    // BaseAudioContext::SetContextState: posts the statechange task.
    fn SetContextState(&mut self, state: ContextState) {
        if self.state == ContextState::Closed || self.state == state {
            return;
        }
        self.state = state;
        self.shared.notifications.Post(Notification::StateChange { context: self.id });
    }

    fn IsAllowedToStart(&self) -> bool {
        !self.user_gesture_required
    }

    // AudioContext::MaybeAllowAutoplayWithUnlockType.
    fn MaybeAllowAutoplay(&mut self, user_activation: bool) {
        if self.user_gesture_required && user_activation {
            self.user_gesture_required = false;
        }
    }

    // AudioContext::StartRendering -> the destination starts pulling.
    fn StartRendering(&mut self) {
        if let Rendering::Realtime { device, rendering } = &mut self.rendering {
            if !*rendering {
                device.Start();
                *rendering = true;
            }
            if !self.pending_resumes.is_empty() {
                self.shared.resume_pending.store(true, Ordering::Release);
            }
        }
    }

    fn StopDevice(&mut self) {
        if let Rendering::Realtime { device, rendering } = &mut self.rendering {
            if *rendering {
                device.Stop();
                *rendering = false;
            }
        }
    }

    /// AudioContext::resumeContext (or OfflineAudioContext's resume).
    /// Returns the events to run now (an immediate settlement); otherwise
    /// the promise settles from a later notification.
    pub fn Resume(&mut self, promise: u64, user_activation: bool) -> Vec<ContextEvent> {
        if self.state == ContextState::Closed {
            return vec![ContextEvent::RejectPromise {
                promise,
                name: "InvalidStateError",
                message: "Cannot resume a closed AudioContext.".into(),
            }];
        }
        if let Rendering::Offline { started, .. } = &self.rendering {
            // OfflineAudioContext::resumeContext.
            if !*started {
                return vec![ContextEvent::RejectPromise {
                    promise,
                    name: "InvalidStateError",
                    message: "cannot resume an offline context that has not started".into(),
                }];
            }
            if self.state == ContextState::Suspended {
                self.SetContextState(ContextState::Running);
                let (lock, condvar) = &self.shared.offline_resume;
                if let Ok(mut resumed) = lock.lock() {
                    *resumed = true;
                }
                condvar.notify_all();
            }
            return vec![ContextEvent::ResolvePromise(promise)];
        }
        self.suspended_by_user = false;
        if self.state == ContextState::Running {
            return vec![ContextEvent::ResolvePromise(promise)];
        }
        self.pending_resumes.push(promise);
        self.MaybeAllowAutoplay(user_activation);
        if self.IsAllowedToStart() {
            self.StartRendering();
        }
        Vec::new()
    }

    /// AudioContext::suspendContext (feature-off path: suspends at once).
    pub fn Suspend(&mut self, promise: u64) -> Vec<ContextEvent> {
        if self.state == ContextState::Closed {
            return vec![ContextEvent::RejectPromise {
                promise,
                name: "InvalidStateError",
                message: "Cannot suspend a closed AudioContext.".into(),
            }];
        }
        self.suspended_by_user = true;
        self.StopDevice();
        if self.state == ContextState::Running {
            self.SetContextState(ContextState::Suspended);
        }
        vec![ContextEvent::ResolvePromise(promise)]
    }

    /// OfflineAudioContext.suspend(suspendTime): resolved when rendering
    /// reaches the quantized frame.
    pub fn SuspendOfflineAt(&mut self, when: f64, promise: u64) -> Vec<ContextEvent> {
        let reject = |message: String| {
            vec![ContextEvent::RejectPromise {
                promise,
                name: "InvalidStateError",
                message,
            }]
        };
        let Rendering::Offline { length, .. } = self.rendering else {
            return reject("not an OfflineAudioContext".into());
        };
        if self.state == ContextState::Closed {
            return reject("Cannot schedule a suspend on a closed OfflineAudioContext.".into());
        }
        if !(when >= 0.0) {
            return reject(format!("negative suspend time ({when}) is not allowed"));
        }
        let duration = length as f64 / self.sample_rate as f64;
        if when >= duration {
            return reject(format!("cannot schedule a suspend at {when} seconds because it is greater than or equal to the total render duration of {duration} seconds"));
        }
        let quantum = RENDER_QUANTUM_FRAMES as u64;
        let frame = ((when * self.sample_rate as f64) as u64) / quantum * quantum;
        let current = self.shared.current_frame.load(Ordering::Acquire);
        if frame < current {
            return reject(format!("cannot schedule a suspend at frame {frame} ({when} seconds) because it is earlier than the current frame of {current}"));
        }
        if self.offline_suspends.contains_key(&frame) {
            return reject(format!("cannot schedule more than one suspend at frame {frame} ({when} seconds)"));
        }
        self.offline_suspends.insert(frame, promise);
        if let Ok(mut suspends) = self.shared.offline_suspends.lock() {
            suspends.insert(frame);
        }
        Vec::new()
    }

    /// AudioContext::closeContext.
    pub fn Close(&mut self, promise: u64) -> Vec<ContextEvent> {
        if self.state == ContextState::Closed {
            return vec![ContextEvent::RejectPromise {
                promise,
                name: "InvalidStateError",
                message: "Cannot close a closed AudioContext.".into(),
            }];
        }
        let mut events = self.Shutdown("Audio context is going away");
        events.push(ContextEvent::ResolvePromise(promise));
        events
    }

    /// ExecutionContext destruction (AudioContext::ContextDestroyed /
    /// Uninitialize) or close(): stop rendering and reject what waits.
    pub fn Shutdown(&mut self, reason: &str) -> Vec<ContextEvent> {
        self.StopDevice();
        self.shared.closed.store(true, std::sync::atomic::Ordering::Release);
        {
            let (lock, condvar) = &self.shared.offline_resume;
            if let Ok(mut resumed) = lock.lock() {
                *resumed = true;
            }
            condvar.notify_all();
        }
        self.SetContextState(ContextState::Closed);
        let mut events: Vec<ContextEvent> = self
            .pending_resumes
            .drain(..)
            .map(|promise| ContextEvent::RejectPromise {
                promise,
                name: "InvalidStateError",
                message: reason.into(),
            })
            .collect();
        events.extend(self.offline_suspends.drain().map(|(_, promise)| ContextEvent::RejectPromise {
            promise,
            name: "InvalidStateError",
            message: reason.into(),
        }));
        events
    }

    /// OfflineAudioContext::startOfflineRendering.
    pub fn StartOfflineRendering(&mut self, promise: u64) -> Result<()> {
        let state = self.state;
        let Rendering::Offline {
            length,
            graph,
            started,
            render_promise,
        } = &mut self.rendering
        else {
            return Err(WebAudioError::new("InvalidStateError", "not an OfflineAudioContext"));
        };
        if state == ContextState::Closed {
            return Err(WebAudioError::new(
                "InvalidStateError",
                "cannot call startRendering on an OfflineAudioContext in a stopped state.",
            ));
        }
        if *started {
            return Err(WebAudioError::new("InvalidStateError", "cannot call startRendering more than once"));
        }
        let Some(graph) = graph.take() else {
            return Err(WebAudioError::new("InvalidStateError", "cannot call startRendering more than once"));
        };
        *started = true;
        *render_promise = Some(promise);
        let length = *length;
        StartOfflineRendering(self.shared.clone(), graph, length);
        self.SetContextState(ContextState::Running);
        Ok(())
    }

    /// Run a notification addressed to this context as its control-thread
    /// task.
    pub fn HandleNotification(&mut self, notification: Notification) -> Vec<ContextEvent> {
        match notification {
            Notification::StateChange { .. } => vec![ContextEvent::StateChange],
            Notification::SourceEnded { node, .. } => {
                if let Some(record) = self.nodes.get_mut(&node) {
                    record.source = SourceState::Finished;
                }
                vec![ContextEvent::Ended(node)]
            }
            Notification::RenderingStarted { .. } => {
                // AudioContext::PerformCleanupPendingResumePromises.
                if self.pending_resumes.is_empty() {
                    return Vec::new();
                }
                if self.state == ContextState::Closed {
                    return self
                        .pending_resumes
                        .drain(..)
                        .map(|promise| ContextEvent::RejectPromise {
                            promise,
                            name: "InvalidStateError",
                            message: "Cannot resume a closed AudioContext.".into(),
                        })
                        .collect();
                }
                self.SetContextState(ContextState::Running);
                self.pending_resumes.drain(..).map(ContextEvent::ResolvePromise).collect()
            }
            Notification::OfflineSuspended { frame, .. } => {
                self.SetContextState(ContextState::Suspended);
                self.offline_suspends
                    .remove(&frame)
                    .map(ContextEvent::ResolvePromise)
                    .into_iter()
                    .collect()
            }
            Notification::OfflineComplete { rendered, .. } => {
                // OfflineAudioContext::FireCompletionEvent.
                self.SetContextState(ContextState::Closed);
                self.shared.closed.store(true, Ordering::Release);
                let promise = match &mut self.rendering {
                    Rendering::Offline { render_promise, .. } => render_promise.take(),
                    Rendering::Realtime { .. } => None,
                };
                match promise {
                    Some(promise) => vec![ContextEvent::Complete {
                        promise,
                        sample_rate: self.sample_rate,
                        rendered,
                    }],
                    None => Vec::new(),
                }
            }
            Notification::DecodeComplete { .. } => Vec::new(),
        }
    }

    // ---- AudioNode ----

    fn Record(&self, node: u64) -> Result<&NodeRecord> {
        self.nodes
            .get(&node)
            .ok_or_else(|| WebAudioError::new("InvalidAccessError", "the node belongs to no live graph"))
    }

    fn RecordMut(&mut self, node: u64) -> Result<&mut NodeRecord> {
        self.nodes
            .get_mut(&node)
            .ok_or_else(|| WebAudioError::new("InvalidAccessError", "the node belongs to no live graph"))
    }

    /// BaseAudioContext::create* / the node constructors.
    pub fn CreateNode(&mut self, mut options: NodeOptions) -> Result<NodeInfo> {
        match options.kind {
            NodeKind::Destination | NodeKind::Listener => {
                return Err(WebAudioError::new("TypeError", "Illegal constructor"));
            }
            NodeKind::Delay => {
                let max = options.max_delay_time;
                if !(max > 0.0 && max < 180.0) {
                    return Err(WebAudioError::new(
                        "NotSupportedError",
                        format!("The max delay time provided ({max}) is outside the range (0, 180)."),
                    ));
                }
            }
            NodeKind::ChannelSplitter | NodeKind::ChannelMerger => {
                let count = options.number_of_ports;
                if count == 0 || count > MAX_NUMBER_OF_CHANNELS {
                    let what = if options.kind == NodeKind::ChannelSplitter { "outputs" } else { "inputs" };
                    return Err(WebAudioError::new(
                        "IndexSizeError",
                        format!("The number of {what} provided ({count}) is outside the range [1, {MAX_NUMBER_OF_CHANNELS}]."),
                    ));
                }
            }
            NodeKind::IIRFilter => {
                let (feedforward, feedback) = (&options.feedforward, &options.feedback);
                if feedforward.is_empty() || feedforward.len() > 20 {
                    return Err(WebAudioError::new(
                        "NotSupportedError",
                        format!("The feedforward array length provided ({}) is outside the range [1, 20].", feedforward.len()),
                    ));
                }
                if feedback.is_empty() || feedback.len() > 20 {
                    return Err(WebAudioError::new(
                        "NotSupportedError",
                        format!("The feedback array length provided ({}) is outside the range [1, 20].", feedback.len()),
                    ));
                }
                if feedforward.iter().all(|value| *value == 0.0) {
                    return Err(WebAudioError::new("InvalidStateError", "At least one feedforward coefficient must be non-zero."));
                }
                if feedback[0] == 0.0 {
                    return Err(WebAudioError::new("InvalidStateError", "First feedback coefficient cannot be zero."));
                }
            }
            NodeKind::ScriptProcessor => {
                let size = options.buffer_size;
                if !matches!(size, 0 | 256 | 512 | 1024 | 2048 | 4096 | 8192 | 16384) {
                    return Err(WebAudioError::new(
                        "IndexSizeError",
                        format!("buffer size ({size}) must be 0 or a power of two between 256 and 16384."),
                    ));
                }
                if options.script_inputs == 0 && options.script_outputs == 0 {
                    return Err(WebAudioError::new(
                        "IndexSizeError",
                        "number of input channels and output channels cannot both be zero.",
                    ));
                }
                if options.script_inputs > MAX_NUMBER_OF_CHANNELS || options.script_outputs > MAX_NUMBER_OF_CHANNELS {
                    return Err(WebAudioError::new("IndexSizeError", "too many channels for a ScriptProcessorNode"));
                }
            }
            // Source: third_party/blink/renderer/modules/webaudio/
            // media_element_audio_source_node.cc:53-83
            // (MediaElementAudioSourceNode::Create): an element whose audio a
            // node already took cannot be taken again; otherwise the handler
            // becomes the provider's client (SetClient), which moves the
            // element's audio from its output device to this graph.
            NodeKind::MediaElementSource => {
                let Some(source) = &options.media_element else {
                    return Err(WebAudioError::new("TypeError", "The provided value is not of type 'HTMLMediaElement'."));
                };
                if source.0.HasClient() {
                    return Err(WebAudioError::new(
                        "InvalidStateError",
                        "HTMLMediaElement already connected previously to a different MediaElementSourceNode.",
                    ));
                }
                source.0.SetClient(true);
            }
            _ => {}
        }
        let shape = NodeShape::For(&options, 2);
        let id = self.next_node;
        let mut params = options.kind.Params(self.sample_rate);
        if options.kind == NodeKind::Delay {
            params[0].max_value = options.max_delay_time as f32;
        }
        let mut record = NodeRecord::New(options.kind, shape, params.clone());
        if options.kind == NodeKind::ScriptProcessor {
            record.fixed_channel_count = Some(shape.channel_count);
        }
        if options.kind == NodeKind::IIRFilter {
            let a0 = options.feedback[0];
            record.iir = Some((
                options.feedforward.iter().map(|value| value / a0).collect(),
                options.feedback.iter().map(|value| value / a0).collect(),
            ));
        }
        let mut shared = NodeSharedState::default();
        if options.kind == NodeKind::Analyser {
            let analyser = Arc::new(AnalyserShared::default());
            record.analyser = Some(analyser.clone());
            shared.analyser = Some(analyser);
        }
        if options.kind == NodeKind::DynamicsCompressor {
            let reduction = Arc::new(AtomicU32::new(0f32.to_bits()));
            record.reduction = Some(reduction.clone());
            shared.reduction = Some(reduction);
        }
        self.nodes.insert(id, record);
        // The AudioNodeOptions channel settings go through the attribute
        // setters (AudioNode::HandleChannelOptions), which validate them per
        // class.
        let (count, mode, interpretation) = (
            options.channel_count.take(),
            options.channel_count_mode.take(),
            options.channel_interpretation.take(),
        );
        self.next_node += 1;
        self.shared.Push(GraphCommand::CreateNode {
            id,
            options,
            params: params.clone(),
            shared,
        });
        let applied = (|| -> Result<()> {
            if let Some(count) = count {
                self.SetChannelCount(id, count)?;
            }
            if let Some(mode) = mode {
                self.SetChannelCountMode(id, mode)?;
            }
            if let Some(interpretation) = interpretation {
                self.SetChannelInterpretation(id, interpretation)?;
            }
            Ok(())
        })();
        if let Err(error) = applied {
            self.Release(id);
            return Err(error);
        }
        let record = &self.nodes[&id];
        Ok(NodeInfo {
            id,
            inputs: record.inputs,
            outputs: record.outputs,
            channel_count: record.channel_count,
            mode: record.mode,
            interpretation: record.interpretation,
            params: params
                .iter()
                .map(|descriptor| ParamInfo {
                    name: descriptor.name,
                    default_value: descriptor.default_value,
                    min_value: descriptor.min_value,
                    max_value: descriptor.max_value,
                    rate: descriptor.rate,
                })
                .collect(),
        })
    }

    /// The destination's and listener's ids (created with the context).
    pub fn DestinationNode(&self) -> NodeInfo {
        let record = &self.nodes[&DESTINATION_NODE];
        NodeInfo {
            id: DESTINATION_NODE,
            inputs: record.inputs,
            outputs: record.outputs,
            channel_count: record.channel_count,
            mode: record.mode,
            interpretation: record.interpretation,
            params: Vec::new(),
        }
    }
    pub fn ListenerNode(&self) -> NodeInfo {
        let record = &self.nodes[&LISTENER_NODE];
        NodeInfo {
            id: LISTENER_NODE,
            inputs: 0,
            outputs: 0,
            channel_count: 1,
            mode: ChannelCountMode::Max,
            interpretation: ChannelInterpretation::Speakers,
            params: record
                .params
                .iter()
                .map(|param| ParamInfo {
                    name: param.descriptor.name,
                    default_value: param.descriptor.default_value,
                    min_value: param.descriptor.min_value,
                    max_value: param.descriptor.max_value,
                    rate: param.rate,
                })
                .collect(),
        }
    }

    /// AudioNode::connect(AudioNode, output, input).
    pub fn Connect(&mut self, source: u64, output: u32, destination: u64, input: u32) -> Result<()> {
        let outputs = self.Record(source)?.outputs;
        if output >= outputs {
            return Err(WebAudioError::new(
                "IndexSizeError",
                format!("output index ({output}) exceeds number of outputs ({outputs})."),
            ));
        }
        let inputs = self.Record(destination)?.inputs;
        if input >= inputs {
            return Err(WebAudioError::new(
                "IndexSizeError",
                format!("input index ({input}) exceeds number of inputs ({inputs})."),
            ));
        }
        let connection = Connection {
            source,
            output,
            target: ConnectionTarget::Input { node: destination, input },
        };
        let record = self.RecordMut(source)?;
        if !record.connections.contains(&connection) {
            record.connections.push(connection);
            self.shared.Push(GraphCommand::Connect(connection));
        }
        Ok(())
    }

    /// AudioNode::connect(AudioParam, output).
    pub fn ConnectParam(&mut self, source: u64, output: u32, node: u64, param: u32) -> Result<()> {
        let outputs = self.Record(source)?.outputs;
        if output >= outputs {
            return Err(WebAudioError::new(
                "IndexSizeError",
                format!("output index ({output}) exceeds number of outputs ({outputs})."),
            ));
        }
        if self.Record(node)?.params.len() <= param as usize {
            return Err(WebAudioError::new("InvalidAccessError", "unknown AudioParam"));
        }
        let connection = Connection {
            source,
            output,
            target: ConnectionTarget::Param { node, param },
        };
        let record = self.RecordMut(source)?;
        if !record.connections.contains(&connection) {
            record.connections.push(connection);
            self.shared.Push(GraphCommand::Connect(connection));
        }
        Ok(())
    }

    /// Every AudioNode::disconnect overload: `output` / `target` narrow the
    /// connections removed; a named target that is not connected throws
    /// InvalidAccessError.
    pub fn Disconnect(
        &mut self,
        source: u64,
        output: Option<u32>,
        target_node: Option<u64>,
        target_input: Option<u32>,
        target_param: Option<u32>,
    ) -> Result<()> {
        let record = self.Record(source)?;
        if let Some(output) = output {
            if output >= record.outputs {
                return Err(WebAudioError::new(
                    "IndexSizeError",
                    format!("output index ({output}) exceeds number of outputs ({}).", record.outputs),
                ));
            }
        }
        if let (Some(node), Some(input)) = (target_node, target_input) {
            let inputs = self.Record(node)?.inputs;
            if input >= inputs {
                return Err(WebAudioError::new(
                    "IndexSizeError",
                    format!("input index ({input}) exceeds number of inputs ({inputs})."),
                ));
            }
        }
        let record = self.Record(source)?;
        let matches = |connection: &Connection| {
            if output.is_some_and(|output| output != connection.output) {
                return false;
            }
            match (target_node, connection.target) {
                (None, _) => true,
                (Some(node), ConnectionTarget::Input { node: to, input }) => {
                    target_param.is_none() && to == node && target_input.map_or(true, |wanted| wanted == input)
                }
                (Some(node), ConnectionTarget::Param { node: to, param }) => {
                    target_param.is_some_and(|wanted| wanted == param) && to == node
                }
            }
        };
        let removed: Vec<Connection> = record.connections.iter().copied().filter(|c| matches(c)).collect();
        if target_node.is_some() && removed.is_empty() {
            return Err(WebAudioError::new(
                "InvalidAccessError",
                "the given destination is not connected.",
            ));
        }
        let record = self.RecordMut(source)?;
        record.connections.retain(|connection| !removed.contains(connection));
        for connection in removed {
            self.shared.Push(GraphCommand::Disconnect(connection));
        }
        Ok(())
    }

    /// AudioNode::setChannelCount with each class's rules.
    pub fn SetChannelCount(&mut self, node: u64, count: u32) -> Result<()> {
        let offline_channels = match self.rendering {
            Rendering::Offline { .. } => Some(self.max_channel_count),
            Rendering::Realtime { .. } => None,
        };
        let max_channel_count = self.max_channel_count;
        let record = self.RecordMut(node)?;
        match record.kind {
            NodeKind::Destination => {
                if let Some(channels) = offline_channels {
                    if count != channels {
                        return Err(WebAudioError::new(
                            "InvalidStateError",
                            format!("Cannot change channel count of an OfflineAudioContext destination from {channels} to {count}."),
                        ));
                    }
                } else if count == 0 || count > max_channel_count {
                    return Err(WebAudioError::new(
                        "IndexSizeError",
                        format!("The channel count provided ({count}) is outside the range [1, {max_channel_count}]."),
                    ));
                }
            }
            NodeKind::Panner | NodeKind::StereoPanner | NodeKind::Convolver | NodeKind::DynamicsCompressor => {
                if count == 0 || count > 2 {
                    return Err(WebAudioError::new(
                        "NotSupportedError",
                        format!("The channel count provided ({count}) is outside the range [1, 2]."),
                    ));
                }
            }
            NodeKind::ChannelMerger => {
                if count != 1 {
                    return Err(WebAudioError::new(
                        "InvalidStateError",
                        format!("ChannelMerger: channelCount cannot be changed from 1 to {count}"),
                    ));
                }
            }
            NodeKind::ChannelSplitter => {
                if count != record.outputs {
                    return Err(WebAudioError::new(
                        "InvalidStateError",
                        format!("ChannelSplitter: channelCount cannot be changed from {} to {count}", record.outputs),
                    ));
                }
            }
            NodeKind::ScriptProcessor => {
                if Some(count) != record.fixed_channel_count {
                    return Err(WebAudioError::new(
                        "NotSupportedError",
                        format!("channelCount cannot be changed from {} to {count}", record.channel_count),
                    ));
                }
            }
            _ => {
                if count == 0 || count > MAX_NUMBER_OF_CHANNELS {
                    return Err(ChannelCountError(count));
                }
            }
        }
        record.channel_count = count;
        self.shared.Push(GraphCommand::SetChannelCount { node, count });
        Ok(())
    }

    /// AudioNode::setChannelCountMode with each class's rules.
    pub fn SetChannelCountMode(&mut self, node: u64, mode: ChannelCountMode) -> Result<()> {
        let record = self.RecordMut(node)?;
        match record.kind {
            NodeKind::Panner | NodeKind::StereoPanner | NodeKind::Convolver | NodeKind::DynamicsCompressor => {
                if mode == ChannelCountMode::Max {
                    return Err(WebAudioError::new("NotSupportedError", "Panner: 'max' is not allowed"));
                }
            }
            NodeKind::ChannelMerger | NodeKind::ChannelSplitter => {
                if mode != ChannelCountMode::Explicit {
                    return Err(WebAudioError::new(
                        "InvalidStateError",
                        format!("channelCountMode cannot be changed from 'explicit' to '{}'", mode.Name()),
                    ));
                }
            }
            NodeKind::ScriptProcessor => {
                if mode != ChannelCountMode::Explicit {
                    return Err(WebAudioError::new(
                        "NotSupportedError",
                        format!("channelCountMode cannot be changed from 'explicit' to '{}'", mode.Name()),
                    ));
                }
            }
            _ => {}
        }
        record.mode = mode;
        self.shared.Push(GraphCommand::SetChannelCountMode { node, mode });
        Ok(())
    }

    /// AudioNode::setChannelInterpretation.
    pub fn SetChannelInterpretation(&mut self, node: u64, interpretation: ChannelInterpretation) -> Result<()> {
        let record = self.RecordMut(node)?;
        if record.kind == NodeKind::ChannelSplitter && interpretation != ChannelInterpretation::Discrete {
            return Err(WebAudioError::new(
                "InvalidStateError",
                "channelInterpretation cannot be changed from 'discrete' to 'speakers'",
            ));
        }
        record.interpretation = interpretation;
        self.shared.Push(GraphCommand::SetChannelInterpretation { node, interpretation });
        Ok(())
    }

    pub fn ChannelCount(&self, node: u64) -> Result<u32> {
        Ok(self.Record(node)?.channel_count)
    }
    pub fn ChannelCountMode(&self, node: u64) -> Result<ChannelCountMode> {
        Ok(self.Record(node)?.mode)
    }
    pub fn ChannelInterpretation(&self, node: u64) -> Result<ChannelInterpretation> {
        Ok(self.Record(node)?.interpretation)
    }

    /// The node's wrapper was collected: forget it (AudioNode::Dispose).
    pub fn Release(&mut self, node: u64) {
        if node == DESTINATION_NODE || node == LISTENER_NODE {
            return;
        }
        if self.nodes.remove(&node).is_none() {
            return;
        }
        for record in self.nodes.values_mut() {
            record.connections.retain(|connection| match connection.target {
                ConnectionTarget::Input { node: to, .. } | ConnectionTarget::Param { node: to, .. } => to != node,
            });
        }
        self.shared.Push(GraphCommand::Release { node });
    }

    // ---- AudioParam ----

    fn Param(&self, node: u64, param: u32) -> Result<&ParamRecord> {
        self.Record(node)?
            .params
            .get(param as usize)
            .ok_or_else(|| WebAudioError::new("InvalidAccessError", "unknown AudioParam"))
    }

    /// AudioParam.value: the automation's value now, else the intrinsic
    /// value (clamped to the nominal range).
    pub fn ParamValue(&self, node: u64, param: u32) -> Result<f32> {
        let now = self.CurrentTime();
        let record = self.Param(node, param)?;
        let value = if record.timeline.HasEvents() {
            record.timeline.ValueAtTime(now, record.value)
        } else {
            record.value
        };
        Ok(value.clamp(record.descriptor.min_value, record.descriptor.max_value))
    }

    /// AudioParam.value setter: the intrinsic value and
    /// setValueAtTime(value, currentTime).
    pub fn SetParamValue(&mut self, node: u64, param: u32, value: f32) -> Result<()> {
        let now = self.CurrentTime();
        let record = self.RecordMut(node)?;
        let Some(param_record) = record.params.get_mut(param as usize) else {
            return Err(WebAudioError::new("InvalidAccessError", "unknown AudioParam"));
        };
        let clamped = value.clamp(param_record.descriptor.min_value, param_record.descriptor.max_value);
        param_record.value = clamped;
        self.shared.Push(GraphCommand::SetParamValue { node, param, value: clamped });
        self.ParamAutomation(node, param, ParamCall::SetValueAtTime { value, time: now })
    }

    pub fn AutomationRate(&self, node: u64, param: u32) -> Result<AutomationRate> {
        Ok(self.Param(node, param)?.rate)
    }

    /// AudioParam.automationRate setter.
    pub fn SetAutomationRate(&mut self, node: u64, param: u32, rate: AutomationRate) -> Result<()> {
        let record = self.RecordMut(node)?;
        let Some(param_record) = record.params.get_mut(param as usize) else {
            return Err(WebAudioError::new("InvalidAccessError", "unknown AudioParam"));
        };
        if param_record.descriptor.rate_fixed && rate != param_record.rate {
            return Err(WebAudioError::new(
                "InvalidStateError",
                format!("{}.automationRate cannot be changed", param_record.descriptor.name),
            ));
        }
        param_record.rate = rate;
        self.shared.Push(GraphCommand::SetAutomationRate { node, param, rate });
        Ok(())
    }

    /// The AudioParam automation methods, validated as audio_param.cc does.
    pub fn ParamAutomation(&mut self, node: u64, param: u32, call: ParamCall) -> Result<()> {
        let time_error = |what: &str, time: f64| {
            WebAudioError::new("RangeError", format!("The {what} provided ({time}) is less than the minimum bound (0)."))
        };
        match &call {
            ParamCall::SetValueAtTime { time, .. }
            | ParamCall::LinearRampToValueAtTime { time, .. }
            | ParamCall::CancelScheduledValues { time }
            | ParamCall::CancelAndHoldAtTime { time } => {
                if *time < 0.0 {
                    return Err(time_error("time", *time));
                }
            }
            ParamCall::ExponentialRampToValueAtTime { value, time } => {
                if *time < 0.0 {
                    return Err(time_error("time", *time));
                }
                if *value == 0.0 {
                    return Err(WebAudioError::new(
                        "RangeError",
                        format!("The float target value provided ({value}) should not be in the range (-1.40130e-45, 1.40130e-45)."),
                    ));
                }
            }
            ParamCall::SetTargetAtTime { time, time_constant, .. } => {
                if *time < 0.0 {
                    return Err(time_error("time", *time));
                }
                if *time_constant < 0.0 {
                    return Err(time_error("time constant", *time_constant));
                }
            }
            ParamCall::SetValueCurveAtTime { curve, time, duration } => {
                if curve.len() < 2 {
                    return Err(WebAudioError::new(
                        "InvalidStateError",
                        format!("The curve length provided ({}) is less than the minimum bound (2).", curve.len()),
                    ));
                }
                if *time < 0.0 {
                    return Err(time_error("time", *time));
                }
                if !(*duration > 0.0) {
                    return Err(WebAudioError::new(
                        "RangeError",
                        format!("The duration provided ({duration}) is less than or equal to the minimum bound (0)."),
                    ));
                }
            }
        }
        let now = self.CurrentTime();
        let record = self.RecordMut(node)?;
        let Some(param_record) = record.params.get_mut(param as usize) else {
            return Err(WebAudioError::new("InvalidAccessError", "unknown AudioParam"));
        };
        param_record.timeline.RemoveOldEvents(now);
        let intrinsic = param_record.value;
        param_record
            .timeline
            .Apply(&call, now, intrinsic)
            .map_err(|error| WebAudioError::new(error.name, error.message))?;
        self.shared.Push(GraphCommand::ParamCall { node, param, call, now });
        Ok(())
    }

    // ---- node attributes ----

    /// A node attribute or setter, validated per class.
    pub fn SetNodeProperty(&mut self, node: u64, property: NodeProperty) -> Result<()> {
        let sample_rate = self.sample_rate;
        let record = self.RecordMut(node)?;
        match (&record.kind, &property) {
            (NodeKind::AudioBufferSource, NodeProperty::Buffer(buffer)) => {
                if buffer.is_some() {
                    if record.buffer_set {
                        return Err(WebAudioError::new(
                            "InvalidStateError",
                            "Cannot set buffer to non-null after it has been already been set to a non-null buffer",
                        ));
                    }
                    record.buffer_set = true;
                }
            }
            (NodeKind::Convolver, NodeProperty::ConvolverBuffer(Some(buffer))) => {
                let channels = buffer.channels.len();
                if !matches!(channels, 1 | 2 | 4) {
                    return Err(WebAudioError::new(
                        "NotSupportedError",
                        format!("The buffer must have 1, 2, or 4 channels, not {channels}"),
                    ));
                }
                if buffer.sample_rate != sample_rate {
                    return Err(WebAudioError::new(
                        "NotSupportedError",
                        format!(
                            "The buffer sample rate of {} does not match the context rate of {sample_rate} Hz.",
                            buffer.sample_rate
                        ),
                    ));
                }
            }
            (NodeKind::WaveShaper, NodeProperty::Curve(Some(curve))) => {
                if curve.len() < 2 {
                    return Err(WebAudioError::new(
                        "InvalidStateError",
                        format!("The curve length provided ({}) is less than the minimum bound (2).", curve.len()),
                    ));
                }
            }
            (NodeKind::Oscillator, NodeProperty::OscillatorType(OscillatorType::Custom)) => {
                return Err(WebAudioError::new(
                    "InvalidStateError",
                    "'type' cannot be set directly to 'custom'.  Use setPeriodicWave() to create a custom Oscillator type.",
                ));
            }
            (NodeKind::BiquadFilter, NodeProperty::BiquadType(kind)) => record.biquad_type = *kind,
            (NodeKind::Panner, NodeProperty::RefDistance(value)) if *value < 0.0 => {
                return Err(WebAudioError::new("RangeError", format!("The refDistance provided ({value}) is less than the minimum bound (0).")));
            }
            (NodeKind::Panner, NodeProperty::MaxDistance(value)) if *value <= 0.0 => {
                return Err(WebAudioError::new("RangeError", format!("The maxDistance provided ({value}) is less than or equal to the minimum bound (0).")));
            }
            (NodeKind::Panner, NodeProperty::RolloffFactor(value)) if *value < 0.0 => {
                return Err(WebAudioError::new("RangeError", format!("The rolloffFactor provided ({value}) is less than the minimum bound (0).")));
            }
            (NodeKind::Panner, NodeProperty::ConeOuterGain(value)) if !(0.0..=1.0).contains(value) => {
                return Err(WebAudioError::new("InvalidStateError", format!("The coneOuterGain provided ({value}) is outside the range [0, 1].")));
            }
            _ => {}
        }
        self.shared.Push(GraphCommand::SetProperty { node, property });
        Ok(())
    }

    /// AnalyserNode attributes (fftSize, min/maxDecibels,
    /// smoothingTimeConstant), validated as analyser_node.cc does.
    pub fn SetAnalyser(&mut self, node: u64, fft_size: Option<u32>, decibels: Option<(f64, f64)>, smoothing: Option<f64>) -> Result<()> {
        let record = self.Record(node)?;
        let Some(analyser) = record.analyser.clone() else {
            return Err(WebAudioError::new("InvalidAccessError", "not an AnalyserNode"));
        };
        if let Some(size) = fft_size {
            if !(32..=32768).contains(&size) || !size.is_power_of_two() {
                return Err(WebAudioError::new(
                    "IndexSizeError",
                    format!("The value provided ({size}) is not a power of two in the range [32, 32768]."),
                ));
            }
        }
        if let Some((min, max)) = decibels {
            if min >= max {
                return Err(WebAudioError::new(
                    "IndexSizeError",
                    format!("The minDecibels provided ({min}) must be less than the maxDecibels ({max})."),
                ));
            }
        }
        if let Some(value) = smoothing {
            if !(0.0..=1.0).contains(&value) {
                return Err(WebAudioError::new(
                    "IndexSizeError",
                    format!("The smoothing value provided ({value}) is outside the range [0, 1]."),
                ));
            }
        }
        if let Some(size) = fft_size {
            analyser.SetFftSize(size as usize);
        }
        if let Some((min, max)) = decibels {
            analyser.SetMinDecibels(min);
            analyser.SetMaxDecibels(max);
        }
        if let Some(value) = smoothing {
            analyser.SetSmoothingTimeConstant(value);
        }
        Ok(())
    }

    /// The AnalyserNode's shared analyser (the get*Data reads).
    pub fn Analyser(&self, node: u64) -> Result<Arc<AnalyserShared>> {
        self.Record(node)?
            .analyser
            .clone()
            .ok_or_else(|| WebAudioError::new("InvalidAccessError", "not an AnalyserNode"))
    }

    /// DynamicsCompressorNode.reduction.
    pub fn CompressorReduction(&self, node: u64) -> Result<f32> {
        Ok(self
            .Record(node)?
            .reduction
            .as_ref()
            .map_or(0.0, |reduction| f32::from_bits(reduction.load(Ordering::Relaxed))))
    }

    /// BiquadFilterNode / IIRFilterNode getFrequencyResponse.
    pub fn FrequencyResponse(&self, node: u64, frequencies: &[f32]) -> Result<(Vec<f32>, Vec<f32>)> {
        let record = self.Record(node)?;
        match record.kind {
            NodeKind::BiquadFilter => {
                let value = |index: u32| self.ParamValue(node, index).unwrap_or(0.0);
                let coefficients = BiquadCoefficientsFor(record.biquad_type, self.sample_rate, value(0), value(1), value(2), value(3));
                Ok(BiquadFrequencyResponse(&coefficients, self.sample_rate, frequencies))
            }
            NodeKind::IIRFilter => {
                let (feedforward, feedback) = record.iir.as_ref().map(|(a, b)| (a.as_slice(), b.as_slice())).unwrap_or((&[], &[]));
                Ok(IIRFrequencyResponse(feedforward, feedback, self.sample_rate, frequencies))
            }
            _ => Err(WebAudioError::new("InvalidAccessError", "not a filter node")),
        }
    }

    // ---- AudioScheduledSourceNode ----

    /// AudioScheduledSourceNode::start / AudioBufferSourceNode::start.
    pub fn Start(&mut self, node: u64, when: f64, offset: Option<f64>, duration: Option<f64>, user_activation: bool) -> Result<()> {
        // AudioContext::NotifySourceNodeStart.
        if !self.IsOffline() && self.state != ContextState::Closed && self.user_gesture_required {
            self.MaybeAllowAutoplay(user_activation);
            if self.state == ContextState::Suspended && !self.suspended_by_user && self.IsAllowedToStart() {
                self.StartRendering();
                self.SetContextState(ContextState::Running);
            }
        }
        let now = self.CurrentTime();
        let record = self.RecordMut(node)?;
        if !record.kind.IsScheduledSource() {
            return Err(WebAudioError::new("InvalidAccessError", "not a source node"));
        }
        if record.source != SourceState::Unscheduled {
            return Err(WebAudioError::new("InvalidStateError", "cannot call start more than once."));
        }
        if when < 0.0 {
            return Err(WebAudioError::new("RangeError", format!("The start time provided ({when}) is less than the minimum bound (0).")));
        }
        if let Some(offset) = offset {
            if offset < 0.0 {
                return Err(WebAudioError::new("RangeError", format!("The offset provided ({offset}) is less than the minimum bound (0).")));
            }
        }
        if let Some(duration) = duration {
            if duration < 0.0 {
                return Err(WebAudioError::new("RangeError", format!("The duration provided ({duration}) is less than the minimum bound (0).")));
            }
        }
        record.source = SourceState::Scheduled;
        self.shared.Push(GraphCommand::Schedule {
            node,
            call: ScheduleCall::Start {
                when: when.max(now),
                offset: offset.unwrap_or(0.0),
                duration,
                has_offset: offset.is_some(),
            },
        });
        Ok(())
    }

    /// AudioScheduledSourceNode::stop.
    pub fn Stop(&mut self, node: u64, when: f64) -> Result<()> {
        let record = self.RecordMut(node)?;
        if record.source == SourceState::Unscheduled {
            return Err(WebAudioError::new("InvalidStateError", "cannot call stop without calling start first."));
        }
        if when < 0.0 {
            return Err(WebAudioError::new("RangeError", format!("The stop time provided ({when}) is less than the minimum bound (0).")));
        }
        self.shared.Push(GraphCommand::Schedule {
            node,
            call: ScheduleCall::Stop { when },
        });
        Ok(())
    }

    /// Whether this context still produces notifications or is otherwise
    /// alive for script (AudioContext::HasPendingActivity).
    pub fn IsClosed(&self) -> bool {
        self.state == ContextState::Closed
    }
}

impl NodeRecord {
    fn New(kind: NodeKind, shape: NodeShape, params: Vec<ParamDescriptor>) -> Self {
        Self {
            kind,
            inputs: shape.inputs,
            outputs: shape.outputs,
            channel_count: shape.channel_count,
            mode: shape.mode,
            interpretation: shape.interpretation,
            params: params
                .into_iter()
                .map(|descriptor| ParamRecord {
                    descriptor,
                    value: descriptor.default_value,
                    rate: descriptor.rate,
                    timeline: ParamTimeline::default(),
                })
                .collect(),
            connections: Vec::new(),
            source: SourceState::Unscheduled,
            buffer_set: false,
            biquad_type: BiquadFilterType::Lowpass,
            iir: None,
            analyser: None,
            reduction: None,
            fixed_channel_count: None,
        }
    }
}

impl Drop for BaseAudioContext {
    fn drop(&mut self) {
        if self.state != ContextState::Closed {
            let _ = self.Shutdown("Audio context is going away");
        }
    }
}

/// The AudioBuffer contents a source or convolver acquires.
pub fn AudioBufferContents(sample_rate: f32, channels: Vec<Vec<f32>>) -> Arc<AudioBufferData> {
    let length = channels.iter().map(Vec::len).min().unwrap_or(0);
    Arc::new(AudioBufferData {
        sample_rate,
        length,
        channels,
    })
}
