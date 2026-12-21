//! The render-thread side of a context's graph (Blink's AudioHandler /
//! AudioNodeInput / AudioNodeOutput / AudioSummingJunction rendering state
//! and DeferredTaskHandler).
//!
//! The control thread never touches these objects: it queues
//! [`GraphCommand`]s, which the render thread applies at the start of a
//! render quantum when it gets the graph lock without waiting
//! (AudioContext::HandlePreRenderTasks' GraphAutoTryLocker ->
//! DeferredTaskHandler::HandleDeferredTasks). Each quantum the destination
//! pulls its inputs: every node reachable from it (and every automatic-pull
//! node, AnalyserNode / ScriptProcessorNode) is processed once, after the
//! nodes it reads (AudioNodeOutput::Pull -> AudioHandler::ProcessIfNecessary).
//! A connection that closes a cycle reads its source's previous quantum
//! (Blink mutes a cycle without a DelayNode instead).

use std::collections::HashMap;

use crate::audio_bus::{AudioBus, ChannelCountMode, ChannelInterpretation, RENDER_QUANTUM_FRAMES};
use crate::nodes::{Kernel, NodeKind, NodeOptions, NodeProperty, NodeShape, NodeSharedState, RenderArgs, ScheduleCall};
use crate::param::{AutomationRate, ParamCall, ParamDescriptor, ParamTimeline};

/// Where a connection ends: a node input or an AudioParam.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ConnectionTarget {
    Input { node: u64, input: u32 },
    Param { node: u64, param: u32 },
}

/// One connection (source output -> target).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Connection {
    pub source: u64,
    pub output: u32,
    pub target: ConnectionTarget,
}

/// A control-thread change, applied by the render thread
/// (DeferredTaskHandler's deferred tasks and the handlers' setters).
pub enum GraphCommand {
    CreateNode {
        id: u64,
        options: NodeOptions,
        params: Vec<ParamDescriptor>,
        shared: NodeSharedState,
    },
    Connect(Connection),
    Disconnect(Connection),
    SetChannelCount { node: u64, count: u32 },
    SetChannelCountMode { node: u64, mode: ChannelCountMode },
    SetChannelInterpretation { node: u64, interpretation: ChannelInterpretation },
    SetParamValue { node: u64, param: u32, value: f32 },
    ParamCall { node: u64, param: u32, call: ParamCall, now: f64 },
    SetAutomationRate { node: u64, param: u32, rate: AutomationRate },
    SetProperty { node: u64, property: NodeProperty },
    Schedule { node: u64, call: ScheduleCall },
    /// The node's wrapper was collected (AudioNode::Dispose): drop it once
    /// it no longer plays.
    Release { node: u64 },
}

/// An AudioParam's rendering state (AudioParamHandler + its summing
/// junction).
pub(crate) struct RenderParam {
    pub descriptor: ParamDescriptor,
    pub intrinsic: f32,
    pub rate: AutomationRate,
    pub timeline: ParamTimeline,
    pub inputs: Vec<(usize, u32)>,
    /// This quantum's values (all equal for k-rate).
    pub values: Vec<f32>,
    /// AudioParamHandler::HasSampleAccurateValues for this quantum.
    pub sample_accurate: bool,
    mix: AudioBus,
}

impl RenderParam {
    fn new(descriptor: ParamDescriptor) -> Self {
        Self {
            descriptor,
            intrinsic: descriptor.default_value,
            rate: descriptor.rate,
            timeline: ParamTimeline::default(),
            inputs: Vec::new(),
            values: vec![descriptor.default_value; RENDER_QUANTUM_FRAMES],
            sample_accurate: false,
            mix: AudioBus::new(1, RENDER_QUANTUM_FRAMES),
        }
    }
    /// AudioParamHandler::FinalValue: this quantum's first value.
    pub fn Final(&self) -> f32 {
        self.values[0]
    }
    pub fn IsARate(&self) -> bool {
        self.rate == AutomationRate::ARate
    }
}

/// An input's summing junction and the bus it mixes into.
pub(crate) struct RenderInput {
    pub connections: Vec<(usize, u32)>,
    bus: AudioBus,
}

