// Translated Chromium identifiers (DoThing, kEnumValue, kConstant) keep their source names.
#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

pub mod geometry;

pub mod shape_coverage;
pub mod shape_path;
pub mod shape_path_measure;

/// Services shared by an engine and its resident LayoutView. No tree,
/// scratch buffers or document-specific state are shared by these handles.
#[derive(Clone, Default)]
pub struct LayoutGeometry {
    pub shape_coverage: Option<std::sync::Arc<dyn shape_coverage::IShapeCoverageEngine>>,
    pub path_measure: Option<std::sync::Arc<dyn shape_path_measure::IPathMeasureEngine>>,
}
