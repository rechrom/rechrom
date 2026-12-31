//! ScrollMarkerPseudoElement::DefaultEventHandler and
//! ScrollMarkerGroupPseudoElement::ActivateScrollMarker over the live DOM
//! owner (the ScrollMarkerGroupData focus group and selection) and the
//! frame's LocalFrameView (the scroll into view).
//!
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! core/dom/scroll_marker_pseudo_element.cc:58-114;
//! core/dom/scroll_marker_group_pseudo_element.cc:82-143;
//! core/dom/element.cc:2321-2361 (ScrollIntoViewNoVisualUpdate).
use super::super::{default_event::DefaultEvent, InputTypeContext};
use crate::core::dom::element::SelectionBehaviorOnFocus;
use crate::public::mojom::input::focus_type::FocusType;
use dom::persistent_document::ScrollMarkerActivationFacts;
use foundation::LogicalDirection;
use interaction_focus::core::dom::focus_params::FocusParams;
use layout_style::style::computed_style_constants::PseudoId;

// ui/events/keycodes/keyboard_codes_posix.h (platform/keyboard_codes.h).
const VKEY_RETURN: u32 = 0x0D;
const VKEY_SPACE: u32 = 0x20;
const VKEY_LEFT: u32 = 0x25;
const VKEY_UP: u32 = 0x26;
const VKEY_RIGHT: u32 = 0x27;
const VKEY_DOWN: u32 = 0x28;

fn ActivationFacts(context: &InputTypeContext<'_>, marker: u64) -> Option<ScrollMarkerActivationFacts> {
    context
        .document
        .borrow()
        .GetDocument()
        .ScrollMarkerActivationFacts(marker)
}

fn IsScrollMarkerPseudoElement(context: &InputTypeContext<'_>, node: u64) -> bool {
    let owner = context.document.borrow();
    let document = owner.GetDocument();
    document
        .FindNodeById(node)
        .and_then(|index| document.PseudoElementFacts(index))
        .is_some_and(|facts| facts.pseudo_id == PseudoId::kPseudoIdScrollMarker)
}

/// The WritingDirectionMode of `scroll_marker_group_->parentElement()`'s
/// ComputedStyle mapped from a physical arrow key to its logical direction.
fn LogicalDirectionOfArrow(context: &InputTypeContext<'_>, scroller: u64, key_code: u32) -> Option<LogicalDirection> {
    let owner = context.document.borrow();
    let document = owner.GetDocument();
    let index = document.FindNodeById(scroller)?;
    let resolved = document.ResolvedStyleFor(index)?;
    let style = resolved.ComputedStyle()?;
    let wdm = style.GetWritingDirection();
    Some(match key_code {
        VKEY_LEFT => wdm.Left(),
        VKEY_RIGHT => wdm.Right(),
        VKEY_UP => wdm.Top(),
        _ => wdm.Bottom(),
    })
}

/// ScrollMarkerPseudoElement::DefaultEventHandler (scroll_marker_pseudo_
/// element.cc:58-114). Returns true when the event was intercepted (and is
/// now default-handled); otherwise PseudoElement::DefaultEventHandler's
/// Element / Node defaults run.
pub(crate) fn HandleDefaultEvent(
    context: &InputTypeContext<'_>,
    node: u64,
    event: &DefaultEvent<'_>,
) -> bool {
    if !IsScrollMarkerPseudoElement(context, node) {
        return false;
    }
    let is_click = event.IsMouseEvent() && event.IsType("click");
    let is_key_down = event.IsKeyboardEvent() && event.IsType("keydown");
    let key_code = if is_key_down { event.KeyCode() } else { 0 };
    let is_enter_or_space = is_key_down && (key_code == VKEY_RETURN || key_code == VKEY_SPACE);
    let is_arrow_key =
        is_key_down && matches!(key_code, VKEY_LEFT | VKEY_RIGHT | VKEY_UP | VKEY_DOWN);
    let should_intercept =
        event.RawTargetNodeId() == Some(node) && (is_click || is_enter_or_space || is_arrow_key);
    if !should_intercept {
        return false;
    }
    if let Some(facts) = ActivationFacts(context, node) {
        if is_click || is_enter_or_space {
            ActivateScrollMarker(context, node, !is_click);
        } else if let Some(direction) =
            LogicalDirectionOfArrow(context, facts.group_parent_id, key_code)
        {
            // ActivateNextScrollMarker / ActivatePrevScrollMarker
            // (scroll_marker_group_pseudo_element.cc:82-88): the marker after
            // or before the group's Selected() one.
            let target = match direction {
                LogicalDirection::kInlineEnd | LogicalDirection::kBlockEnd => facts.next_marker_id,
                LogicalDirection::kInlineStart | LogicalDirection::kBlockStart => {
                    facts.previous_marker_id
                }
            };
            if let Some(target) = target {
                ActivateScrollMarker(context, target, true);
            }
        }
    }
    event.SetDefaultHandled();
    true
}

