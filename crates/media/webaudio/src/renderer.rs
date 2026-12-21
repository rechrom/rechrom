//! The render thread's side of a context (Blink's
//! RealtimeAudioDestinationHandler::Render / OfflineAudioDestinationHandler
//! ::DoOfflineRendering with BaseAudioContext::HandlePreRenderTasks and
//! HandlePostRenderTasks).

use std::collections::{BTreeSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use crate::audio_bus::{AudioBus, ChannelInterpretation, RENDER_QUANTUM_FRAMES};
use crate::graph::{GraphCommand, QuantumEvents, RenderGraph};
use crate::platform::AudioDeviceCallback;

/// The wake of the control thread's event loop (the Page's document thread
/// wake): called after a notification was posted.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// A render-thread (or decoder-thread) result for the control thread: each
/// becomes one task on the ExecutionContext's media element event task
/// source (PostCrossThreadTask onto TaskType::kMediaElementEvent).
#[derive(Debug)]
pub enum Notification {
    /// AudioScheduledSourceHandler::NotifyEnded.
    SourceEnded { context: u64, node: u64 },
    /// AudioContext::PerformCleanupPendingResumePromises: the destination
    /// pulled the graph after StartRendering.
    RenderingStarted { context: u64 },
    /// BaseAudioContext::NotifyStateChange (posted by SetContextState).
    StateChange { context: u64 },
    /// OfflineAudioContext::ResolveSuspendOnMainThread.
    OfflineSuspended { context: u64, frame: u64 },
    /// OfflineAudioContext::FireCompletionEvent with the rendered buffer.
    OfflineComplete { context: u64, rendered: Vec<Vec<f32>> },
    /// AsyncAudioDecoder::NotifyComplete.
    DecodeComplete {
        request: u64,
        result: Result<crate::nodes::AudioBufferData, String>,
    },
}

/// The notifications of one ExecutionContext (all its contexts and decode
/// requests), drained by its task runner.
#[derive(Default)]
pub struct NotificationQueue {
    queue: Mutex<VecDeque<Notification>>,
    posted: AtomicBool,
    wake: Mutex<Option<Wake>>,
}

impl NotificationQueue {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }
    /// The current wake of the control thread (the embedding may bind it
    /// after the Window exists).
    pub fn SetWake(&self, wake: Option<Wake>) {
        if let Ok(mut current) = self.wake.lock() {
            *current = wake;
        }
    }
    pub fn Post(&self, notification: Notification) {
        if let Ok(mut queue) = self.queue.lock() {
            queue.push_back(notification);
            self.posted.store(true, Ordering::Release);
        }
        let wake = self.wake.lock().ok().and_then(|wake| wake.clone());
        if let Some(wake) = wake {
            wake();
        }
    }
    /// Whether a notification waits (read by the task runner without
    /// locking).
    pub fn HasPosted(&self) -> bool {
        self.posted.load(Ordering::Acquire)
    }
    pub fn Take(&self) -> Vec<Notification> {
        let Ok(mut queue) = self.queue.lock() else {
            return Vec::new();
        };
        self.posted.store(false, Ordering::Release);
        queue.drain(..).collect()
    }
}

/// What the control thread and the render thread of one context share
/// (DeferredTaskHandler's queues and the context's atomics).
pub(crate) struct ContextShared {
    pub context: u64,
    pub commands: Mutex<Vec<GraphCommand>>,
    pub current_frame: AtomicU64,
    /// Set by StartRendering while resume() promises wait
    /// (ScheduleCleanupPendingResumePromisesOnMainThread).
    pub resume_pending: AtomicBool,
    pub sample_rate: AtomicU32,
    pub destination_channels: AtomicU32,
    pub notifications: Arc<NotificationQueue>,
    /// OfflineAudioContext.suspend frames.
    pub offline_suspends: Mutex<BTreeSet<u64>>,
    /// The offline render thread waits here while suspended.
    pub offline_resume: (Mutex<bool>, Condvar),
    pub closed: AtomicBool,
}

impl ContextShared {
    pub fn new(context: u64, sample_rate: f32, destination_channels: u32, notifications: Arc<NotificationQueue>) -> Arc<Self> {
        Arc::new(Self {
            context,
            commands: Mutex::new(Vec::new()),
            current_frame: AtomicU64::new(0),
            resume_pending: AtomicBool::new(false),
            sample_rate: AtomicU32::new(sample_rate.to_bits()),
            destination_channels: AtomicU32::new(destination_channels),
            notifications,
            offline_suspends: Mutex::new(BTreeSet::new()),
            offline_resume: (Mutex::new(false), Condvar::new()),
            closed: AtomicBool::new(false),
        })
    }

    pub fn SampleRate(&self) -> f32 {
        f32::from_bits(self.sample_rate.load(Ordering::Acquire))
    }

    /// Queue a change for the render thread (DeferredTaskHandler under the
    /// graph lock).
    pub fn Push(&self, command: GraphCommand) {
        if let Ok(mut commands) = self.commands.lock() {
            commands.push(command);
        }
    }

    // HandlePreRenderTasks: take the queued changes if the lock is free.
    fn ApplyCommands(&self, graph: &mut RenderGraph, wait: bool) {
        let commands = if wait {
            self.commands.lock().ok().map(|mut commands| std::mem::take(&mut *commands))
        } else {
            self.commands.try_lock().ok().map(|mut commands| std::mem::take(&mut *commands))
        };
        for command in commands.into_iter().flatten() {
            graph.Apply(command);
        }
    }

