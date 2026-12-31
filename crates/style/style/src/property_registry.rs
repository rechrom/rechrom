//! The document's PropertyRegistry is sheet-layer state
//! (`style_sheets::property_registry`); registered values are computed by the
//! resolver (style_builder_converter.cc:3548-3600), re-exported here with it.
pub use style_variables::custom_properties::{ComputeRegisteredValue, RegisteredVariableData};
pub use style_sheets::property_registry::*;
