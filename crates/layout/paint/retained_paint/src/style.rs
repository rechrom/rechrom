use layout_base::internal::layout_object_builder::{LayoutObjectTree, PaintInputUpdate};
use layout_base::layout_engine::{AnimatedPaintInputs, IRetainedPaintEngine, RetainedPaintInputs};
use layout_base::style_projection::StyleResourceBindings;
use layout_style::style::computed_style::ComputedStyle as StyleComputedStyle;

pub struct RetainedPaintEngine;

impl IRetainedPaintEngine for RetainedPaintEngine {
    fn UpdateStyle(
        &self,
        tree: &mut LayoutObjectTree,
        node_id: u64,
        style: &StyleComputedStyle,
        resources: &StyleResourceBindings<'_>,
    ) -> Option<PaintInputUpdate> {
        tree.SetPaintOnlyStyleForNode(node_id, style, resources)
    }

    /// Refresh local paint inputs of the restyled source objects, retaining layout
    /// geometry, shaping, physical fragment identities and resource ownership.
    /// Special geometry clients retain ordinary export until its proof is available.
    ///
    /// Source: core/layout/layout_object.cc:2970-3120 (LayoutObject::SetStyle /
    /// StyleDidChange). Chromium updates only the restyled object: its
    /// FragmentData is reached from the object itself and painters read the new
    /// ComputedStyle through it. Each changed object's bound occurrence sidecars
    /// are therefore visited directly from its FragmentData list; no document
    /// walk is involved.
    fn Refresh(&self, inputs: RetainedPaintInputs<'_>) -> bool {
        inputs.RefreshIf(|data| {
            !data.ViewHasCollapsedBorders()
                && data.ViewSvgText().is_none()
                && !data.paint.IsTextCombine()
        })
    }

    fn UpdateAnimatedStyle(&self, inputs: AnimatedPaintInputs<'_>) -> Option<usize> {
        inputs.Rebind()
    }
}
