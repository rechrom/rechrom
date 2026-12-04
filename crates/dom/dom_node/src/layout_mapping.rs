//! The document-owned SVG resource graphs (clip paths, masks, filters) and
//! the SVG shape geometry projection shared by LayoutTreeBuilder and Style.
//! They read only the live DOM and its ComputedStyle owners, so they live
//! below Layout and Style; `dom::layout_mapping` (the LayoutTreeBuilder host
//! above Layout) re-exports them.

#![allow(non_snake_case)]

pub mod svg_clip_path_graph;
pub mod svg_filter_graph;
pub mod svg_shape_data;

pub use svg_clip_path_graph::SVGMaskShape;
pub use svg_shape_data::SVGShapeDataForResourceNode;

use crate::DOM;

impl DOM {
    /// Finish the document-owned SVG resource lifecycle after computed style
    /// resolution and before an assembly root chooses retained paint. This
    /// conservative invalidation refreshes every consumer on a resource change.
    pub fn UpdateSVGResources(&mut self) -> bool {
        if self.GetDocument().SVGResources().is_some() {
            return false;
        }
        let snapshot = svg_clip_path_graph::build_persistent(self.GetDocument());
        let filters = svg_filter_graph::build_persistent(self.GetDocument());
        let changed = self.GetDocumentMut().PublishSVGResources(snapshot, filters);
        if changed {
            // No whole-document layout-tree rebuild: the resource
            // LayoutObjects invalidate only their own clients through the
            // routed SVG resource invalidations (svg_tree_scope_resources).
            // Phase LD round 2 deletes this catalog.
            // Resource clients can lie outside the local changed-style batch.
            // Refresh their bindings through the ordinary export lifecycle;
            // an unrelated element's empty binding cannot certify them.
            self.GetDocumentMut()
                .StyleStateMut()
                .paint_style_requires_export = true;
            self.InvalidatePaint();
        }
        changed
    }
}
