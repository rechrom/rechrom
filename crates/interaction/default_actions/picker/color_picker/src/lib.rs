//! ColorInputType (ColorInputType : InputType, KeyboardClickableInputTypeView,
//! ColorChooserClient): the view's DOMActivate and OpenPopupView, which open
//! the Page's color chooser (color_input_type.cc:248-290), and the
//! ColorChooserClient half the chooser reports to (DidChooseColor,
//! DidEndChooser, CurrentColor, Suggestions; cc:341-358,405-438).
//!
//! The value itself (SanitizeValue, cc:170-214, ColorInputAcceptsCSSColors
//! stable) and the swatch (CreateShadowSubtree / UpdateView, cc:225-238,
//! 378-385) are the DOM owner's (`PersistentDocument::
//! SanitizeColorInputValue`, `EnsureColorUAShadowTree`); the open chooser
//! (`chooser_`) is the DOM owner's `ColorInputHasOpenedPopup`, which `:open`
//! reads (HTMLInputElement::IsPickerVisible).
//!
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! third_party/blink/renderer/core/html/forms/color_input_type.cc,
//! core/html/forms/text_control_element.cc:396-404 (EnqueueChangeEvent),
//! core/html/forms/html_input_element.cc:1533-1560 (SetValueFromRenderer).
#![allow(non_snake_case)]

pub use interaction_event_dispatch::core::dom::events::scoped_event_queue::EventQueueScope;
pub use interaction_output::core::page::color_chooser::{ColorChooserReply, ColorChooserRequest};
use interaction_output::core::page::color_chooser::{
    ColorSuggestion, SimpleColorToSkColor, SkColorToSimpleColor,
};

/// color_input_type.cc:60-61 kMaxSuggestions.
#[allow(non_upper_case_globals)]
const kMaxSuggestions: usize = 1000;
/// color_input_type.cc:62-63 kMaxSuggestionLabelLength (UTF-16 units).
#[allow(non_upper_case_globals)]
const kMaxSuggestionLabelLength: usize = 1000;
/// color_input_type.cc:64-67 kBlackColorValue / kFallbackColorValue as an
/// opaque SkColor.
#[allow(non_upper_case_globals)]
const kBlackSkColor: u32 = 0xFF00_0000;

// Kept: HTMLInputElement::SetValueFromRenderer, ChromeClient and the scoped event queue.
pub trait IColorPickerInput {
    fn NodeId(&self) -> u64;
    fn Document(&self) -> &std::cell::RefCell<dom::DOM>;
    fn OpenColorChooser(&self, request: ColorChooserRequest) -> bool;
    fn BeginEventQueueScope(&self) -> EventQueueScope<'_>;
    fn SetControlValue(&self, value: String);
    fn DispatchInputEvent(&self);
}

// Kept: ColorInputType::OpenPopupView and ColorChooserClient (color_input_type.cc:280-290,341-358).
pub trait IColorPickerEngine {
    fn OpenPopupView(&self, input: &dyn IColorPickerInput);
    fn Reply(&self, input: &dyn IColorPickerInput, reply: ColorChooserReply);
}

pub struct ColorPickerEngine;

impl IColorPickerEngine for ColorPickerEngine {
    fn Reply(&self, input: &dyn IColorPickerInput, reply: ColorChooserReply) {
        match reply {
            ColorChooserReply::DidChooseColor(color) => DidChooseColor(input, color),
            ColorChooserReply::DidEndChooser => DidEndChooser(input),
        }
    }
    /// ColorInputType::OpenPopupView (color_input_type.cc:280-290) of `input`:
    /// chooser_ = chrome_client->OpenColorChooser(frame, this, ValueAsColor()).
    /// ChromeClientImpl::OpenColorChooser hands the browser the client's
    /// CurrentColor() and Suggestions() (ColorChooserUIController::
    /// OpenColorChooser, color_chooser_ui_controller.cc:92-105).
    ///
    /// Gaps: a second OpenPopupView while the chooser is open (showPicker)
    /// keeps the open chooser instead of replacing it (Blink creates a new
    /// controller; WebContentsImpl::OpenColorChooser ends the previous one);
    /// SetShouldDoFullPaintInvalidation for the focus ring (cc:285-288,
    /// HTMLInputElement::ShouldHaveFocusAppearance) is not issued.
    fn OpenPopupView(&self, input: &dyn IColorPickerInput) {
        if HasOpenedPopup(input) {
            return;
        }
        let request = ColorChooserRequest {
            document: input
                .Document()
                .borrow()
                .GetDocument()
                .RootHandle()
                .Identity(),
            input: input.NodeId(),
            color: CurrentColor(input),
            suggestions: Suggestions(input),
        };
        if input.OpenColorChooser(request) {
            SetHasOpenedPopup(input, true);
        }
    }
}

fn ReadNode<R>(
    input: &dyn IColorPickerInput,
    read: impl FnOnce(&dom::Document, usize) -> R,
) -> Option<R> {
    let owner = input.Document().borrow();
    let document = owner.GetDocument();
    let index = document.FindNodeById(input.NodeId())?;
    Some(read(document, index))
}

/// ColorInputType::HasOpenedPopup (color_input_type.cc:297-299):
/// `chooser_ != nullptr`.
fn HasOpenedPopup(input: &dyn IColorPickerInput) -> bool {
    ReadNode(input, |document, index| {
        document.ColorInputHasOpenedPopup(index)
    })
    .unwrap_or(false)
}

