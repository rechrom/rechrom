//! Element.requestFullscreen / Document.exitFullscreen (host members of the
//! generated Element and Document; Blink core/fullscreen/fullscreen.cc
//! RequestFullscreen / ExitFullscreen). The DOM owner keeps the fullscreen
//! element stack (`kRequestFullscreen` / `kExitFullscreen`); platform
//! presentation stays outside this platform-neutral lifecycle. As Blink's
//! Fullscreen enqueues its events and settles the promise after the change
//! (RunFullscreenSteps / EnqueueTaskForRequest), the `fullscreenchange` or
//! `fullscreenerror` event (bubbles, composed) is fired at the element in a
//! task of the Window's host task queue, followed by the promise's
//! resolution or its TypeError rejection.
use super::*;

impl DOMJavaScriptBindings {
    pub(super) fn PrepareFullscreen(
        &mut self,
        receiver: HostObjectId,
        member: &str,
    ) -> Option<HostContinuation> {
        if !matches!(member, "requestFullscreen" | "exitFullscreen") {
            return None;
        }
        let index = self.node(receiver)?;
        let (target, mutation, error) = {
            let owner = self.document.borrow();
            let document = owner.GetDocument();
            let node = document.Node(index);
            if member == "requestFullscreen" {
                if node.Type() != DOMNodeType::kElement {
                    return None;
                }
                // fullscreen.cc:566-590 GetErrorString for the ready check
                // the DOM owner's RequestFullscreen runs.
                let error = if document.IsConnectedToDocument(index) {
                    "Fullscreen is not supported"
                } else {
                    "Element is not connected"
                };
                (receiver, DOMMutationType::kRequestFullscreen, error)
            } else {
                if node.Type() != DOMNodeType::kDocument {
                    return None;
                }
                // fullscreen.cc:1076-1086 ExitFullscreen: without a
                // fullscreen element the promise rejects at once; the change
                // event's target is the exited fullscreen element.
                let Some(element) = document.FullscreenElement() else {
                    return Some(Box::new(|_| Self::type_error("Document not active")));
                };
                (document.Node(element).Id(), DOMMutationType::kExitFullscreen, "")
            }
        };
        let mutation = DOMMutation {
            mutation_type: mutation,
            target_node_id: receiver,
            ..Default::default()
        };
        let applied = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            (self.emit_mutation.borrow_mut())(&mutation)
        }));
        let succeeded = match applied {
            Ok(()) => true,
            Err(payload) if payload.downcast_ref::<dom::error::DOMException>().is_some() => false,
            Err(payload) => std::panic::resume_unwind(payload),
        };
        let event = if succeeded { "fullscreenchange" } else { "fullscreenerror" };
        Some(self.FullscreenPromise(target, event, succeeded.then_some(()).ok_or(error)))
    }

    /// The promise of a fullscreen request, settled in a Window task after
    /// `event` is fired at `target` (fullscreen.cc:522-542 FireEvent: at
    /// the element when it is connected, else at its document), rejected
    /// with a TypeError carrying `outcome`'s message.
    fn FullscreenPromise(
        &self,
        target: HostObjectId,
        event: &'static str,
        outcome: Result<(), &'static str>,
    ) -> HostContinuation {
        let store = self.window_store.clone();
        let fire = self.method_wrappers.get("__fireFullscreenEvent").cloned();
        Box::new(move |runtime| {
            let capability = match runtime.NewPromiseCapability() {
                Ok(capability) => capability,
                Err(exception) => {
                    return HostResult {
                        exception: Some(exception),
                        ..Default::default()
                    }
                }
            };
            let resolve = capability.resolve;
            let reject = capability.reject;
            store.PostWindowTask(Box::new(move |runtime| {
                if let Some(fire) = fire {
                    let _ = runtime.CallValue(
                        &HostValue::JavaScriptFunction(fire),
                        &HostValue::default(),
                        &[
                            HostValue::Object(HostObjectRef { id: target }),
                            HostValue::String(event.into()),
                        ],
                    );
                }
                if let Err(message) = outcome {
                    let message: Vec<u16> = message.encode_utf16().collect();
                    let error = runtime.NewTypeError(&message).value;
                    let _ = runtime.CallValue(
                        &HostValue::JavaScriptFunction(reject),
                        &HostValue::default(),
                        &[error],
                    );
                } else {
                    let _ = runtime.CallValue(
                        &HostValue::JavaScriptFunction(resolve),
                        &HostValue::default(),
                        &[],
                    );
                }
            }));
            Self::value(capability.promise)
        })
    }
}
