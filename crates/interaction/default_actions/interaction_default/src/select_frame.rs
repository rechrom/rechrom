//! Default-action effects lent to the selected control engine for this call.
use crate::default_actions_unit::{
    input_types::{FormOwner, SubmitImplicitly},
    DefaultEvent, InputTypeContext,
};
use interaction_event_dispatch::core::dom::events::event::EventRef;
use select_control::{
    ControlKeyEvent, ISelectControlFrame, ISelectPickerHost, SelectControlEvent,
    SelectControlInput, SelectMouseEvent,
};
use std::rc::Rc;

impl InputTypeContext<'_> {
    pub fn SaveSelect(&self, node: u64) -> crate::form_history::StateVector {
        self.SelectControlEngine().map_or_else(Vec::new, |engine| {
            engine.SaveFormControlState(&self.SelectInput(node))
        })
    }

    pub fn RestoreSelect(&self, node: u64, state: &[crate::form_history::StateString]) {
        if let Some(engine) = self.SelectControlEngine() {
            engine.RestoreFormControlState(&self.SelectInput(node), state);
        }
    }

    pub fn SelectInput(&self, node: u64) -> SelectControlInput<'_> {
        let preferences = self.default_action_state.input_preferences.get();
        SelectControlInput {
            node,
            document: &self.document,
            state: &self.default_action_state.select_controls,
            frame: self,
            autoscroll: self.host.as_ref(),
            open_select_with_arrows: preferences.open_select_with_arrows,
            meta_accelerator: preferences.keyboard.meta_accelerator,
            use_touch_select_menu: preferences.use_touch_select_menu,
        }
    }
}

// The installed popup engine owns both the popover stack and CloseWatcher.
// This turn lends it the current document through the dispatcher.
impl ISelectPickerHost for InputTypeContext<'_> {
    fn SetMouseFocusType(&self) {
        use crate::public::mojom::input::focus_type::FocusType;
        self.document
            .borrow_mut()
            .GetDocumentMut()
            .SetLastFocusType(FocusType::kMouse);
    }
    fn ShowPickerPopover(&self, picker: u64, select: u64) {
        self.host
            .DispatchPopupInput(crate::popup::PopupInput::ShowSelectPicker { picker, select });
    }
    fn HidePickerPopover(&self, picker: u64, normal: bool) {
        self.host
            .DispatchPopupInput(crate::popup::PopupInput::HideSelectPicker { picker, normal });
    }
}

