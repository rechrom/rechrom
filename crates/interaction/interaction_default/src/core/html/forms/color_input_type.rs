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
use super::html_input_element::HTMLInputElement;
use super::input_type::{InputType, Type};
use super::input_type_view::InputTypeView;
use super::keyboard_clickable_input_type_view::KeyboardClickableInputTypeView;
use crate::default_actions_unit::{DefaultEvent, ReadNode};
use interaction_output::core::page::color_chooser::{
    ColorChooserRequest, ColorSuggestion, SimpleColorToSkColor, SkColorToSimpleColor,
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

/// ColorInputType's view half for one dispatch over its element.
pub struct ColorInputType<'a> {
    input_type: InputType<'a>,
}

impl<'a> ColorInputType<'a> {
    pub fn new(element: HTMLInputElement<'a>) -> Self {
        Self {
            input_type: InputType::new(Type::kColor, element),
        }
    }
}

impl<'a> InputTypeView<'a> for ColorInputType<'a> {
    fn GetElement(&self) -> &HTMLInputElement<'a> {
        self.input_type.GetElement()
    }
    /// HTMLInputElement::HasActivationBehavior (html_input_element.cc:
    /// 1709-1711) is true for every type.
    fn HasActivationBehavior(&self) -> bool {
        true
    }
    fn HandleKeydownEvent(&self, event: &DefaultEvent<'_>) {
        KeyboardClickableInputTypeView::HandleKeydownEventFor(self.GetElement(), event);
    }
    fn HandleKeypressEvent(&self, event: &DefaultEvent<'_>) {
        KeyboardClickableInputTypeView::HandleKeypressEventFor(self.GetElement(), event);
    }
    fn HandleKeyupEvent(&self, event: &DefaultEvent<'_>) {
        KeyboardClickableInputTypeView::HandleKeyupEventFor(self.GetElement(), event);
    }
    /// ColorInputType::HandleDOMActivateEvent (color_input_type.cc:248-274).
    fn HandleDOMActivateEvent(&self, event: &DefaultEvent<'_>) {
        let input = self.GetElement();
        if input.IsDisabledFormControl() {
            return;
        }
        let host = &input.Context().host;
        if !host.HasTransientUserActivation() {
            // Gap: Document::AddConsoleMessage of the kJavaScript kWarning
            // "A user gesture is required to show the color picker."
            // (cc:253-258); no console door reaches the default actions.
            return;
        }
        // RuntimeEnabledFeatures::FileColorPickerConsumeActivationEnabled()
        // is stable (runtime_enabled_features.json5).
        host.ConsumeTransientUserActivation();
        // cc:264-271: the ChromeClient is the Page's, always present here.
        // Gap: UseCounter kColorInputTypeChooserBy{Trusted,Untrusted}Click.
        if !HasOpenedPopup(input) {
            self.OpenPopupView();
        }
        event.SetDefaultHandled();
    }
    /// ColorInputType::OpenPopupView (color_input_type.cc:280-290).
    fn OpenPopupView(&self) {
        OpenPopupView(self.GetElement());
    }
}

/// ColorInputType::HasOpenedPopup (color_input_type.cc:297-299):
/// `chooser_ != nullptr`.
pub fn HasOpenedPopup(input: &HTMLInputElement<'_>) -> bool {
    ReadNode(&input.Context().document, input.NodeId(), |document, _, index| {
        document.ColorInputHasOpenedPopup(index)
    })
    .unwrap_or(false)
}

