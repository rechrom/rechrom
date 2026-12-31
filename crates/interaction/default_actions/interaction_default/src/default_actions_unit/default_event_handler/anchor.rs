//! Lend a live link, its event and dispatcher to the Page's anchor engine.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! Source: html_anchor_element.cc:137-206,366-430,441-531, node.cc:3407-3426.
use super::{node, DefaultEvent, InputTypeContext, ReadNode};
use crate::{AnchorInput, IAnchorActions, IAnchorEngine};

/// Activation and default dispatch consult the same installed policy.
fn Eligible(engine: &dyn IAnchorEngine, context: &InputTypeContext<'_>, node: u64) -> bool {
    ReadNode(&context.document, node, |d, _, index| {
        engine.HasActivationBehavior(d, index)
    })
    .unwrap_or(false)
}
pub(super) fn IsLink(context: &InputTypeContext<'_>, node: u64) -> bool {
    context
        .host
        .AnchorEngine()
        .is_some_and(|engine| Eligible(engine, context, node))
}

pub(super) fn HandleDefaultEvent(
    context: &InputTypeContext<'_>,
    node: u64,
    event: &DefaultEvent<'_>,
) -> bool {
    let Some(engine) = context.host.AnchorEngine() else {
        return false;
    };
    if !Eligible(engine, context, node) {
        return false;
    }
    let Some(frame) = context.anchor_navigation.as_ref() else {
        panic!("anchor default action requires its LocalFrame and LocalFrameClient");
    };
    let focused = context
        .interaction_state
        .borrow()
        .focused_element
        .is_some_and(|focused| focused.Id() == node);
    let actions = DefaultActions {
        context,
        node,
        event: *event,
    };
    engine.HandleDefaultEvent(&AnchorInput {
        node,
        document: &context.document,
        targets: &context.event_targets,
        frame,
        actions: &actions,
        event: event.Native(),
        invocation: context.script_invocation,
        focused,
        meta_accelerator: context
            .default_action_state
            .input_preferences
            .get()
            .keyboard
            .meta_accelerator,
    });
    true
}
struct DefaultActions<'a, 'scope> {
    context: &'a InputTypeContext<'scope>,
    node: u64,
    event: DefaultEvent<'a>,
}
impl IAnchorActions for DefaultActions<'_, '_> {
    fn DispatchSimulatedClick(&self) {
        self.context
            .host
            .DispatchSimulatedClick(self.node, self.event.Native());
    }
    fn BaseDefaultEventHandler(&self) {
        // Node::DefaultEventHandler only runs the click default for RawTarget.
        if self.event.IsType("click") && self.event.TargetNodeId() == self.node {
            if node::HandleClickDefaultAction(|| {
                self.context
                    .host
                    .DispatchDOMActivate(self.node, self.event.Native())
            }) {
                self.event
                    .Native()
                    .borrow_mut()
                    .BaseEventMut()
                    .SetDefaultHandled();
            }
        }
    }
    fn ServerMapPoint(&self) -> Option<(f32, f32, f32)> {
        let (target, point) = {
            let event = self.event.Native().borrow();
            let mouse = event.AsMouseEvent()?;
            (
                interaction_event_dispatch::core::dom::events::node_event_targets::HostTargetId(
                    &event.BaseEvent().RawTarget()?,
                )?,
                *mouse.AbsoluteLocation(),
            )
        };
        if !ReadNode(&self.context.document, target, |_, node, _| {
            node.IsHTMLElement("img") && node.FindAttribute("ismap").is_some()
        })
        .unwrap_or(false)
        {
            return None;
        }
        // HTMLAnchorElement::HandleClick (html_anchor_element.cc) reads the
        // image's LayoutObject after Document::UpdateStyleAndLayoutForNode,
        // in the frame's own Document.
        let frame = self.context.frame_host.as_ref()?;
        let _ = frame.UpdateLifecycle(
            interaction_hit_testing::frame::LifecycleTarget::StyleAndLayoutForNode(target),
        );
        frame
            .ReadView(|view| {
                view.LayoutOutput()?
                    .Node(target)?
                    .ServerMapContentPoint(&point)
            })
            .ok()
            .flatten()
    }
}
