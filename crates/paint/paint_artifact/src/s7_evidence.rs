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

use std::cell::{Cell, RefCell};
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
    /// below kDrawRect) appended outside any DrawingRecorder while a
    /// PaintContext replay scope fn was running.
    pub non_drawing_appends_in_scope_fns: u32,
    /// (2) The same, appended by any other caller (painters such as SVG
    /// markers, design F5).
    pub non_drawing_appends_elsewhere: u32,
    /// (2) Per call site (`file:line` of the `GraphicsContext::Append`
    /// caller): (count, appended inside a replay scope fn).
    pub non_drawing_append_sites: Vec<(&'static Location<'static>, u32, bool)>,
    /// (3) Replay scope Begin* fns entered while InDrawingRecorder.
    pub scope_begins_in_drawing_recorder: u32,
    /// (3) Replay scope End* fns entered while InDrawingRecorder.
    pub scope_ends_in_drawing_recorder: u32,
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
    in_scope_fns: u32,
    elsewhere: u32,
    sites: HashMap<(&'static str, u32, u32, bool), (&'static Location<'static>, u32)>,
    scope_begins: u32,
    scope_ends: u32,
    reordered_lists: u32,
    moved: u32,
    shadow_checks: u32,
    shadow_set: u32,
    shadow_order: u32,
}

thread_local! {
    static COUNTERS: RefCell<Counters> = RefCell::new(Counters::default());
    /// Depth of PaintContext replay scope fns running on this thread.
    static SCOPE_FN_DEPTH: Cell<u32> = const { Cell::new(0) };
}

fn With(f: impl FnOnce(&mut Counters)) {
    COUNTERS.with(|counters| f(&mut counters.borrow_mut()));
}

/// Marks a PaintContext replay scope fn (BeginNode, BeginGeometry, ...,
/// EndGeometry) for its lifetime: non-drawing appends made meanwhile count
/// as scope-fn appends (counter 2), and the entry counts when the context is
/// inside a DrawingRecorder (counter 3). Inert while the switch is off.
pub struct ScopeFnGuard {
    active: bool,
}

impl ScopeFnGuard {
    #[inline]
    pub fn new(is_begin: bool, in_drawing_recorder: bool) -> Self {
        if !Enabled() {
            return Self { active: false };
        }
        if in_drawing_recorder {
            With(|counters| {
                if is_begin {
                    counters.scope_begins += 1;
                } else {
                    counters.scope_ends += 1;
                }
            });
        }
        SCOPE_FN_DEPTH.with(|depth| depth.set(depth.get() + 1));
        Self { active: true }
    }
}

impl Drop for ScopeFnGuard {
    #[inline]
    fn drop(&mut self) {
        if self.active {
            SCOPE_FN_DEPTH.with(|depth| depth.set(depth.get().saturating_sub(1)));
        }
    }
}

/// Counter 2: a non-drawing DisplayItem appended outside a DrawingRecorder
/// by the `GraphicsContext::Append` caller at `site`.
pub fn NoteNonDrawingAppend(site: &'static Location<'static>) {
    let in_scope_fn = SCOPE_FN_DEPTH.with(Cell::get) != 0;
    With(|counters| {
        if in_scope_fn {
            counters.in_scope_fns += 1;
        } else {
            counters.elsewhere += 1;
        }
        counters
            .sites
            .entry((site.file(), site.line(), site.column(), in_scope_fn))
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
        .map(|((_, _, _, in_scope_fn), (site, count))| (site, count, in_scope_fn))
        .collect();
    sites.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| (a.0.file(), a.0.line()).cmp(&(b.0.file(), b.0.line()))));
    Some(S7PaintEvidence {
        non_drawing_appends_in_scope_fns: counters.in_scope_fns,
        non_drawing_appends_elsewhere: counters.elsewhere,
        non_drawing_append_sites: sites,
        scope_begins_in_drawing_recorder: counters.scope_begins,
        scope_ends_in_drawing_recorder: counters.scope_ends,
        logical_children_reordered_lists: counters.reordered_lists,
        logical_children_moved: counters.moved,
        occurrence_shadow_checks: counters.shadow_checks,
        occurrence_shadow_set_mismatches: counters.shadow_set,
        occurrence_shadow_order_mismatches: counters.shadow_order,
    })
}
