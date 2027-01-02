// Copyright The Chromium Authors. BSD-style license. See Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/editing/ime/input_method_controller.cc
// (TextInputInfo, TextInputType, InputModeOfFocusedElement,
// InputActionOfFocusedElement and VirtualKeyboardPolicyOfFocusedElement:1947-1959),
// core/html/forms/text_control_element.cc (EnclosingTextControl).
//! Widget-facing text control queries. A hit precedes focus. Only a full
//! snapshot needs to retain the field's UTF-16 value beyond this call.
#![allow(non_snake_case)]
use ::dom::IDocumentToken as _;
use interaction_editing_core::core::editing::editing_owners::{
    InteractionDocument, ReadNode, SelectionState,
};
use std::ops::Range;

pub struct TextInputInfoContext<'a> {
    pub document: &'a InteractionDocument,
    pub selections: &'a SelectionState,
    pub focused: Option<u64>,
    pub ime_sequence: u64,
}

// Kept: the same installed implementation answers pre-focus keyboard
// targeting, widget snapshots and the insertion caret's presence probe.
pub trait ITextInputInfoEngine {
    fn Target(&self, document: &InteractionDocument, hit: u64) -> Option<TextInputTarget>;
    fn State(&self, ctx: &TextInputInfoContext<'_>) -> Option<TextInputState>;
    fn HasState(&self, ctx: &TextInputInfoContext<'_>) -> bool;
}

pub struct TextInputInfoEngine;

impl ITextInputInfoEngine for TextInputInfoEngine {
    fn Target(&self, document: &InteractionDocument, hit: u64) -> Option<TextInputTarget> {
        ReadNode(document, hit, |document, _, mut index| {
            // A text node, placeholder or UA inner editor belongs to its
            // TextControlElement. A disabled/read-only control ends the query.
            loop {
                let node = document.Node(index);
                if node.IsHTMLElement("input") || node.IsHTMLElement("textarea") {
                    let traits = TextInputTraits::ForControl(document, index)?;
                    if traits.virtual_keyboard_manual || traits.mode == TextInputMode::None {
                        return None;
                    }
                    return Some(TextInputTarget {
                        document_token: document.Token(),
                        node_id: node.Id(),
                        traits,
                    });
                }
                index = document.ParentOrShadowHostElement(index)?;
            }
        })?
    }

    fn State(&self, ctx: &TextInputInfoContext<'_>) -> Option<TextInputState> {
        let focused = ctx.focused?;
        if ctx.selections.ActiveControl() != Some(focused) {
            return None;
        }
        ReadNode(ctx.document, focused, |document, _, index| {
            let selection = ctx.selections.Get(document, focused)?;
            let traits = TextInputTraits::ForControl(document, index)?;
            let text = document.TextControlInnerEditorValueUTF16(index);
            let selection = selection.Start().min(text.len())..selection.End().min(text.len());
            let composition = ctx
                .selections
                .Composition(focused)
                .map(|range| range.Start().min(text.len())..range.End().min(text.len()));
            Some(TextInputState {
                document_token: document.Token(),
                node_id: focused,
                ime_sequence: ctx.ime_sequence,
                input_type: traits.input_type,
                mode: traits.mode,
                virtual_keyboard_manual: traits.virtual_keyboard_manual,
                show_ime_if_needed: false,
                action: traits.action,
                text: text.to_vec(),
                selection,
                composition,
            })
        })?
    }

    // FrameSelection::UpdateAppearance needs an active control selection
    // even when a read-only control cannot open the software keyboard.
    fn HasState(&self, ctx: &TextInputInfoContext<'_>) -> bool {
        let Some(focused) = ctx.focused else {
            return false;
        };
        ctx.selections.ActiveControl() == Some(focused)
            && ReadNode(ctx.document, focused, |document, node, _| {
                (node.IsHTMLElement("input") || node.IsHTMLElement("textarea"))
                    && ctx.selections.Get(document, focused).is_some()
            })
            .unwrap_or(false)
    }
}

/// An editable hit in the current document. Only the focused widget can
/// supply text or selection through TextInputState.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextInputTarget {
    pub document_token: [u64; 2],
    pub node_id: u64,
    pub traits: TextInputTraits,
}

// WebTextInputInfo and ui::mojom::TextInputState. Keep the control type
// separate from the author's inputmode, including for password controls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextInputType {
    Text,
    TextArea,
    Password,
    Search,
    Email,
    Number,
    Telephone,
    Url,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextInputMode {
    Default,
    None,
    Text,
    Tel,
    Url,
    Email,
    Numeric,
    Decimal,
    Search,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextInputAction {
    Default,
    Enter,
    Done,
    Go,
    Next,
    Previous,
    Search,
    Send,
}

/// Control metadata shared by hit testing and the focused IME client.
/// Reading this never accesses the field's text or selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextInputTraits {
    pub input_type: TextInputType,
    pub mode: TextInputMode,
    pub action: TextInputAction,
    pub virtual_keyboard_manual: bool,
}

impl TextInputTraits {
    pub fn ForControl(document: &dom::Document, index: usize) -> Option<Self> {
        let node = document.Node(index);
        // InputMethodController::TextInputType, InputModeOfFocusedElement
        // and InputActionOfFocusedElement (input_method_controller.cc).
        use dom::DOMInputType;
        if document.IsDisabledFormControl(index) || node.FindAttribute("readonly").is_some() {
            return None;
        }
        let input_type = match document.InputType(index) {
            Some(DOMInputType::kText) => TextInputType::Text,
            Some(DOMInputType::kPassword) => TextInputType::Password,
            Some(DOMInputType::kSearch) => TextInputType::Search,
            Some(DOMInputType::kEmail) => TextInputType::Email,
            Some(DOMInputType::kNumber) => TextInputType::Number,
            Some(DOMInputType::kTelephone) => TextInputType::Telephone,
            Some(DOMInputType::kURL) => TextInputType::Url,
            None if node.IsHTMLElement("textarea") => TextInputType::TextArea,
            _ => return None,
        };
        let keyword = |name| {
            node.FindAttribute(name)
                .map(|a| a.value.to_ascii_lowercase())
        };
        let mode = match keyword("inputmode").as_deref() {
            Some("none") => TextInputMode::None,
            Some("text") => TextInputMode::Text,
            Some("tel") => TextInputMode::Tel,
            Some("url") => TextInputMode::Url,
            Some("email") => TextInputMode::Email,
            Some("numeric") => TextInputMode::Numeric,
            Some("decimal") => TextInputMode::Decimal,
            Some("search") => TextInputMode::Search,
            _ => TextInputMode::Default,
        };
        let action = match keyword("enterkeyhint").as_deref() {
            Some("enter") => TextInputAction::Enter,
            Some("done") => TextInputAction::Done,
            Some("go") => TextInputAction::Go,
            Some("next") => TextInputAction::Next,
            Some("previous") => TextInputAction::Previous,
            Some("search") => TextInputAction::Search,
            Some("send") => TextInputAction::Send,
            _ => TextInputAction::Default,
        };
        Some(Self {
            input_type,
            mode,
            action,
            // InputMethodController::VirtualKeyboardPolicyOfFocusedElement
            // (input_method_controller.cc:1947-1959).
            virtual_keyboard_manual: keyword("virtualkeyboardpolicy").as_deref() == Some("manual"),
        })
    }
}

/// Canonical editable text state exported to the platform IME host.
/// Offsets are UTF-16 code units, matching Blink and AppKit's text ranges.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextInputState {
    pub document_token: [u64; 2],
    pub node_id: u64,
    pub ime_sequence: u64,
    pub input_type: TextInputType,
    pub mode: TextInputMode,
    pub virtual_keyboard_manual: bool,
    /// WidgetBase sets this for one outgoing IME update, never on a DOM query.
    pub show_ime_if_needed: bool,
    pub action: TextInputAction,
    pub text: Vec<u16>,
    pub selection: Range<usize>,
    pub composition: Option<Range<usize>>,
}
