//! Attach one form history controller to each Document. Navigation reads
//! control values lazily and restores matching controls in document order.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/html/forms/form_controller.{h,cc}
#![allow(non_snake_case)]

mod control;
mod controller;
mod document;
mod files;
mod state;

pub use state::GetReferencedFilePaths;
pub use state::{StateString, StateVector};
use std::{cell::RefCell, rc::Rc};

pub type FormStateTaskRunner = Rc<dyn Fn(Box<dyn FnOnce()>)>;

// Kept: Blink FormController retains its Document. SelectType, temporal
// editors, mutation delivery and EventQueueScope belong to the live frame.
pub trait IFormHistoryFrame {
    fn Document(&self) -> &Rc<RefCell<dom::DOM>>;
    fn SaveSelect(&self, node: u64) -> StateVector;
    fn RestoreSelect(&self, node: u64, state: &[StateString]);
    fn SaveTemporal(&self, node: u64) -> Option<StateVector>;
    fn RestoreTemporal(&self, node: u64, state: &[StateString]) -> bool;
    fn SetChecked(&self, node: u64, checked: bool);
    fn SetValue(&self, node: u64, value: StateString);
    fn WithEventQueue(&self, restore: &mut dyn FnMut());
}

// Kept: Document::GetFormController is also the recipient of the frame's
// task runner when the Window is bound after document creation.
pub trait IFormHistoryController: dom::form_controller::DocumentFormController {
    fn SetTaskRunner(&self, runner: FormStateTaskRunner);
}

// Kept: one Page policy constructs a fresh FormController for every
// Document, including the scriptless path (document.cc:4785-4789).
pub trait IFormHistoryEngine {
    fn Attach(&self, frame: Rc<dyn IFormHistoryFrame>) -> Rc<dyn IFormHistoryController>;
}

pub struct FormHistoryEngine;

impl IFormHistoryEngine for FormHistoryEngine {
    fn Attach(&self, frame: Rc<dyn IFormHistoryFrame>) -> Rc<dyn IFormHistoryController> {
        document::History::new(frame)
    }
}
