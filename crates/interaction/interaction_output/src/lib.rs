//! ◆ OutputUnit: everything that leaves `InteractionEngine`
//! (`crates/interaction/README.md`, "Units"). It holds the Page-level
//! ChromeClient state Blink keeps on the engine side and delivers each
//! output to the host the moment it is emitted, in emission order.

#![allow(non_snake_case)]

pub mod core;

pub use core::page::chrome_client::{
    ChromeClient, ChromeEffect, ControlAccessibilityNotification, MouseOverFacts,
};

use std::{cell::RefCell, rc::Rc};

/// The host side of the ChromeClient effects (Blink's ChromeClientImpl).
pub type ChromeEffectSink = Rc<dyn Fn(ChromeEffect)>;

/// ◆ OutputUnit. One per Page, owned by `InteractionEngine`.
#[derive(Default)]
pub struct OutputUnit {
    chrome: Rc<ChromeClient>,
    sink: Rc<RefCell<Option<ChromeEffectSink>>>,
}

/// A frame's handle on the OutputUnit: the frame's units emit their outputs
/// through it, to the same embedder sink and in emission order, and reach
/// the Page's one ChromeClient (its tooltip state). It holds no output
/// across a call.
#[derive(Clone)]
pub struct OutputEmitter {
    sink: Rc<RefCell<Option<ChromeEffectSink>>>,
    chrome: Rc<ChromeClient>,
}

impl OutputEmitter {
    pub fn Emit(&self, effect: ChromeEffect) {
        let sink = self.sink.borrow().clone();
        if let Some(sink) = sink {
            sink(effect);
        }
    }

    /// ChromeClient::MouseDidMoveOverElement (chrome_client.cc:158-176)
    /// from a frame's EventHandler.
    pub fn MouseDidMoveOverElement(&self, frame: u64, facts: MouseOverFacts) {
        for effect in self.chrome.MouseDidMoveOverElement(frame, facts) {
            self.Emit(effect);
        }
    }

    /// ChromeClient::ClearToolTip (chrome_client.cc:235-240) from a frame's
    /// EventHandler.
    pub fn ClearToolTip(&self, frame: u64) {
        self.Emit(ChromeClient::ClearToolTip(frame));
    }
}

impl OutputUnit {
    /// The embedder installs its ChromeClientImpl side once, when the Page
    /// binds its client.
    pub fn SetChromeEffectSink(&self, sink: ChromeEffectSink) {
        *self.sink.borrow_mut() = Some(sink);
    }

    /// ChromeClient::MouseDidMoveOverElement (chrome_client.cc:158-176).
    pub fn MouseDidMoveOverElement(&self, frame: u64, facts: MouseOverFacts) {
        let effects = self.chrome.MouseDidMoveOverElement(frame, facts);
        self.Emit(effects);
    }

    /// ChromeClient::ClearToolTip (chrome_client.cc:235-240).
    pub fn ClearToolTip(&self, frame: u64) {
        self.Emit([ChromeClient::ClearToolTip(frame)]);
    }

    /// The handle a frame's units emit through (given to each frame as it
    /// attaches).
    pub fn Emitter(&self) -> OutputEmitter {
        OutputEmitter {
            sink: self.sink.clone(),
            chrome: self.chrome.clone(),
        }
    }

    /// An effect the engine side forwards unchanged (pointer-down and
    /// mouse-down notices for the embedder's autofill and replay clients).
    pub fn EmitChromeEffect(&self, effect: ChromeEffect) {
        self.Emit([effect]);
    }

    fn Emit(&self, effects: impl IntoIterator<Item = ChromeEffect>) {
        let sink = self.sink.borrow().clone();
        let Some(sink) = sink else {
            return;
        };
        for effect in effects {
            sink(effect);
        }
    }
}
