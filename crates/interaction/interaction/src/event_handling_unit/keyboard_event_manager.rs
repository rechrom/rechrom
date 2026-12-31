//! Live Page assembly for Blink's retained `KeyboardEventManager`.
//!
//! Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
//! Source: third_party/blink/renderer/core/input/keyboard_event_manager.h:28-86
//! Source: third_party/blink/renderer/core/input/keyboard_event_manager.cc:203-699
//!
//! Event creation, keydown/keypress ordering, editor/default dispatch, focus
//! navigation and scroll completion stay in the translated manager. These
//! projections retain canonical DOM/EventTarget owners and borrow live facts
//! for each operation. No DOM borrow survives dispatch, focus or host callbacks.

use std::{cell::RefCell, rc::Rc};
use crate::engine::components::{DispatchContext, PopupInput};

pub(crate) mod caps_lock;
pub use caps_lock::UpdatePasswordCapsLockIndicator;

use interaction_event_dispatch::core::{
    dom::events::{
        event::{EventRef, EventTargetRef},
        event_dispatch_result::DispatchEventResult,
        simulated_click_options::SimulatedClickCreationScope,
    },
    events::{
        keyboard_event::{KeyboardEventRef, KeycodeConverter},
        ui_event::InputDeviceCapabilitiesRef,
    },
};
use interaction_scrolling::core::input::scroll_manager::{ScrollManager, ScrollNodeRef};

use crate::{
    interaction_contract::{InteractionDocument, ReadNode},
    event_dispatch_unit::dispatcher::EventDispatcher,
    scroll::core::frame::local_frame_scroll::LocalFrameScrollOwners,
};
use crate::event_handling_unit::event_handler_binding::BindingRegistry;
use crate::core::input::event_handler_managers::KeyboardEventManagerFrame;
use crate::core::input::keyboard_event_manager::{
    KeyboardDocument, KeyboardDocumentServices, KeyboardScrollNodes,
};

/// Assembly ports retain the existing frame/editor/page controllers. A frame's
/// `GetDocument` must resolve its current document after every synchronous
/// callback; its editor and page ports invoke their source owners immediately.
/// In particular, the compatibility text editor is not a replacement for
/// `Editor::HandleKeyboardEvent` or SpatialNavigationController.
pub use crate::core::input::keyboard_event_manager::{
    KeyboardDisplayMode, KeyboardEditor, KeyboardFrame, KeyboardPage,
};

/// Binds keyboard target identity to the same resident ScrollManager owner
/// used by wheel and logical scroll. It retains neither DOM nodes nor layout
/// cursors; each key transaction resolves the current target and LayoutObject.
pub struct PageKeyboardScrollNodesForPage {
    scroll: Rc<LocalFrameScrollOwners>,
}

impl PageKeyboardScrollNodesForPage {
    pub fn new(scroll: Rc<LocalFrameScrollOwners>) -> Rc<Self> {
        Rc::new(Self { scroll })
    }
}

impl KeyboardScrollNodes for PageKeyboardScrollNodesForPage {
    fn ScrollNode(&self, target: &EventTargetRef) -> ScrollNodeRef {
        self.scroll.KeyboardScrollNode(
            crate::event_dispatch_unit::dom_event::HostTargetId(target)
                .expect("keyboard target belongs to the current Page document"),
        )
    }
}

struct PageKeyboardDocumentServicesForDispatch<'listener, 'frame> {
    dispatcher: EventDispatcher<'listener, 'frame>,
    error: Rc<RefCell<Option<&'static str>>>,
}

impl KeyboardDocumentServices for PageKeyboardDocumentServicesForDispatch<'_, '_> {
    fn DispatchEvent(&self, target: &EventTargetRef, event: EventRef) -> DispatchEventResult {
        self.dispatcher.DispatchCanonicalKeyboardEvent(target, event).0
    }

    fn FocusAccessKey(&self, element: &EventTargetRef) {
        if let Some(focus) = self.dispatcher.InputFocus() {
            focus.FocusAccessKey(element);
        }
    }

    fn AccessKeyAction(&self, element: &EventTargetRef, scope: SimulatedClickCreationScope) {
        // Keyboard access keys use kFromUserAgent; the Page clock supplies
        // the sole required construction input when no underlying event exists.
        let _ = self.dispatcher.DispatchAccessKeyAction(element, scope);
    }

    fn HadKeyboardEventChanged(&self, target: &EventTargetRef) {
        self.dispatcher.KeyboardHadEventChanged(target)
    }

    fn FrameHasComposition(&self) -> Option<bool> {
        self.dispatcher.units.components.editing.as_ref()
            .and_then(|engine| engine.FrameHasComposition(&DispatchContext(&self.dispatcher)))
    }

    fn InputCapsLockStateMayHaveChanged(&self, element: &EventTargetRef) {
        let Some(selection) = &self.dispatcher.units.components.selection else { return };
        if let Err(error) = selection.CapsLockStateMayHaveChanged(&DispatchContext(&self.dispatcher), element) {
            self.error.borrow_mut().get_or_insert(error);
        }
    }
}