/// An AudioHandler's rendering state.
pub(crate) struct RenderNode {
    pub id: u64,
    pub kind: NodeKind,
    pub kernel: Kernel,
    pub inputs: Vec<RenderInput>,
    pub outputs: Vec<AudioBus>,
    pub params: Vec<RenderParam>,
    pub channel_count: u32,
    pub mode: ChannelCountMode,
    pub interpretation: ChannelInterpretation,
    pub released: bool,
    /// The quantum this node last processed (ProcessIfNecessary).
    last_quantum: u64,
}

impl RenderNode {
    // AudioNodeInput::NumberOfChannels for one input: the largest
    // connected output (max), bounded by channelCount (clamped-max), or
    // channelCount (explicit); one channel of silence when unconnected.
    fn InputChannels(&self, input: usize, nodes: &[Option<Box<RenderNode>>]) -> usize {
        let connections = &self.inputs[input].connections;
        if connections.is_empty() && self.mode != ChannelCountMode::Explicit {
            return 1;
        }
        let maximum = connections
            .iter()
            .filter_map(|(slot, output)| {
                nodes.get(*slot)?.as_ref()?.outputs.get(*output as usize).map(AudioBus::NumberOfChannels)
            })
            .max()
            .unwrap_or(1);
        match self.mode {
            ChannelCountMode::Max => maximum,
            ChannelCountMode::ClampedMax => maximum.min(self.channel_count as usize),
            ChannelCountMode::Explicit => self.channel_count as usize,
        }
        .max(1)
    }
}

/// What a quantum produced for the control thread.
#[derive(Default)]
pub(crate) struct QuantumEvents {
    /// Scheduled sources that finished (onended).
    pub ended: Vec<u64>,
}

/// A context's render graph.
pub(crate) struct RenderGraph {
    sample_rate: f32,
    nodes: Vec<Option<Box<RenderNode>>>,
    slots: HashMap<u64, usize>,
    destination: usize,
    listener: usize,
    /// The next quantum's first frame.
    frame: u64,
    quantum: u64,
    order: Vec<usize>,
    order_dirty: bool,
    automatic_pull: Vec<usize>,
    sources: Vec<usize>,
    pending_release: Vec<usize>,
}

pub(crate) const DESTINATION_NODE: u64 = 1;
pub(crate) const LISTENER_NODE: u64 = 2;

impl RenderGraph {
    pub fn new(sample_rate: f32, destination_channels: u32) -> Self {
        let mut graph = Self {
            sample_rate,
            nodes: Vec::new(),
            slots: HashMap::new(),
            destination: 0,
            listener: 0,
            frame: 0,
            quantum: 1,
            order: Vec::new(),
            order_dirty: true,
            automatic_pull: Vec::new(),
            sources: Vec::new(),
            pending_release: Vec::new(),
        };
        let mut destination = NodeOptions::new(NodeKind::Destination);
        destination.channel_count = Some(destination_channels);
        graph.CreateNode(DESTINATION_NODE, destination, Vec::new(), NodeSharedState::default(), destination_channels);
        let listener_params = NodeKind::Listener.Params(sample_rate);
        graph.CreateNode(LISTENER_NODE, NodeOptions::new(NodeKind::Listener), listener_params, NodeSharedState::default(), destination_channels);
        graph.destination = graph.slots[&DESTINATION_NODE];
        graph.listener = graph.slots[&LISTENER_NODE];
        graph
    }

    pub fn CurrentFrame(&self) -> u64 {
        self.frame
    }

    fn CreateNode(
        &mut self,
        id: u64,
        options: NodeOptions,
        params: Vec<ParamDescriptor>,
        shared: NodeSharedState,
        destination_channels: u32,
    ) {
        let shape = NodeShape::For(&options, destination_channels);
        let kernel = Kernel::Create(&options, self.sample_rate, &shared);
        let node = RenderNode {
            id,
            kind: options.kind,
            kernel,
            inputs: (0..shape.inputs)
                .map(|_| RenderInput {
                    connections: Vec::new(),
                    bus: AudioBus::new(1, RENDER_QUANTUM_FRAMES),
                })
                .collect(),
            outputs: (0..shape.outputs).map(|_| AudioBus::new(1, RENDER_QUANTUM_FRAMES)).collect(),
            params: params.into_iter().map(RenderParam::new).collect(),
            channel_count: options.channel_count.unwrap_or(shape.channel_count),
            mode: options.channel_count_mode.unwrap_or(shape.mode),
            interpretation: options.channel_interpretation.unwrap_or(shape.interpretation),
            released: false,
            last_quantum: 0,
        };
        let slot = self.nodes.len();
        if node.kind.IsAutomaticPull() {
            self.automatic_pull.push(slot);
        }
        if node.kind.IsScheduledSource() {
            self.sources.push(slot);
        }
        self.nodes.push(Some(Box::new(node)));
        self.slots.insert(id, slot);
        self.order_dirty = true;
    }

