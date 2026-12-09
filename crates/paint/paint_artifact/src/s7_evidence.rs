//! S7.0 evidence counters (S7 local-space design, sections 0 and 4 "S7.0
//! Evidence"): measurements that decide how the flat replay stream can be
//! retired. Not Chromium. Behind one runtime switch, the environment variable
//! `RECHROM_TRACE_S7_EVIDENCE` (any value but empty or `0`), read once; while
//! it is off every hook is one cached boolean test and records nothing. The
//! counters change no painted output. They are deleted by the stage that
//! deletes the code they measure.
//!
//! The paint-time counters live here, per document thread (a Page records on
//! its own sequence), and are drained by the `paint` facade after each
//! recording (`Paint.S7.*` trace instants). The PrePaint counter (flat paint
//! offset delta by cause) is a `PrePaintUpdateStats` field.

#![allow(non_snake_case)]

use std::cell::RefCell;
use std::collections::HashMap;
use std::panic::Location;
use std::sync::OnceLock;

/// Whether the S7.0 evidence counters record (`RECHROM_TRACE_S7_EVIDENCE`).
#[inline]
pub fn Enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        std::env::var_os("RECHROM_TRACE_S7_EVIDENCE")
            .is_some_and(|value| !value.is_empty() && value != "0")
    })
}

/// One recording's paint-time evidence.
#[derive(Clone, Debug, Default)]
pub struct S7PaintEvidence {
    /// (2) Non-drawing DisplayItems (save/restore/clip/concat... ops, type
    /// below kDrawRect) appended outside any DrawingRecorder. The PaintContext
    /// replay scope fns that appended them are gone (S7.B), so any count is a
    /// painter appending state ops outside its drawing.
    pub non_drawing_appends: u32,
    /// (2) Per call site (`file:line` of the `GraphicsContext::Append`
    /// caller): count.
    pub non_drawing_append_sites: Vec<(&'static Location<'static>, u32)>,
    /// (4) LogicalPaintChildren calls whose sort changed the cursor order.
    pub logical_children_reordered_lists: u32,
    /// (4) Children whose logical paint position differs from their cursor
    /// position.
    pub logical_children_moved: u32,
    /// (5) Child layers of an unfragmented painting layer whose occurrences
    /// were compared with FragmentsForLayoutObject.
    pub occurrence_shadow_checks: u32,
    /// (5) Comparisons whose fragment sets differ.
    pub occurrence_shadow_set_mismatches: u32,
    /// (5) Comparisons with the same set in a different order.
    pub occurrence_shadow_order_mismatches: u32,
}

#[derive(Default)]
struct Counters {
    non_drawing: u32,
    sites: HashMap<(&'static str, u32, u32), (&'static Location<'static>, u32)>,
    reordered_lists: u32,
    moved: u32,
    shadow_checks: u32,
    shadow_set: u32,
    shadow_order: u32,
}

thread_local! {
    static COUNTERS: RefCell<Counters> = RefCell::new(Counters::default());
}

fn With(f: impl FnOnce(&mut Counters)) {
    COUNTERS.with(|counters| f(&mut counters.borrow_mut()));
}

/// Counter 2: a non-drawing DisplayItem appended outside a DrawingRecorder
/// by the `GraphicsContext::Append` caller at `site`.
pub fn NoteNonDrawingAppend(site: &'static Location<'static>) {
    With(|counters| {
        counters.non_drawing += 1;
        counters
            .sites
            .entry((site.file(), site.line(), site.column()))
            .or_insert((site, 0))
            .1 += 1;
    });
}

/// Counter 4: one LogicalPaintChildren call; `moved` children changed slot.
pub fn NoteLogicalChildrenReorder(moved: u32) {
    if moved == 0 {
        return;
    }
    With(|counters| {
        counters.reordered_lists += 1;
        counters.moved += moved;
    });
}

/// Counter 5: one Occurrences(layer) vs FragmentsForLayoutObject comparison.
pub fn NoteOccurrenceShadowCheck(set_mismatch: bool, order_mismatch: bool) {
    With(|counters| {
        counters.shadow_checks += 1;
        counters.shadow_set += set_mismatch as u32;
        counters.shadow_order += order_mismatch as u32;
    });
}

/// Drop what this thread recorded so far (before a recording starts).
pub fn Reset() {
    if !Enabled() {
        return;
    }
    COUNTERS.with(|counters| *counters.borrow_mut() = Counters::default());
}

/// Drain this thread's paint-time counters. None while the switch is off.
pub fn Take() -> Option<S7PaintEvidence> {
    if !Enabled() {
        return None;
    }
    let counters = COUNTERS.with(|counters| std::mem::take(&mut *counters.borrow_mut()));
    let mut sites: Vec<_> = counters
        .sites
        .into_iter()
        .map(|(_, (site, count))| (site, count))
        .collect();
    sites.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| (a.0.file(), a.0.line()).cmp(&(b.0.file(), b.0.line()))));
    Some(S7PaintEvidence {
        non_drawing_appends: counters.non_drawing,
        non_drawing_append_sites: sites,
        logical_children_reordered_lists: counters.reordered_lists,
        logical_children_moved: counters.moved,
        occurrence_shadow_checks: counters.shadow_checks,
        occurrence_shadow_set_mismatches: counters.shadow_set,
        occurrence_shadow_order_mismatches: counters.shadow_order,
    })
}
