//! Blink core/css/color_function.h:15-123. Channel order and the value
//! represented by 100% in each color function, shared by parsing and use.
use foundation::{ColorChannelKeyword, ColorSpace};

pub struct Metadata {
    pub names: [ColorChannelKeyword; 3],
    pub percentages: [Option<f32>; 3],
}

pub fn MetadataForColorSpace(space: ColorSpace) -> Metadata {
    use ColorChannelKeyword::*;
    use ColorSpace::*;
    let (names, percentages) = match space {
        kSRGBLegacy => ([kR, kG, kB], [Some(255.); 3]),
        kSRGB | kSRGBLinear | kDisplayP3 | kDisplayP3Linear | kA98RGB | kProPhotoRGB | kRec2020
        | kRec2100Linear => ([kR, kG, kB], [Some(1.); 3]),
        kXYZD50 | kXYZD65 => ([kX, kY, kZ], [Some(1.); 3]),
        kLab => ([kL, kA, kB], [Some(100.), Some(125.), Some(125.)]),
        kOklab => ([kL, kA, kB], [Some(1.), Some(0.4), Some(0.4)]),
        kLch => ([kL, kC, kH], [Some(100.), Some(150.), None]),
        kOklch => ([kL, kC, kH], [Some(1.), Some(0.4), None]),
        kHSL => ([kH, kS, kL], [None, Some(100.), Some(100.)]),
        kHWB => ([kH, kW, kB], [None, Some(100.), Some(100.)]),
        kNone => unreachable!("a CSS color function needs a color space"),
    };
    Metadata { names, percentages }
}
