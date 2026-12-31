//! HTMLSummaryElement default actions on the live DOM and dispatch turn.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! core/html/html_summary_element.cc:161-173,188-204.
use super::{keyboard, DefaultEvent, DefaultEventHandler, ReadNode};
use crate::activation::{
    ISummaryActivationFrame, KeyboardActivationTarget, SummaryActivationEvent,
    SummaryActivationInput, SummaryTarget,
};
use dom::dom_mutation::{DOMMutation, DOMMutationType};

impl DefaultEventHandler<'_> {
    pub(super) fn HandleSummary(&self, summary: u64, event: &DefaultEvent<'_>) -> bool {
        let kind = if event.IsType("DOMActivate") {
            SummaryActivationEvent::DOMActivate {
                raw_target: event.RawTargetNodeId(),
            }
        } else if event.IsKeyboardEvent() {
            SummaryActivationEvent::Keyboard
        } else {
            return false;
        };
        let Some(engine) = self.context.host.ActivationEngine() else {
            return false;
        };
        let handled = engine.HandleSummary(&SummaryActivationInput {
            summary,
            event: kind,
            frame: &SummaryFrame {
                handler: self,
                summary,
                event: *event,
            },
        });
        // Space keydown matches without marking the event default-handled.
        // The keyboard child owns that distinction for all keyboard events.
        if handled && matches!(kind, SummaryActivationEvent::DOMActivate { .. }) {
            event.SetDefaultHandled();
        }
        handled
    }
}

struct SummaryFrame<'a, 'b> {
    handler: &'a DefaultEventHandler<'b>,
    summary: u64,
    event: DefaultEvent<'a>,
}

impl ISummaryActivationFrame for SummaryFrame<'_, '_> {
    fn IsMainSummary(&self) -> bool {
        ReadNode(&self.handler.context.document, self.summary, |d, _, i| {
            d.IsDetailsMainSummary(i)
        })
        .unwrap_or(false)
    }

    fn ClassifyTarget(&self, node: u64) -> SummaryTarget {
        ReadNode(&self.handler.context.document, node, |d, n, i| {
            if n.Type() != dom::persistent_document::DOMNodeType::kElement {
                return SummaryTarget::NonElement;
            }
            if d.IsFormControlElement(i)
                || d.OwnerShadowHost(i)
                    .is_some_and(|host| d.IsFormControlElement(host))
            {
                SummaryTarget::FormControlOrShadowContent
            } else {
                SummaryTarget::Element
            }
        })
        .unwrap_or(SummaryTarget::NonElement)
    }

    fn HasActivationBehavior(&self, node: u64) -> bool {
        self.handler.HasActivationBehavior(node)
    }

    fn ParentOrShadowHost(&self, node: u64) -> Option<u64> {
        ReadNode(&self.handler.context.document, node, |d, n, i| {
            n.Parent()
                .or_else(|| d.OwnerShadowHost(i))
                .map(|parent| d.Node(parent).Id())
        })
        .flatten()
    }

    fn HandleKeyboardActivation(&self) -> bool {
        keyboard::HandleKey(
            &self.handler.context,
            self.summary,
            KeyboardActivationTarget::Summary,
            &self.event,
        )
    }

    // HTMLDetailsElement::ToggleOpen (html_details_element.cc:271-273).
    // Resolve the owner and read open after the injected policy returns.
    fn ToggleOpen(&self) {
        let context = &self.handler.context;
        let Some((details, open)) = ReadNode(&context.document, self.summary, |d, n, i| {
            let details = n
                .Parent()
                .filter(|&id| d.Node(id).IsHTMLElement("details"))
                .or_else(|| {
                    d.OwnerShadowHost(i)
                        .filter(|&id| d.Node(id).IsHTMLElement("details"))
                })?;
            let node = d.Node(details);
            Some((node.Id(), node.FindAttribute("open").is_some()))
        })
        .flatten() else {
            return;
        };
        (context.emit_mutation)(&DOMMutation {
            mutation_type: if open {
                DOMMutationType::kRemoveAttribute
            } else {
                DOMMutationType::kSetAttribute
            },
            target_node_id: details,
            name: "open".into(),
            ..Default::default()
        });
    }
}