/// `chooser_` set (OpenPopupView) or cleared (DidEndChooser), with
/// GetElement().PseudoStateChanged(CSSSelector::kPseudoOpen)
/// (color_input_type.cc:289,357) in the DOM owner.
fn SetHasOpenedPopup(input: &HTMLInputElement<'_>, open: bool) {
    let Ok(mut owner) = input.Context().document.try_borrow_mut() else {
        return;
    };
    let document = owner.GetDocumentMut();
    if let Some(index) = document.FindNodeById(input.NodeId()) {
        document.SetColorInputHasOpenedPopup(index, open);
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
pub fn OpenPopupView(input: &HTMLInputElement<'_>) {
    if HasOpenedPopup(input) {
        return;
    }
    let context = input.Context();
    let request = ColorChooserRequest {
        document: context.DocumentIdentity(),
        input: input.NodeId(),
        color: CurrentColor(input),
        suggestions: Suggestions(input),
    };
    if context.host.OpenColorChooser(request) {
        SetHasOpenedPopup(input, true);
    }
}

/// ColorInputType::ValueAsColor (color_input_type.cc:216-223) /
/// CurrentColor (cc:405-407): the sanitized `#rrggbb` value as an opaque
/// SkColor.
pub fn CurrentColor(input: &HTMLInputElement<'_>) -> u32 {
    SimpleColorToSkColor(&input.Value()).unwrap_or(kBlackSkColor)
}

/// ColorInputType::Suggestions (color_input_type.cc:417-438): the enabled,
/// non-empty, valid options of the `list` datalist (HTMLInputElement::
/// DataList), at most kMaxSuggestions, each label cut to
/// kMaxSuggestionLabelLength. IsValidValue is !TypeMismatchFor, a valid
/// simple color (IsValidColorString, cc:69-78,309-315), which ParseColor
/// then reads.
pub fn Suggestions(input: &HTMLInputElement<'_>) -> Vec<ColorSuggestion> {
    ReadNode(&input.Context().document, input.NodeId(), |document, _, index| {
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
pub fn DidChooseColor(input: &HTMLInputElement<'_>, color: u32) {
    let is_color_input = ReadNode(&input.Context().document, input.NodeId(), |document, _, index| {
        document.IsActive()
            && document.InputType(index) == Some(dom::persistent_document::DOMInputType::kColor)
    })
    .unwrap_or(false);
    if !is_color_input || input.IsDisabledFormControl() || color == CurrentColor(input) {
        return;
    }
    let context = input.Context();
    let _scope = context.host.BeginEventQueueScope();
    // SerializeColorForColorSpaceAndAlpha (cc:121-168): without the
    // InputTypeColorEnhancements `colorspace` / `alpha` attributes, the
    // opaque lower-case simple color.
    let value = SkColorToSimpleColor(color);
    // SetValueFromRenderer: SetValueBeforeFirstUserEditIfNotSet, then the
    // dirty non-attribute value.
    {
        let Ok(mut owner) = context.document.try_borrow_mut() else {
            return;
        };
        let document = owner.GetDocumentMut();
        if let Some(index) = document.FindNodeById(input.NodeId()) {
            document.SetValueBeforeFirstUserEditIfNotSet(index);
        }
    }
    (context.emit_mutation)(&dom::dom_mutation::DOMMutation {
        mutation_type: dom::dom_mutation::DOMMutationType::kSetControlValue,
        target_node_id: input.NodeId(),
        value,
        ..Default::default()
    });
    // "Input event is fired by the Node::defaultEventHandler for editable
    // controls." A color input is not a text field.
    context.DispatchInputEvent(input.NodeId());
    // Gap: NotifyFormStateChanged (the FormController's saved state) and
    // the AX value-change notification.
}

/// ColorInputType::DidEndChooser (color_input_type.cc:350-358): the
/// chooser closed; GetElement().EnqueueChangeEvent()
/// (TextControlElement::EnqueueChangeEvent, text_control_element.cc:
/// 396-404: a bubbling `change` for the next animation frame when the value
/// differs from the value before the first user edit, which is cleared),
/// then `chooser_` is cleared and `:open` ends.
pub fn DidEndChooser(input: &HTMLInputElement<'_>) {
    {
        let Ok(mut owner) = input.Context().document.try_borrow_mut() else {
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
