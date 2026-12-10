//! S7.C verification aid (S7 local-space design, section 4 S7.C): under
//! `RECHROM_S7_LOCAL_SHADOW=1` each recorded frame is painted a second time,
//! cache-less, in the retired Flat replay space into a scratch recording, and
//! compared with the production recording (LOCAL property space, Chromium's).
//!
//! Expected: an occurrence whose flat-to-property delta is zero records
//! bit-identical items; one with a nonzero delta records the same ops moved
//! by that delta and a visual rect equal after translate+enclose. Anything
//! else is logged as a mismatch. Not Chromium; deleted with the Flat space.

#![allow(non_snake_case)]

use std::cell::RefCell;

use paint_artifact::{DisplayItem, PaintRecording, RecordedDisplayItem};
use paint_painter_base::paint_object::{PaintSpace, ScopedPaintSpace};
use paint_painter_base::PaintContext;

use crate::pre_paint_tree_walk::{PaintFragmentSource, PrePaintTreeWalk};
use paint_artifact::PaintRect;

/// The scratch Flat recording of one frame, painted without any cache
/// (every drawing is recorded, so the comparison sees every op).
pub(super) fn RecordFlatShadow(
    pre_paint: &PrePaintTreeWalk,
    fragments: PaintFragmentSource<'_>,
    editing: paint_painter_base::EditingPaintState,
    caret_geometry: Option<(layout::values::LocalCaretRect, paint_input_types::CaretShape)>,
    drag_caret_geometry: Option<layout::values::LocalCaretRect>,
    foreign_layers: &foundation::TrustedIdentityHashMap<u64, std::sync::Arc<dyn paint_artifact::ForeignLayer>>,
    painters: &paint_painter_base::PainterRegistry,
) -> PaintRecording {
    let _trace = browser_tracing::span("paint", "Paint.S7LocalShadow.RecordFlat");
    let _space = ScopedPaintSpace::new(PaintSpace::Flat);
    let mut scratch = PaintRecording::default();
    scratch.resources = fragments.Cursor().DocumentResources().cloned();
    {
        let mut paint_context = PaintContext::WithEditing(&mut scratch, editing);
        paint_context.BindForeignLayers(foreign_layers);
        paint_context.BindPainterRegistry(painters);
        paint_context.drag_caret_local_rect = drag_caret_geometry;
        paint_context
            .SetDocumentElementIsInvisible(fragments.Cursor().Style().Opacity() == 0.0);
        paint_context.BindPaintTimingRoot(
            paint_painter_base::paint_object::PaintObject::FromCursor(
                fragments.Cursor(),
                paint_painter_base::paint_object::PaintWalkContext::default(),
            ),
        );
        if let Some((rect, shape)) = caret_geometry {
            paint_context.caret_local_rect = Some(rect);
            paint_context.caret_shape = Some(shape);
        }
        paint_context.SetNextPropertyId(pre_paint.next_property_id);
        let context = RefCell::new(paint_context);
        {
            let _resident_sources = layout::result::ResidentPaintSourceScope::new();
            let frames: &dyn crate::paint_layer_painter::LocalFrameRoots = pre_paint;
            crate::paint_layer_painter::PaintLayerPainter::new(
                fragments.Cursor(),
                &context,
                Some(frames),
            )
            .Paint();
        }
        context.borrow_mut().Finish();
    }
    scratch
}

fn Translated(rect: PaintRect, dx: f64, dy: f64) -> PaintRect {
    PaintRect {
        x: rect.x + dx,
        y: rect.y + dy,
        ..rect
    }
}

/// The op offset between the two records: the first op whose rect differs
/// (Local minus Flat), else zero.
fn OpDelta(local: &[DisplayItem], flat: &[DisplayItem]) -> (f64, f64) {
    local
        .iter()
        .zip(flat)
        .find(|(local, flat)| local.rect != flat.rect)
        .map_or((0.0, 0.0), |(local, flat)| {
            (local.rect.x - flat.rect.x, local.rect.y - flat.rect.y)
        })
}

fn OpsEqualAfterTranslate(local: &[DisplayItem], flat: &[DisplayItem], dx: f64, dy: f64) -> bool {
    local.len() == flat.len()
        && local.iter().zip(flat).all(|(local, flat)| {
            let moved = DisplayItem {
                rect: Translated(flat.rect, dx, dy),
                inner_rect: Translated(flat.inner_rect, dx, dy),
                ..flat.clone()
            };
            *local == moved || local == flat
        })
}

