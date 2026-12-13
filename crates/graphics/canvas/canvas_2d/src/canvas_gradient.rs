//! Blink's CanvasGradient (third_party/blink/renderer/modules/canvas/
//! canvas2d/canvas_gradient.h/.cc at 6c1d401fcca5e1b0030563a90c2f2bba168e0c15)
//! over platform/graphics/gradient.h's geometry and colour stops. A draw
//! captures the gradient as an immutable [`CanvasGradientShader`] (Blink's
//! Gradient::ApplyToFlags creates the PaintShader at draw time), so a later
//! addColorStop does not change recorded draws.
#![allow(non_snake_case)]

use std::cell::RefCell;
use std::sync::Arc;

use crate::canvas_style::{ParseCanvasColorString, CanvasColor};
use crate::CanvasException;

/// Gradient::Type and its geometry (gradient.h:60-140).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CanvasGradientKind {
    Linear { x0: f32, y0: f32, x1: f32, y1: f32 },
    Radial { x0: f32, y0: f32, r0: f32, x1: f32, y1: f32, r1: f32 },
    /// Gradient::CreateConic(position, rotation (degrees), 0, 360).
    Conic { x: f32, y: f32, rotation_degrees: f32 },
}

/// One colour stop (Gradient::ColorStop).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CanvasColorStop {
    pub offset: f32,
    pub color: CanvasColor,
}

/// The immutable shader a draw records (the PaintShader Gradient::
/// ApplyToFlags makes): geometry and the stops sorted by offset.
#[derive(Clone, Debug, PartialEq)]
pub struct CanvasGradientShader {
    pub kind: CanvasGradientKind,
    pub stops: Vec<CanvasColorStop>,
}

/// CanvasGradient (canvas_gradient.h:41-79).
pub struct CanvasGradient {
    kind: CanvasGradientKind,
    stops: RefCell<Vec<CanvasColorStop>>,
    shader: RefCell<Option<Arc<CanvasGradientShader>>>,
}

impl CanvasGradient {
    /// CanvasGradient(const gfx::PointF& p0, const gfx::PointF& p1).
    pub fn Linear(x0: f64, y0: f64, x1: f64, y1: f64) -> Self {
        Self::new(CanvasGradientKind::Linear {
            x0: x0 as f32,
            y0: y0 as f32,
            x1: x1 as f32,
            y1: y1 as f32,
        })
    }

    /// CanvasGradient(p0, r0, p1, r1): the caller has thrown for a negative
    /// radius (BaseRenderingContext2D::createRadialGradient).
    pub fn Radial(x0: f64, y0: f64, r0: f64, x1: f64, y1: f64, r1: f64) -> Self {
        Self::new(CanvasGradientKind::Radial {
            x0: x0 as f32,
            y0: y0 as f32,
            r0: r0 as f32,
            x1: x1 as f32,
            y1: y1 as f32,
            r1: r1 as f32,
        })
    }

    /// CanvasGradient(start_angle, center) (canvas_gradient.cc:43-51):
    /// Gradient::CreateConic(center, Rad2deg(startAngle) ...): the angle is
    /// measured from the positive x axis, and Skia's sweep starts there too.
    pub fn Conic(start_angle: f64, x: f64, y: f64) -> Self {
        Self::new(CanvasGradientKind::Conic {
            x: x as f32,
            y: y as f32,
            rotation_degrees: start_angle.to_degrees() as f32,
        })
    }

    fn new(kind: CanvasGradientKind) -> Self {
        Self {
            kind,
            stops: RefCell::new(Vec::new()),
            shader: RefCell::new(None),
        }
    }

    pub fn Kind(&self) -> CanvasGradientKind {
        self.kind
    }

    /// CanvasGradient::addColorStop (canvas_gradient.cc:53-73).
    pub fn addColorStop(&self, value: f64, color_string: &str) -> Result<(), CanvasException> {
        if !(0.0..=1.0).contains(&value) {
            return Err(CanvasException::IndexSizeError(format!(
                "The provided value ({value}) is outside the range (0.0, 1.0)."
            )));
        }
        let Some(color) = ParseCanvasColorString(color_string) else {
            return Err(CanvasException::SyntaxError(format!(
                "The value provided ('{color_string}') could not be parsed as a color."
            )));
        };
        // Gradient::AddColorStop keeps insertion order; SortStopsIfNecessary
        // later sorts stably by offset.
        self.stops.borrow_mut().push(CanvasColorStop { offset: value as f32, color });
        *self.shader.borrow_mut() = None;
        Ok(())
    }

    /// The shader a draw records now (Gradient::ApplyToFlags with its cached
    /// PaintShader, rebuilt after a stop is added).
    pub fn Shader(&self) -> Arc<CanvasGradientShader> {
        if let Some(shader) = self.shader.borrow().as_ref() {
            return shader.clone();
        }
        let mut stops = self.stops.borrow().clone();
        // Gradient::SortStopsIfNecessary: std::stable_sort by offset.
        stops.sort_by(|a, b| a.offset.partial_cmp(&b.offset).unwrap_or(std::cmp::Ordering::Equal));
        let shader = Arc::new(CanvasGradientShader { kind: self.kind, stops });
        *self.shader.borrow_mut() = Some(shader.clone());
        shader
    }
}
