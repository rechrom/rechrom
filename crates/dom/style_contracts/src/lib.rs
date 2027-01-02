//! Values and borrowed queries shared by the document and style engines.
//! A host owns its tree and implements IStyleDocument. No DOM arena is required.
#![allow(non_camel_case_types, non_snake_case, non_upper_case_globals)]
#![feature(allocator_api)]

mod dirty_flags;
pub mod document_base_url;
pub mod html_parser_idioms;
pub mod node_handle;
mod resolved_style;
pub mod style_document;
pub mod style_state;
pub mod values;

pub use image_resource::ImageResourceMetadata;
pub use node_handle::{Element, Node};
pub use values::{DOMAutofillState, DOMInputType, DOMNamespace, DOMNodeType, UserInteractionState};
