//! Element eligibility and geometry feedback shared by DOM and drawElementImage.
use crate::CanvasElementIdentity;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DrawElementImageError {
    OffscreenCanvas,
    RequiresLayoutSubtree,
    NearestAncestorCanvas,
    DrawableRequired,
    NoCachedPaintRecord,
    ClosedElementImage,
    DifferentCanvas,
}

pub trait DrawElementImageGeometryHost {
    fn CanvasIdentity(&self) -> CanvasElementIdentity;
    fn VerifyElementEligibility(
        &self,
        element: CanvasElementIdentity,
    ) -> Result<(), DrawElementImageError>;
    fn UpdateDrawnElementGeometry(
        &self,
        element: CanvasElementIdentity,
        transform: gfx::Transform,
        update_hit_test_order: bool,
    );
}