/// LocalFrame's call-scoped Editor edge. Native key-binding IDs and fallback
/// EditingBehavior commands use the existing canonical EditorCommand table.
/// Other commands continue through their existing default-action owners.
pub struct KeyboardEditContext<'listener, 'frame> {
    dispatcher: EventDispatcher<'listener, 'frame>,
    /// The member's pending edit commands of the current KeyEvent.
    edit_commands: PendingEditCommands,
    error: Rc<RefCell<Option<&'static str>>>,
}
impl KeyboardEditContext<'_, '_> {
    pub fn Document(&self) -> &InteractionDocument {
        &self.dispatcher.document
    }

    /// Move the current widget commands out before a listener can reenter.
    pub fn TakeEditCommands(&self) -> Vec<crate::input_events::web::EditCommand> {
        self.edit_commands.take()
    }

    pub(crate) fn WithEditCommands(
        &self,
        execute: impl FnOnce(
            &dyn interaction_editing::core::editing::editing_event_dispatch::EditingEventDispatch,
            Vec<crate::input_events::web::EditCommand>,
        ) -> Result<(), &'static str>,
    ) {
        if self.error.borrow().is_some() || self.dispatcher.frame_selection.is_none() {
            return;
        }
        if let Err(error) = execute(self.dispatcher.Editing(), self.TakeEditCommands()) {
            self.error.borrow_mut().get_or_insert(error);
        }
    }
}

impl<'listener: 'frame, 'frame> KeyboardEditor for KeyboardEditContext<'listener, 'frame> {
    fn HandleKeyboardEvent(&self, event: &KeyboardEventRef) {
        if let Some(engine) = &self.dispatcher.units.components.editing {
            engine.HandleKeyboardEvent(self, event);
        }
    }
}

// The frame already holds the listener turn. Borrow its Page facet instead
// of retaining a second navigation owner across keydown listeners.
impl<'listener: 'frame, 'frame> KeyboardPage<'frame>
    for PageKeyboardFrameForDispatch<'listener, 'frame>
{
    fn IsFocusedOrMainFrame(&self, _frame: &dyn KeyboardFrame<'frame>) -> bool {
        let dispatcher = &self.editor.dispatcher;
        if let Some(focus) = dispatcher.InputFocus() {
            return focus.IsFocusedOrMainFrame();
        }
        // With no focus controller the widget routes keys to its root.
        let host = dispatcher.units.frame_host.borrow().clone();
        host.is_some_and(|host| host.frame == host.host.Root())
    }
    fn TabKeyCyclesThroughElements(&self) -> bool {
        true
    }
    fn AdvanceFocus(
        &self,
        focus_type: crate::engine::components::FocusType,
        capabilities: InputDeviceCapabilitiesRef,
    ) -> bool {
        self.editor.dispatcher.InputFocus()
            .is_some_and(|focus| focus.AdvanceFocus(focus_type, capabilities))
    }
}

struct PageKeyboardFrameForDispatch<'listener, 'frame> {
    document: Rc<KeyboardDocument<'frame>>,
    editor: KeyboardEditContext<'listener, 'frame>,
}
impl<'listener: 'frame, 'frame> KeyboardFrame<'frame>
    for PageKeyboardFrameForDispatch<'listener, 'frame>
{
    fn GetDocument(&self) -> Rc<KeyboardDocument<'frame>> {
        self.document.clone()
    }
    fn GetPage(&self) -> Option<&dyn KeyboardPage<'frame>> {
        Some(self)
    }
    fn GetEditor(&self) -> &dyn KeyboardEditor {
        &self.editor
    }
    fn NotifyInteractionUserActivation(&self) {
        // Source keyboard_event_manager.cc:244-260. Pointer and keyboard input
        // activate the same LocalFrame user-activation owner before listeners.
        let dispatcher = &self.editor.dispatcher;
        dispatcher
            .InputFrame()
            .as_ref()
            .expect("keyboard input requires its LocalFrame activation owner")
            .activation
            .borrow_mut()
            .Activate(
                interaction_input::public::common::frame::user_activation_state::UserActivationNotificationType::kInteraction,
                dispatcher.EventClock().Now(),
            );
        dispatcher.NotifyWidgetUserInteraction();
    }
    fn DontSendKeyEventsToJavascript(&self) -> bool {
        false
    }
    fn DisplayMode(&self) -> KeyboardDisplayMode {
        KeyboardDisplayMode::Browser
    }
    fn IsSpatialNavigationEnabled(&self) -> bool {
        false
    }
    fn HandleFocusgroupKeyboardEvent(&self, event: &KeyboardEventRef) -> bool {
        self.editor.dispatcher.InputFocus()
            .is_some_and(|focus| focus.HandleFocusgroupKeyboardEvent(event))
    }
    fn CloseWatcherEscapeKeyHandler(&self, event: &KeyboardEventRef) {
        self.editor.dispatcher.HandlePopupInput(PopupInput::Escape(event))
            .unwrap_or_else(|error| std::panic::panic_any(error));
    }
    fn MacDisableCtrlHomeEndEnabled(&self) -> bool {
        foundation::RuntimeEnabledFeatures::MacDisableCtrlHomeEndEnabled()
    }
    fn MiddleClickAutoscrollEnabled(&self) -> bool {
        false
    }
}

