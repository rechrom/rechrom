//! Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
//! Source: core/frame/web_frame_widget_impl.h:1316-1324;
//! core/frame/web_frame_widget_impl.cc:1061-1150,1419-1470,5626-5629.
//! The retained suppression bit belongs to the widget, while frame selection,
//! popup forwarding, plugins and EventHandler remain their existing owners.
use interaction_event_dispatch::public::platform::web_input_event_result::WebInputEventResult;
use interaction_input::public::common::input::{
    web_input_event::{Type, WebInputEvent},
    web_keyboard_event::WebKeyboardEvent,
};
use std::cell::Cell;

use interaction_input::host::input_preferences::InputPreferences;

#[derive(Default)]
pub struct WidgetKeyboardState {
    suppress_next_keypress_event: Cell<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FocusedPluginKeyboardState {
    NotEmbeddedObject,
    EmbeddedObject {
        supports_keyboard_focus: Option<bool>,
    },
}

// Kept: upward facet (WebFrameWidgetImpl -> the facade's frame binding). The one facet of its implementing type.
pub trait WidgetKeyboardContext {
    type Frame;
    type Error;
    fn HandlePopupKeyEvent(
        &self,
        event: &WebKeyboardEvent,
    ) -> Result<Option<WebInputEventResult>, Self::Error>;
    fn PagePopupCopyPasteEnabled(&self) -> bool;
    fn FocusedCoreFrame(&self) -> Result<Option<Self::Frame>, Self::Error>;
    fn HasLocalRoot(&self) -> bool;
    fn KeyEvent(&self, frame: &Self::Frame, event: &WebKeyboardEvent) -> WebInputEventResult;
    fn HandleAccessKey(&self, frame: &Self::Frame, event: &WebKeyboardEvent) -> bool;
    fn FocusedPluginKeyboardState(&self) -> Result<FocusedPluginKeyboardState, Self::Error>;
    fn SendKeyboardContextMenu(&self) -> Result<(), Self::Error>;
}

impl WidgetKeyboardState {
    pub fn HandleKeyEvent<C: WidgetKeyboardContext>(
        &self,
        context: &C,
        preferences: &InputPreferences,
        event: &WebKeyboardEvent,
    ) -> Result<WebInputEventResult, C::Error> {
        debug_assert!(matches!(
            event.GetType(),
            Type::kRawKeyDown | Type::kKeyDown | Type::kKeyUp
        ));
        self.suppress_next_keypress_event.set(false);
        if let Some(result) = context.HandlePopupKeyEvent(event)? {
            if event.GetType() == Type::kRawKeyDown {
                self.suppress_next_keypress_event.set(true);
            }
            return Ok(if context.PagePopupCopyPasteEnabled() {
                result
            } else {
                WebInputEventResult::kHandledSystem
            });
        }
        let Some(frame) = context.FocusedCoreFrame()? else {
            return Ok(WebInputEventResult::kNotHandled);
        };
        let result = context.KeyEvent(&frame, event);
        if !context.HasLocalRoot() {
            return Ok(result);
        }
        if result != WebInputEventResult::kNotHandled {
            if event.GetType() == Type::kRawKeyDown {
                match context.FocusedPluginKeyboardState()? {
                    FocusedPluginKeyboardState::NotEmbeddedObject => {
                        self.suppress_next_keypress_event.set(true)
                    }
                    FocusedPluginKeyboardState::EmbeddedObject {
                        supports_keyboard_focus,
                    } => {
                        if event.windows_key_code == 0x09 && supports_keyboard_focus == Some(true) {
                            self.suppress_next_keypress_event.set(true);
                        }
                    }
                }
            }
            return Ok(result);
        }
        let menu_type = if preferences.menu_key_on_key_up {
            Type::kKeyUp
        } else {
            Type::kRawKeyDown
        };
        let modifiers = event.GetModifiers() & WebInputEvent::kInputModifiers;
        let menu_key = modifiers == 0 && event.windows_key_code == 0x5d;
        let shift_f10 = preferences.shift_f10_context_menu
            && modifiers == WebInputEvent::kShiftKey
            && event.windows_key_code == 0x79;
        if (menu_key && event.GetType() == menu_type)
            || (shift_f10 && event.GetType() == Type::kRawKeyDown)
        {
            context.SendKeyboardContextMenu()?;
            return Ok(WebInputEventResult::kHandledSystem);
        }
        Ok(WebInputEventResult::kNotHandled)
    }

