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

mod caps_lock;
pub use caps_lock::UpdatePasswordCapsLockIndicator;
mod editing_keyboard;
use interaction_event_handling::event_handling_unit::keycodes;

use interaction_focus::core::dom::focus_params::FocusParams;
use interaction_event_dispatch::core::{
    dom::events::{
        event::{EventRef, EventTargetRef},
        event_dispatch_result::DispatchEventResult,
        simulated_click_options::SimulatedClickCreationScope,
    },
    events::{
        keyboard_event::{KeyboardEventKeycodeConverter, KeyboardEventRef},
        ui_event::InputDeviceCapabilitiesRef,
    },
};
use interaction_input::public::common::input::web_keyboard_event::WebKeyboardEvent;
use interaction_scrolling::core::input::scroll_manager::ScrollEffectEmitter;
use interaction_scrolling::core::input::scroll_manager::{ScrollManager, ScrollNodeRef};

use crate::{
    event_dispatch_unit::dom_event::DomEventTargets,
    event_dispatch_unit::event::EventTargetResolver,
    interaction_contract::{InteractionDocument, ReadNode},
    event_dispatch_unit::dispatcher::{DispatchEventResult as PageDispatchEventResult, EventDispatcher},
    scroll::core::frame::local_frame_scroll::LocalFrameScrollOwners,
};
use crate::event_handling_unit::event_handler_frame::PageEventHandlerFrameRegistry;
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
    KeyboardDisplayMode, KeyboardEditor, KeyboardFrame, KeyboardManagerKeycodeConverter,
    KeyboardPage, KeyboardSpatialNavigation,
};

/// Source KeycodeConverter with the current host event's exact string pair.
///
/// The host boundary already carries the standardized UI Events `key` and
/// `code` strings. `KeyEvent::ToWebEvent` converts those strings with
/// Chromium's dom_code_data/dom_key_data values; this owner retains the exact
/// inverse pair for the same WebKeyboardEvent. The source mapping also handles
/// keys outside that event, so a mouse/gesture binding needs no fabricated key.
// Source: ui/events/keycodes/dom/keycode_converter.cc:319-345,429-474.
#[derive(Default)]
pub struct PageKeyboardKeycodeConverter {
    dom_code: i32,
    code: String,
    dom_key: u32,
    key: String,
}

impl PageKeyboardKeycodeConverter {
    pub fn new(host: &crate::input_event::KeyEvent, web: &WebKeyboardEvent) -> Rc<Self> {
        Rc::new(Self {
            dom_code: web.dom_code,
            code: host.code.clone(),
            dom_key: web.dom_key,
            key: host.key.clone(),
        })
    }
}

impl KeyboardEventKeycodeConverter for PageKeyboardKeycodeConverter {
    fn DomCodeToCodeString(&self, dom_code: i32) -> String {
        if dom_code != 0 && dom_code == self.dom_code {
            self.code.clone()
        } else {
            keycodes::DomCodeToCodeString(dom_code)
        }
    }

    fn DomKeyToKeyString(&self, dom_key: u32) -> String {
        if dom_key != 0 && dom_key == self.dom_key {
            self.key.clone()
        } else {
            keycodes::DomKeyToKeyString(dom_key)
        }
    }
}

impl KeyboardManagerKeycodeConverter for PageKeyboardKeycodeConverter {
    fn IsDomKeyForModifier(&self, dom_key: u32) -> bool {
        const SYMBOLIC: u32 = 1 << 21;
        matches!(
            dom_key,
            value if value == SYMBOLIC | 0x0101 // Accel
                || value == SYMBOLIC | 0x0102 // Alt
                || value == SYMBOLIC | 0x0103 // AltGraph
                || value == SYMBOLIC | 0x0104 // CapsLock
                || value == SYMBOLIC | 0x0105 // Control
                || value == SYMBOLIC | 0x0106 // Fn
                || value == SYMBOLIC | 0x0107 // FnLock
                || value == SYMBOLIC | 0x0108 // Hyper
                || value == SYMBOLIC | 0x0109 // Meta
                || value == SYMBOLIC | 0x010a // NumLock
                || value == SYMBOLIC | 0x010c // ScrollLock
                || value == SYMBOLIC | 0x010d // Shift
                || value == SYMBOLIC | 0x010e // Super
                || value == SYMBOLIC | 0x010f // Symbol
                || value == SYMBOLIC | 0x0110 // SymbolLock
                || value == SYMBOLIC | 0x0111 // ShiftLevel5
        )
    }

