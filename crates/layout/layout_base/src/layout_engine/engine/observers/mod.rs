//! Observer family: anchor-element-metrics geometry. IntersectionObserver
//! geometry lives in the optional intersection_geometry service.
//! `resize_observer_geometry.rs` (ResizeObserver sizes on `LayoutNode`) is
//! compiled as a child of `layout_output`. Not a `layout::views` view: the
//! facade forwards these queries from `LayoutEngine` and `layout::output`.

mod anchor_metrics;
