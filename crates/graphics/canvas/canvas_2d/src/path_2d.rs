//! Blink's Path2D (third_party/blink/renderer/modules/canvas/canvas2d/
//! path_2d.h/.cc at 6c1d401fcca5e1b0030563a90c2f2bba168e0c15): a
//! CanvasPath with the identity transform, built empty, from another
//! Path2D's path or from SVG path data (BuildPathFromString), plus
//! addPath.
//!
//! The ScriptWrappable side (the wrapper, the union and DOMMatrix2DInit
//! conversions, DOMMatrixReadOnly::fromMatrix2D's validation) is the
//! WebAPI canvas area's; this engine object takes plain values.
#![allow(non_snake_case)]

use foundation::blink_geometry::transforms::affine_transform::AffineTransform;
use foundation::svg_path_string_source::BuildPathFromString;

use crate::canvas_path::CanvasPath;
use crate::path_builder::{Path, PathBuilder};

/// Path2D (path_2d.h:54-125).
pub struct Path2D {
    canvas_path: CanvasPath,
}

impl Default for Path2D {
    fn default() -> Self {
        Self::new()
    }
}

impl Path2D {
    /// Path2D(ScriptState*) (path_2d.h:95-98).
    pub fn new() -> Self {
        let mut canvas_path = CanvasPath::new();
        canvas_path.GetModifiablePath().SetIsVolatile(false);
        Self { canvas_path }
    }

    /// Path2D(ScriptState*, const Path&) (path_2d.h:99-103).
    pub fn FromPath(path: &Path) -> Self {
        let mut canvas_path = CanvasPath::FromPath(path);
        canvas_path.GetModifiablePath().SetIsVolatile(false);
        Self { canvas_path }
    }

    /// Path2D(ScriptState*, Path2D*) (path_2d.h:104-105).
    pub fn FromPath2D(path: &Path2D) -> Self {
        Self::FromPath(&path.GetPath())
    }

    /// Path2D(ScriptState*, const String&) (path_2d.h:106-111):
    /// `GetModifiablePath() = PathBuilder(BuildPathFromString(path_data))`.
    /// The SVGPathBuilder emits straight into the new PathBuilder, which is
    /// the PathBuilder of the finalized path.
    pub fn FromPathData(path_data: &str) -> Self {
        let mut canvas_path = CanvasPath::new();
        let mut builder = PathBuilder::new();
        BuildPathFromString(path_data, &mut builder);
        canvas_path.SetModifiablePath(builder);
        canvas_path.GetModifiablePath().SetIsVolatile(false);
        Self { canvas_path }
    }

    /// The CanvasPath members (canvas_path.idl's mixin).
    pub fn CanvasPath(&mut self) -> &mut CanvasPath {
        &mut self.canvas_path
    }

    /// CanvasPath::GetPath.
    pub fn GetPath(&self) -> Path {
        self.canvas_path.GetPath()
    }

    /// Path2D::addPath (path_2d.h:72-83) after DOMMatrixReadOnly::
    /// fromMatrix2D: `matrix` is the validated (m11, m12, m21, m22, m41,
    /// m42); a non-finite member adds nothing.
    pub fn addPath(&mut self, path: &Path, matrix: [f64; 6]) {
        if !matrix.iter().all(|value| value.is_finite()) {
            return;
        }
        // DOMMatrixReadOnly::GetAffineTransform: (m11, m12, m21, m22, m41,
        // m42).
        let [m11, m12, m21, m22, m41, m42] = matrix;
        let transform = AffineTransform::new(m11, m12, m21, m22, m41, m42);
        self.canvas_path.GetModifiablePath().AddPath(path, &transform);
    }
}
