//! LayoutView::HitTestNoLifecycleUpdate over one borrowed paint tree.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
//! core/layout/layout_view.cc:160-231, core/paint/paint_layer.cc:1039-1094.

use super::{query_services::ResidentQueryError, ResidentFragment, ResidentLayer};
use crate::core::layout::hit_test_phase::HitTestPhase;
use crate::core::layout::{hit_test_location::HitTestLocation, hit_test_result::HitTestResult};
use crate::core::page::touch_adjustment::ITouchAdjustmentEngine;
use foundation::{PhysicalOffset, PhysicalRect};

/// The request can carry a callback borrowed from the enclosing hit test.
pub type TraversalHitResult<'r> = HitTestResult<'r, ()>;

/// One set per installation. Frame clients share its identity. Child
/// frames and recursive layout dispatch borrow it for the current query.
pub struct HitTestEngines {
    pub layers: Box<dyn IHitTestTraversalEngine>,
    pub fragments: Box<dyn IFragmentHitTestEngine>,
    pub touch: Box<dyn ITouchAdjustmentEngine>,
}

/// PaintLayer enters through the fragment traversal gate. LayoutBlock and
/// LayoutInline have already performed their own virtual dispatch.
#[derive(Clone, Copy)]
pub enum FragmentEntry<'a> {
    Layer,
    Block,
    Inline {
        container: &'a ResidentFragment<'a>,
        item_index: usize,
        inline_root_offset: PhysicalOffset,
    },
}

pub struct FragmentHitTest<'a> {
    pub fragment: &'a ResidentFragment<'a>,
    pub entry: FragmentEntry<'a>,
    pub location: &'a HitTestLocation,
    pub offset: PhysicalOffset,
    pub phase: HitTestPhase,
}

// Kept: injected BoxFragmentPainter::NodeAtPoint overloads shared by
// PaintLayer, LayoutBlock and LayoutInline (box_fragment_painter.h:68-84,
// box_fragment_painter.cc:376-393,2243-2259).
pub trait IFragmentHitTestEngine: 'static {
    fn HitTest(&self, query: &FragmentHitTest<'_>, result: &mut TraversalHitResult<'_>) -> bool;
}

impl ResidentFragment<'_> {
    pub(crate) fn HitTest(
        &self,
        entry: FragmentEntry<'_>,
        result: &mut TraversalHitResult<'_>,
        location: &HitTestLocation,
        offset: PhysicalOffset,
        phase: HitTestPhase,
    ) -> bool {
        self.services.traversal.fragments.HitTest(
            &FragmentHitTest {
                fragment: self,
                entry,
                location,
                offset,
                phase,
            },
            result,
        )
    }
}

/// The two PaintLayer entry points (paint_layer.h:250-257). Replaced
/// inlines use the location's bounds and their enclosing container.
#[derive(Clone, Copy)]
pub enum HitTestTraversal<'a> {
    PaintLayer {
        layer: &'a ResidentLayer<'a>,
        area: &'a PhysicalRect,
    },
    ReplacedNormalFlowInline {
        layer: &'a ResidentLayer<'a>,
    },
}

// Kept: injected PaintLayer traversal (paint_layer.cc:1039-1116) for
// LayoutView, SVG foreignObject and replaced inline content.
pub trait IHitTestTraversalEngine: 'static {
    /// Return whether the walk hit inside this layer. LayoutView uses
    /// that answer to decide whether the result can enter its cache.
    fn HitTest(
        &self,
        context: &HitTestTraversal<'_>,
        location: &HitTestLocation,
        result: &mut TraversalHitResult<'_>,
    ) -> Result<bool, ResidentQueryError>;
}

impl<'a> HitTestTraversal<'a> {
    pub fn Layer(&self) -> &'a ResidentLayer<'a> {
        match *self {
            Self::PaintLayer { layer, .. } | Self::ReplacedNormalFlowInline { layer } => layer,
        }
    }

    /// A failed nested walk invalidates the enclosing query as well.
    pub(super) fn Run(
        &self,
        location: &HitTestLocation,
        result: &mut TraversalHitResult<'_>,
    ) -> Result<bool, ResidentQueryError> {
        let services = self.Layer().services;
        let hit = services.traversal.layers.HitTest(self, location, result);
        if let Err(error) = hit {
            services.Reject(error);
        }
        match services.QueryError() {
            Some(error) => Err(error),
            None => hit,
        }
    }
}

impl ResidentLayer<'_> {
    pub fn HitTest(
        &self,
        location: &HitTestLocation,
        result: &mut TraversalHitResult<'_>,
        area: &PhysicalRect,
    ) -> Result<bool, ResidentQueryError> {
        HitTestTraversal::PaintLayer { layer: self, area }.Run(location, result)
    }
}
