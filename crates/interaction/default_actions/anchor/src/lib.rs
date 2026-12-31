//! HTMLAnchorElementBase and HTMLAreaElement activation and hyperlink navigation.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! Source: core/html/html_anchor_element.cc:137-206,366-430,441-531.
#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

mod element;
pub mod navigation;
pub mod utils;

use interaction_event_dispatch::{
    bindings::script_invocation::ScriptInvocation,
    core::dom::events::{event::EventRef, node_event_targets::DomEventTargets},
};
use navigation::AnchorFrame;
use std::{cell::RefCell, rc::Rc};

/// Dispatch and layout stay on the stack. The engine can resume only
/// against the original live document after the synchronous turn ends.
pub struct AnchorInput<'a> {
    pub node: u64,
    pub document: &'a Rc<RefCell<dom::DOM>>,
    pub targets: &'a Rc<DomEventTargets>,
    pub frame: &'a Rc<dyn AnchorFrame>,
    pub actions: &'a dyn IAnchorActions,
    pub event: &'a EventRef,
    pub invocation: Option<&'a dyn ScriptInvocation>,
    pub focused: bool,
    pub meta_accelerator: bool,
}

// Kept: Node::DefaultEventHandler (node.cc:3407-3426) and HTMLAnchorElementBase::HandleClick (html_anchor_element.cc:137-206).
pub trait IAnchorActions {
    fn DispatchSimulatedClick(&self);
    fn BaseDefaultEventHandler(&self);
    fn ServerMapPoint(&self) -> Option<(f32, f32, f32)>;
}

// Kept: HTMLAnchorElementBase::HasActivationBehavior and DefaultEventHandler (html_anchor_element.cc:366-430).
pub trait IAnchorEngine {
    fn HasActivationBehavior(&self, document: &dom::Document, index: usize) -> bool;
    fn HandleDefaultEvent(&self, input: &AnchorInput<'_>);
}

pub struct AnchorEngine;
impl IAnchorEngine for AnchorEngine {
    fn HasActivationBehavior(&self, document: &dom::Document, index: usize) -> bool {
        let node = document.Node(index);
        (node.IsHTMLElement("a") || node.IsHTMLElement("area"))
            && node.FindAttribute("href").is_some()
    }
    fn HandleDefaultEvent(&self, input: &AnchorInput<'_>) {
        element::HTMLAnchorElementBase::new(input).DefaultEventHandler(input);
    }
}
