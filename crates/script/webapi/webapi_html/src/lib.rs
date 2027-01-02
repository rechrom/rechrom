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
//! Interfaces whose Chromium `.idl` is in `idl/` are generated (`idl`, by
//! build.rs through `webidl_codegen`): HTMLInputElement, HTMLOptionElement,
//! HTMLSelectElement, HTMLDialogElement, HTMLDetailsElement and
//! HTMLImageElement. Their native implementations (`input_element`,
//! `option_element`, `select_element`, `dialog_element`, `details_element`,
//! `image_element`) implement the generated `<Name>Impl` traits on
//! `bindings::HTMLElementBinding`, and `bindings` routes the facade's host
//! calls to them.
//!
//! HTMLMediaElement's media algorithms (`html_media_element`) run the
//! `media` side engine's WebMediaPlayerImpl; its resource loads go through
//! the frame's URL loader (`loader`'s transport, `media_resource_loader`).
//!
//! Dependencies: `webapi_bindings`, `javascript`, `dom`, `interaction`'s
//! public core/html values, `media`, `loader` and value roots only; never
//! `webapi` or another `webapi_*` area (crates/script/webapi/README.md,
//! `tools/crate_ladder`).
#![allow(non_snake_case)]

pub mod anchor_element;
pub mod bindings;
pub mod close_watcher;
pub mod custom_element_bindings;
pub mod custom_element_reactions;
pub mod custom_element_registry;
pub mod details_element;
pub mod dialog;
pub mod dialog_element;
pub mod element_internals;
pub mod doors;
pub mod form_data;
pub mod form_validation;
pub mod form_controls;
pub mod forms;
pub mod radio_node_list;
pub mod html_element;
pub mod html_element_text;
pub mod idl;
pub mod image;
pub mod image_element;
pub mod html_media_element;
mod media_resource_loader;
pub mod input_element;
pub mod internals_bindings;
pub mod media_element;
pub mod option_element;
pub mod options_collection;
pub mod other_elements;
pub mod popover_target_attributes;
pub mod text_and_options_members;
pub mod text_track;
pub mod select_element;
pub mod simple_elements;
pub mod table_element;
pub mod text_control_selection;
pub mod validity_state;
