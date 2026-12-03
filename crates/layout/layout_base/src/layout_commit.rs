//! Layout result publication and the Paint client commit receipt.
//!
//! Formerly the `layout_commit` crate. Blink has no separate commit step:
//! LayoutView::UpdateLayout leaves the result on the LayoutBox and Paint
//! validates its used clients on the LayoutObjects (paint_controller.cc
//! CommitNewDisplayItems). These are base functions over the concrete
//! LayoutEnvironment, LayoutObject and LayoutResult. The module keeps the
//! `layout_commit.` and `layout_fragment.` trace names so recorded traces
//! stay comparable.

#![allow(non_snake_case)]

use std::{collections::HashSet, sync::Arc};

use crate::fragment_tree::LayoutResultHandle;
use crate::internal::boundary::layout_boundary::LayoutEnvironment;
use crate::internal::layout_input::ConstraintSpace;
use crate::internal::layout_object::LayoutObject;
use crate::layout_boundary_support::LayoutBoundaryCache;
use crate::layout_result::LayoutResult;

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

/// Opaque client set produced by Paint after its artifact is complete: the
/// used clients Paint's resident client directory could not validate itself
/// (paint_controller.cc:127-143 validates each used client directly).
/// Layout consumes it to advance those source DisplayItemClients. Delayed
/// full paint invalidations are re-armed by PrePaint itself at the end of
/// its walk (paint_invalidator.cc:291-294), so the commit carries none.
#[derive(Clone)]
pub struct PaintClientCommit {
    used_clients: Arc<HashSet<u64>>,
}

impl PaintClientCommit {
    pub fn FromClientSet(used_clients: HashSet<u64>) -> Self {
        Self {
            used_clients: Arc::new(used_clients),
        }
    }

    pub fn UsedClients(&self) -> &HashSet<u64> {
        &self.used_clients
    }
}

/// Implemented by the Paint engine output, which lives downstream of Layout:
/// it hands Layout the commit receipt without Layout naming Paint.
pub trait PaintCommitOutput {
    type Artifact;

    fn IntoLayoutCommit(self) -> (Self::Artifact, PaintClientCommit);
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
    pub fn Begin(root: &mut LayoutObject, space: &ConstraintSpace) -> Self {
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
        root: &mut LayoutObject,
        result: &LayoutResult,
        space: &ConstraintSpace,
        cache: &mut LayoutBoundaryCache,
    ) -> LayoutResultHandle {
        let output = {
            let _phase = fragment_trace::publish_fragment_tree();
            crate::internal::boundary::layout_boundary::PublishLayoutResult(
                root, result, space, cache,
            )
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
    root: &mut LayoutObject,
    result: &LayoutResult,
    space: &ConstraintSpace,
    cache: &mut LayoutBoundaryCache,
) -> LayoutResultHandle {
    let mut trace = trace_span(TracePhase::PublishLayoutResult);
    trace.set("cached_objects", cache.objects.len() as f64);
    trace.set("cached_styles", cache.styles.len() as f64);
    LayoutCommitTransaction::Begin(root, space).Publish(root, result, space, cache)
}
