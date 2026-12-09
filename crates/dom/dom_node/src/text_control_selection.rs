// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/html/forms/text_control_element.h
// (cached_selection_start_, cached_selection_end_,
// cached_selection_direction_) and text_control_element.cc (CacheSelection,
// selectionStart, selectionEnd, selectionDirection).
//! TextControlElement's cached selection. The element owns it, as Blink's
//! TextControlElement does: editing writes it when FrameSelection changes
//! inside the control or script calls setSelectionRange, and Layout, Paint,
//! the caret and the selection IDL attributes read it from the element.

/// The cached selection of one text control, in UTF-16 code units of its
/// inner-editor value. `anchor` / `focus` carry Blink's start, end and
/// direction: the selection is backward when `focus` precedes `anchor`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TextControlSelection {
    pub anchor: usize,
    pub focus: usize,
}

impl TextControlSelection {
    /// TextControlElement::selectionStart.
    pub fn Start(&self) -> usize {
        self.anchor.min(self.focus)
    }
    /// TextControlElement::selectionEnd.
    pub fn End(&self) -> usize {
        self.anchor.max(self.focus)
    }
    pub fn Collapsed(&self) -> bool {
        self.anchor == self.focus
    }
    /// selectionDirection() == "backward".
    pub fn IsBackward(&self) -> bool {
        self.anchor > self.focus
    }
}