/// `chooser_` set (OpenPopupView) or cleared (DidEndChooser), with
/// GetElement().PseudoStateChanged(CSSSelector::kPseudoOpen)
/// (color_input_type.cc:289,357) in the DOM owner.
fn SetHasOpenedPopup(input: &dyn IColorPickerInput, open: bool) {
    let Ok(mut owner) = input.Document().try_borrow_mut() else {
        return;
    };
    let document = owner.GetDocumentMut();
    if let Some(index) = document.FindNodeById(input.NodeId()) {
        document.SetColorInputHasOpenedPopup(index, open);
    }
}

/// ColorInputType::ValueAsColor (color_input_type.cc:216-223) /
/// CurrentColor (cc:405-407): the sanitized `#rrggbb` value as an opaque
/// SkColor.
fn CurrentColor(input: &dyn IColorPickerInput) -> u32 {
    SimpleColorToSkColor(&ReadNode(input, |d, i| d.ControlValue(i)).unwrap_or_default())
        .unwrap_or(kBlackSkColor)
}

/// ColorInputType::Suggestions (color_input_type.cc:417-438): the enabled,
/// non-empty, valid options of the `list` datalist (HTMLInputElement::
/// DataList), at most kMaxSuggestions, each label cut to
/// kMaxSuggestionLabelLength. IsValidValue is !TypeMismatchFor, a valid
/// simple color (IsValidColorString, cc:69-78,309-315), which ParseColor
/// then reads.
fn Suggestions(input: &dyn IColorPickerInput) -> Vec<ColorSuggestion> {
    ReadNode(input, |document, index| {
        let mut suggestions = Vec::new();
        let Some(options) = document.InputDataListOptionNodeIds(index) else {
            return suggestions;
        };
        for &option_id in options.iter() {
            let Some(option) = document.FindNodeById(option_id) else {
                continue;
            };
            let value = document.OptionValue(option);
            if document.IsDisabledFormControl(option) || value.is_empty() {
                continue;
            }
            let Some(color) = SimpleColorToSkColor(&value) else {
                continue;
            };
            let label = document.OptionLabelUTF16(option);
            let label = &label[..label.len().min(kMaxSuggestionLabelLength)];
            suggestions.push(ColorSuggestion {
                color,
                label: String::from_utf16_lossy(label),
            });
            if suggestions.len() >= kMaxSuggestions {
                break;
            }
        }
        suggestions
    })
    .unwrap_or_default()
}

/// ColorInputType::DidChooseColor (color_input_type.cc:341-348): a color
/// the browser's chooser picked becomes the value
/// (HTMLInputElement::SetValueFromRenderer, html_input_element.cc:
/// 1533-1560: the value before the first user edit is recorded, the value
/// is stored dirty and, the color input not being a text field, an `input`
/// event is dispatched) inside an EventQueueScope. A Document no longer
/// active, a node that is gone or no longer a color input (its
/// ColorInputType `will_be_destroyed_`), a disabled control or an unchanged
/// color receives nothing.
fn DidChooseColor(input: &dyn IColorPickerInput, color: u32) {
    let is_color_input = ReadNode(input, |document, index| {
        document.IsActive()
            && !document.IsDisabledFormControl(index)
            && document.InputType(index) == Some(dom::persistent_document::DOMInputType::kColor)
    })
    .unwrap_or(false);
    if !is_color_input || color == CurrentColor(input) {
        return;
    }
    let _scope = input.BeginEventQueueScope();
    // SerializeColorForColorSpaceAndAlpha (cc:121-168): without the
    // InputTypeColorEnhancements `colorspace` / `alpha` attributes, the
    // opaque lower-case simple color.
    let value = SkColorToSimpleColor(color);
    // SetValueFromRenderer: SetValueBeforeFirstUserEditIfNotSet, then the
    // dirty non-attribute value.
    {
        let Ok(mut owner) = input.Document().try_borrow_mut() else {
            return;
        };
        let document = owner.GetDocumentMut();
        if let Some(index) = document.FindNodeById(input.NodeId()) {
            document.SetValueBeforeFirstUserEditIfNotSet(index);
        }
    }
    input.SetControlValue(value);
    // "Input event is fired by the Node::defaultEventHandler for editable
    // controls." A color input is not a text field.
    input.DispatchInputEvent();
    // Gap: NotifyFormStateChanged (the FormController's saved state) and
    // the AX value-change notification.
}

/// ColorInputType::DidEndChooser (color_input_type.cc:350-358): the
/// chooser closed; GetElement().EnqueueChangeEvent()
/// (TextControlElement::EnqueueChangeEvent, text_control_element.cc:
/// 396-404: a bubbling `change` for the next animation frame when the value
/// differs from the value before the first user edit, which is cleared),
/// then `chooser_` is cleared and `:open` ends.
fn DidEndChooser(input: &dyn IColorPickerInput) {
    {
        let Ok(mut owner) = input.Document().try_borrow_mut() else {
            return;
        };
        let document = owner.GetDocumentMut();
        if let Some(index) = document.FindNodeById(input.NodeId()) {
            if document.InputType(index) == Some(dom::persistent_document::DOMInputType::kColor)
                && document.TakeFormControlChangeSinceFirstUserEdit(index)
            {
                document.EnqueueAnimationFrameEventRecord(
                    dom::persistent_document::AnimationFrameEvent {
                        node_id: input.NodeId(),
                        event_type: "change",
                        detail: dom::persistent_document::AnimationFrameEventDetail::BubblingEvent,
                    },
                );
            }
        }
    }
    SetHasOpenedPopup(input, false);
    // Gap: SetShouldDoFullPaintInvalidation for the focus ring (cc:353-356).
}
