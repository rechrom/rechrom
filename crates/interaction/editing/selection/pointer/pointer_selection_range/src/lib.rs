// Copyright (C) 2005, 2006, 2007, 2008 Apple Inc. All rights reserved.
// This library is free software under the GNU Library General Public License,
// version 2 or (at your option) any later version; see Chromium COPYING.LIB.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/editing/selection_controller.cc:88-136,162-262,275-413.
//! Compute flat-tree ranges for pointer input without publishing a selection.
#![allow(non_snake_case)]

pub use interaction_editing_core::core::editing::frame_selection_positions::FrameSelectionPosition;
use interaction_editing_core::core::editing::text_granularity::TextGranularity;
pub use interaction_event_dispatch::core::dom::events::event::EventTargetRef;
use pointer_selection_frame::{FrameFlatSelection, FrameMouseSelection};
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerSelectionExpansion {
    UserSelectAll,
    Word { append_whitespace: bool },
    Paragraph,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerSelectionExtension {
    Directional,
    NonDirectional,
}

// Kept: embedders may change which range an input proposes while retaining
// the controller's dispatch, cancellation, frame state and commit policy.
// Transfer a disposable candidate and borrow all live geometry and targets.
pub trait IPointerSelectionRangeEngine {
    fn Expand(
        &self,
        frame: &FrameMouseSelection<'_>,
        node: &EventTargetRef,
        selection: FrameFlatSelection,
        expansion: PointerSelectionExpansion,
    ) -> FrameFlatSelection;

    fn AdjustPosition(
        &self,
        frame: &FrameMouseSelection<'_>,
        node: &EventTargetRef,
        selection: &FrameFlatSelection,
        position: Option<FrameSelectionPosition>,
    ) -> Option<FrameSelectionPosition>;

    fn Extend(
        &self,
        frame: &FrameMouseSelection<'_>,
        selection: FrameFlatSelection,
        position: &FrameSelectionPosition,
        granularity: TextGranularity,
        direction: PointerSelectionExtension,
    ) -> FrameFlatSelection;
}

pub struct PointerSelectionRangeEngine;

impl IPointerSelectionRangeEngine for PointerSelectionRangeEngine {
    fn Expand(
        &self,
        frame: &FrameMouseSelection<'_>,
        node: &EventTargetRef,
        selection: FrameFlatSelection,
        expansion: PointerSelectionExpansion,
    ) -> FrameFlatSelection {
        let selection = match expansion {
            PointerSelectionExpansion::Paragraph => {
                return AdjustSelectionByUserSelect(frame, node, selection)
            }
            PointerSelectionExpansion::Word {
                append_whitespace: true,
            } => AdjustSelectionWithTrailingWhitespace(frame, selection),
            _ => selection,
        };
        ExpandSelectionToRespectUserSelectAll(frame, node, selection)
    }

    // Source: selection_controller.cc:275-302.
    fn AdjustPosition(
        &self,
        frame: &FrameMouseSelection<'_>,
        node: &EventTargetRef,
        selection: &FrameFlatSelection,
        position: Option<FrameSelectionPosition>,
    ) -> Option<FrameSelectionPosition> {
        let collapsed = position
            .as_ref()
            .map_or_else(|| frame.Empty(), |position| frame.Collapse(position));
        let all = frame.VisibleSelection(&ExpandSelectionToRespectUserSelectAll(
            frame, node, collapsed,
        ));
        if !all.IsRange() {
            return position;
        }
        let start = all.Start()?;
        if start < selection.Start()? {
            return Some(start);
        }
        let end = all.End()?;
        if selection.End()? < end {
            return Some(end);
        }
        position
    }

    fn Extend(
        &self,
        frame: &FrameMouseSelection<'_>,
        selection: FrameFlatSelection,
        position: &FrameSelectionPosition,
        granularity: TextGranularity,
        direction: PointerSelectionExtension,
    ) -> FrameFlatSelection {
        match direction {
            PointerSelectionExtension::Directional => {
                ExtendSelectionAsDirectional(frame, position, selection, granularity)
            }
            PointerSelectionExtension::NonDirectional => {
                ExtendSelectionAsNonDirectional(frame, position, selection, granularity)
            }
        }
    }
}

fn ExpandSelectionToRespectUserSelectAll(
    frame: &FrameMouseSelection<'_>,
    node: &EventTargetRef,
    selection: FrameFlatSelection,
) -> FrameFlatSelection {
    if selection.IsNone() {
        return frame.Empty();
    }
    if let Some((start, end)) = frame.RootUserSelectAllBounds(node) {
        return frame.WithBaseAndExtent(&selection, &start, &end);
    }
    selection
}
// Source: selection_controller.cc:162-185.
fn IsNonSelectable(frame: &FrameMouseSelection<'_>, node: Option<&EventTargetRef>) -> bool {
    node.is_some_and(|node| frame.HasLayoutObject(node) && !frame.IsSelectable(node))
}
fn ShouldIgnoreNodeForCheckSelectable(
    frame: &FrameMouseSelection<'_>,
    block: Option<&EventTargetRef>,
    node: Option<&EventTargetRef>,
) -> bool {
    match (block, node) {
        (Some(block), Some(node)) if Rc::ptr_eq(block, node) => true,
        (None, None) => true,
        (_, Some(node)) => frame.NodeIsText(node),
        _ => false,
    }
}
// Source: selection_controller.cc:189-207.
fn AdjustSelectionWithTrailingWhitespace(
    frame: &FrameMouseSelection<'_>,
    selection: FrameFlatSelection,
) -> FrameFlatSelection {
    if !selection.IsRange() {
        return selection;
    }
    let Some(end) = selection.End() else {
        return selection;
    };
    let new_end = frame.SkipWhitespace(&end);
    if new_end == end {
        return selection;
    }
    if selection.IsAnchorFirst() {
        if let Some(anchor) = selection.Anchor() {
            return frame.WithBaseAndExtent(&selection, &anchor, &new_end);
        }
    } else if let Some(focus) = selection.Focus() {
        return frame.WithBaseAndExtent(&selection, &new_end, &focus);
    }
    selection
}
// Source: selection_controller.cc:209-262. Iterators borrow the native
// flat-tree owner; no descendant list is copied.
fn AdjustSelectionByUserSelect(
    frame: &FrameMouseSelection<'_>,
    node: &EventTargetRef,
    selection: FrameFlatSelection,
) -> FrameFlatSelection {
    if selection.IsNone() {
        return frame.Empty();
    }
    let expanded = ExpandSelectionToRespectUserSelectAll(frame, node, selection);
    let block = frame.EnclosingBlock(node);
    let (Some(anchor), Some(focus)) = (expanded.Anchor(), expanded.Focus()) else {
        return frame.Empty();
    };
    let mut start = frame.FirstPositionInNode(node);
    {
        let mut iter = frame.PositionIterator(&start);
        while !iter.AtStart() {
            let current = iter.Position();
            if current <= anchor {
                start = anchor;
                break;
            }
            let current_node = iter.Node();
            if !ShouldIgnoreNodeForCheckSelectable(frame, block.as_ref(), current_node.as_ref())
                && IsNonSelectable(frame, current_node.as_ref())
            {
                start = current;
                break;
            }
            iter.Decrement();
        }
    }
    let mut end = frame.LastPositionInNode(node);
    {
        let mut iter = frame.PositionIterator(&end);
        while !iter.AtEnd() {
            let current = iter.Position();
            if current >= focus {
                end = focus;
                break;
            }
            let current_node = iter.Node();
            if !ShouldIgnoreNodeForCheckSelectable(frame, block.as_ref(), current_node.as_ref())
                && IsNonSelectable(frame, current_node.as_ref())
            {
                end = current;
                break;
            }
            iter.Increment();
        }
    }
    frame.Build(&start, &end)
}
// Source: selection_controller.cc:304-369.
fn ExtendSelectionAsDirectional(
    frame: &FrameMouseSelection<'_>,
    position: &FrameSelectionPosition,
    selection: FrameFlatSelection,
    granularity: TextGranularity,
) -> FrameFlatSelection {
    let Some(anchor) = selection.Anchor() else {
        return selection;
    };
    let (start, end, backward) = if *position < anchor {
        let Some(start) = frame.StartRespectingGranularity(position, granularity) else {
            return selection;
        };
        let end = if selection.IsAnchorFirst() {
            frame.EndRespectingGranularity(&start, &anchor, granularity)
        } else {
            Some(anchor)
        };
        (Some(start), end, true)
    } else {
        let start = if selection.IsAnchorFirst() || granularity == TextGranularity::kCharacter {
            Some(anchor)
        } else {
            frame
                .PreviousPosition(&anchor)
                .and_then(|previous| frame.StartRespectingGranularity(&previous, granularity))
        };
        let end = start
            .as_ref()
            .and_then(|start| frame.EndRespectingGranularity(start, position, granularity));
        (start, end, false)
    };
    let (Some(start), Some(end)) = (start, end) else {
        return selection;
    };
    let built = if backward {
        frame.Build(&end, &start)
    } else {
        frame.Build(&start, &end)
    };
    if start == end {
        frame.WithAffinityOf(&built, position)
    } else {
        built
    }
}
// Source: selection_controller.cc:372-413.
fn ExtendSelectionAsNonDirectional(
    frame: &FrameMouseSelection<'_>,
    position: &FrameSelectionPosition,
    selection: FrameFlatSelection,
    granularity: TextGranularity,
) -> FrameFlatSelection {
    let Some((start, end)) = selection.Endpoints() else {
        return selection;
    };
    if start == end && *position == start {
        return selection;
    }
    // Outside the range, move the nearer endpoint without measuring text.
    let move_start = if *position < start {
        true
    } else if end < *position {
        false
    } else {
        let Some((before, after)) = frame.TextDistancesToEndpoints(&start, position, &end) else {
            return selection;
        };
        before <= after
    };
    if move_start {
        frame
            .StartRespectingGranularity(position, granularity)
            .map_or_else(|| frame.Empty(), |new_start| frame.Build(&end, &new_start))
    } else {
        frame
            .EndRespectingGranularity(&start, position, granularity)
            .map_or_else(|| frame.Empty(), |new_end| frame.Build(&start, &new_end))
    }
}
