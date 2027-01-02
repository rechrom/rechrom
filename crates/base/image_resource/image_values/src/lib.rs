//! Shared image identity and sizing. No backing store, decoder or document.
#![allow(non_snake_case)]
#![no_std]

/// Identifies a request before a decoded resource ID exists, including
/// failures. A retry at the same URL starts a distinct request.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ImageRequestId(pub core::num::NonZeroU64);

/// The encoded image's EXIF orientation. Bitmap pixels remain in encoded
/// storage order so CSS `image-orientation: none` and `from-image` can select
/// independently at each use, matching Blink's ImageOrientation contract.
#[repr(u8)]
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ImageOrientation {
    #[default]
    kDefault = 1,
    kFlipHorizontal = 2,
    kRotate180 = 3,
    kFlipVertical = 4,
    kTranspose = 5,
    kRotate90 = 6,
    kTransverse = 7,
    kRotate270 = 8,
}

impl ImageOrientation {
    pub fn from_exif(value: u8) -> Self {
        match value {
            2 => Self::kFlipHorizontal,
            3 => Self::kRotate180,
            4 => Self::kFlipVertical,
            5 => Self::kTranspose,
            6 => Self::kRotate90,
            7 => Self::kTransverse,
            8 => Self::kRotate270,
            _ => Self::kDefault,
        }
    }

    pub fn exif(self) -> u8 {
        self as u8
    }

    pub fn uses_width_as_height(self) -> bool {
        matches!(
            self,
            Self::kTranspose | Self::kRotate90 | Self::kTransverse | Self::kRotate270
        )
    }

    pub fn oriented_size(self, width: f64, height: f64) -> (f64, f64) {
        if self.uses_width_as_height() {
            (height, width)
        } else {
            (width, height)
        }
    }
}

/// NaturalSizingInfo (core/layout/natural_sizing_info.h) of a document
/// (SVG) image, as SVGImage::GetNaturalDimensions (svg_image.cc:238-265,
/// over LayoutSVGRoot::UnscaledNaturalSizingInfo) reports it, in unzoomed
/// CSS pixels: a natural width / height only where the root `<svg>`
/// specifies an absolute one, and the natural aspect ratio (width and height,
/// else the viewBox) when there is one. A bitmap image has none: its
/// Image::Size is a fixed natural size (NaturalSizingInfo::MakeFixed).
///
/// This is the sizing Layout and Style consume (LayoutImageResource::
/// GetNaturalDimensions, StyleFetchedImage::GetNaturalSizingInfo /
/// ImageSize); the image's IntrinsicSize stays its default-object-size
/// concrete size, which only the document-image raster uses.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ImageNaturalSizing {
    pub width: Option<f64>,
    pub height: Option<f64>,
    pub aspect_ratio: Option<(f64, f64)>,
}

#[allow(non_snake_case)]
impl ImageNaturalSizing {
    /// NaturalSizingInfo::IsNone (natural_sizing_info.h).
    pub fn IsNone(&self) -> bool {
        self.width.is_none() && self.height.is_none() && self.aspect_ratio.is_none()
    }

    /// ConcreteObjectSize (natural_sizing_info.cc:53-99, the CSS Images
    /// default sizing algorithm) of this sizing with its natural dimensions
    /// multiplied by `zoom`, against `default_object_size` (already in the
    /// zoomed space).
    pub fn ConcreteObjectSize(&self, zoom: f64, default_object_size: (f64, f64)) -> (f64, f64) {
        let ratio = self
            .aspect_ratio
            .filter(|(width, height)| *width > 0.0 && *height > 0.0);
        let width = self.width.map(|width| width * zoom);
        let height = self.height.map(|height| height * zoom);
        match (width, height, ratio) {
            (Some(width), Some(height), _) => (width, height),
            (Some(width), None, None) => (width, default_object_size.1),
            (Some(width), None, Some((rw, rh))) => (width, width * rh / rw),
            (None, Some(height), None) => (default_object_size.0, height),
            (None, Some(height), Some((rw, rh))) => (height * rw / rh, height),
            (None, None, Some((rw, rh))) => {
                // A contain constraint against the default object size.
                let solution_width = default_object_size.1 * rw / rh;
                if solution_width <= default_object_size.0 {
                    (solution_width, default_object_size.1)
                } else {
                    (default_object_size.0, default_object_size.0 * rh / rw)
                }
            }
            (None, None, None) => default_object_size,
        }
    }
}

// cpp: dom/document.h:158-163
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImageResourceMetadata {
    pub id: u64,
    pub natural_width: f64,
    pub natural_height: f64,
    pub resolution_scale: f64,
    pub orientation: ImageOrientation,
    /// Image::IsOpaque published by the decoded resource owner.
    pub known_to_be_opaque: bool,
    /// ImageResourceContent::IsCorsSameOrigin(), retained for SVG feImage's
    /// FilterEffect origin-taint decision.
    pub is_cors_same_origin: bool,
}

impl Default for ImageResourceMetadata {
    fn default() -> Self {
        Self {
            id: 0,
            natural_width: 0.0,
            natural_height: 0.0,
            resolution_scale: 1.0,
            orientation: Default::default(),
            known_to_be_opaque: false,
            is_cors_same_origin: false,
        }
    }
}

impl ImageResourceMetadata {
    pub fn NaturalSize(&self, respect_orientation: bool) -> (f64, f64) {
        if respect_orientation {
            self.orientation
                .oriented_size(self.natural_width, self.natural_height)
        } else {
            (self.natural_width, self.natural_height)
        }
    }

    /// CSS intrinsic size for one HTML responsive-image use. Candidate
    /// density is element-owned; resource resolution remains the fallback for
    /// ordinary `src` and CSS image consumers.
    pub fn NaturalSizeForCandidate(
        &self,
        respect_orientation: bool,
        candidate_density: Option<f64>,
    ) -> (f64, f64) {
        let size = self.NaturalSize(respect_orientation);
        let density = candidate_density
            .filter(|density| density.is_finite() && *density > 0.0)
            .unwrap_or(self.resolution_scale);
        let scale = self.resolution_scale / density;
        (size.0 * scale, size.1 * scale)
    }
}
