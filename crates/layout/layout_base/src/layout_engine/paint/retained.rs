//! Refresh the source objects of a retained publication, or rebind a
//! paint-only animation without replacing the physical fragments.
use crate::fragment_tree::{FragmentPaintData, LayoutResultHandle};
use crate::internal::boundary::layout_boundary::RefreshObjectPaintStyle;
use crate::internal::layout_object_builder::{LayoutObjectTree, PaintInputUpdate};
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

impl RetainedPaintInputs<'_> {
    /// Check the current publication's bound occurrences before invalidating
    /// ink or rebinding any style. The object pointers and mutable sidecars
    /// never leave this transaction.
    #[inline(never)]
    pub fn RefreshIf(self, accepts: impl Fn(&FragmentPaintData) -> bool) -> bool {
        let RetainedPaintInputs {
            tree,
            fragments,
            changed,
            inline_ink_changes,
        } = self;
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
            let mut rejected = false;
            let visited = state.VisitBoundObjectPaintData(unsafe { &*object }, &mut |data| {
                if data.paint.DisplayItemClientId() == client_id && !accepts(data) {
                    rejected = true;
                }
            });
            if !visited || rejected {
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
}

impl FragmentPaintData {
    /// Keep only a managed style identity, as on initial publication.
    pub fn RebindPaintStyle(&mut self, style: &StyleComputedStyle) {
        self.paint.BindSourceStyle(style);
    }
}
