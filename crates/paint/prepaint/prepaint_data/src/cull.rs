/// Inputs already computed by ObjectPaintProperties during the same PrePaint
/// lifecycle. Special recording reuses them without reinterpreting CSS.
#[derive(Clone, Copy, Debug, Default)]
pub struct CullRectDecisionInputs {
    pub has_filter_that_moves_pixels: bool,
    pub has_perspective: bool,
    pub has_active_transform_animation: bool,
    pub has_non_composited_transform: bool,
}

impl From<[bool; 4]> for CullRectDecisionInputs {
    fn from([moves, perspective, animated, non_composited]: [bool; 4]) -> Self {
        Self {
            has_filter_that_moves_pixels: moves,
            has_perspective: perspective,
            has_active_transform_animation: animated,
            has_non_composited_transform: non_composited,
        }
    }
}
