use layout_base::fragment_tree::{FragmentPaintData, LayoutResultHandle};
use layout_base::internal::layout_object_builder::{LayoutObjectTree, PaintInputUpdate};
use layout_base::layout_engine::{IRetainedPaintEngine, PaintFragmentCursor, RetainedPaintInputs};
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

    fn UpdateAnimatedStyle(
        &self,
        fragments: &LayoutResultHandle,
        node_id: u64,
        style: &StyleComputedStyle,
    ) -> Option<f32> {
        let mut found = false;
        let mut opacity = 0.0;
        VisitMutablePaintInputs(fragments, &mut |fragment| {
            UpdateFragmentPaintStyle(fragment, node_id, style, &mut found);
            if fragment.node_id == node_id {
                opacity = fragment
                    .paint
                    .SourceStyle()
                    .map_or(1.0, |style| style.Opacity());
            }
        });
        found.then_some(opacity)
    }
}

/// Rebind the retained fragments of `node_id` to its new ComputedStyle
/// after a paint-only restyle (LayoutObject::SetStyle,
/// core/layout/layout_object.cc:2970-3120): the fragment records only the
/// style's identity; PrePaint and the painters read the new owner in place.
#[inline(never)]
fn UpdateFragmentPaintStyle(
    fragment: &mut FragmentPaintData,
    node_id: u64,
    style: &StyleComputedStyle,
    found: &mut bool,
) {
    if fragment.ViewNodeId() == node_id {
        fragment.RebindPaintStyle(style);
        *found = true;
    }
}

#[inline(never)]
fn VisitMutablePaintInputs(
    fragments: &LayoutResultHandle,
    visitor: &mut impl FnMut(&mut FragmentPaintData),
) {
    unsafe fn visit(
        cursor: PaintFragmentCursor<'_>,
        visitor: &mut impl FnMut(&mut FragmentPaintData),
    ) {
        let children = cursor.Children();
        unsafe { cursor.WriteFragmentPaintData(cursor.FragmentId(), &mut *visitor) }
            .expect("current retained fragment");
        for child in children {
            unsafe { visit(child, visitor) };
        }
    }
    unsafe { visit(PaintFragmentCursor::FromHandle(fragments), visitor) };
}
