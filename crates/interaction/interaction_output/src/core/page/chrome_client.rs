// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/page/chrome_client.h:399-416,674-679
// Source: third_party/blink/renderer/core/page/chrome_client.cc:158-218,235-240
//
// The base-class ChromeClient state and tooltip logic. The embedder's
// ChromeClientImpl overrides (ShowMouseOverURL, UpdateTooltipUnderCursor,
// the autofill and replay notices) are the `ChromeEffect` values the host
// receives.

use std::cell::RefCell;

use foundation::{PhysicalOffset, TextDirection};

/// The ChromeClient calls the embedder implements, as values.
#[derive(Clone, Debug, PartialEq)]
pub enum ChromeEffect {
    WillDispatchPointerDown {
        frame: u64,
        node: u64,
    },
    DidDispatchMouseDown {
        frame: u64,
        node: u64,
    },
    MouseDidMoveOverElement {
        frame: u64,
        node: Option<u64>,
        title: Option<String>,
        point: (f32, f32),
        modifiers: i32,
    },
    ClearToolTip {
        frame: u64,
    },
    ShowMouseOverUrl {
        frame: u64,
        url: Option<String>,
    },
    UpdateToolTip {
        frame: u64,
        text: Option<String>,
        direction: foundation::TextDirection,
    },
    // The default actions' outputs. `document` is the DOM owner identity of
    // the frame's Document (child frames keep their own node ids).
    /// ChromeClient::DidChangeSelectionInSelectControl (chrome_client.h).
    DidChangeSelectionInSelectControl {
        document: u128,
        select: u64,
    },
    /// MenuListSelectType::UpdatePopup: the open external PopupMenu that
    /// ChromeClient::OpenPopupMenu created re-reads its element
    /// (PopupMenu::UpdateFromElement).
    UpdatePopupFromElement {
        document: u128,
        select: u64,
    },
    /// Editing and form notifications for an existing AXObjectCache.
    ControlAccessibility {
        document: u128,
        notification: ControlAccessibilityNotification,
    },
    /// HTMLFormElement::reset: the embedder's form tool (autofill) cancels an
    /// active script tool on the form before reset runs.
    CancelActiveScriptTool {
        document: u128,
        form: u64,
    },
    /// HTMLFormElement::reset finished: the embedder's autofill agent hears
    /// of it (WebLocalFrameClient form reset notice).
    DidResetFormElement {
        document: u128,
        form: u64,
    },
    /// HTMLFormControlElementWithState::NotifyFormStateChanged:
    /// LocalFrameClient::DidUpdateCurrentHistoryItem, so the history item's
    /// saved form state is refreshed.
    DidUpdateCurrentHistoryItem {
        document: u128,
    },
    /// ValidationMessageClient::ShowValidationMessage
    /// (validation_message_client.h): the bubble for `anchor`'s message and
    /// title sub-message.
    ShowValidationMessage {
        document: u128,
        anchor: u64,
        message: std::sync::Arc<[u16]>,
        sub_message: std::sync::Arc<[u16]>,
    },
    /// ValidationMessageClient::HideValidationMessage.
    HideValidationMessage {
        document: u128,
        anchor: u64,
    },
    /// ChromeClient::AutoscrollStart (chrome_client.h): a middle-click
    /// autoscroll began at `position` (root-frame coordinates).
    AutoscrollStart {
        frame: u64,
        position: (f32, f32),
    },
    /// ChromeClient::AutoscrollFling: the middle-click autoscroll velocity.
    AutoscrollFling {
        frame: u64,
        velocity: (f32, f32),
    },
    /// ChromeClient::AutoscrollEnd.
    AutoscrollEnd {
        frame: u64,
    },
    /// WebFrameWidgetImpl::NotifyAutoscrollForSelectionInMainFrame
    /// (web_frame_widget_impl.cc:4549-4566), through the local root's
    /// widget.
    AutoscrollForSelectionInMainFrame {
        frame: u64,
        active: bool,
    },
    /// AXObjectCache::OnTouchAccessibilityHover (event_handler.cc
    /// HandleTouchAccessibilityHover's hit), at `point` in the frame.
    TouchAccessibilityHover {
        frame: u64,
        point: (i32, i32),
    },
}

