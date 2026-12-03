//! Scroll-end trace values of InputHandler::ScrollEnd
//! (cc/input/input_handler.cc:592-694, input_handler.rs ScrollEndForNode).

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScrollEndOutcome {
    #[default]
    NoScroller,
    ExplicitNodeCleanup,
    LatchedNodeCleanup,
    DeferredForAnimation,
    DeferredForElasticOverscroll,
    DeferredForSnap,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScrollEndResult {
    pub updates_need_main_thread_repaint: bool,
    pub outcome: ScrollEndOutcome,
    pub requested_commit: bool,
}

/// Records the outcome on the `Compositor.Input.ScrollEnd` span.
pub fn FinishScrollEndTrace(trace: &mut browser_tracing::Span, result: ScrollEndResult) {
    trace.set(
        "main_thread_repaint",
        result.updates_need_main_thread_repaint as u8 as f64,
    );
    trace.set("outcome", result.outcome as u8 as f64);
    trace.set("requested_commit", result.requested_commit as u8 as f64);
}
