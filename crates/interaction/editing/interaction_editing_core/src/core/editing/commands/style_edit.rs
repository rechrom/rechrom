// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Apply a resolved CSS edit to a live selection. Command names, user
//! parameters and event sources stay with the caller (style_commands.cc:56-125).
use super::{
    apply_style_command::StyleApplication,
    paragraph_editing_context::{EditResult, EditingAborted},
};
use crate::core::editing::commands::structural_editing_context::StructuralCommand;
use crate::core::editing::editing_owners::NativeEditingStyle;
#[allow(unused_imports)]
use crate::core::editing::position::{PositionDOM as _, PositionTree as _};
use crate::core::editing::{position::Position, text_offset_mapping::NextNode};
use style_values::{CSSPropertyID as P, CSSValueID as V};

use cssom::editing_style::EditingStylePropertyValue as Property;

/// Requested change. Toggles inspect the current selection inside the
/// transaction, after any beforeinput listeners have run.
pub enum StyleEdit {
    Set(Vec<(P, Property)>),
    Paragraph(P, V),
    Toggle { property: P, off: V, on: V },
    ToggleDecoration(V),
}

#[derive(PartialEq, Eq)]
pub(crate) enum StyleEditResult {
    Rejected,
    Accepted,
    Applied,
}

fn SelectionHasStyle(
    c: &StructuralCommand,
    start: &Position<u64>,
    end: &Position<u64>,
    desired: &NativeEditingStyle,
) -> EditResult<bool> {
    if start == end || c.ShouldToggleStyleBasedOnStartOfSelection() {
        let style_start = StyleStart(c, start, end);
        return c.CommandStylePresent(
            *style_start.AnchorNode().ok_or(EditingAborted)?,
            desired,
            true,
        );
    }
    let first = *start.AnchorNode().ok_or(EditingAborted)?;
    // EditingStyle::TriStateOfStyle: element state establishes the initial
    // value; only a differing text node makes a range mixed.
    let mut state = None;
    let mut node = Some(first);
    while let Some(current) = node {
        if c.NodeFacts(current).has_layout && c.Editable(current) {
            let present = c.CommandStylePresent(current, desired, false)?;
            match state {
                None => state = Some(present),
                Some(previous) if previous != present && c.IsText(&current) => return Ok(false),
                _ => {}
            }
        }
        if end.AnchorNode() == Some(&current) {
            break;
        }
        node = NextNode(c, &current, None);
    }
    Ok(state.unwrap_or(false))
}
fn StyleStart(c: &StructuralCommand, start: &Position<u64>, end: &Position<u64>) -> Position<u64> {
    if start != end
        && start.AnchorNode().is_some_and(|node| {
            c.IsText(node)
                && Some(start.ComputeOffsetInContainerNode(c)) == c.CharacterDataLength(node)
        })
    {
        c.ApplyDistinctCandidate(start, true)
    } else {
        start.clone()
    }
}
fn Apply(
    c: &StructuralCommand,
    mut style: NativeEditingStyle,
    start: &Position<u64>,
    end: &Position<u64>,
) -> EditResult<bool> {
    if c.StylePropertyCount(&style)? == 0 {
        return Ok(false);
    }
    if start == end {
        if let Some(mut typing) = c.TypingStyle() {
            c.MergeStyleInto(&mut typing, style)?;
            style = typing;
        }
        let style = c.PrepareOwnedStyle(style, start)?;
        let Some(mut style) = style else {
            c.SetTypingStyle(None);
            return Ok(false);
        };
        let extracted = c.ExtractBlockStyle(&mut style)?;
        c.SetTypingStyle(Some(style));
        if c.StylePropertyCount(&extracted)? == 0 {
            return Ok(false);
        }
        c.ApplyStyle(StyleApplication::Range(extracted), start, end)?;
    } else {
        c.ApplyStyle(StyleApplication::Range(style), start, end)?;
    }
    Ok(true)
}

pub(crate) fn ApplyEdit(
    c: &StructuralCommand,
    edit: StyleEdit,
    start: &Position<u64>,
    end: &Position<u64>,
) -> EditResult<StyleEditResult> {
    use Property::Identifier as Id;
    use StyleEditResult::*;
    let style = match edit {
        StyleEdit::Set(properties) => c.CreateCommandStyle(properties)?,
        StyleEdit::Paragraph(property, value) => {
            let Some(style) = c.CreateCommandStyle(vec![(property, Id(value))])? else {
                return Ok(Rejected);
            };
            c.ApplyStyle(StyleApplication::Paragraph(style), start, end)?;
            return Ok(Applied);
        }
        StyleEdit::Toggle { property, off, on } => {
            let desired = c
                .CreateCommandStyle(vec![(property, Id(on))])?
                .ok_or(EditingAborted)?;
            if SelectionHasStyle(c, start, end, &desired)? {
                c.CreateCommandStyle(vec![(property, Id(off))])?
            } else {
                Some(desired)
            }
        }
        StyleEdit::ToggleDecoration(value) => {
            let style_start = StyleStart(c, start, end);
            let selected =
                c.CommandStyleAtStart(*style_start.AnchorNode().ok_or(EditingAborted)?)?;
            let (style, is_none) =
                c.ToggleCommandList(selected, P::kWebkitTextDecorationsInEffect, value)?;
            if is_none && start == end {
                let mut element = start.AnchorNode().copied();
                while element.is_some_and(|node| !c.IsElement(node)) {
                    element = element.and_then(|node| c.Parent(&node));
                }
                if element.is_some_and(|node| c.ChildCount(&node) == 0) {
                    if let Some(typing) = c.TypingStyle() {
                        let typing = c.RemoveStyleProperties(
                            typing,
                            vec![P::kWebkitTextDecorationsInEffect, P::kTextDecoration],
                        )?;
                        c.SetTypingStyle(Some(typing));
                        return Ok(Accepted);
                    }
                }
            }
            Some(style)
        }
    };
    let Some(style) = style else {
        return Ok(Rejected);
    };
    Ok(if Apply(c, style, start, end)? {
        Applied
    } else {
        Accepted
    })
}