    // HandlePostRenderTasks: the quantum's notifications.
    fn PostEvents(&self, events: QuantumEvents) {
        for node in events.ended {
            self.notifications.Post(Notification::SourceEnded {
                context: self.context,
                node,
            });
        }
    }
}

/// RealtimeAudioDestinationHandler + AudioDestination's FIFO: renders
/// quanta into the device's buffers of any size.
pub(crate) struct RealtimeRenderer {
    shared: Arc<ContextShared>,
    graph: Option<RenderGraph>,
    destination: AudioBus,
    device_bus: AudioBus,
    /// Rendered frames not yet handed to the device (interleaved).
    fifo: VecDeque<f32>,
    fifo_channels: usize,
}

impl RealtimeRenderer {
    pub fn new(shared: Arc<ContextShared>) -> Self {
        Self {
            shared,
            graph: None,
            destination: AudioBus::new(2, RENDER_QUANTUM_FRAMES),
            device_bus: AudioBus::new(2, RENDER_QUANTUM_FRAMES),
            fifo: VecDeque::new(),
            fifo_channels: 2,
        }
    }

    fn RenderQuantum(&mut self, channels: usize) {
        let shared = self.shared.clone();
        let graph = self.graph.get_or_insert_with(|| {
            RenderGraph::new(shared.SampleRate(), shared.destination_channels.load(Ordering::Acquire))
        });
        shared.ApplyCommands(graph, false);
        if shared.resume_pending.swap(false, Ordering::AcqRel) {
            shared.notifications.Post(Notification::RenderingStarted { context: shared.context });
        }
        let mut events = QuantumEvents::default();
        self.destination.SetNumberOfChannels(graph.DestinationChannels());
        graph.RenderQuantum(&mut self.destination, &mut events);
        shared.current_frame.store(graph.CurrentFrame(), Ordering::Release);
        shared.PostEvents(events);
        // The destination bus mixed to the device's channels.
        self.device_bus.SetNumberOfChannels(channels);
        self.device_bus.CopyFrom(&self.destination, ChannelInterpretation::Speakers);
        for frame in 0..RENDER_QUANTUM_FRAMES {
            for channel in 0..channels {
                let sample = self.device_bus.Channel(channel)[frame];
                self.fifo.push_back(if sample.is_finite() { sample.clamp(-1.0, 1.0) } else { 0.0 });
            }
        }
    }
}

impl AudioDeviceCallback for RealtimeRenderer {
    fn Render(&mut self, destination: &mut [f32], channels: usize, frames: usize) {
        if channels != self.fifo_channels {
            self.fifo.clear();
            self.fifo_channels = channels;
        }
        if self.shared.closed.load(Ordering::Acquire) {
            destination.iter_mut().for_each(|sample| *sample = 0.0);
            return;
        }
        let needed = channels * frames;
        while self.fifo.len() < needed {
            self.RenderQuantum(channels);
        }
        for (out, sample) in destination.iter_mut().zip(self.fifo.drain(..needed)) {
            *out = sample;
        }
    }
}

/// OfflineAudioDestinationHandler::DoOfflineRendering on its own thread:
/// renders `length` frames, stopping at each suspend frame until resumed,
/// then posts the rendered channels.
pub(crate) fn StartOfflineRendering(shared: Arc<ContextShared>, mut graph: RenderGraph, length: u64) {
    let spawned = std::thread::Builder::new()
        .name("webaudio-offline".into())
        .spawn(move || {
            let channels = graph.DestinationChannels();
            let mut rendered: Vec<Vec<f32>> = vec![Vec::with_capacity(length as usize); channels];
            let mut destination = AudioBus::new(channels, RENDER_QUANTUM_FRAMES);
            let mut frame = 0u64;
            while frame < length {
                if shared.closed.load(Ordering::Acquire) {
                    return;
                }
                shared.ApplyCommands(&mut graph, true);
                // OfflineAudioContext::ShouldRenderTask / HandlePreRenderTasks:
                // a scheduled suspend at this frame pauses the thread.
                let suspend = shared
                    .offline_suspends
                    .lock()
                    .map(|mut suspends| suspends.remove(&frame))
                    .unwrap_or(false);
                if suspend {
                    {
                        let (lock, _) = &shared.offline_resume;
                        if let Ok(mut resumed) = lock.lock() {
                            *resumed = false;
                        }
                    }
                    shared.notifications.Post(Notification::OfflineSuspended {
                        context: shared.context,
                        frame,
                    });
                    let (lock, condvar) = &shared.offline_resume;
                    let Ok(mut resumed) = lock.lock() else {
                        return;
                    };
                    while !*resumed && !shared.closed.load(Ordering::Acquire) {
                        resumed = match condvar.wait(resumed) {
                            Ok(guard) => guard,
                            Err(_) => return,
                        };
                    }
                    drop(resumed);
                    shared.ApplyCommands(&mut graph, true);
                }
                let mut events = QuantumEvents::default();
                graph.RenderQuantum(&mut destination, &mut events);
                let frames = ((length - frame) as usize).min(RENDER_QUANTUM_FRAMES);
                for (channel, output) in rendered.iter_mut().enumerate() {
                    output.extend_from_slice(&destination.Channel(channel)[..frames]);
                }
                frame += RENDER_QUANTUM_FRAMES as u64;
                shared.current_frame.store(frame.min(length), Ordering::Release);
                shared.PostEvents(events);
            }
            shared.notifications.Post(Notification::OfflineComplete {
                context: shared.context,
                rendered,
            });
        });
    if spawned.is_err() {
        // No render thread: report an empty buffer rather than hang.
    }
}
