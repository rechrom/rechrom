//! Refresh the source objects of a retained publication, or rebind a
//! paint-only animation without replacing the physical fragments.
use crate::fragment_tree::{FragmentPaintData, LayoutResultHandle};
use crate::internal::boundary::layout_boundary::RefreshObjectPaintStyle;
use crate::internal::layout_object_builder::{LayoutObjectTree, PaintInputUpdate};
use crate::layout_engine::PaintFragmentCursor;
use crate::style_projection::StyleResourceBindings;
use foundation::graphics_types::graphics::paint::display_item_client::DisplayItemClient;
use layout_style::style::computed_style::ComputedStyle as StyleComputedStyle;
use std::collections::HashSet;

pub struct RetainedPaintInputs<'a> {
    pub tree: &'a LayoutObjectTree,
    pub fragments: &'a LayoutResultHandle,
    pub changed: &'a HashSet<u64>,
    pub inline_ink_changes: &'a HashSet<u64>,
}

// Kept: a retained renderer can decline an unsupported restyle before
// mutating sidecars. The lifecycle then publishes the settled result.
pub trait IRetainedPaintEngine: Send + Sync {
    fn UpdateStyle(
        &self,
        tree: &mut LayoutObjectTree,
        node_id: u64,
        style: &StyleComputedStyle,
        resources: &StyleResourceBindings<'_>,
    ) -> Option<PaintInputUpdate>;
    fn Refresh(&self, inputs: RetainedPaintInputs<'_>) -> bool;
    fn UpdateAnimatedStyle(
        &self,
        fragments: &LayoutResultHandle,
        node_id: u64,
        style: &StyleComputedStyle,
    ) -> Option<f32>;
}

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
    #[inline(never)]
    fn Refresh(&self, inputs: RetainedPaintInputs<'_>) -> bool {
        let RetainedPaintInputs {
            tree,
            fragments,
            changed,
            inline_ink_changes,
        } = inputs;
        let Some(state) = fragments.PaintState::<crate::layout_engine::LayoutPaintState>() else {
            return false;
        };
        let mut objects = Vec::new();
        for &id in changed {
            for object in tree.InputObjects(id) {
                if !object.is_null() && !objects.contains(&object) {
                    objects.push(object);
                }
            }
        }
        for &object in &objects {
            let client_id = unsafe { &*(object as *const DisplayItemClient) }.Id() as u64;
            let mut special = false;
            let visited = state.VisitBoundObjectPaintData(unsafe { &*object }, &mut |data| {
                if data.paint.DisplayItemClientId() == client_id
                    && (data.ViewHasCollapsedBorders()
                        || data.ViewSvgText().is_some()
                        || data.paint.IsTextCombine())
                {
                    special = true;
                }
            });
            if !visited || special {
                return false;
            }
        }
        // Source: core/layout/layout_object.cc:2289-2302 (InvalidateVisualOverflow,
        // reached from LayoutObject::SetStyle when
        // StyleDifference::NeedsRecomputeVisualOverflow()). A decoration change
        // keeps shaping resident: invalidate the text's FragmentItem ink overflow
        // and mark its painting layer. PaintLayer::UpdateDescendantDependentFlags
        // (paint_layer.cc:386-514), run immediately before PrePaint, recomputes it
        // through RecalcVisualOverflow and FragmentItem::RecalcInkOverflow
        // (fragment_item.cc:946-1078) before any painter reads it.
        for &id in inline_ink_changes {
            for object in tree.InputObjects(id) {
                if !object.is_null() {
                    unsafe { &mut *object }.InvalidateVisualOverflow();
                }
            }
        }
        let mut retained_style_trace = crate::layout_commit::fragment_trace::span(
            crate::layout_commit::fragment_trace::TracePhase::RefreshRetainedPaintStyle,
        );
        retained_style_trace.set("objects", objects.len() as f64);
        for &object in &objects {
            RefreshObjectPaintStyle(state, unsafe { &*object });
        }
        true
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
        fragment.paint.BindSourceStyle(style);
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
        visitor(unsafe { cursor.PaintDataMut() });
        for child in children {
            unsafe { visit(child, visitor) };
        }
    }
    unsafe { visit(PaintFragmentCursor::FromHandle(fragments), visitor) };
}