impl ISelectControlFrame for InputTypeContext<'_> {
    fn EmitMutation(&self, mutation: &dom::dom_mutation::DOMMutation) {
        (self.emit_mutation)(mutation);
    }
    fn EmitOutput(&self, effect: interaction_output::ChromeEffect) {
        InputTypeContext::EmitOutput(self, effect);
    }
    fn DispatchInputEvent(&self, node: u64) {
        InputTypeContext::DispatchInputEvent(self, node);
    }
    fn DispatchChangeEvent(&self, node: u64) {
        InputTypeContext::DispatchChangeEvent(self, node);
    }
    fn FocusWithScriptTrigger(&self, option: u64) {
        InputTypeContext::FocusWithScriptTrigger(self, option);
    }
    fn SubmitImplicitly(&self, node: u64) {
        if let Some(form) = FormOwner(self, node) {
            SubmitImplicitly(self, form, None, false);
        }
    }
    fn SetMultiSelectFocused(&self, option: u64, focused: bool) {
        let Some(option) = self.Element(option) else {
            return;
        };
        let mut state = self.interaction_state.borrow_mut();
        if focused {
            state.multi_select_focused_option = Some(option);
        } else if state.multi_select_focused_option == Some(option) {
            state.multi_select_focused_option = None;
        }
    }
    /// select_->Focus with FocusTrigger::kUserGesture
    /// (select_type.cc:487-490 for a mouse press, 577 for a key and 1358 for a list box).
    fn OptionIsFocusable(&self, node: u64) -> bool {
        self.host.ElementIsFocusable(node)
    }
    fn FocusForSelect(&self, node: u64, mouse: bool) {
        use crate::core::dom::element::SelectionBehaviorOnFocus;
        use crate::core::dom::focus_params::{FocusParams, FocusTrigger};
        use crate::core::html::focus_options::FocusOptions;
        use crate::public::mojom::input::focus_type::FocusType;
        let params = if mouse {
            FocusParams::new(
                SelectionBehaviorOnFocus::kRestore,
                FocusType::kMouse,
                None,
                Rc::new(FocusOptions::default()),
                FocusTrigger::kUserGesture,
            )
        } else {
            FocusParams::WithTrigger(FocusTrigger::kUserGesture)
        };
        self.host.FocusWithParams(node, &params);
    }
    /// EventHandler::HandleTargetedMouseEvent(owner, event, type) of
    /// InternalPopupMenu::SetValueAndClosePopup (internal_popup_menu.cc:
    /// 646-669): a trusted, bubbling mouse event at the select.
    fn DispatchPopupMouseEvent(&self, node: u64, kind: &str) {
        use interaction_event_dispatch::core::events::mouse_event::{
            MenuSourceType, MouseCoordinateContext, MouseEvent, MouseEventInit, SyntheticEventType,
        };
        let mut init = MouseEventInit::default();
        {
            let ui = &mut init.event_modifier_init.ui_event_init;
            ui.event_init.bubbles = true;
            ui.event_init.cancelable = true;
            ui.event_init.composed = true;
            if kind == "click" {
                ui.detail = 1;
            }
        }
        // DirectDispatchMousePointerEvent passes no pointer override.
        // MouseEventManager::DispatchMouseEvent (mouse_event_manager.cc:
        // 232-246 and .h:55-65) still constructs a PointerEvent for click.
        if kind == "click" {
            use interaction_event_dispatch::core::events::{
                pointer_event::{PointerEvent, PointerEventInit},
                pointer_event_factory::PointerEventFactory,
            };
            let event = PointerEvent::new(
                kind,
                &PointerEventInit {
                    mouse_event_init: init,
                    pointer_id: Some(PointerEventFactory::kInvalidId),
                    pointer_type: Some(String::new()),
                    ..Default::default()
                },
                self.clock.Now(),
                SyntheticEventType::kRealOrIndistinguishable,
                MenuSourceType::kNone,
                false,
                MouseCoordinateContext::default(),
            );
            self.DispatchEvent(node, EventRef::new(event));
            return;
        }
        let event = MouseEvent::new(
            kind,
            &init,
            self.clock.Now(),
            SyntheticEventType::kRealOrIndistinguishable,
            MenuSourceType::kNone,
            None,
            MouseCoordinateContext::default(),
        );
        self.DispatchEvent(node, EventRef::new(event));
    }
}

pub fn SelectDefaultEventHandler(c: &InputTypeContext<'_>, node: u64, event: &DefaultEvent<'_>) {
    let Some(engine) = c.SelectControlEngine() else {
        return;
    };
    let key;
    let input = if event.IsType("gesturetap") && event.Native().borrow().IsGestureEvent() {
        SelectControlEvent::GestureTap {
            target: event.RawTargetNodeId(),
            shift: event.Modifiers().shift,
        }
    } else if event.IsType("mousedown") && event.Button() == Some(0) {
        let (from_touch, location) = {
            let native = event.Native().borrow();
            let Some(mouse) = native.AsMouseEvent() else {
                return;
            };
            let point = mouse.AbsoluteLocation();
            (mouse.FromTouch(), (point.x(), point.y()))
        };
        let modifiers = event.Modifiers();
        SelectControlEvent::Mouse(SelectMouseEvent::Down {
            target: event.RawTargetNodeId(),
            shift: modifiers.shift,
            accelerator: if c
                .default_action_state
                .input_preferences
                .get()
                .keyboard
                .meta_accelerator
            {
                modifiers.meta
            } else {
                modifiers.control
            },
            from_touch,
            location,
        })
    } else if event.IsType("mousemove")
        && event.Button() == Some(0)
        && event.Native().borrow().AsMouseEvent().is_some_and(|mouse| {
            // A move can carry kNoButton as its changed button while the
            // primary button remains down in WebMouseEvent's modifiers.
            mouse.buttons() & 1 != 0 || (mouse.ButtonDown() && mouse.RawButton() == 0)
        })
    {
        SelectControlEvent::Mouse(SelectMouseEvent::Drag {
            target: event.RawTargetNodeId(),
        })
    } else if event.IsType("mouseup") && event.Button() == Some(0) {
        SelectControlEvent::Mouse(SelectMouseEvent::Up)
    } else if event.IsType("keydown") || event.IsType("keypress") {
        let modifiers = event.Modifiers();
        key = ControlKeyEvent {
            kind: event.TypeName(),
            keyboard: true,
            key: event.Key(),
            key_code: event.KeyCode() as i32,
            char_code: event.CharCode() as i32,
            repeat: event.Repeat(),
            platform_time_us: event
                .Native()
                .borrow()
                .BaseEvent()
                .PlatformTimeStamp()
                .ToInternalValue(),
            shift: modifiers.shift,
            ctrl: modifiers.control,
            alt: modifiers.alt,
            meta: modifiers.meta,
            modifiers: i32::from(modifiers.shift)
                | i32::from(modifiers.control) << 1
                | i32::from(modifiers.alt) << 2
                | i32::from(modifiers.meta) << 3,
        };
        SelectControlEvent::Keyboard(&key)
    } else {
        SelectControlEvent::Other
    };
    if engine.HandleEvent(&c.SelectInput(node), input) {
        event.SetDefaultHandled();
    }
}