    fn IsEscapeDomKey(&self, dom_key: u32) -> bool {
        const CODEPOINT: u32 = 1 << 22;
        dom_key == CODEPOINT | 0x001b
    }

    fn EventKeycodeConverter(&self) -> &dyn KeyboardEventKeycodeConverter {
        self
    }
}

/// Binds keyboard target identity to the same resident ScrollManager owner
/// used by wheel and logical scroll. It retains neither DOM nodes nor layout
/// cursors; each key transaction resolves the current target and LayoutObject.
pub struct PageKeyboardScrollNodesForPage {
    targets: Rc<DomEventTargets>,
    scroll: Rc<LocalFrameScrollOwners>,
}

impl PageKeyboardScrollNodesForPage {
    pub fn new(targets: Rc<DomEventTargets>, scroll: Rc<LocalFrameScrollOwners>) -> Rc<Self> {
        Rc::new(Self { targets, scroll })
    }
}

impl KeyboardScrollNodes for PageKeyboardScrollNodesForPage {
    fn ScrollNode(&self, target: &EventTargetRef) -> ScrollNodeRef {
        self.scroll.KeyboardScrollNode(
            self.targets
                .NodeId(target)
                .expect("keyboard target belongs to the current Page document"),
        )
    }
}

struct PageKeyboardDocumentServicesForDispatch<'listener, 'frame> {
    dispatcher: EventDispatcher<'listener, 'frame>,
    last_result: Rc<RefCell<PageDispatchEventResult>>,
    error: Rc<RefCell<Option<&'static str>>>,
}

impl KeyboardDocumentServices for PageKeyboardDocumentServicesForDispatch<'_, '_> {
    fn DispatchEvent(&self, target: &EventTargetRef, event: EventRef) -> DispatchEventResult {
        let (native, result) = self
            .dispatcher
            .DispatchCanonicalKeyboardEvent(target, event);
        *self.last_result.borrow_mut() = result;
        native
    }

    fn Focus(&self, element: &EventTargetRef, params: &FocusParams) {
        self.dispatcher.FocusKeyboardTarget(element, params)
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
        self.dispatcher.KeyboardFrameHasComposition()
    }

    fn InputCapsLockStateMayHaveChanged(&self, element: &EventTargetRef) {
        if let Err(error) = caps_lock::CapsLockStateMayHaveChanged(&self.dispatcher, element) {
            self.error.borrow_mut().get_or_insert(error);
        }
    }
}

/// LocalFrame's call-scoped Editor edge. Native key-binding IDs and fallback
/// EditingBehavior commands use the existing canonical EditorCommand table.
/// Other commands continue through their existing default-action owners.
struct PageKeyboardEditor<'listener, 'frame> {
    dispatcher: EventDispatcher<'listener, 'frame>,
    /// The member's pending edit commands of the current KeyEvent.
    edit_commands: PendingEditCommands,
    error: Rc<RefCell<Option<&'static str>>>,
}
impl<'listener: 'frame, 'frame> KeyboardEditor for PageKeyboardEditor<'listener, 'frame> {
    fn HandleKeyboardEvent(&self, event: &KeyboardEventRef) {
        self.HandleSourceKeyboardEvent(event)
    }
}

