//! WebAPI topic: Blink core/dom AbortController, AbortSignal and the
//! AbortSignalRegistry (crate `interaction_default`).

pub use interaction_default::core::dom::abort_controller::AbortController;
pub use interaction_default::core::dom::abort_signal::{
    AbortAlgorithm, AbortSignal, AbortSignalContext, AbortSignalInvocation, AbortSignalTimeoutTask,
    AlgorithmHandle, CancellableAbortTask, ScriptAbortInvocation,
};
pub use interaction_default::core::dom::abort_signal_registry::{
    AbortSignalRegistry, AbortSignalRegistryObserver,
};
