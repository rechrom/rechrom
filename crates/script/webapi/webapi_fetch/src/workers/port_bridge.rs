//! The Window side of a MessagePort pipe that crosses to a dedicated
//! worker's thread. In Chromium a MessagePort transferred to a worker
//! (DedicatedWorker::postMessage -> PostMessageHelper::
//! SerializeMessageByMove -> MessagePort::DisentanglePorts, core/messaging/
//! message_port.cc) gives up its mojo pipe end, which travels with the
//! BlinkTransferableMessage and is entangled with a new port on the worker
//! thread (WorkerGlobalScope::ReceiveMessage -> MessagePort::
//! EntanglePorts); the pipe itself is thread-agnostic. Rechrom's Window
//! pipes are thread-confined (`messaging::PipeEnd`), so the disentangled
//! end is bridged to a [`CrossThreadPortEnd`] pair: one cross-thread end
//! travels, the other stays with the bridged Window end. A port arriving
//! from the worker gets a new Window pipe bridged the same way.
//!
//! The Window side of each bridge is a cross-thread task source of the
//! Window's task runner (the one its workers' parent tasks use,
//! [`WorkerTaskRunner`]): a message arriving from the worker thread wakes
//! the document thread, and the Window's next turn queues it on the peer
//! port and posts that port's accept task (the connector's post to
//! `accept_message_task_runner_`). Ports transferred inside a forwarded
//! message are bridged recursively.

use crate::messaging::{BridgedPipeEnd, MessagePort, MessagePortChannel, PortBridge, PortTask};
use crate::window_fetch::WindowFetchStore;
use crate::workers::cross_thread_port::{CrossThreadPortEnd, CrossThreadPortMessage};
use interaction::script::SerializedScriptValue;
use std::cell::Cell;
use std::rc::Rc;

/// The bridge of a Window pipe end to cross-thread end `remote`: what the
/// Window peer posts goes to the other thread, with its transferred
/// channels bridged in turn; the peer's closing closes `remote`.
fn BridgeTo<S: WindowFetchStore>(store: &S, remote: &Rc<CrossThreadPortEnd>) -> PortBridge {
    let owner = store.WeakSelf();
    let forward_remote = remote.clone();
    let closed_remote = remote.clone();
    PortBridge {
        forward: Box::new(
            move |message: Rc<dyn SerializedScriptValue>, channels: Vec<MessagePortChannel>| {
                let Some(owner) = owner.upgrade() else {
                    return;
                };
                let ports = channels
                    .into_iter()
                    .filter_map(|channel| BridgeWindowChannel(&*owner, channel))
                    .collect();
                forward_remote.PostMessage(CrossThreadPortMessage {
                    message: message.StorageBytes(),
                    ports,
                });
            },
        ),
        closed: Box::new(move || closed_remote.Close()),
    }
}

/// A disentangled Window channel moving to another thread: its end is
/// bridged to a new cross-thread pipe, whose other end is returned to
/// travel with the message. `None` when the Window has no worker task
/// runner (the port is then dropped, which closes its pipe).
pub(crate) fn BridgeWindowChannel<S: WindowFetchStore>(
    store: &S,
    channel: MessagePortChannel,
) -> Option<CrossThreadPortEnd> {
    store.FetchState().workers.TaskRunner()?;
    let (local, travelling) = CrossThreadPortEnd::Pair();
    let local = Rc::new(local);
    let bridged = channel.Bridge(BridgeTo(store, &local));
    RegisterBridgeSource(store, local, bridged);
    Some(travelling)
}

/// A cross-thread pipe end arriving in this Window (a port the worker
/// transferred): a new Window pipe bridged to it. The returned channel is
/// entangled with the new port (MessagePort::EntanglePorts).
pub(crate) fn EntangleCrossThreadEnd<S: WindowFetchStore>(
    store: &S,
    remote: CrossThreadPortEnd,
) -> MessagePortChannel {
    let remote = Rc::new(remote);
    let (channel, bridged) = MessagePortChannel::NewBridged(BridgeTo(store, &remote));
    RegisterBridgeSource(store, remote, bridged);
    channel
}

/// The bridge's Window half as a cross-thread task source of the Window's
/// task runner: each arriving message is queued on the peer port, whose
/// accept task the port's Window runs; the other thread's closing
/// disconnects the pipe (the peer's connection-error task). The source
/// leaves once either side closed.
fn RegisterBridgeSource<S: WindowFetchStore>(
    store: &S,
    remote: Rc<CrossThreadPortEnd>,
    bridged: BridgedPipeEnd,
) {
    let state = &store.FetchState().workers;
    let (Some(runner), Some(host)) = (state.TaskRunner(), state.Host()) else {
        return;
    };
    remote.SetWake(Some(host.DocumentThreadWake()));
    let bridged = Rc::new(bridged);
    let source: Rc<Cell<Option<u64>>> = Rc::new(Cell::new(None));
    let has_posted: Rc<dyn Fn() -> bool> = {
        let remote = remote.clone();
        Rc::new(move || remote.HasMessage() || remote.IsPeerClosed() || remote.IsClosed())
    };
    let owner = store.WeakSelf();
    let unregister = runner.unregister.clone();
    let take_source = source.clone();
    let take: Rc<dyn Fn()> = Rc::new(move || {
        let leave = || {
            if let Some(id) = take_source.take() {
                unregister(id);
            }
        };
        let Some(owner) = owner.upgrade() else {
            remote.Close();
            leave();
            return;
        };
        // Read the closing first: every message the other thread posted
        // before closing is queued by then.
        let peer_closed = remote.IsPeerClosed();
        while let Some(message) = remote.TakeMessage() {
            let channels = message
                .ports
                .into_iter()
                .map(|end| EntangleCrossThreadEnd(&*owner, end))
                .collect();
            let serialized: Rc<dyn SerializedScriptValue> =
                navigation_history::StoredSerializedScriptValue::new(message.message);
            if let Some(port) = bridged.Deliver(serialized, channels) {
                if let Some(runner) = port.TaskRunner() {
                    runner(PortTask::Accept(port));
                }
            }
        }
        if peer_closed {
            if let Some(port) = bridged.Disconnect() {
                if let Some(runner) = port.TaskRunner() {
                    runner(PortTask::ConnectionError(port));
                }
            }
            remote.Close();
        }
        if remote.IsClosed() {
            leave();
        }
    });
    source.set(Some((runner.register)(has_posted, take)));
}

/// DedicatedWorker::postMessage's transfer of Window MessagePorts
/// (PostMessageHelper::SerializeMessageByMove -> MessagePort::
/// DisentanglePorts): each port gives up its pipe end, which is bridged to
/// the cross-thread end that travels to the worker.
pub(crate) fn DisentanglePortsForWorker<S: WindowFetchStore>(
    store: &S,
    ports: &[Rc<MessagePort>],
) -> webapi_bindings::idl::IDLResult<Vec<CrossThreadPortEnd>> {
    let channels = MessagePort::DisentanglePorts(ports)?;
    Ok(channels
        .into_iter()
        .filter_map(|channel| BridgeWindowChannel(store, channel))
        .collect())
}