    fn Node(&mut self, id: u64) -> Option<&mut RenderNode> {
        let slot = *self.slots.get(&id)?;
        self.nodes.get_mut(slot)?.as_deref_mut()
    }

    /// DeferredTaskHandler::HandleDeferredTasks: one queued change.
    pub fn Apply(&mut self, command: GraphCommand) {
        let sample_rate = self.sample_rate;
        match command {
            GraphCommand::CreateNode {
                id,
                options,
                params,
                shared,
            } => self.CreateNode(id, options, params, shared, 2),
            GraphCommand::Connect(connection) => {
                let Some(&source) = self.slots.get(&connection.source) else {
                    return;
                };
                let entry = (source, connection.output);
                match connection.target {
                    ConnectionTarget::Input { node, input } => {
                        if let Some(node) = self.Node(node) {
                            if let Some(input) = node.inputs.get_mut(input as usize) {
                                if !input.connections.contains(&entry) {
                                    input.connections.push(entry);
                                }
                            }
                        }
                    }
                    ConnectionTarget::Param { node, param } => {
                        if let Some(node) = self.Node(node) {
                            if let Some(param) = node.params.get_mut(param as usize) {
                                if !param.inputs.contains(&entry) {
                                    param.inputs.push(entry);
                                }
                            }
                        }
                    }
                }
                self.order_dirty = true;
            }
            GraphCommand::Disconnect(connection) => {
                let Some(&source) = self.slots.get(&connection.source) else {
                    return;
                };
                let entry = (source, connection.output);
                match connection.target {
                    ConnectionTarget::Input { node, input } => {
                        if let Some(node) = self.Node(node) {
                            if let Some(input) = node.inputs.get_mut(input as usize) {
                                input.connections.retain(|existing| *existing != entry);
                            }
                        }
                    }
                    ConnectionTarget::Param { node, param } => {
                        if let Some(node) = self.Node(node) {
                            if let Some(param) = node.params.get_mut(param as usize) {
                                param.inputs.retain(|existing| *existing != entry);
                            }
                        }
                    }
                }
                self.order_dirty = true;
            }
            GraphCommand::SetChannelCount { node, count } => {
                if let Some(node) = self.Node(node) {
                    node.channel_count = count;
                }
            }
            GraphCommand::SetChannelCountMode { node, mode } => {
                if let Some(node) = self.Node(node) {
                    node.mode = mode;
                }
            }
            GraphCommand::SetChannelInterpretation { node, interpretation } => {
                if let Some(node) = self.Node(node) {
                    node.interpretation = interpretation;
                }
            }
            GraphCommand::SetParamValue { node, param, value } => {
                if let Some(param) = self.Node(node).and_then(|node| node.params.get_mut(param as usize)) {
                    param.intrinsic = value;
                }
            }
            GraphCommand::ParamCall { node, param, call, now } => {
                if let Some(param) = self.Node(node).and_then(|node| node.params.get_mut(param as usize)) {
                    let intrinsic = param.intrinsic;
                    let _ = param.timeline.Apply(&call, now, intrinsic);
                }
            }
            GraphCommand::SetAutomationRate { node, param, rate } => {
                if let Some(param) = self.Node(node).and_then(|node| node.params.get_mut(param as usize)) {
                    param.rate = rate;
                }
            }
            GraphCommand::SetProperty { node, property } => {
                if let Some(node) = self.Node(node) {
                    node.kernel.SetProperty(property, sample_rate);
                }
            }
            GraphCommand::Schedule { node, call } => {
                if let Some(node) = self.Node(node) {
                    node.kernel.Schedule(call, sample_rate);
                }
            }
            GraphCommand::Release { node } => {
                if let Some(&slot) = self.slots.get(&node) {
                    if let Some(node) = self.nodes[slot].as_deref_mut() {
                        node.released = true;
                    }
                    self.pending_release.push(slot);
                }
            }
        }
    }

