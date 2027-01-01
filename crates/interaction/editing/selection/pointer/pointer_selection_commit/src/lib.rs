// Copyright (C) 2005, 2006, 2007, 2008 Apple Inc. All rights reserved.
// This library is free software under the GNU Library General Public License,
// version 2 or (at your option) any later version; see Chromium COPYING.LIB.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/editing/selection_controller.cc:955-1024,1222-1265,1428-1453.
//! Publish a pointer selection using the current frame's original bidi anchor.
#![allow(non_snake_case)]

use interaction_editing_core::core::editing::set_selection_options::CursorAlignOnScroll;
pub use interaction_editing_core::core::editing::set_selection_options::SetSelectionOptions;
use pointer_selection_frame::{FrameFlatSelection, FrameMouseSelection};

#[derive(Clone, Copy, Debug)]
pub enum PointerSelectionCommit {
    Place(SetSelectionOptions),
    Drag(SetSelectionOptions),
    EndTyping,
}

// Kept: one installed policy owns pointer writes, including release and
// subframe collapse. SelectionController owns event dispatch and hit testing.
pub trait IPointerSelectionCommitEngine {
    fn Commit(
        &self,
        frame: &FrameMouseSelection<'_>,
        selection: &FrameFlatSelection,
        action: PointerSelectionCommit,
    );
}

pub struct PointerSelectionCommitEngine;

impl IPointerSelectionCommitEngine for PointerSelectionCommitEngine {
    fn Commit(
        &self,
        frame: &FrameMouseSelection<'_>,
        selection: &FrameFlatSelection,
        action: PointerSelectionCommit,
    ) {
        let (mut options, adjust_bidi) = match action {
            PointerSelectionCommit::Place(options) => (options, false),
            PointerSelectionCommit::Drag(options) => (options, true),
            PointerSelectionCommit::EndTyping => {
                frame.SetSelectionAndEndTyping(selection);
                return;
            }
        };
        let adjusted = AdjustedSelection(frame, selection, adjust_bidi);
        let chosen = adjusted.as_ref().unwrap_or(selection);
        let directional = frame.ShouldConsiderSelectionAsDirectional() || options.is_directional;
        if frame.Current() == frame.VisibleSelection(chosen)
            && frame.IsHandleVisible() == options.should_show_handle
            && directional == frame.IsDirectional()
        {
            return;
        }
        options.should_close_typing = true;
        options.should_clear_typing_style = true;
        options.is_directional = directional;
        options.cursor_align_on_scroll = CursorAlignOnScroll::kIfNeeded;
        frame.SetSelection(chosen, options);
    }
}

// selection_controller.cc:955-1024. Keep the caller's selection borrowed
// unless we have to replace its endpoints. No cell guard spans a frame call.
fn AdjustedSelection(
    frame: &FrameMouseSelection<'_>,
    selection: &FrameFlatSelection,
    adjust_bidi: bool,
) -> Option<FrameFlatSelection> {
    let saved = &frame.positions.selection.gesture_state.original_anchor;
    let previous = saved.borrow().clone();
    let original = previous
        .filter(|p| frame.PositionIsConnected(p))
        .and_then(|p| frame.VisiblePositionOfPlain(&p));
    let visible_anchor = || {
        selection
            .Anchor()
            .and_then(|p| frame.VisiblePositionOfPlain(&p))
    };
    let restore = original.is_some();
    let anchor = original.or_else(visible_anchor);
    let focus = selection
        .Focus()
        .and_then(|p| frame.VisiblePositionOfPlain(&p));
    let (anchor, focus) = (anchor?, focus?);
    let adjusted = if adjust_bidi {
        frame.AdjustAtBidiBoundary(&anchor, &focus)
    } else {
        frame.Build(&anchor, &focus)
    };
    if adjusted.Anchor().as_ref() != Some(&anchor) || adjusted.Focus().as_ref() != Some(&focus) {
        *saved.borrow_mut() = Some(anchor);
        frame.BindOriginalAnchorToCurrentContext();
        return Some(adjusted);
    }
    if !restore {
        return None;
    }
    let restored = if frame
        .Current()
        .Anchor()
        .and_then(|p| frame.VisiblePositionOfPlain(&p))
        == visible_anchor()
    {
        selection.Focus().map(|p| frame.Build(&anchor, &p))
    } else {
        None
    };
    *saved.borrow_mut() = None;
    restored
}
