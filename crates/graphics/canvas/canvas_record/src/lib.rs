//! Canvas child paint records: the cc PaintRecord read leases a canvas
//! records and publishes, and the per-update child-record publication
//! (drawElementImage / PaintArtifactCompositor canvas children).
#![allow(non_snake_case)]

pub mod canvas_child_paint_record;
pub mod child_paint_record;
pub use canvas_child_paint_record::{CanvasChildPaintRecord, CanvasElementIdentity};
pub use child_paint_record::{
    CanvasChildRecordPublication, CanvasDocumentIdentity, CanvasRecord, CanvasRecordReadLease,
    CanvasRecordWithSnapshots, CanvasSnapshotReplacement, PublishedCanvasChildRecord,
};
