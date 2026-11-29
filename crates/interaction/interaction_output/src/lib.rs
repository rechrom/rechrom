//! ◆ OutputUnit: everything that leaves `InteractionEngine`
//! (`crates/interaction/README.md`, "Units"). It holds the Page-level
//! ChromeClient state Blink keeps on the engine side and delivers each
//! output to the host the moment it is emitted, in emission order.

#![allow(non_snake_case)]

pub mod core;

pub use core::page::chrome_client::{ChromeClient, ChromeEffect, MouseOverFacts};

use std::{cell::RefCell, rc::Rc};

/// The host side of the ChromeClient effects (Blink's ChromeClientImpl).
pub type ChromeEffectSink = Rc<dyn Fn(ChromeEffect)>;

/// ◆ OutputUnit. One per Page, owned by `InteractionEngine`.
#[derive(Default)]
pub struct OutputUnit {
    chrome: ChromeClient,
    sink: RefCell<Option<ChromeEffectSink>>,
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
