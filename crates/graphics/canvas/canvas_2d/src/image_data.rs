//! The pixel values of Blink's ImageData (third_party/blink/renderer/core/
//! html/canvas/image_data.h/.cc at 6c1d401fcca5e1b0030563a90c2f2bba168e0c15)
//! as the 2D context produces and consumes them: unpremultiplied sRGB RGBA8
//! rows. The script object (its Uint8ClampedArray) is the WebAPI canvas
//! area's.
#![allow(non_snake_case)]

use crate::CanvasException;

/// ImageData's size and pixels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageDataBuffer {
    pub width: u32,
    pub height: u32,
    /// width * height * 4 bytes, unpremultiplied RGBA.
    pub data: Vec<u8>,
}

impl ImageDataBuffer {
    /// ImageData::ValidateAndCreate's size checks (image_data.cc:47-130)
    /// for a zero-filled ImageData of `width` x `height`: a zero dimension
    /// is an IndexSizeError, a size whose byte length overflows is a
    /// RangeError.
    pub fn Create(width: u32, height: u32) -> Result<Self, CanvasException> {
        if width == 0 {
            return Err(CanvasException::IndexSizeError(
                "The source width is 0.".into(),
            ));
        }
        if height == 0 {
            return Err(CanvasException::IndexSizeError(
                "The source height is 0.".into(),
            ));
        }
        let length = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
            .filter(|n| *n <= i32::MAX as usize)
            .ok_or_else(|| {
                CanvasException::RangeError("Out of memory at ImageData creation".into())
            })?;
        let mut data = Vec::new();
        data.try_reserve_exact(length).map_err(|_| {
            CanvasException::RangeError("Out of memory at ImageData creation".into())
        })?;
        data.resize(length, 0);
        Ok(Self { width, height, data })
    }

    /// ImageData(Uint8ClampedArray data, width[, height]) (image_data.cc:
    /// 132-215): the data length is a non-zero multiple of 4 * width, and
    /// a given height matches it.
    pub fn FromData(data: Vec<u8>, width: u32, height: Option<u32>) -> Result<Self, CanvasException> {
        let length = data.len();
        if length == 0 || length % 4 != 0 {
            return Err(CanvasException::InvalidStateError(
                "The input data length is not a multiple of 4.".into(),
            ));
        }
        if width == 0 {
            return Err(CanvasException::IndexSizeError(
                "The source width is zero or not a number.".into(),
            ));
        }
        let pixels = length / 4;
        if pixels % width as usize != 0 {
            return Err(CanvasException::IndexSizeError(
                "The input data length is not a multiple of (4 * width).".into(),
            ));
        }
        let rows = (pixels / width as usize) as u32;
        if let Some(height) = height {
            if height != rows {
                return Err(CanvasException::IndexSizeError(
                    "The input data length is not equal to (4 * width * height).".into(),
                ));
            }
        }
        Ok(Self { width, height: rows, data })
    }
}