    // AudioNode::Dispose -> AudioHandler::Dispose: a collected node that no
    // longer plays drops its connections and its rendering state.
    fn DisposeReleasedNodes(&mut self) {
        if self.pending_release.is_empty() {
            return;
        }
        let pending = std::mem::take(&mut self.pending_release);
        let mut disposed = Vec::new();
        for slot in pending {
            let keep = match self.nodes[slot].as_deref() {
                Some(node) => node.kernel.IsActiveSource(),
                None => continue,
            };
            if keep {
                self.pending_release.push(slot);
            } else {
                disposed.push(slot);
            }
        }
        if disposed.is_empty() {
            return;
        }
        for slot in &disposed {
            if let Some(node) = self.nodes[*slot].take() {
                self.slots.remove(&node.id);
            }
        }
        for node in self.nodes.iter_mut().flatten() {
            for input in &mut node.inputs {
                input.connections.retain(|(slot, _)| !disposed.contains(slot));
            }
            for param in &mut node.params {
                param.inputs.retain(|(slot, _)| !disposed.contains(slot));
            }
        }
        self.automatic_pull.retain(|slot| !disposed.contains(slot));
        self.sources.retain(|slot| !disposed.contains(slot));
        self.order_dirty = true;
    }

    // The pull order: each node after every node it reads, from the
    // destination and the automatic-pull nodes.
    fn UpdateOrder(&mut self) {
        if !self.order_dirty {
            return;
        }
        self.order_dirty = false;
        self.order.clear();
        let mut state = vec![0u8; self.nodes.len()];
        let mut roots = vec![self.destination];
        roots.extend(self.automatic_pull.iter().copied());
        for root in roots {
            self.Visit(root, &mut state);
        }
    }

    fn Visit(&mut self, root: usize, state: &mut [u8]) {
        // Iterative depth-first post-order; 1 = on the stack, 2 = ordered.
        let mut stack: Vec<(usize, bool)> = vec![(root, false)];
        while let Some((slot, expanded)) = stack.pop() {
            if expanded {
                if state[slot] != 2 {
                    state[slot] = 2;
                    self.order.push(slot);
                }
                continue;
            }
            if state[slot] != 0 {
                continue;
            }
            let Some(node) = self.nodes.get(slot).and_then(|node| node.as_deref()) else {
                continue;
            };
            state[slot] = 1;
            stack.push((slot, true));
            let mut upstream: Vec<usize> = Vec::new();
            for input in &node.inputs {
                upstream.extend(input.connections.iter().map(|(slot, _)| *slot));
            }
            for param in &node.params {
                upstream.extend(param.inputs.iter().map(|(slot, _)| *slot));
            }
            if node.kind == NodeKind::Panner {
                upstream.push(self.listener);
            }
            for source in upstream.into_iter().rev() {
                if state.get(source) == Some(&0) {
                    stack.push((source, false));
                }
            }
        }
    }

    /// One render quantum: apply nothing (the caller applied the deferred
    /// commands), pull the graph, write the destination's input mixed to
    /// `destination`'s channel count and advance the frame.
    pub fn RenderQuantum(&mut self, destination: &mut AudioBus, events: &mut QuantumEvents) {
        self.DisposeReleasedNodes();
        self.UpdateOrder();
        self.quantum += 1;
        let order = std::mem::take(&mut self.order);
        for &slot in &order {
            self.ProcessNode(slot, events);
        }
        self.order = order;
        // HandleStoppableSourceNodes: sources nothing pulled.
        let quantum = self.quantum;
        let (frame, sample_rate) = (self.frame, self.sample_rate);
        for &slot in &self.sources {
            if let Some(node) = self.nodes[slot].as_deref_mut() {
                if node.last_quantum != quantum && node.kernel.HandleStoppableSourceNode(frame + RENDER_QUANTUM_FRAMES as u64, sample_rate) {
                    events.ended.push(node.id);
                }
            }
        }
        if let Some(node) = self.nodes[self.destination].as_deref() {
            destination.CopyFrom(&node.inputs[0].bus, node.interpretation);
        } else {
            destination.Zero();
        }
        self.frame += RENDER_QUANTUM_FRAMES as u64;
        // AudioParamTimeline::RemoveOldEvents.
        let now = self.frame as f64 / self.sample_rate as f64;
        for node in self.nodes.iter_mut().flatten() {
            for param in &mut node.params {
                param.timeline.RemoveOldEvents(now);
            }
        }
    }