pub fn SelectPopupMenuDidClose(
    c: &InputTypeContext<'_>,
    node: u64,
    close: interaction_output::core::page::popup_menu::PopupMenuClose,
) {
    if let Some(engine) = c.SelectControlEngine() {
        engine.PopupDidClose(&c.SelectInput(node), close);
    }
}

pub fn SelectAllSelectControl(c: &InputTypeContext<'_>, node: u64) -> bool {
    c
        .SelectControlEngine()
        .is_some_and(|engine| engine.SelectAll(&c.SelectInput(node)))
}

pub fn RefreshSelectTextStyleAndContent(c: &InputTypeContext<'_>, node: u64) {
    if let Some(engine) = c.SelectControlEngine() {
        engine.RefreshTextStyleAndContent(&c.SelectInput(node));
    }
}

pub fn SelectFinishedParsingChildren(c: &InputTypeContext<'_>, node: u64) {
    if let Some(engine) = c.SelectControlEngine() {
        engine.FinishParsingChildren(&c.SelectInput(node));
    }
}

pub fn ResetSelectControl(c: &InputTypeContext<'_>, node: u64) {
    if let Some(engine) = c.SelectControlEngine() {
        engine.Reset(&c.SelectInput(node));
    }
}

pub fn StopSelectControlAutoscroll(c: &InputTypeContext<'_>, node: u64) {
    if let Some(engine) = c.SelectControlEngine() {
        engine.StopAutoscroll(&c.SelectInput(node));
    }
}

// html_option_element.cc:716-850. Release the native event and document
// borrows before a selection can synchronously dispatch input and change.
pub(crate) fn OptionDefaultEventHandler(
    c: &InputTypeContext<'_>,
    option: u64,
    event: &DefaultEvent<'_>,
) {
    use select_control::OptionEvent;
    let Some(engine) = c.SelectControlEngine() else {
        return;
    };
    let key;
    let action = if event.IsType("click") {
        OptionEvent::Click
    } else if event.IsType("mousedown") && event.Button().is_some() {
        OptionEvent::MouseDown
    } else if event.IsType("mouseup") && event.Button() == Some(0) {
        let native = event.Native().borrow();
        let Some(mouse) = native.AsMouseEvent() else {
            return;
        };
        let point = mouse.AbsoluteLocation();
        OptionEvent::MouseUp((point.x(), point.y()))
    } else if event.IsType("keydown") && !event.Repeat() {
        let modifiers = event.Modifiers();
        if modifiers.control || modifiers.alt || modifiers.meta {
            return;
        }
        key = event.Key();
        OptionEvent::KeyDown {
            key: &key,
            shift: modifiers.shift,
        }
    } else {
        return;
    };
    let select = {
        let owner = c.document.borrow();
        let d = owner.GetDocument();
        let Some(index) = d.FindNodeById(option).and_then(|i| d.OptionOwnerSelect(i)) else {
            return;
        };
        d.Node(index).Id()
    };
    if engine.HandleEvent(
        &c.SelectInput(select),
        SelectControlEvent::Option {
            option,
            event: action,
        },
    ) {
        event.SetDefaultHandled();
    }
}
