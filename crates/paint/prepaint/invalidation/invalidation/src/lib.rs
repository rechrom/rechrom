#![allow(non_snake_case)]

//! Coordinate object, box and table cell work for one retained PrePaint walk.
mod engine;
pub use box_invalidation::{
    BackgroundInvalidation, BackgroundInvalidationType, BoxPaintInvalidator,
    IBoxInvalidationEngine, ViewBackgroundRects,
};
pub use cell_invalidation::{
    CellAncestorUpdate, ICellInvalidationEngine, TableCellPaintInvalidator,
};
pub use engine::{IPaintInvalidator, PaintInvalidator};
pub use invalidation_data::{PaintInvalidationInput, PaintInvalidatorContext};
pub use object_invalidation::{IObjectInvalidationEngine, ObjectPaintInvalidator};