    /// The destination's channel count (destination.channelCount).
    pub fn DestinationChannels(&self) -> usize {
        self.nodes[self.destination]
            .as_deref()
            .map_or(2, |node| node.channel_count as usize)
    }

    fn ProcessNode(&mut self, slot: usize, events: &mut QuantumEvents) {
        let Some(mut node) = self.nodes[slot].take() else {
            return;
        };
        node.last_quantum = self.quantum;
        let nodes = &self.nodes;
        // AudioNodeInput::Pull: mix the connected outputs.
        for index in 0..node.inputs.len() {
            let channels = node.InputChannels(index, nodes);
            let interpretation = node.interpretation;
            let input = &mut node.inputs[index];
            input.bus.SetNumberOfChannels(channels);
            input.bus.Zero();
            for (source, output) in &input.connections {
                if let Some(bus) = nodes
                    .get(*source)
                    .and_then(|node| node.as_deref())
                    .and_then(|node| node.outputs.get(*output as usize))
                {
                    input.bus.SumFrom(bus, interpretation);
                }
            }
        }
        // AudioParamHandler::CalculateSampleAccurateValues.
        let (frame, sample_rate) = (self.frame, self.sample_rate);
        for param in &mut node.params {
            let a_rate = param.rate == AutomationRate::ARate;
            let count = if a_rate { RENDER_QUANTUM_FRAMES } else { 1 };
            let intrinsic = param.intrinsic;
            param.timeline.ComputeValues(frame, sample_rate as f64, &mut param.values[..count], intrinsic);
            param.sample_accurate = a_rate && (param.timeline.HasEvents() || !param.inputs.is_empty());
            if !param.inputs.is_empty() {
                param.mix.Zero();
                for (source, output) in &param.inputs {
                    if let Some(bus) = nodes
                        .get(*source)
                        .and_then(|node| node.as_deref())
                        .and_then(|node| node.outputs.get(*output as usize))
                    {
                        param.mix.SumFrom(bus, ChannelInterpretation::Speakers);
                    }
                }
                let mix = param.mix.Channel(0);
                for (value, input) in param.values[..count].iter_mut().zip(mix) {
                    *value += *input;
                }
            }
            let (min, max) = (param.descriptor.min_value, param.descriptor.max_value);
            for value in &mut param.values[..count] {
                *value = if value.is_nan() { param.descriptor.default_value } else { value.clamp(min, max) };
            }
            if !a_rate {
                let first = param.values[0];
                param.values.iter_mut().for_each(|value| *value = first);
            }
        }
        let listener = if node.kind == NodeKind::Panner {
            nodes
                .get(self.listener)
                .and_then(|node| node.as_deref())
                .map(|node| node.params.as_slice())
        } else {
            None
        };
        let RenderNode {
            kernel,
            inputs,
            outputs,
            params,
            ..
        } = &mut *node;
        let input_buses: Vec<&AudioBus> = inputs.iter().map(|input| &input.bus).collect();
        let owned_inputs: Vec<AudioBus>;
        let inputs_slice: &[AudioBus] = if input_buses.len() == 1 {
            std::slice::from_ref(input_buses[0])
        } else {
            owned_inputs = input_buses.iter().map(|bus| (*bus).clone()).collect();
            &owned_inputs
        };
        let mut args = RenderArgs {
            sample_rate,
            frame,
            inputs: inputs_slice,
            params,
            listener,
            finished: false,
        };
        kernel.Process(&mut args, outputs);
        if args.finished {
            events.ended.push(node.id);
        }
        self.nodes[slot] = Some(node);
    }
}