struct PageKeyboardPage {
    focus: Option<Rc<interaction_focus::core::page::focus_navigation_owner::PageFocusNavigation>>,
}
impl<'scope> KeyboardPage<'scope> for PageKeyboardPage {
    fn IsFocusedOrMainFrame(&self, _frame: &dyn KeyboardFrame<'scope>) -> bool {
        self.focus.as_ref().is_some_and(|focus| {
            focus
                .Controller()
                .FocusedOrMainFrame()
                .is_some_and(|current| Rc::ptr_eq(&current, &focus.Frame()))
        })
    }
    fn TabKeyCyclesThroughElements(&self) -> bool {
        true
    }
    fn AdvanceFocus(
        &self,
        _focus_type: interaction_default::public::mojom::input::focus_type::FocusType,
        _capabilities: InputDeviceCapabilitiesRef,
    ) -> bool {
        // Production keyboard dispatch always calls AdvanceFocusWithScope so
        // focus/blur events receive a fresh canonical Event projection.
        false
    }
    fn AdvanceFocusWithScope(
        &self,
        focus_type: interaction_default::public::mojom::input::focus_type::FocusType,
        capabilities: InputDeviceCapabilitiesRef,
        scope: &interaction_focus::core::page::focus_controller::FocusDispatchScope<'_>,
    ) -> bool {
        self.focus
            .as_ref()
            .is_some_and(|focus| focus.AdvanceFocus(focus_type, capabilities, scope))
    }
    fn SpatialNavigationController(&self) -> &dyn KeyboardSpatialNavigation {
        // Source keyboard_event_manager.cc:534-541,623-625,638-640,651-653
        // requests this owner only behind IsSpatialNavigationEnabled(). The
        // embedding does not enable that setting until it supplies the owner.
        panic!("spatial navigation requires its source controller")
    }
}

struct PageKeyboardFrameForDispatch<'listener, 'frame> {
    document: Rc<KeyboardDocument<'frame>>,
    page: Rc<PageKeyboardPage>,
    editor: PageKeyboardEditor<'listener, 'frame>,
    effects: ScrollEffectEmitter,
}
impl<'listener: 'frame, 'frame> KeyboardFrame<'frame>
    for PageKeyboardFrameForDispatch<'listener, 'frame>
{
    fn GetDocument(&self) -> Rc<KeyboardDocument<'frame>> {
        self.document.clone()
    }
    fn GetPage(&self) -> Option<Rc<dyn KeyboardPage<'frame> + 'frame>> {
        Some(self.page.clone())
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
        dispatcher.PopupLifecycle().SetHadUserInteraction(true);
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
        self.page.focus.as_ref().is_some_and(|focus| {
            focus.HandleFocusgroupKeyboardEvent(&self.editor.dispatcher, event)
        })
    }
    fn CloseWatcherEscapeKeyHandler(&self, event: &KeyboardEventRef) {
        self.editor.dispatcher.PopupLifecycle().CloseWatcherEscapeKeyHandler(
            event,
        )
        .unwrap_or_else(|error| std::panic::panic_any(error));
    }
    fn MacDisableCtrlHomeEndEnabled(&self) -> bool {
        foundation::RuntimeEnabledFeatures::MacDisableCtrlHomeEndEnabled()
    }
    fn MiddleClickAutoscrollEnabled(&self) -> bool {
        false
    }
    fn ScrollEffects(&self) -> ScrollEffectEmitter {
        self.effects.clone()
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
    turn: &'a dyn PageEventHandlerFrameRegistry<'scope>,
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
        turn: &'a dyn PageEventHandlerFrameRegistry<'scope>,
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
            last_result: Rc::new(RefCell::new(PageDispatchEventResult::default())),
            error: self.error.clone(),
        });
        let scroll_nodes = PageKeyboardScrollNodesForPage::new(targets.clone(), scroll.clone());
        let document = KeyboardDocument::new(
            dispatcher.KeyboardState(),
            targets,
            services_for_dispatch,
            scroll_nodes,
        );
        let frame = Rc::new(PageKeyboardFrameForDispatch {
            document,
            page: Rc::new(PageKeyboardPage {
                focus: dispatcher.units.focus.focus_navigation.borrow().clone(),
            }),
            editor: PageKeyboardEditor {
                dispatcher: dispatcher.clone(),
                edit_commands: self.edit_commands.clone(),
                error: self.error.clone(),
            },
            effects: scroll.ScrollEffects(),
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
    fn KeycodeConverter(&self) -> Rc<dyn KeyboardManagerKeycodeConverter> {
        self.turn
            .CurrentKey()
            .map(|(host, web)| PageKeyboardKeycodeConverter::new(host, web))
            .unwrap_or_else(|| Rc::new(PageKeyboardKeycodeConverter::default()))
    }
    fn FocusScope(&self) -> interaction_focus::core::page::focus_controller::FocusDispatchScope<'_> {
        interaction_focus::core::page::focus_controller::FocusDispatchScope {
            focus_events: Some(&self.dispatcher),
            ..Default::default()
        }
    }
    fn SetEditCommandsForCurrentKey(&self) {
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