/// The Editor's pending edit commands of the key being handled
/// (WebFrameWidgetImpl::edit_commands_, web_frame_widget_impl.cc:4164-4185):
/// set for one KeyEvent and consumed once by Editor::HandleKeyboardEvent,
/// which may run in Node::DefaultEventHandler during that KeyEvent.
type PendingEditCommands =
    Rc<RefCell<Vec<interaction_input::public::mojom::input::input_handler::EditCommand>>>;

/// The facade owner of the frame interfaces EventHandler's
/// KeyboardEventManager member (keyboard_event_manager_) is constructed over,
/// constructed once per frame: the KeyEvent's pending edit commands and the
/// interfaces' failure sink. The member keeps the manager's retained
/// KeyboardEventManagerState; key dispatch and defaults stay in
/// KeyboardEventManager.
pub struct PageKeyboardEventManagerFrameOwner {
    identity: Rc<()>,
    edit_commands: PendingEditCommands,
    error: Rc<RefCell<Option<&'static str>>>,
}

/// The frame's keyboard interfaces for one member call bound to the input's
/// turn: the translated manager's frame and editor ports over the frame's
/// dispatcher, with core's KeyboardDocument over the frame's Document.
pub(crate) struct KeyboardCall<'a, 'scope> {
    turn: &'a BindingRegistry<'scope>,
    edit_commands: &'a PendingEditCommands,
    dispatcher: EventDispatcher<'scope, 'scope>,
    frame: Rc<PageKeyboardFrameForDispatch<'scope, 'scope>>,
    scroll: Rc<ScrollManager>,
}

impl PageKeyboardEventManagerFrameOwner {
    pub(crate) fn new(identity: Rc<()>) -> Self {
        Self {
            identity,
            edit_commands: Default::default(),
            error: Rc::new(RefCell::new(None)),
        }
    }
    pub(crate) fn Finish(&self) -> Result<(), &'static str> {
        self.error.borrow_mut().take().map_or(Ok(()), Err)
    }
    /// The frame's keyboard interfaces over its dispatcher for this call.
    pub(crate) fn Call<'a, 'scope>(
        &'a self,
        turn: &'a BindingRegistry<'scope>,
    ) -> KeyboardCall<'a, 'scope> {
        let services = crate::event_handling_unit::event_handler_operations::FrameCallServices::Bind(
            turn,
            &self.identity,
        );
        let dispatcher = services.dispatcher;
        let scroll = dispatcher
            .units
            .scrolling
            .native_scroll
            .borrow()
            .clone()
            .expect("the input's turn binds the frame's ScrollManager");
        let targets = dispatcher.KeyboardTargets();
        let services_for_dispatch = Rc::new(PageKeyboardDocumentServicesForDispatch {
            dispatcher: dispatcher.clone(),
            error: self.error.clone(),
        });
        let scroll_nodes = PageKeyboardScrollNodesForPage::new(scroll.clone());
        let document = KeyboardDocument::new(
            dispatcher.KeyboardState(),
            targets,
            services_for_dispatch,
            scroll_nodes,
        );
        let frame = Rc::new(PageKeyboardFrameForDispatch {
            document,
            editor: KeyboardEditContext {
                dispatcher: dispatcher.clone(),
                edit_commands: self.edit_commands.clone(),
                error: self.error.clone(),
            },
        });
        KeyboardCall {
            turn,
            edit_commands: &self.edit_commands,
            dispatcher,
            frame,
            scroll: scroll.ScrollManager(),
        }
    }
}

impl<'scope> KeyboardEventManagerFrame<'scope> for KeyboardCall<'_, 'scope> {
    fn Frame(&self) -> Rc<dyn KeyboardFrame<'scope> + 'scope> {
        self.frame.clone()
    }
    fn ScrollManager(&self) -> Rc<ScrollManager> {
        self.scroll.clone()
    }
    fn KeycodeConverter(&self) -> Rc<KeycodeConverter> {
        // The current host key's exact UI Events string pair; a mouse or
        // gesture binding uses the source tables alone.
        Rc::new(
            self.turn
                .CurrentKey()
                .map(|(host, web)| {
                    KeycodeConverter::new(web.dom_code, host.code.clone(), web.dom_key, host.key.clone())
                })
                .unwrap_or_default(),
        )
    }
    fn SetEditCommandsForCurrentKey(&self) {
        if self.dispatcher.units.components.editing.is_none() {
            return;
        }
        *self.edit_commands.borrow_mut() = self
            .turn
            .CurrentKey()
            .map(|(host, _)| host.edit_commands.clone())
            .unwrap_or_default();
    }
    fn ClearEditCommands(&self) {
        self.edit_commands.borrow_mut().clear();
    }
}
