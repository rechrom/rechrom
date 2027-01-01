// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// frame_caret.cc:107-114,216-279, caret_display_item_client.cc:189-200,
// drag_caret.cc:55-87.
//! Native provider algorithms over a live, read-only document/layout pair.
//! Only the embedding selects these functions. Blink timers, lifecycle
//! barriers and mutations stay with the interaction children.
use dom::Document;
use interaction_editing_core::core::editing::{
    editing_position_context::{
        CompositionSelectionOffsets, CurrentDOMSelectionForFocus, EditingPositionContext,
        FrameCaretPosition, VisibleDOMSelectionRootEditableElementForFocus,
    },
    visible_position::VisiblePosition,
};
use layout::{
    result::LayoutOutput,
    values::{DOMSelection, EditingPositionWithAffinity},
};

/// Source FrameCaret::ShouldShowCaret and CaretDisplayItemClient's native
/// painter update. Read canonical selection and live resident geometry only.
pub fn FrameCaretForSelection(
    document: &Document,
    layout: LayoutOutput<'_>,
    selections: &layout::values::SelectionState,
    focused: Option<u64>,
) -> Option<layout::values::TextCaret> {
    let _lifecycle = document.Lifecycle().DisallowTransition();
    let focused = focused?;
    let context = EditingPositionContext::ForLayout(document, layout);
    if let Some(control) = selections.ActiveControl().filter(|id| *id == focused) {
        let index = document.FindNodeById(control)?;
        let node = document.Node(index);
        if node.FindAttribute("disabled").is_some() || node.FindAttribute("readonly").is_some() {
            return None;
        }
        let raw_selection = CurrentDOMSelectionForFocus(document, selections)?;
        let position = FrameCaretPosition(document, layout, Some(raw_selection))?;
        let source_position = context.SourceCaretPosition(position);
        let editing_offset = source_position
            .position
            .ComputeEditingOffset(&context)
            .min(i32::MAX as usize) as i32;
        let layout_node = layout.Node(position.position.node_id?)?;
        let composing = selections.Composition(control).is_some();
        let (node_id, native) = layout_node.CaretPainterGeometryForComposition(
            &position,
            editing_offset,
            layout_node.CaretBarWidth(),
            composing,
        )?;
        let mut caret =
            selections.CaretForUTF16Value(document, control, &document.ControlValueUTF16(index))?;
        caret.node_id = node_id;
        caret.native = Some(native);
        caret.control_block_text = caret.composition.is_none()
            && layout
                .Node(control)
                .is_some_and(|node| node.HasBlockCaretTextOverride());
        return Some(caret);
    }
    let raw_selection = selections.DOMSelection()?;
    let root =
        VisibleDOMSelectionRootEditableElementForFocus(document, layout, Some(raw_selection))?;
    let composition = selections.Composition(root);
    let position = FrameCaretPosition(document, layout, Some(raw_selection)).or_else(|| {
        // A selected preedit has no visible insertion bar, but retains the
        // native focus rectangle for the platform candidate window.
        composition?;
        let visible = VisiblePosition::Create(
            &context,
            context.SourceCaretPosition(EditingPositionWithAffinity {
                position: raw_selection.focus,
                affinity: raw_selection.affinity,
            }),
        );
        context.NativeCaretPosition(visible.ToPositionWithAffinity())
    })?;
    let source_position = context.SourceCaretPosition(position);
    context.RootEditableElementOf(&source_position.position)?;
    let offset = source_position
        .position
        .ComputeEditingOffset(&context)
        .min(i32::MAX as usize) as i32;
    if !context.CaretHasFocus(source_position, focused) {
        return None;
    }
    let node = layout.Node(position.position.node_id?)?;
    let (node_id, native) = node.CaretPainterGeometryForComposition(
        &position,
        offset,
        node.CaretBarWidth(),
        composition.is_some(),
    )?;
    let selected_offsets = if raw_selection.anchor != raw_selection.focus && composition.is_some() {
        let range = CompositionSelectionOffsets(&context, root, raw_selection)?;
        Some((range.start as u32, range.end as u32))
    } else {
        None
    };
    Some(layout::values::TextCaret {
        node_id,
        text_control_host: None,
        utf16_offset: offset as u32,
        empty: false,
        composition: composition.map(|range| {
            (
                range.Start().min(u32::MAX as usize) as u32,
                range.End().min(u32::MAX as usize) as u32,
            )
        }),
        selection: selected_offsets,
        native: Some(native),
        control_block_text: false,
    })
}

/// DragCaret::UpdateStyleAndLayoutIfNeeded resolves the retained native range
/// against the same live resident fragments and canonical anchor style.
pub fn DragCaretForSelection(
    document: &Document,
    layout: LayoutOutput<'_>,
    selection: Option<DOMSelection>,
) -> Option<layout::values::TextCaret> {
    let _lifecycle = document.Lifecycle().DisallowTransition();
    let selection = selection?;
    VisibleDOMSelectionRootEditableElementForFocus(document, layout, Some(selection))?;
    let position = FrameCaretPosition(document, layout, Some(selection))?;
    let context = EditingPositionContext::ForLayout(document, layout);
    let source = context.SourceCaretPosition(position).position;
    let offset = source.ComputeEditingOffset(&context).min(u32::MAX as usize) as u32;
    let node = layout.Node(position.position.node_id?)?;
    let (node_id, native) = node.CaretPainterGeometryForComposition(
        &position,
        offset as i32,
        node.CaretBarWidth(),
        false,
    )?;
    Some(layout::values::TextCaret {
        node_id,
        text_control_host: None,
        utf16_offset: offset,
        empty: false,
        composition: None,
        selection: None,
        native: Some(native),
        control_block_text: false,
    })
}
