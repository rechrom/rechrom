//! SkColor4f value (third_party/skia/include/core/SkColor.h) carried by cc
//! layers, display lists, viz quads and the renderer (ui/gfx and viz name
//! SkColor4f directly). compositor_values::color4f re-exports it.

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Color4f {
    pub red: f32,
    pub green: f32,
    pub blue: f32,
    pub alpha: f32,
}