/// AXObjectCache notifications from FrameSelection, Editor and form controls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlAccessibilityNotification {
    SelectionChanged {
        anchor: u64,
    },
    EditableTextContentChanged {
        anchor: Option<u64>,
    },
    /// Each boundary is a live container node ID and DOM offset.
    TextFieldDeletion {
        anchor: (u64, usize),
        focus: (u64, usize),
    },
    ControlValueChanged {
        control: u64,
    },
    ListboxActiveIndexChanged {
        select: u64,
    },
    TextChanged {
        select: u64,
    },
    ActiveMenuOptionChanged {
        select: u64,
        previous: Option<u64>,
    },
}

/// What MouseDidMoveOverElement reads from its HitTestLocation and
/// HitTestResult. The caller derives the tooltip text exactly as
/// UpdateTooltipUnderCursor does (chrome_client.cc:181-198): the hit's
/// `Title()`, or else the element's `DefaultToolTip()` in LTR.
#[derive(Clone, Debug, PartialEq)]
pub struct MouseOverFacts {
    pub point: PhysicalOffset,
    pub has_scrollbar: bool,
    pub inner_node: Option<u64>,
    /// HitTestResult::InnerNodeOrImageMapImage identity.
    pub inner_node_or_image_map_image: Option<u128>,
    pub absolute_link_url: Option<String>,
    pub tool_tip: Option<String>,
    pub tool_tip_direction: TextDirection,
    pub modifiers: i32,
}

#[derive(Default)]
struct ToolTipState {
    last_mouse_over_node: Option<u128>,
    last_tool_tip_point: PhysicalOffset,
    // chrome_client.h:676-679: kept even after ClearToolTip, so the same
    // content is not shown again.
    last_tool_tip_text: Option<String>,
}

#[derive(Default)]
pub struct ChromeClient {
    state: RefCell<ToolTipState>,
}

impl ChromeClient {
    // chrome_client.cc:158-176
    pub(crate) fn MouseDidMoveOverElement(
        &self,
        frame: u64,
        facts: MouseOverFacts,
    ) -> Vec<ChromeEffect> {
        let mut effects = vec![
            ChromeEffect::ShowMouseOverUrl {
                frame,
                url: facts.absolute_link_url.clone(),
            },
            ChromeEffect::MouseDidMoveOverElement {
                frame,
                node: facts.inner_node,
                title: facts.tool_tip.clone(),
                point: (facts.point.left.ToFloat(), facts.point.top.ToFloat()),
                modifiers: facts.modifiers,
            },
        ];
        if facts.has_scrollbar {
            effects.push(Self::ClearToolTip(frame));
        } else {
            self.UpdateTooltipUnderCursor(frame, &facts, &mut effects);
        }
        effects
    }

    // chrome_client.cc:178-218
    fn UpdateTooltipUnderCursor(
        &self,
        frame: u64,
        facts: &MouseOverFacts,
        effects: &mut Vec<ChromeEffect>,
    ) {
        let mut state = self.state.borrow_mut();
        if state.last_tool_tip_point == facts.point && state.last_tool_tip_text == facts.tool_tip {
            return;
        }
        // chrome_client.cc:203-212: a new node with the same tooltip text
        // clears the previous one so it does not stay positioned there.
        if facts.inner_node_or_image_map_image != state.last_mouse_over_node
            && state
                .last_tool_tip_text
                .as_ref()
                .is_some_and(|text| !text.is_empty())
            && facts.tool_tip == state.last_tool_tip_text
        {
            effects.push(Self::ClearToolTip(frame));
        }
        state.last_tool_tip_point = facts.point;
        state.last_tool_tip_text = facts.tool_tip.clone();
        state.last_mouse_over_node = facts.inner_node_or_image_map_image;
        effects.push(ChromeEffect::UpdateToolTip {
            frame,
            text: facts.tool_tip.clone(),
            direction: facts.tool_tip_direction,
        });
    }

    // chrome_client.cc:235-240: last_tool_tip_* are intentionally untouched.
    pub(crate) fn ClearToolTip(frame: u64) -> ChromeEffect {
        ChromeEffect::ClearToolTip { frame }
    }
}
