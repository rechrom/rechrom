//! Backward edges from the fetch area to the Page, injected by the facade
//! (crates/webapi/README.md "Doors only for backward edges").

use interaction::default::core::dom::abort_signal::CancellableAbortTask;
use javascript::javascript_runtime::JavaScriptHostRuntime;
use std::rc::Rc;

/// Posts an AbortSignal.timeout() task through the Window's task runner
/// (Blink abort_signal.cc AbortSignal::Timeout posts a delayed task on its
/// ExecutionContext). Arguments: delay in milliseconds, whether the timer nesting level is
/// high, and the task, which runs with the turn's active host runtime. The
/// returned token cancels the posted task.
pub type AbortTaskScheduler = Rc<
    dyn Fn(
        u64,
        bool,
        Box<dyn FnOnce(&mut dyn JavaScriptHostRuntime)>,
    ) -> Rc<dyn CancellableAbortTask>,
>;

/// The loader transport XMLHttpRequest and fetch() start requests on
/// (core/loader/threadable_loader.cc); the embedding supplies it.
pub use xhr_transport::XMLHttpRequestTransport;
