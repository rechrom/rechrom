//! WebAPI HTML area (Blink third_party/blink/renderer/core/html): the native
//! implementations behind HTMLElement members, form controls and constraint
//! validation (core/html/forms), HTMLImageElement, HTMLDialogElement and the
//! popover API, CloseWatcher (core/html/closewatcher) and FormData
//! (core/html/forms/form_data.cc). The facade
//! (`webapi::dom_bindings::DOMJavaScriptBindings`) keeps the host-call
//! dispatch entry points and the native wrapper store and calls into this
//! package; the Page callbacks it needs (focus, form validation and
//! submission, FormData construction, the CloseWatcher stack) are the typed
//! doors in `doors`.
//!
//! Dependencies: `webapi_bindings`, `javascript`, `dom`, `interaction`'s
//! public core/html values and value roots only; never `webapi` or another
//! `webapi_*` area (crates/webapi/README.md, `tools/crate_ladder`).
#![allow(non_snake_case)]

pub mod close_watcher;
pub mod dialog;
pub mod doors;
pub mod form_data;
pub mod form_validation;
pub mod forms;
pub mod image;