#[derive(Default)]
struct ShadowCounts {
    items: usize,
    identical: usize,
    translated: usize,
    op_mismatches: usize,
    rect_mismatches: usize,
    id_mismatches: usize,
}

fn FormatRect(rect: PaintRect) -> String {
    format!("[{} {} {}x{}]", rect.x, rect.y, rect.width, rect.height)
}

/// Compares the production (Local) recording with the scratch Flat one and
/// reports the counts as a `Paint.S7.LocalShadow` instant; each mismatch
/// (first 32 per frame) is written to stderr as one `rechrom-s7-shadow` line.
pub(super) fn CompareWithFlatShadow(local: &PaintRecording, flat: &PaintRecording) {
    const MAX_LOGGED: usize = 32;
    let access = paint_artifact::artifact_access();
    let local_items: &[RecordedDisplayItem] = local.display_items.get(&access);
    let flat_items: &[RecordedDisplayItem] = flat.display_items.get(&access);
    let mut counts = ShadowCounts::default();
    let mut logged = 0;
    let mut log = |kind: &str, local_item: &RecordedDisplayItem, flat_item: &RecordedDisplayItem| {
        if logged < MAX_LOGGED {
            logged += 1;
            eprintln!(
                "rechrom-s7-shadow kind={kind} local_id={:?} flat_id={:?} local_rect={} flat_rect={}",
                local_item.id,
                flat_item.id,
                FormatRect(local_item.visual_rect),
                FormatRect(flat_item.visual_rect),
            );
        }
    };
    for (local_item, flat_item) in local_items.iter().zip(flat_items) {
        counts.items += 1;
        if local_item.id != flat_item.id || local_item.kind != flat_item.kind {
            counts.id_mismatches += 1;
            log("id", local_item, flat_item);
            continue;
        }
        if local_item.IsTombstone() || flat_item.IsTombstone() || !local_item.IsDrawing() {
            if local_item.visual_rect == flat_item.visual_rect {
                counts.identical += 1;
            } else {
                counts.rect_mismatches += 1;
                log("rect", local_item, flat_item);
            }
            continue;
        }
        let local_ops = local_item.RecordOps(local);
        let flat_ops = flat_item.RecordOps(flat);
        if local_item.visual_rect == flat_item.visual_rect && local_ops == flat_ops {
            counts.identical += 1;
            continue;
        }
        let (dx, dy) = OpDelta(local_ops, flat_ops);
        if !OpsEqualAfterTranslate(local_ops, flat_ops, dx, dy) {
            counts.op_mismatches += 1;
            log("ops", local_item, flat_item);
            continue;
        }
        // Visual rects: equal after translating the flat one by the op delta
        // and enclosing (ToEnclosingRect in the property space).
        let moved = Translated(flat_item.visual_rect, dx, dy).enclosing();
        let local_rect = local_item.visual_rect;
        let close = |a: f64, b: f64| (a - b).abs() <= 1.0;
        if close(moved.x, local_rect.x)
            && close(moved.y, local_rect.y)
            && close(moved.width, local_rect.width)
            && close(moved.height, local_rect.height)
        {
            counts.translated += 1;
        } else {
            counts.rect_mismatches += 1;
            log("rect", local_item, flat_item);
        }
    }
    let length_mismatch = local_items.len() != flat_items.len();
    if length_mismatch {
        eprintln!(
            "rechrom-s7-shadow kind=length local_items={} flat_items={}",
            local_items.len(),
            flat_items.len()
        );
    }
    let local_chunks = local.chunks.get(&access).len();
    let flat_chunks = flat.chunks.get(&access).len();
    browser_tracing::instant(
        "paint_record",
        "Paint.S7.LocalShadow",
        &[
            ("items", counts.items as f64),
            ("identical", counts.identical as f64),
            ("translated", counts.translated as f64),
            ("op_mismatches", counts.op_mismatches as f64),
            ("rect_mismatches", counts.rect_mismatches as f64),
            ("id_mismatches", counts.id_mismatches as f64),
            ("length_mismatch", length_mismatch as u8 as f64),
            ("local_chunks", local_chunks as f64),
            ("flat_chunks", flat_chunks as f64),
        ],
    );
    eprintln!(
        "rechrom-s7-shadow summary items={} identical={} translated={} op_mismatches={} rect_mismatches={} id_mismatches={} local_items={} flat_items={} local_chunks={} flat_chunks={}",
        counts.items,
        counts.identical,
        counts.translated,
        counts.op_mismatches,
        counts.rect_mismatches,
        counts.id_mismatches,
        local_items.len(),
        flat_items.len(),
        local_chunks,
        flat_chunks,
    );
}
