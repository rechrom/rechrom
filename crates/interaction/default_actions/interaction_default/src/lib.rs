//! Page assembly for Chromium activation, form controls and their default actions.

#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

pub mod core;
pub mod platform;
pub mod public;

pub mod action_tasks;
mod select_frame;
mod spin;
pub mod bindings;
pub mod default_actions_unit;

pub use activation;
pub use activation::{ActivationEngine, IActivationEngine};
pub use interaction_form_submission as form_submission;
pub use interaction_form_validation as form_validation;
pub use picker;
pub use picker::{
    ColorPickerEngine, FilePickerEngine, IColorPickerEngine, IColorPickerInput, IFilePickerEngine,
    IFilePickerInput, IFileSelection, IPickerActivation, IPickerEngine, PickerEngine, PickerReply, PickerTarget,
};
pub use popup;
pub use popup::{IPopupEngine, PopupEngine};
pub use select_control as select;
pub use select::{ISelectControlEngine, SelectControlEngine};
pub use interaction_validation_message as validation;
pub use form_data::{FormData, FormDataEngine, FormDataError, FormDataInput, IFormDataEngine, IFormDataFrame};
pub use anchor::{AnchorEngine, AnchorInput, IAnchorActions, IAnchorEngine};
pub use anchor::navigation::IAnchorNavigationClient;
pub use range_input::{IRangeInputEngine, RangeInput, RangeInputEngine, RangeKeyResult};
pub use keyboard_default::{
    IKeyboardDefaultEngine, IKeyboardDefaultFrame, KeyboardDefaultEngine, KeyboardDefaultInput,
    KeyboardScroll,
};
pub use spin_button::{
    ISpinButtonEngine, ISpinButtonFrame, ISpinButtonOwner, SpinButtonEngine, SpinButtonEvent,
    SpinButtonInput, SpinButtonMouse, SpinButtonState, SpinButtonTimer,
};
pub use temporal_input::{
    ITemporalInputEngine, ITemporalInputFrame, ITemporalInputSession, TemporalFocus, TemporalInput,
    TemporalInputEngine, TemporalInputLocaleData, TemporalKey, NumberTypeParser as TemporalNumberParser, InteractionTextSettings as TemporalTextSettings,
};
pub use form_history;
pub use form_history::{FormHistoryEngine, FormStateTaskRunner, IFormHistoryController, IFormHistoryEngine, IFormHistoryFrame};
pub use form_reset::{FormResetEngine, FormResetInput, FormResetState, IFormResetEngine, IFormResetFrame};
pub use form_submission::{FormSubmissionEngine, IFormSubmissionEngine};
pub use form_validation::{FormValidationEngine, IFormValidationEngine};
pub use validation::{IValidationMessageEngine, ValidationMessageEngine};

/// Shared by the Page's frames. Form values and pending submissions stay
/// in each Document. The validation client can retain that state, so it
/// must stay outside the policies that the state holds.
struct ControlEngines {
    temporal_input: Box<dyn ITemporalInputEngine>,
    activation: Box<dyn IActivationEngine>,
    form_validation: Box<dyn IFormValidationEngine>,
    form_submission: Box<dyn IFormSubmissionEngine>,
    form_data: Box<dyn IFormDataEngine>,
    form_reset: Box<dyn IFormResetEngine>,
    spin_button: Box<dyn ISpinButtonEngine>,
    range_input: Box<dyn IRangeInputEngine>,
    keyboard_default: Box<dyn IKeyboardDefaultEngine>,
    anchor: Box<dyn IAnchorEngine>,
    picker: Box<dyn IPickerEngine>,
    select: Box<dyn ISelectControlEngine>,
}

pub struct DefaultActionEngine {
    controls: std::rc::Rc<ControlEngines>,
    form_history: Box<dyn IFormHistoryEngine>,
    popup: Box<dyn IPopupEngine>,
    validation: Box<dyn IValidationMessageEngine>,
}

impl DefaultActionEngine {
    pub fn new(
        activation: Box<dyn IActivationEngine>,
        form_validation: Box<dyn IFormValidationEngine>,
        form_submission: Box<dyn IFormSubmissionEngine>,
        form_data: Box<dyn IFormDataEngine>,
        form_reset: Box<dyn IFormResetEngine>,
        form_history: Box<dyn IFormHistoryEngine>,
        temporal_input: Box<dyn ITemporalInputEngine>,
        spin_button: Box<dyn ISpinButtonEngine>,
        range_input: Box<dyn IRangeInputEngine>,
        keyboard_default: Box<dyn IKeyboardDefaultEngine>,
        anchor: Box<dyn IAnchorEngine>,
        picker: Box<dyn IPickerEngine>,
        popup: Box<dyn IPopupEngine>,
        select: Box<dyn ISelectControlEngine>,
        validation: Box<dyn IValidationMessageEngine>,
    ) -> Self {
        Self {
            controls: std::rc::Rc::new(ControlEngines {
                activation, form_validation, form_submission, form_data, form_reset,
                temporal_input, spin_button, range_input, keyboard_default, anchor, picker, select,
            }),
            form_history,
            popup,
            validation,
        }
    }

    pub fn FormHistory(&self) -> &dyn IFormHistoryEngine {
        self.form_history.as_ref()
    }
    pub fn SpinButton(&self) -> &dyn ISpinButtonEngine {
        self.controls.spin_button.as_ref()
    }
    pub fn Picker(&self) -> &dyn IPickerEngine {
        self.controls.picker.as_ref()
    }

    pub fn Popup(&self) -> &dyn IPopupEngine {
        self.popup.as_ref()
    }

    pub fn SelectControl(&self) -> &dyn ISelectControlEngine {
        self.controls.select.as_ref()
    }

    pub fn Validation(&self) -> &dyn IValidationMessageEngine {
        self.validation.as_ref()
    }
}

impl Default for DefaultActionEngine {
    fn default() -> Self {
        Self::new(
            Box::new(ActivationEngine::default()),
            Box::new(FormValidationEngine),
            Box::new(FormSubmissionEngine),
            Box::new(FormDataEngine),
            Box::new(FormResetEngine),
            Box::new(FormHistoryEngine),
            Box::new(TemporalInputEngine),
            Box::new(SpinButtonEngine),
            Box::new(RangeInputEngine),
            Box::new(KeyboardDefaultEngine),
            Box::new(AnchorEngine),
            Box::new(PickerEngine::default()),
            Box::new(PopupEngine::default()),
            Box::new(SelectControlEngine::default()),
            Box::new(ValidationMessageEngine::default()),
        )
    }
}
