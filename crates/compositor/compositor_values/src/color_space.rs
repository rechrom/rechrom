//! cc/paint colour values named by both compositor halves: TargetColorParams
//! and PaintImage::DecodingMode (cc/paint is used on the main and the impl
//! thread in Chromium; these are plain values). The ui/gfx/color_space.h
//! values they carry live in the `gfx` value root and are re-exported here.

pub use gfx::color_space::*;

// Source dependency: cc/paint/target_color_params.h:18-35. This typed paint
// boundary retains both native fields and the source default sRGB/no headroom.
#[derive(Clone, Debug, PartialEq)]
pub struct HostTargetColorParams<C> {
    pub color_space: C,
    pub hdr_headroom: Option<f32>,
}
impl<C: HostColorSpace> Default for HostTargetColorParams<C> {
    fn default() -> Self {
        Self {
            color_space: C::CreateSRGB(),
            hdr_headroom: None,
        }
    }
}
impl<C> HostTargetColorParams<C> {
    // Source: cc/paint/target_color_params.h color_space.
    pub fn color_space(&self) -> &C {
        &self.color_space
    }
    pub fn GetHdrHeadroom(&self) -> f32 {
        self.hdr_headroom.unwrap_or(0.)
    }
}

// Source dependency: cc/paint/paint_image.h:219-232.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum HostImageDecodingMode {
    kUnspecified = 0,
    kSync = 1,
    kAsync = 2,
}
