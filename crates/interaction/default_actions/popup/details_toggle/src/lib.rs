//! HTMLDetailsElement pending toggle events for one Document.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! core/html/html_details_element.cc:58-70,156-183.
#![allow(non_snake_case)]

use dom_values::popup_types::PopupToggleEvent;
use popup_context::{PointerDomError, PopupContext, PopupTask};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DetailsOpenChange {
    pub node: u64,
    pub was_open: bool,
    pub open: bool,
    pub by_parser: bool,
}

// Kept: HTMLDetailsElement::ParseAttribute and DispatchPendingEvent.
pub trait IDetailsToggleEngine {
    fn OpenChanged(
        &self,
        frame: &PopupContext<'_>,
        change: DetailsOpenChange,
    ) -> Result<(), PointerDomError>;
    fn DispatchPending(&self, frame: &PopupContext<'_>, node: u64, by_parser: bool);
}

pub struct DetailsToggleEngine;

impl IDetailsToggleEngine for DetailsToggleEngine {
    fn OpenChanged(
        &self,
        frame: &PopupContext<'_>,
        change: DetailsOpenChange,
    ) -> Result<(), PointerDomError> {
        let DetailsOpenChange {
            node,
            was_open,
            open,
            by_parser,
        } = change;
        if open == was_open {
            return Ok(());
        }
        let services = frame.Services()?;
        // A replacement task carries the first old state and the latest
        // new state, even when several writes leave the element unchanged.
        let previous = frame.Write(|d| {
            let data = d.PopupLifecycleStateMut().details.entry(node).or_default();
            let old_open = data
                .pending_toggle_event
                .map_or(was_open, |event| event.old_open);
            data.pending_toggle_event = Some(PopupToggleEvent {
                old_open,
                new_open: open,
                source: None,
                composed: false,
            });
            data.pending_event_task.take()
        });
        if let Some(task) = previous {
            services.CancelTask(task);
        }
        let task = services.PostTask(0.0, PopupTask::DetailsToggle { node, by_parser });
        frame.Write(|d| {
            d.PopupLifecycleStateMut()
                .details
                .entry(node)
                .or_default()
                .pending_event_task = Some(task);
        });
        Ok(())
    }

    fn DispatchPending(&self, frame: &PopupContext<'_>, node: u64, by_parser: bool) {
        // Remove the completed entry before calling script. A toggle listener
        // can immediately enqueue a fresh event for the same element.
        let pending = frame.Write(|d| {
            d.PopupLifecycleStateMut()
                .details
                .remove(&node)?
                .pending_toggle_event
        });
        let Some(pending) = pending else {
            return;
        };
        if by_parser {
            frame.Write(|d| d.SetDetailsToggleDuringParsing(true));
        }
        frame.Toggle(
            node,
            "toggle",
            pending.old_open,
            pending.new_open,
            None,
            false,
        );
        if by_parser {
            frame.Write(|d| d.SetDetailsToggleDuringParsing(false));
        }
    }
}
