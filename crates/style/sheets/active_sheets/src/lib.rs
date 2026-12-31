// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Blink StyleEngine::UpdateActiveStyleSheets (style_engine.cc:673-734).
//! The document synchronizes owners and retains both lists until commit.
//! The selected service chooses author sheets in cascade order.
#![allow(non_snake_case)]

mod engine;

pub use engine::{
    ActiveStyleSheetCandidate, ActiveStyleSheetsContext, ActiveStyleSheetsEngine,
    IActiveStyleSheetsEngine, PreparedStyleSheets, ScopeList, SheetList, StyleSheetError,
    StyleSheetRequest, UserAgentStyleSheetInput,
};
