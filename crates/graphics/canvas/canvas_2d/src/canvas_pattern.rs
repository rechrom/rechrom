//! Blink's CanvasPattern (third_party/blink/renderer/modules/canvas/
//! canvas2d/canvas_pattern.h/.cc at 6c1d401fcca5e1b0030563a90c2f2bba168e0c15)
//! and the immutable image frame a CanvasImageSource yields for canvas
//! drawing (CanvasImageSource::GetSourceImageForCanvas's StaticBitmapImage).
#![allow(non_snake_case)]

use std::cell::Cell;

use foundation::blink_geometry::transforms::affine_transform::AffineTransform;

use crate::CanvasException;

pub use canvas_resource::{Canvas2DImage, Canvas2DImageAlpha};

/// Pattern::RepeatMode (platform/graphics/pattern.h).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PatternRepeatMode {
    Repeat,
    RepeatX,
    RepeatY,
    NoRepeat,
}

impl PatternRepeatMode {
    pub fn RepeatX(self) -> bool {
        matches!(self, Self::Repeat | Self::RepeatX)
    }
    pub fn RepeatY(self) -> bool {
        matches!(self, Self::Repeat | Self::RepeatY)
    }
}

/// The immutable pattern a draw records (Pattern::ApplyToFlags's shader):
/// the frame, its repeat mode and the pattern transform.
#[derive(Clone, Debug)]
pub struct CanvasPatternShader {
    pub image: Canvas2DImage,
    pub repeat: PatternRepeatMode,
    pub transform: AffineTransform,
}

/// CanvasPattern (canvas_pattern.h:41-77).
pub struct CanvasPattern {
    image: Canvas2DImage,
    repeat: PatternRepeatMode,
    transform: Cell<AffineTransform>,
}

impl CanvasPattern {
    /// CanvasPattern::ParseRepetitionType (canvas_pattern.cc:35-52): the
    /// null / empty string and "repeat" repeat both ways.
    pub fn ParseRepetitionType(repetition: Option<&str>) -> Result<PatternRepeatMode, CanvasException> {
        match repetition.unwrap_or("") {
            "" | "repeat" => Ok(PatternRepeatMode::Repeat),
            "no-repeat" => Ok(PatternRepeatMode::NoRepeat),
            "repeat-x" => Ok(PatternRepeatMode::RepeatX),
            "repeat-y" => Ok(PatternRepeatMode::RepeatY),
            other => Err(CanvasException::SyntaxError(format!(
                "The provided type ('{other}') is not one of 'repeat', 'no-repeat', 'repeat-x', or 'repeat-y'."
            ))),
        }
    }

    pub fn new(image: Canvas2DImage, repeat: PatternRepeatMode) -> Self {
        Self {
            image,
            repeat,
            transform: Cell::new(AffineTransform::default()),
        }
    }

    /// CanvasPattern::OriginClean.
    pub fn OriginClean(&self) -> bool {
        self.image.origin_clean
    }

    /// CanvasPattern::setTransform (canvas_pattern.cc:62-71): the
    /// DOMMatrix2DInit, already validated by the binding, as (a, b, c, d,
    /// e, f).
    pub fn setTransform(&self, matrix: [f64; 6]) {
        if !matrix.iter().all(|v| v.is_finite()) {
            return;
        }
        self.transform.set(AffineTransform::new(
            matrix[0], matrix[1], matrix[2], matrix[3], matrix[4], matrix[5],
        ));
    }

    /// The shader a draw records now.
    pub fn Shader(&self) -> CanvasPatternShader {
        CanvasPatternShader {
            image: self.image.clone(),
            repeat: self.repeat,
            transform: self.transform.get(),
        }
    }
}
