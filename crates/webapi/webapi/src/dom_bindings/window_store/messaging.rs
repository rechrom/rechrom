//! The Window's MessageChannels, MessagePorts and MessageEvents
//! (`webapi_fetch::messaging`, Chromium core/messaging and
//! core/events/message_event.cc) in its wrapper store. A generated member
//! runs in the Window's script invocation (postMessage serializes, a
//! MessageEvent's data deserializes); the accept and connection-error tasks
//! it asks for are posted on the Window's posted-message task source
//! (TaskType::kPostedMessage, MessagePort's `accept_message_task_runner_`),
//! one task per message, as the port's connector does.
use super::*;
use interaction::dispatch::core::dom::events::event::EventTargetRef;
use webapi_bindings::idl::IDLOperation;
use webapi_fetch::messaging::{DispatchMessaging, MessagePort, MessagingBinding, MessagingTasks};

/// The host graph root reason of a port with pending activity (as
/// XMLHttpRequest's).
const PENDING_ACTIVITY_ROOT: u64 = 13;

/// Posts one task on the Window's posted-message task source.
pub(in crate::dom_bindings) type PostedMessageTaskRunner =
    Rc<dyn Fn(Box<dyn FnOnce(&mut dyn JavaScriptHostRuntime)>)>;

impl WindowWrapperStore {
    pub(in crate::dom_bindings) fn BindPostedMessageTaskRunner(&self, runner: PostedMessageTaskRunner) {
        let _ = self.posted_message.set(runner);
    }

    /// The MessagePort bound to wrapper `id`.
    pub(in crate::dom_bindings) fn MessagePortOf(&self, id: u64) -> Option<Rc<MessagePort>> {
        self.NativeObject(id)?.downcast().ok()
    }

    /// One generated MessageChannel / MessagePort / MessageEvent member.
    pub(in crate::dom_bindings) fn DispatchMessagingGenerated(
        &self,
        interface: &str,
        receiver: u64,
        operation: IDLOperation,
        member: &str,
        args: &[HostValue],
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> Option<HostResult> {
        let (result, tasks) = {
            let i = self.NavigationInvocation(runtime);
            let mut binding = MessagingBinding {
                store: self,
                invocation: &i,
                receiver,
                tasks: MessagingTasks::default(),
            };
            let result = DispatchMessaging(&mut binding, interface, operation, member, args);
            (result, binding.tasks)
        };
        self.PostMessagingTasks(tasks);
        if let Some(port) = self.MessagePortOf(receiver) {
            self.UpdateMessagePortActivity(&port);
        }
        result
    }

    /// [ActiveScriptWrappable] MessagePort::HasPendingActivity
    /// (message_port.cc:256-267): a started, entangled port's wrapper is a
    /// root, so its listeners survive while messages can arrive.
    fn UpdateMessagePortActivity(&self, port: &Rc<MessagePort>) {
        let Some(id) = self.identities.borrow().get(&port.ScriptIdentity()).copied() else {
            return;
        };
        let pending = port.HasPendingActivity() && !self.destroyed.get();
        let changed = if pending {
            self.message_ports_pending.borrow_mut().insert(id)
        } else {
            self.message_ports_pending.borrow_mut().remove(&id)
        };
        if changed {
            self.Publish([C::Root {
                id,
                reason: PENDING_ACTIVITY_ROOT,
                rooted: pending,
            }]);
        }
    }

    /// MessagePort's `onmessage` setter: setting the handler implicitly
    /// starts the port (message_port.h setOnmessage -> start()).
    pub(in crate::dom_bindings) fn StartMessagePortForHandler(&self, receiver: u64) {
        let Some(port) = self.MessagePortOf(receiver) else {
            return;
        };
        let mut tasks = MessagingTasks::default();
        for _ in 0..port.Start() {
            tasks.accept.push(port.clone());
        }
        self.PostMessagingTasks(tasks);
        self.UpdateMessagePortActivity(&port);
    }

    fn PostMessagingTasks(&self, tasks: MessagingTasks) {
        let Some(post) = self.posted_message.get().cloned() else {
            return;
        };
        for port in tasks.accept {
            let owner = self.self_.clone();
            post(Box::new(move |runtime| {
                let Some(owner) = owner.upgrade() else {
                    return;
                };
                if owner.destroyed.get() {
                    return;
                }
                let Some(clock) = owner.clock.clone() else {
                    return;
                };
                // MessagePort::Accept -> DispatchMessageEvent.
                let Some(event) = port.TakeMessageEvent(clock.as_ref()) else {
                    return;
                };
                // EventTarget::DispatchEvent from the engine: trusted.
                event.borrow_mut().BaseEventMut().SetTrusted(true);
                let target = port.Target().clone();
                if target.GetExecutionContext().is_none() {
                    return;
                }
                let invocation = AbortInvocation {
                    owner: &owner,
                    runtime: RefCell::new(runtime),
                    native_events: RefCell::new(Vec::new()),
                    synthetic: None,
                };
                let current: EventTargetRef = target.clone();
                target.DispatchEventInternalWithTarget(&event, current, Some(&invocation));
            }));
        }
        for peer in tasks.disconnected {
            // MessagePort::OnConnectionError, after the pipe reports the
            // closed peer.
            let owner = self.self_.clone();
            post(Box::new(move |_| {
                peer.OnConnectionError();
                if let Some(owner) = owner.upgrade() {
                    owner.UpdateMessagePortActivity(&peer);
                }
            }));
        }
    }
}
