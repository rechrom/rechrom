use std::{error::Error, fmt};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FrameValidationError {
    MissingRenderPass,
    DuplicateRenderPass,
    DuplicateResource,
    MissingSharedQuadState,
    MissingResource,
    InvalidRenderPassOrder,
}
impl fmt::Display for FrameValidationError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "{self:?}")
    }
}
impl Error for FrameValidationError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VizError {
    InvalidSurface,
    DuplicateSurface,
    DuplicateRenderPass,
    DuplicateResource,
    MissingRenderPass,
    MissingSharedQuadState,
    MissingResource,
    InvalidPlacement,
    DuplicateSwap,
    Frame(FrameValidationError),
}
impl fmt::Display for VizError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "{self:?}")
    }
}
impl Error for VizError {}
