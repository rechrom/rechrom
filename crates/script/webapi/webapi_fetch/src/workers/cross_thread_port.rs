//! The message pipe of a MessagePort whose ends live on different threads:
//! Chromium's MessagePortDescriptorPair over one mojo message pipe
//! (third_party/blink/public/common/messaging/message_port_descriptor.h,
//! core/messaging/message_port_channel.h at 6c1d401f). A mojo pipe is
//! thread-agnostic: either end can travel with a BlinkTransferableMessage
//! to another thread, and the receiving end's connector posts each
//! arriving message as a task on its port's task runner
//! (MessagePort::Entangle -> mojo::Connector bound to
//! `accept_message_task_runner_`, message_port.cc:232-254).
//!
//! Here a pipe is two queues behind a mutex, one per end, and each end's
//! wake (the owning thread's task runner wake: the worker loop's task
//! runner or the parent document thread's wake). Posting on one end queues
//! the message on the other end and wakes its thread; the owning thread
//! takes the message in its own task. Closing an end (MessagePort::close,
//! or the end's owner going away) is observed by the other end as
//! `IsPeerClosed` (mojo's peer-closed signal, MessagePort::
//! OnConnectionError). Only owned values cross: the serialized message
//! bytes and the pipe ends transferred with them.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

/// The wake of the thread that owns a pipe end (callable from any thread).
pub type PortWake = Arc<dyn Fn() + Send + Sync>;

/// A message on a cross-thread pipe (BlinkTransferableMessage as it
/// crosses): the SerializedScriptValue storage bytes (transferred
/// ArrayBuffer contents included) and the pipe ends of the MessagePorts
/// transferred with it.
pub struct CrossThreadPortMessage {
    pub message: Arc<[u8]>,
    pub ports: Vec<CrossThreadPortEnd>,
}

/// One end's state inside the pipe: the messages the other end posted, the
/// owning thread's wake and whether this end closed.
struct Side {
    queue: Mutex<VecDeque<CrossThreadPortMessage>>,
    wake: Mutex<Option<PortWake>>,
    closed: AtomicBool,
}

impl Side {
    fn new() -> Self {
        Self {
            queue: Mutex::new(VecDeque::new()),
            wake: Mutex::new(None),
            closed: AtomicBool::new(false),
        }
    }
    fn Queue(&self) -> MutexGuard<'_, VecDeque<CrossThreadPortMessage>> {
        self.queue.lock().unwrap_or_else(|error| error.into_inner())
    }
    fn Wake(&self) {
        let wake = self
            .wake
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        if let Some(wake) = wake {
            wake();
        }
    }
}

struct Pipe {
    sides: [Side; 2],
}

/// One end of a cross-thread message pipe (a MessagePortDescriptor's mojo
/// handle). Dropping the end closes it.
pub struct CrossThreadPortEnd {
    pipe: Arc<Pipe>,
    side: usize,
}

impl CrossThreadPortEnd {
    /// MessagePortDescriptorPair: a new pipe and its two ends.
    pub fn Pair() -> (Self, Self) {
        let pipe = Arc::new(Pipe {
            sides: [Side::new(), Side::new()],
        });
        (
            Self {
                pipe: pipe.clone(),
                side: 0,
            },
            Self { pipe, side: 1 },
        )
    }
    fn Own(&self) -> &Side {
        &self.pipe.sides[self.side]
    }
    fn Peer(&self) -> &Side {
        &self.pipe.sides[1 - self.side]
    }
    /// Bind the end to its owning thread (the connector's task runner): a
    /// message the other end posts, or its closing, wakes `wake`. Wakes at
    /// once when something is already pending.
    pub fn SetWake(&self, wake: Option<PortWake>) {
        let pending = wake.is_some() && (self.HasMessage() || self.IsPeerClosed());
        *self
            .Own()
            .wake
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = wake;
        if pending {
            self.Own().Wake();
        }
    }
    /// mojo::Connector::Accept on the other end: queue `message` there and
    /// wake its thread. A closed pipe drops the message (and closes the
    /// ports transferred with it). Returns whether the message was queued.
    pub fn PostMessage(&self, message: CrossThreadPortMessage) -> bool {
        if self.IsClosed() || self.IsPeerClosed() {
            drop(message);
            return false;
        }
        self.Peer().Queue().push_back(message);
        self.Peer().Wake();
        true
    }
    /// The oldest message the other end posted.
    pub fn TakeMessage(&self) -> Option<CrossThreadPortMessage> {
        if self.IsClosed() {
            return None;
        }
        self.Own().Queue().pop_front()
    }
    pub fn HasMessage(&self) -> bool {
        !self.IsClosed() && !self.Own().Queue().is_empty()
    }
    /// This end closed (MessagePort::close, or its owner went away).
    pub fn IsClosed(&self) -> bool {
        self.Own().closed.load(Ordering::Acquire)
    }
    /// The other end closed (mojo's peer-closed signal).
    pub fn IsPeerClosed(&self) -> bool {
        self.Peer().closed.load(Ordering::Acquire)
    }
    /// Close this end: its queued messages (and the ports they carry) are
    /// dropped and the other end's thread is woken to observe the closing.
    pub fn Close(&self) {
        if self.Own().closed.swap(true, Ordering::AcqRel) {
            return;
        }
        let dropped = std::mem::take(&mut *self.Own().Queue());
        drop(dropped);
        *self
            .Own()
            .wake
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = None;
        self.Peer().Wake();
    }
}

impl Drop for CrossThreadPortEnd {
    fn drop(&mut self) {
        self.Close();
    }
}
