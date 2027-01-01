//! Document-owned Node defaults. An event turn asks for an action, then
//! releases the event and DOM reads before dispatching a nested event.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15, core/dom/node.cc:3420-3426
//! and core/html/forms/text_control_inner_elements.cc:97-106.
use crate::DOM;
use std::{cell::RefCell, rc::Rc};

pub enum DocumentDefaultAction {
    Activate,
    RedispatchAt(u64),
}

pub trait IDocumentDefaultActionEngine: 'static {
    fn Action(
        &self,
        document: &RefCell<DOM>,
        node: u64,
        kind: &str,
        target: Option<u64>,
    ) -> Option<DocumentDefaultAction>;
}

/// A Document installs its defaults once, before any of its listeners run.
pub trait DocumentDefaultActionRegistry {
    fn RegisterDocumentActions(&mut self, actions: Rc<dyn IDocumentDefaultActionEngine>);
}

pub struct NodeDefaultActionEngine;
impl IDocumentDefaultActionEngine for NodeDefaultActionEngine {
    fn Action(
        &self,
        document: &RefCell<DOM>,
        node: u64,
        kind: &str,
        target: Option<u64>,
    ) -> Option<DocumentDefaultAction> {
        match kind {
            "click" if target == Some(node) => Some(DocumentDefaultAction::Activate),
            // The non-composed event stops at the UA shadow root. Deliver
            // the same event to the text control that owns the inner editor.
            "scroll" | "scrollend" => {
                let owner = document.borrow();
                let tree = owner.GetDocument();
                let host = tree.TextControlInnerEditorHost(tree.FindNodeById(node)?)?;
                Some(DocumentDefaultAction::RedispatchAt(tree.Node(host).Id()))
            }
            _ => None,
        }
    }
}
