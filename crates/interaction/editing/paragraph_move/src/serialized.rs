// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! third_party/blink/renderer/core/editing/commands/composite_edit_command.cc:1598-1990.
use crate::{
    cleanup::{CleanupAfterDeletion, Track, VisibleTracked},
    ParagraphMoveResult, ParagraphTransferContext,
};
use interaction_editing_core::core::editing::{
    commands::{
        apply_style_command::StyleApplication, composite_edit_command::InsertNodeAt,
        paragraph_editing_context::EditingAborted, paragraph_iteration::Ordered,
    },
    position::{Position, PositionDOM},
};
use std::cmp::Ordering;

// The frame host supplies serialization and fragment insertion. Read the
// command from that same host to preserve the selection and undo owner.
pub(super) fn Move(context: ParagraphTransferContext<'_, '_, '_>) -> ParagraphMoveResult {
    let ParagraphTransferContext {
        host,
        start,
        end,
        destination,
        preserve_style,
        constraining_ancestor,
    } = context;
    let c = host.Context();
    let start = c.VisibleDeepEquivalent(start);
    let end = c.VisibleDeepEquivalent(end);
    let destination = c.VisibleDeepEquivalent(destination);
    if start.IsNull() || start == destination {
        return Ok(());
    }
    if end.IsNull() || destination.IsNull() {
        return Err(EditingAborted);
    }
    if Ordered(c, &start, &destination) && Ordered(c, &destination, &end) {
        return Err(EditingAborted);
    }
    let selection = c.EndingRange();
    let selection = (
        c.VisibleDeepEquivalent(&selection.0),
        c.VisibleDeepEquivalent(&selection.1),
    );
    let indices = if selection.0.IsNull()
        || selection.1.IsNull()
        || c.Compare(&selection.0, &end) == Some(Ordering::Greater)
        || c.Compare(&selection.1, &start) == Some(Ordering::Less)
    {
        None
    } else {
        let start_index = if Ordered(c, &start, &selection.0) {
            host.RangeLength(
                &start.ParentAnchoredEquivalent(c),
                &selection.0.ParentAnchoredEquivalent(c),
            )?
        } else {
            0
        };
        let end_index = if Ordered(c, &selection.1, &end) {
            host.RangeLength(
                &start.ParentAnchoredEquivalent(c),
                &selection.1.ParentAnchoredEquivalent(c),
            )?
        } else {
            0
        };
        Some((start_index, end_index))
    };
    let before = Track(c, c.PreviousPositionWithinEditable(&start))?;
    let after = Track(c, c.NextPositionWithinEditable(&end))?;
    let empty = start == end;
    let (from, mut to) = if empty {
        (start.clone(), end.clone())
    } else {
        (
            c.MostForwardCaretPosition(&start),
            c.MostBackwardCaretPosition(&end),
        )
    };
    if c.Compare(&from, &to) == Some(Ordering::Greater) {
        to = from.clone();
    }
    let fragment = if empty {
        None
    } else {
        Some(host.CreateFragment(
            &from.ParentAnchoredEquivalent(c),
            &to.ParentAnchoredEquivalent(c),
            constraining_ancestor,
        )?)
    };
    let empty_style = if style::editing_style::ENABLED && empty && preserve_style {
        let mut style = c.MergeTypingStyle(c.CaptureStyle(&start, false)?)?;
        c.ExtractBlockStyle(&mut style)?;
        Some(style)
    } else {
        None
    };
    c.SetEndingRange(&from, &to);
    let destination_visible = c.VisibleDeepEquivalent(&destination);
    if destination_visible
        .ComputeContainerNode(c)
        .and_then(|n| c.RootEditable(n))
        .is_none()
        || c.EndingRange()
            .0
            .ComputeContainerNode(c)
            .and_then(|n| c.RootEditable(n))
            .is_none()
    {
        return Ok(());
    }
    let caret = c.DeleteSelection((from, to), Default::default())?;
    CleanupAfterDeletion(c, &caret, Some(&destination))?;
    if !destination.AnchorNode().is_some_and(|n| c.IsConnected(n)) {
        return Err(EditingAborted);
    }
    c.UpdateStyleAndLayout();
    let before = VisibleTracked(c, &before);
    let after = VisibleTracked(c, &after);
    if !before.IsNull()
        && ((!c.IsStartOfParagraph(&before) && !c.IsEndOfParagraph(&before)) || before == after)
    {
        let br = c.CreateElement("br")?;
        InsertNodeAt(c, br, &before)?;
    }
    c.UpdateStyleAndLayout();
    let document_element = host.DocumentElement().ok_or(EditingAborted)?;
    let destination_index = host.RangeLength(
        &Position::FirstPositionInNode(document_element),
        &destination.ParentAnchoredEquivalent(c),
    )?;
    let destination = c.VisibleDeepEquivalent(&destination);
    if destination.IsNull() {
        return Err(EditingAborted);
    }
    c.SetEndingRange(&destination, &destination);
    let root = destination
        .ComputeContainerNode(c)
        .and_then(|n| c.RootEditable(n))
        .ok_or(EditingAborted)?;
    host.InsertMovedFragment(fragment, root, &destination, preserve_style)?;
    c.UpdateStyleAndLayout();
    let ending = c.EndingRange();
    if let Some(style) = empty_style {
        if style::editing_style::ENABLED
            && ending.0 == ending.1
            && c.IsStartOfParagraph(&ending.0)
            && c.IsEndOfParagraph(&ending.0)
        {
            c.ApplyStyle(StyleApplication::Range(style), &ending.0, &ending.1)?;
        }
    }
    if let Some((start, end)) = indices {
        if host.DocumentElement().is_some() {
            c.UpdateStyleAndLayout();
            let start = host.PositionForIndex(destination_index.saturating_add(start));
            let end = host.PositionForIndex(destination_index.saturating_add(end));
            if !start.IsNull() && !end.IsNull() {
                c.SetEndingRange(&start, &end);
            }
        }
    }
    Ok(())
}
