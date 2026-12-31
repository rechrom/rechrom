//! Per-document editing of date, datetime-local, month, time and week controls.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15, core/html/forms.
#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

mod editor;
mod history;
pub mod locale;
mod precision;
mod session;

pub use input_values::number::NumberTypeParser;
pub use interaction_output::core::editing::editing_behavior::InteractionTextSettings;
pub use locale::TemporalInputLocaleData;
use std::{cell::RefCell, rc::Rc};

/// A document can retain its value sanitizer after its frame has detached.
/// Keep all frame services on the synchronous call stack.
// Kept: MultipleFieldsTemporalInputTypeView::CreateShadowSubtree (multiple_fields_temporal_input_type_view.cc).
pub trait ITemporalInputEngine {
    fn Attach(&self, numbers: &NumberTypeParser) -> Box<dyn ITemporalInputSession>;
}

pub struct TemporalInputEngine;
impl ITemporalInputEngine for TemporalInputEngine {
    fn Attach(&self, numbers: &NumberTypeParser) -> Box<dyn ITemporalInputSession> {
        Box::new(session::Editors::new(numbers.clone()))
    }
}

/// The same editor observes DOM writes, validation, history and user edits.
// Kept: MultipleFieldsTemporalInputTypeView (multiple_fields_temporal_input_type_view.cc:205-222,413-428,476-480,593-598).
pub trait ITemporalInputSession {
    fn SetLocale(&self, locale: Rc<TemporalInputLocaleData>);
    fn DidCommitValue(
        &self,
        identity: dom::Node,
        kind: dom::DOMInputType,
        value: &[u16],
        revision: u64,
    );
    fn HasBadInput(&self, document: &dom::Document, index: usize, value: &[u16]) -> bool;
    fn SaveFields(&self, document: &dom::Document, index: usize) -> Option<Vec<Rc<[u16]>>>;
    fn RestoreFields(&self, input: TemporalInput<'_>, state: &[Rc<[u16]>]) -> bool;
    fn Focus(&self, input: TemporalInput<'_>, focus: TemporalFocus);
    fn HandleKey(
        &self,
        input: TemporalInput<'_>,
        field: u64,
        key: TemporalKey<'_>,
        handled: &dyn Fn(),
    );
}

/// Live control and dispatch services for one synchronous operation.
pub struct TemporalInput<'a> {
    pub document: &'a RefCell<dom::DOM>,
    pub node: u64,
    pub frame: &'a dyn ITemporalInputFrame,
}
pub enum TemporalFocus {
    Backward,
    Forward,
    Other(Option<u64>),
}
pub enum TemporalKey<'a> {
    Down {
        key: &'a str,
        alt: bool,
    },
    Press {
        code: u32,
        timestamp: i64,
        modified: bool,
    },
}

// Kept: DateTimeEditElement::FocusByOwner (date_time_edit_element.cc:613-657) and HTMLInputElement edit notifications.
pub trait ITemporalInputFrame {
    fn AdvanceBackward(&self);
    fn FocusField(&self, field: u64) -> bool;
    fn TypeAheadSettings(&self) -> Option<InteractionTextSettings>;
    fn InvalidateValidity(&self, node: u64);
    fn DispatchInputEvent(&self, node: u64);
    fn DispatchFormControlChangeEvent(&self, node: u64);
}
