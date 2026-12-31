// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
#![allow(non_camel_case_types, non_snake_case, non_upper_case_globals)]
mod engine;
pub use engine::{
    IVariableSubstitutionEngine, VariableSource, VariableSubstitution, VariableSubstitutionContext,
    VariableSubstitutionEngine,
};