    pub fn HandleCharEvent<C: WidgetKeyboardContext>(
        &self,
        context: &C,
        event: &WebKeyboardEvent,
    ) -> Result<WebInputEventResult, C::Error> {
        debug_assert_eq!(event.GetType(), Type::kChar);
        let suppress = self.suppress_next_keypress_event.replace(false);
        if let Some(result) = context.HandlePopupKeyEvent(event)? {
            return Ok(result);
        }
        let Some(frame) = context.FocusedCoreFrame()? else {
            return Ok(if suppress {
                WebInputEventResult::kHandledSuppressed
            } else {
                WebInputEventResult::kNotHandled
            });
        };
        if !event.IsCharacterKey() {
            return Ok(WebInputEventResult::kHandledSuppressed);
        }
        if context.HandleAccessKey(&frame, event) {
            return Ok(WebInputEventResult::kHandledSystem);
        }
        if event.is_system_key {
            return Ok(WebInputEventResult::kNotHandled);
        }
        if suppress {
            return Ok(WebInputEventResult::kHandledSuppressed);
        }
        Ok(context.KeyEvent(&frame, event))
    }
}

// Source: web_frame_widget_impl.cc:650-750,1499-1525 (DragTargetDragEnter,
// DragTargetDragOver, DragTargetDragLeave, DragTargetDrop and
// DragTargetDragEnterOrOver): the widget hands each drag target action to
// GetPage()->GetDragController() with *local_root_->GetFrame(), whose
// EventHandler and Document the controller reaches as the frame's drop
// target (core `FrameDragTarget`) for this input's turn.
pub fn DragTarget<'scope>(
    turn: &dyn crate::core::input::event_handler::EventHandlerTurn<'scope>,
    local_root: &std::rc::Rc<()>,
    action: &interaction_default::core::page::drag_controller::DragTargetAction,
    event: &interaction_input::public::common::input::web_mouse_event::WebMouseEvent,
) -> Result<interaction_default::core::page::drag_controller::DragTargetOperation, &'static str> {
    use crate::core::input::mouse_drag_frame::{FrameDragTarget, FrameMouseDrag};
    let dispatcher = turn.Dispatcher(local_root);
    let handler = turn.Frame(local_root).Handler();
    let drag = dispatcher.GetPage().GetDragController();
    // The Page's DragController observes this frame's Document while it runs
    // the drop target (ExecutionContextLifecycleObserver).
    drag.SetExecutionContext(dispatcher.ExecutionContextIdentity());
    let mouse = handler.MouseEventManager();
    let target = FrameDragTarget {
        source: FrameMouseDrag::new(turn, local_root, &*dispatcher, mouse.SelectionState()),
        mouse: mouse.State().clone(),
        state: handler.DragState().clone(),
        scroll: handler.GetScrollManager().clone(),
    };
    drag.HandleTargetDrag(&target, action, event)
}

// Source: web_frame_widget_impl.cc:752-791 (DragSourceEndedAt and its
// DragSourceSystemDragEnded runner): the local root's EventHandler routes
// the completion (event_handler.cc:2477-2493), then the Page's
// DragController ends the drag.
pub fn DragSourceEndedAt<'scope>(
    turn: &dyn crate::core::input::event_handler::EventHandlerTurn<'scope>,
    local_root: &std::rc::Rc<()>,
    event: &interaction_input::public::common::input::web_mouse_event::WebMouseEvent,
    operation: interaction_event_dispatch::core::clipboard::data_transfer::DragOperation,
) {
    turn.Frame(local_root)
        .Handler()
        .DragSourceEndedAt(turn, event, operation);
    // DragSourceSystemDragEnded: GetPage()->GetDragController().DragEnded().
    turn.Dispatcher(local_root)
        .GetPage()
        .GetDragController()
        .DragEnded();
}
