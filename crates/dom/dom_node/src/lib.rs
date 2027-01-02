//! Blink `core/dom` node tree below Layout and Style: the canonical Document
//! arena, typed DOM mutation, event paths, ranges, mutation observers and the
//! DOM-owned SVG resource graphs. Layout and Style name the real node from
//! here; the `dom` crate above Layout re-exports this crate and hosts
//! LayoutTreeBuilder (AGENTS.md 1.3 "DOM").

// Identifiers keep Chromium's C++ names (methods, enum constants) for source alignment.
#![allow(non_camel_case_types, non_snake_case, non_upper_case_globals)]
#![feature(allocator_api)]
// Test linkage to the real Layout providers of layout_style's link-time
// symbols (a dev-dependency only; production code names no Layout package).
pub mod fragment_directive;
pub mod web_time_ranges;
pub mod origin_access_list;
pub mod shared_value;
pub mod media_element;
pub mod select_content_types;
#[cfg(test)]
extern crate layout as _;
pub mod control_mutation;
mod popup_mutation;
pub use popup_mutation::PopupMutation;
mod interaction_mutation;
pub use interaction_mutation::{DocumentInteractionMutation, DocumentInteractionSink};
pub use interaction_mutation::{FocusMutation, UserActionMutation};
pub mod user_interaction_state;
pub use user_interaction_state::{InteractionStateMutation, UserInteractionState};
pub mod use_counter;
pub use use_counter::WebFeature;
pub mod attribute_lifecycle;
pub mod content_security_policy;
pub mod custom_elements;
pub mod document_base_url;
mod http_refresh;
pub mod document_lifecycle;
pub mod document_metadata;
mod supplementable;
pub mod document_mutation;
mod policy_dictionary;
pub mod document_policy;
pub mod dom_mutation;
pub mod element_internals;
pub mod error;
pub mod event_path;
pub mod lazy_load_frame_observer;
pub use persistent_document::{DOMButtonType, DOMFormControlClass, DOMSelectCollection};
pub mod tree_mutation;
pub use event_path::{DOMEventPath, DOMEventPathEntry};
pub mod image_resource;
pub mod mutation_observers;
pub mod node_layout_facts;
pub use node_layout_facts::{ContentLockState, EditingNodeFacts, MediaChildKind, VideoLayoutState};
pub mod native_execution_context_lifetime;
pub mod node_references;
pub mod node_iterator;
// Blink core/xml XPath (document.evaluate, XPathEvaluator).
pub mod xpath;
pub use node_iterator::DOMNodeIteratorHandle;
pub mod node_handle;
pub use node_handle::{Element, Node};
pub use style_contracts::html_parser_idioms;
pub mod live_node;
pub use live_node::LiveNode;
pub mod element_rare_data;
pub use element_rare_data::{ElementRareData, ElementRareDataLayoutSlot, LayoutObjectSlot};
pub mod node_removal_observer;
pub mod persistent_document;
pub mod popup_state;
pub mod range;
pub use range::{DOMBoundaryPoint, DOMRangeError, DOMRangeHandle, DOMStaticRange};
pub mod style_state;
pub mod style_document;
pub mod svg_element_layout;
pub mod svg_path_parser;
pub mod svg_path_query;
pub use persistent_document::{
    DOMAutofillState, DOMInputType, DOMNamespace, DOMNodeType, PersistentDocument,
    PersistentDocument as Document, DOM,
};
pub use persistent_document::{DateTimeEditFieldValues, DateTimeEditLocale, SetDefaultDateTimeEditLocale};

pub use ::image_resource::ImageResourceMetadata;

/// Immutable current-frame metadata retained by HTMLVideoElement. Pixel
/// storage remains in the Document's PaintImage catalog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VideoFrameMetadata {
    pub resource_id: ::image_resource::ImageId,
    pub revision: u64,
    pub width: u32,
    pub height: u32,
}

pub mod layout_mapping;

mod lifecycle;

pub mod public_url_manager;

pub mod network_permissions_policy;
pub mod permissions_policy_features;

pub mod frame_ad_evidence;

pub mod document_parser_lifecycle;

pub mod load_event_delay_count;

pub mod navigation_tokens;

pub mod find_buffer;

pub mod render_blocking_resource_manager;

pub mod render_blocking_elements;

pub mod font_loading;

pub mod opaque_range;
pub mod text_control_selection;
pub use text_control_selection::TextControlSelection;
pub use opaque_range::DOMOpaqueRangeHandle;

pub mod range_geometry;

pub mod link_preload;

mod history_url;

pub use persistent_document::content_frames;
pub mod frame_lifecycle;
pub mod frame_owner_loading;

pub mod video_timing;

pub mod form_controller;

pub mod atomic_move;
pub mod input_value;
