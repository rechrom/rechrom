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

/// The Page shares these policies across its local frames. Controls and
/// submission guards stay with their own Document and HTMLFormElement.
pub struct DefaultActionEngine {
    activation: Box<dyn IActivationEngine>,
    form_validation: Box<dyn IFormValidationEngine>,
    form_submission: Box<dyn IFormSubmissionEngine>,
    form_data: Box<dyn IFormDataEngine>,
    form_reset: Box<dyn IFormResetEngine>,
    form_history: Box<dyn IFormHistoryEngine>,
    temporal_input: Box<dyn ITemporalInputEngine>,
    spin_button: Box<dyn ISpinButtonEngine>,
    anchor: Box<dyn IAnchorEngine>,
    picker: Box<dyn IPickerEngine>,
    popup: Box<dyn IPopupEngine>,
    select: Box<dyn ISelectControlEngine>,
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
        anchor: Box<dyn IAnchorEngine>,
        picker: Box<dyn IPickerEngine>,
        popup: Box<dyn IPopupEngine>,
        select: Box<dyn ISelectControlEngine>,
        validation: Box<dyn IValidationMessageEngine>,
    ) -> Self {
        Self { activation, form_validation, form_submission, form_data, form_reset, form_history, temporal_input, spin_button, anchor, picker, popup, select, validation }
    }

    pub fn Activation(&self) -> &dyn IActivationEngine {
        self.activation.as_ref()
    }

    pub fn FormValidation(&self) -> &dyn IFormValidationEngine {
        self.form_validation.as_ref()
    }

    pub fn FormSubmission(&self) -> &dyn IFormSubmissionEngine {
        self.form_submission.as_ref()
    }
    pub fn FormData(&self) -> &dyn IFormDataEngine {
        self.form_data.as_ref()
    }
    pub fn FormReset(&self) -> &dyn IFormResetEngine {
        self.form_reset.as_ref()
    }
    pub fn FormHistory(&self) -> &dyn IFormHistoryEngine {
        self.form_history.as_ref()
    }
    pub fn TemporalInput(&self) -> &dyn ITemporalInputEngine {
        self.temporal_input.as_ref()
    }
    pub fn SpinButton(&self) -> &dyn ISpinButtonEngine {
        self.spin_button.as_ref()
    }
    pub fn Anchor(&self) -> &dyn IAnchorEngine {
        self.anchor.as_ref()
    }
    pub fn Picker(&self) -> &dyn IPickerEngine {
        self.picker.as_ref()
    }

    pub fn Popup(&self) -> &dyn IPopupEngine {
        self.popup.as_ref()
    }

    pub fn SelectControl(&self) -> &dyn ISelectControlEngine {
        self.select.as_ref()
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
            Box::new(AnchorEngine),
            Box::new(PickerEngine::default()),
            Box::new(PopupEngine::default()),
            Box::new(SelectControlEngine::default()),
            Box::new(ValidationMessageEngine::default()),
        )
    }
}
