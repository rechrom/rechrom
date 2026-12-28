//! DedicatedWorker is a LocalDOMWindow supplement. Only its installer
//! references the Worker IDL, thread entry point and worker global scope.
use super::*;
use webapi_bindings::{idl::IDLOperation, wrapper_store::GeneratedCall};
use webapi_fetch::workers::{self, dedicated_worker, WindowWorkersState};

pub struct Worker;

impl WebApiFeature for Worker {
    fn install(self, registry: &mut WebApiRegistry) {
        registry.bindings(workers::WORKER_INTERFACES, workers::WORKER_BOOTSTRAP_SOURCE);
        registry.window_constructor("Worker");
        registry.window(|store| {
            Rc::new(Workers {
                store,
                state: Default::default(),
            })
        });
    }
}

struct Workers {
    store: Rc<WindowWrapperStore>,
    state: WindowWorkersState,
}

impl Workers {
    fn owns(&self, id: u64) -> bool {
        self.store
            .ScriptObject(id)
            .is_some_and(|object| object.AsAny().is::<workers::DedicatedWorker>())
    }
}

impl WindowSupplement for Workers {
    fn prepare(
        self: Rc<Self>,
        call: &HostCall<'_>,
        local: &LocalObject<'_>,
    ) -> Option<HostContinuation> {
        let (receiver, operation, member, arguments) = match GeneratedCall::Read(call)? {
            GeneratedCall::Construct {
                interface: "Worker",
                arguments,
            } => (0, IDLOperation::Construct, "constructor", arguments),
            GeneratedCall::Operation {
                receiver,
                member,
                arguments,
            } if matches!(member, "terminate" | "postMessage") => {
                let id = local(receiver)?;
                if !self.owns(id) {
                    return None;
                }
                (id, IDLOperation::Call, member, arguments)
            }
            _ => return None,
        };
        let member = member.to_owned();
        let arguments = arguments.to_vec();
        Some(Box::new(move |runtime| {
            dedicated_worker::DispatchWorker(
                &*self.store,
                &self.state,
                self.store.worker_environment.get(),
                runtime,
                receiver,
                operation,
                &member,
                &arguments,
            )
            .expect("registered Worker member")
        }))
    }

    fn implements(&self, id: u64, interface: &str) -> Option<bool> {
        (interface == "Worker").then(|| self.owns(id))
    }

    fn context_destroyed(&self) {
        dedicated_worker::WorkersContextDestroyed(&*self.store, &self.state);
    }

    fn needs_begin_frame(&self) -> bool {
        dedicated_worker::WorkersNeedBeginFrame(&self.state)
    }

    fn begin_frame(&self, time: std::time::Instant) {
        dedicated_worker::ForwardBeginFrameToWorkers(&self.state, time);
    }

    fn observe_placeholder(
        &self,
        placeholder: &std::sync::Arc<
            canvas::offscreen_canvas_placeholder::OffscreenCanvasPlaceholder,
        >,
        did_draw: &Rc<dyn Fn()>,
    ) {
        dedicated_worker::RegisterOffscreenCanvasPlaceholder(
            &*self.store,
            placeholder,
            did_draw.clone(),
        );
    }
}