/// ScrollMarkerGroupPseudoElement::ActivateScrollMarker (scroll_marker_
/// group_pseudo_element.cc:90-143), with CSSScrollMarkerGroupModes
/// (experimental, off): scroll the marker's target into view inside the
/// group's scroller, focus the marker, select it, and start sequential
/// focus navigation from its originating element.
pub(crate) fn ActivateScrollMarker(
    context: &InputTypeContext<'_>,
    marker: u64,
    apply_snap_alignment: bool,
) {
    let Some(facts) = ActivationFacts(context, marker) else {
        return;
    };
    // scroll_marker->ScrollIntoViewNoVisualUpdate(params,
    // &UltimateOriginatingElement(), include_self = marker's ultimate
    // originating element == the group's). Its ScrollRectToVisible pins the
    // marker in the group scroller it reaches (scroll_into_view_util.cc:
    // 356-375) before that area scrolls.
    let include_self = facts.marker_origin_id == facts.group_origin_id;
    context
        .document
        .borrow_mut()
        .GetDocumentMut()
        .PinScrollMarkerForTargetedScroll(facts.group_id, facts.marker_origin_id);
    if let Some(frame) = &context.frame_host {
        let result = frame
            .MutateLayout(|layout| {
                layout
                    .ScrollMut()
                    .NativeScrollSource(facts.marker_origin_id)
                    .map(|mut source| {
                        source.ScrollMarkerTargetIntoView(facts.group_origin_id, include_self)
                    })
            })
            .flatten();
        if let Some(result) = result {
            frame.DidScroll(result);
        }
    }
    // element.cc:2360: ScrollIntoViewNoVisualUpdate's own
    // SetSequentialFocusNavigationStartingPoint(originating_element).
    interaction_focus::core::dom::document_focus::SetSequentialFocusNavigationStartingPoint(
        &context.document,
        Some(facts.marker_origin_id),
    );
    // GetDocument().SetFocusedElement(scroll_marker, FocusParams(
    // SelectionBehaviorOnFocus::kNone, FocusType::kNone, nullptr))
    // (cc:111-117); Document::SetFocusedElement never scrolls.
    context.host.FocusWithParams(
        marker,
        &FocusParams {
            selection_behavior: SelectionBehaviorOnFocus::kNone,
            r#type: FocusType::kNone,
            ..FocusParams::default()
        },
    );
    // cc:124-131: the focus events may have removed the scroller; then
    // SetSelected (MaybeSetPendingSelectedMarker).
    let selected = context
        .document
        .borrow_mut()
        .GetDocumentMut()
        .SelectActivatedScrollMarker(facts.group_id, marker, apply_snap_alignment);
    if !selected {
        return;
    }
    // cc:138-142.
    interaction_focus::core::dom::document_focus::SetSequentialFocusNavigationStartingPoint(
        &context.document,
        Some(facts.marker_origin_id),
    );
}
