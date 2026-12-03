//! WebAPI topic: Blink core/html/forms InputType state and form-control
//! validation the HTML bindings call (crate `interaction_default`,
//! `default_actions_unit` and `core::html::forms`).

pub use interaction_default::core::html::forms::base_text_input_type::{
    ScriptRegexp, ScriptRegexpFactory,
};
pub use interaction_default::core::html::forms::email_input_type::kEmailPattern;
pub use interaction_default::core::html::forms::input_validation::ValidationPatternEngine;
pub use interaction_default::default_actions_unit::DefaultActionState;
pub use interaction_default::default_actions_unit::form_validation::{
    ControlValidity, InstallStandaloneInputValueSanitizer, RefreshControlValidity,
    ValidationRequired,
};
