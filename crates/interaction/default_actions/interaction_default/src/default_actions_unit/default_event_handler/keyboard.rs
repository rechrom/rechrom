//! Live frame operations for keyboard activation of controls and summaries.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! core/html/html_element.cc:4210-4240 and forms/radio_input_type.cc:104-193.
use super::{DefaultEvent, HTMLInputElement, InputTypeContext, ReadNode};
use crate::activation::{
    ActivationKey, IKeyboardActivationFrame, IRadioNavigationFrame, KeyboardActivationEvent,
    KeyboardActivationInput, KeyboardActivationResult, KeyboardActivationTarget, RadioArrow,
};

// Decode only the keys consumed here. Release the native borrow before
// calling an installed policy, which may dispatch another event.
fn KeyEvent(event: &DefaultEvent<'_>) -> Option<KeyboardActivationEvent> {
    let owner = event.Native().borrow();
    let keyboard = owner.AsKeyboardEvent()?;
    let key = match keyboard.key() {
        " " => ActivationKey::Space,
        "Enter" => ActivationKey::Enter,
        "ArrowUp" => ActivationKey::Arrow(RadioArrow::Up),
        "ArrowDown" => ActivationKey::Arrow(RadioArrow::Down),
        "ArrowLeft" => ActivationKey::Arrow(RadioArrow::Left),
        "ArrowRight" => ActivationKey::Arrow(RadioArrow::Right),
        _ => ActivationKey::Other,
    };
    Some(match owner.BaseEvent().r#type() {
        "keydown" => {
            let modifiers = event.Modifiers();
            KeyboardActivationEvent::Down {
                key,
                ctrl_alt_meta: modifiers.control || modifiers.meta || modifiers.alt,
            }
        }
        "keypress" => KeyboardActivationEvent::Press {
            key,
            char_code: keyboard.charCode(),
        },
        "keyup" => KeyboardActivationEvent::Up { key },
        _ => return None,
    })
}

pub(crate) fn HandleInput(
    element: &HTMLInputElement<'_>,
    target: KeyboardActivationTarget,
    event: &DefaultEvent<'_>,
) {
    HandleKey(element.Context(), element.NodeId(), target, event);
}

pub(super) fn HandleKey(
    context: &InputTypeContext<'_>,
    node: u64,
    target: KeyboardActivationTarget,
    event: &DefaultEvent<'_>,
) -> bool {
    let Some(key) = KeyEvent(event) else {
        return false;
    };
    let Some(engine) = context.host.ActivationEngine() else {
        return false;
    };
    let result = engine.HandleKey(&KeyboardActivationInput {
        node,
        target,
        event: key,
        frame: &KeyboardFrame {
            context,
            node,
            event: *event,
        },
    });
    if result == KeyboardActivationResult::Handled {
        event.SetDefaultHandled();
    }
    result != KeyboardActivationResult::Ignored
}

struct KeyboardFrame<'a, 'b> {
    context: &'a InputTypeContext<'b>,
    node: u64,
    event: DefaultEvent<'a>,
}

impl IKeyboardActivationFrame for KeyboardFrame<'_, '_> {
    fn HasLayoutObject(&self) -> bool {
        // Native input turns may have no prepared editing geometry. Consult
        // the resident layout tree before rejecting a rendered radio.
        self.context.host.HasLayoutObject(self.node)
            || self.context.frame_host.as_ref().is_some_and(|frame| {
                frame
                    .ReadView(|view| {
                        view.LayoutOutput()
                            .is_some_and(|out| out.Node(self.node).is_some())
                    })
                    .unwrap_or(false)
            })
    }

    // Element::SetActive (element.cc:13146-13193). The element's own flag
    // survives pointer hover recomputation between keydown and keyup.
    fn SetActive(&self, active: bool) {
        let mut owner = self.context.document.borrow_mut();
        let d = owner.GetDocumentMut();
        if let Some(i) = d.FindNodeById(self.node) {
            d.SetElementActive(i, active);
        }
    }

    fn IsActive(&self) -> bool {
        ReadNode(&self.context.document, self.node, |d, _, i| {
            d.IsElementActive(i)
        })
        .unwrap_or(false)
    }

    fn Checked(&self) -> bool {
        ReadNode(&self.context.document, self.node, |d, _, i| {
            d.ControlChecked(i)
        })
        .unwrap_or(false)
    }

    fn FocusRadio(&self, node: u64) {
        use crate::core::dom::element::SelectionBehaviorOnFocus;
        use crate::core::dom::focus_params::FocusParams;
        use crate::public::mojom::input::focus_type::FocusType;
        self.context.host.FocusWithParams(
            node,
            &FocusParams {
                selection_behavior: SelectionBehaviorOnFocus::kRestore,
                r#type: FocusType::kNone,
                ..Default::default()
            },
        );
    }

    fn DispatchSimulatedClick(&self, node: u64) {
        self.context
            .host
            .DispatchSimulatedClick(node, self.event.Native());
    }
}

impl IRadioNavigationFrame for KeyboardFrame<'_, '_> {
    fn IsRightToLeft(&self) -> bool {
        ReadNode(&self.context.document, self.node, |d, _, i| {
            d.ResolvedStyleFor(i)
                .and_then(|style| style.ComputedStyle())
                .is_some_and(|style| style.Direction() == foundation::TextDirection::kRtl)
        })
        .unwrap_or(false)
    }

    fn UpdateStyleAndLayout(&self) {
        if let Some(frame) = &self.context.frame_host {
            let _ = frame
                .UpdateLifecycle(interaction_hit_testing::frame::LifecycleTarget::StyleAndLayout);
        }
    }

    // RadioInputType::NextRadioButtonInGroup (radio_input_type.cc:321-338).
    // Walk inputs in DOM order. The membership hash table has no such order.
    fn NextRadioInGroup(&self, current: u64, forward: bool) -> Option<u64> {
        let owner = self.context.document.borrow();
        let d = owner.GetDocument();
        let origin = d.FindNodeById(self.node)?;
        let form = d.FormOwner(origin);
        let root = d.TreeScopeRoot(origin);
        let name = |i| {
            d.Node(i)
                .FindAttribute("name")
                .map_or("", |a| a.value.as_str())
        };
        let group = name(origin);
        let mut i = d.FindNodeById(current)?;
        while let Some(id) = d.NextRadioTraversalInput(i, form, Some(root), forward) {
            i = d.FindNodeById(id)?;
            if d.InputType(i) == Some(dom::DOMInputType::kRadio)
                && d.FormOwner(i) == form
                && d.TreeScopeRoot(i) == root
                && name(i) == group
            {
                return Some(id);
            }
        }
        None
    }

    fn IsFocusable(&self, node: u64) -> bool {
        self.context.host.ElementIsFocusable(node)
    }
}
