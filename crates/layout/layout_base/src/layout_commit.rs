//! Layout result publication.
//!
//! Formerly the `layout_commit` crate. Blink has no separate commit step:
//! LayoutView::UpdateLayout leaves the result on the LayoutBox and Paint
//! validates its used clients on the LayoutObjects (paint_controller.cc
//! CommitNewDisplayItems). These are base functions over the concrete
//! LayoutEnvironment, LayoutObject and LayoutResult. The module keeps the
//! `layout_commit.` and `layout_fragment.` trace names so recorded traces
//! stay comparable.

#![allow(non_snake_case)]


use crate::fragment_tree::LayoutResultHandle;
use crate::internal::boundary::layout_boundary::LayoutEnvironment;
use crate::internal::layout_input::FrameLayoutState;
use crate::internal::layout_object::LayoutObject;
use crate::layout_boundary_support::LayoutBoundaryCache;
use crate::layout_result::LayoutResult;
use crate::layout_engine::{ILayoutPublicationEngine, PublishLayoutResult as PublishFragments};

pub mod trace;
pub use trace::{span as trace_span, TracePhase};

/// Trace entry points for fragment publication and fragment Paint-sidecar
/// work. Their category prefix stays `layout_fragment.` (the name of the
/// former fragment package) so recorded traces, DevTools owner attribution
/// and the profiling tools keep reading the same names.
pub mod fragment_trace;

// Recordings are process-global; the trace tests of this module run one at a
// time.
#[cfg(test)]
pub(crate) static TRACE_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Layout updates retain source fragments for borrowed queries. Paint also
/// materializes the current paint boundary output.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutUpdateKind {
    Layout,
    Paint,
}

/// The environment of one layout pass. Creating it before layout lets source
/// preparation reuse its resources; consuming it through `Publish` or
/// `Commit` keeps the publication order shared by the ordinary layout path
/// and retained-result publication.
///
/// Source: core/layout/layout_view.cc UpdateLayout (the font, hyphenation and
/// text services stay installed for the whole pass).
#[must_use = "a layout commit transaction must publish or commit its environment"]
pub struct LayoutCommitTransaction {
    environment: LayoutEnvironment,
}

impl LayoutCommitTransaction {
    #[inline(never)]
    pub fn Begin(root: &mut LayoutObject, space: &FrameLayoutState) -> Self {
        let _phase = trace_span(TracePhase::CreateEnvironment);
        Self {
            environment: LayoutEnvironment::new(root, space),
        }
    }

    pub fn Environment(&self) -> &LayoutEnvironment {
        &self.environment
    }

    /// Publish the fragment tree of `result`, and only then commit the
    /// environment.
    #[inline(never)]
    pub fn Publish(
        mut self,
        publication: &dyn ILayoutPublicationEngine,
        root: &mut LayoutObject,
        result: &LayoutResult,
        space: &FrameLayoutState,
        cache: &mut LayoutBoundaryCache,
    ) -> LayoutResultHandle {
        let output = {
            let _phase = fragment_trace::publish_fragment_tree();
            PublishFragments(publication, root, result, space, cache)
        };
        {
            let _phase = trace_span(TracePhase::CommitEnvironment);
            self.environment.Commit(root);
        }
        output
    }

    /// Finish a transaction which intentionally produces no published result.
    #[inline(never)]
    pub fn Commit(mut self, root: &mut LayoutObject) {
        let _phase = trace_span(TracePhase::CommitEnvironment);
        self.environment.Commit(root);
    }
}

/// Publish the result already stored on the persistent tree inside its own
/// layout environment.
#[inline(never)]
pub fn PublishLayoutResult(
    publication: &dyn ILayoutPublicationEngine,
    root: &mut LayoutObject,
    result: &LayoutResult,
    space: &FrameLayoutState,
    cache: &mut LayoutBoundaryCache,
) -> LayoutResultHandle {
    let mut trace = trace_span(TracePhase::PublishLayoutResult);
    trace.set("cached_objects", cache.objects.len() as f64);
    LayoutCommitTransaction::Begin(root, space).Publish(publication, root, result, space, cache)
}
