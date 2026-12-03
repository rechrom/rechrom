// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source core/editing/selection_editor.cc:106-115,123-137,597-648.
//! SelectionEditor's retained derived bounds. The FrameSelection owner keeps
//! this cache beside its existing canonical selection; it stores no positions.
use foundation::gfx::Rect;
use std::cell::Cell;

pub struct SelectionEditorAbsoluteBounds {
    dirty: Cell<bool>,
    has_bounds: Cell<bool>,
    anchor: Cell<Rect>,
    focus: Cell<Rect>,
}
impl Default for SelectionEditorAbsoluteBounds {
    fn default() -> Self {
        Self {
            dirty: Cell::new(true),
            has_bounds: Cell::new(false),
            anchor: Cell::new(Rect::default()),
            focus: Cell::new(Rect::default()),
        }
    }
}
impl SelectionEditorAbsoluteBounds {
    pub fn MarkCacheDirty(&self) {
        if !self.dirty.replace(true) {
            self.has_bounds.set(false);
            self.anchor.set(Rect::default());
            self.focus.set(Rect::default());
        }
    }
}
