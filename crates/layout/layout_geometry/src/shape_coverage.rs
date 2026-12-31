//! Physical antialiased path coverage. Layout owns the zeroed A8 storage,
//! logical-axis conversion, exclusion intervals and shape-margin policy.
use crate::shape_path::ShapePath;

#[derive(Debug, PartialEq, Eq)]
pub enum CoverageError {
    InvalidTarget,
    InvalidPath,
}

/// A borrowed A8 surface. Rows have `size.width()` active pixels followed
/// by optional padding. The rasterizer must leave padding untouched.
pub struct CoverageTarget<'a> {
    pub size: gfx::Size,
    pub stride: usize,
    pub alpha: &'a mut [u8],
}

impl CoverageTarget<'_> {
    /// Check every byte reachable through the non-owning native pixmap.
    pub fn Validate(&self) -> Result<(), CoverageError> {
        let (width, height) = (self.size.width(), self.size.height());
        if width <= 0
            || height <= 0
            || self.stride < width as usize
            || self.stride > i32::MAX as usize
            || self
                .stride
                .checked_mul(height as usize)
                .is_none_or(|len| len > self.alpha.len() || len > i32::MAX as usize)
        {
            return Err(CoverageError::InvalidTarget);
        }
        Ok(())
    }
}

// Kept: embedder service for the coverage draw in Blink Shape::CreateRasterShape.
pub trait IShapeCoverageEngine: Send + Sync {
    fn Rasterize(&self, path: &ShapePath, target: CoverageTarget<'_>) -> Result<(), CoverageError>;
}
