// Copyright 2016 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the Chromium LICENSE file.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/input/keyboard_event_manager.h:1-91
// Source: third_party/blink/renderer/core/input/keyboard_event_manager.cc:1-699
// Rust modules replace includes/namespaces/GC annotations. Rc retains the live
// owners corresponding to Blink's Member fields; ports project those owners,
// never copied document/editor/navigation models. Cell and short RefCell
// borrows preserve synchronous dispatch reentry and the source AutoReset
// lifetime.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicU8, Ordering};

use interaction_default::public::mojom::input::focus_type::FocusType;
use dom::UserInteractionState;
use interaction_event_dispatch::core::dom::events::event::{EventRef, EventTargetRef};
use interaction_event_dispatch::core::dom::events::node_event_targets::DomEventTargets;
use interaction_event_dispatch::core::events::ui_event::AbstractViewRef;
use interaction_event_dispatch::core::dom::events::event_dispatch_result::DispatchEventResult;
use interaction_event_dispatch::core::dom::events::simulated_click_options::SimulatedClickCreationScope;
use interaction_event_dispatch::core::events::keyboard_event::{
    KeyboardEvent, KeyboardEventRef, KeyboardEventWindow, KeycodeConverter,
};
use interaction_event_dispatch::core::events::ui_event::InputDeviceCapabilitiesRef;
use interaction_event_dispatch::core::input::event_handling_util::ToWebInputEventResult;
use interaction_event_dispatch::public::platform::web_input_event_result::WebInputEventResult;
use interaction_input::public::common::input::web_input_event::{Type, WebInputEvent};
use interaction_input::public::common::input::web_keyboard_event::WebKeyboardEvent;
use interaction_input::ui::events::types::scroll_types::ScrollGranularity;
use interaction_scrolling::core::input::scroll_manager::{
    LogicalScrollResult, ScrollKeyboardEventManager, ScrollManager,
    ScrollNodeRef, ScrollableArea, ScrollableAreaRef,
};

// Source: keyboard_event_manager.h:26
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum OverrideCapsLockState {
    #[default]
    kDefault,
    kOn,
    kOff,
}

// Source: third_party/blink/renderer/platform/keyboard_codes.h:71-72,112-134,567
// Source: third_party/blink/renderer/platform/windows_keyboard_codes.h:64-65
const VKEY_UNKNOWN: i32 = 0;
const VKEY_CAPITAL: i32 = 0x14;
/// The frame's operations on its Document whose owners are outside the
/// Document itself: the synchronous dispatcher and default handlers, the
/// FocusController, Element::AccessKeyAction, Node::UpdateHadKeyboardEvent's
/// LayoutObject / FocusVisibleStateChanged effects, the frame's
/// InputMethodController and HTMLInputElement::CapsLockStateMayHaveChanged.
///
/// Dispatch passes the supplied canonical EventRef through the existing
/// synchronous dispatcher and default handlers; focus and access-key actions
/// finish before returning. Implementations must not retain borrowed Layout
/// geometry or defer these operations beyond listener reentry.
// Kept: upward facet (KeyboardEventManager -> the facade's Document services). The one facet of its implementing type; the keyboard facets are the Blink objects LocalFrame, Page, Editor and Document KeyboardEventManager reaches.
pub trait KeyboardDocumentServices {
    fn DispatchEvent(&self, target: &EventTargetRef, event: EventRef) -> DispatchEventResult;
    fn FocusAccessKey(&self, element: &EventTargetRef);
    fn AccessKeyAction(&self, element: &EventTargetRef, scope: SimulatedClickCreationScope);
    /// Node::UpdateHadKeyboardEvent effects after the Document bit changes:
    /// resident LayoutObject effective-appearance invalidation and an
    /// Element's FocusVisibleStateChanged, only when it has a LayoutObject.
    fn HadKeyboardEventChanged(&self, target: &EventTargetRef);
    fn FrameHasComposition(&self) -> Option<bool>;
    fn InputCapsLockStateMayHaveChanged(&self, element: &EventTargetRef);
}

/// The ScrollManager node of a keyboard target (its LayoutBox, if any): the
/// same resident ScrollManager owner wheel and logical scroll use. A
/// target without a LayoutObject yields a node whose `has_layout_object` is
/// false, so ScrollManager keeps its focused/mouse/default ordering.
// Kept: upward facet (KeyboardEventManager -> the facade's scroll node owners). The one facet of its implementing type; the keyboard facets are the Blink objects LocalFrame, Page, Editor and Document KeyboardEventManager reaches.
pub trait KeyboardScrollNodes {
    fn ScrollNode(&self, target: &EventTargetRef) -> ScrollNodeRef;
}

// Source: keyboard_event_manager.cc:214-222,246,299-307,324-327,357
// A Node of the frame's Document as the manager reads it: its EventTarget
// (Blink's Node is its own EventTarget) and the live Document. It retains
// canonical node/target identity across listener reentry. DispatchEvent
// synchronously uses the existing dispatch/default path; it does not queue
// the DOM event or postpone its default actions.
pub struct KeyboardNode<'scope> {
    document: Rc<DomEventTargets>,
    target: EventTargetRef,
    services: Rc<dyn KeyboardDocumentServices + 'scope>,
    scroll: Rc<dyn KeyboardScrollNodes>,
}
impl KeyboardNode<'_> {
    pub fn EventTarget(&self) -> EventTargetRef {
        self.target.clone()
    }
    // Source: keyboard_event_manager.cc:326-327,361-363,410-411.
    pub fn DispatchEvent(&self, event: &KeyboardEventRef) -> DispatchEventResult {
        self.services
            .DispatchEvent(&self.target, EventRef::FromShared(event.clone()))
    }
    // Source: keyboard_event_manager.cc:354-357; node.cc:3472-3488.
    pub fn UpdateHadKeyboardEvent(&self, _event: &KeyboardEventRef) {
        let was_keyboard = self
            .document
            .DocumentOwner()
            .borrow_mut()
            .GetDocumentMut()
            .SetHadKeyboardEvent(true);
        if !was_keyboard {
            self.services.HadKeyboardEventChanged(&self.target);
        }
    }
    // Source: keyboard_event_manager.cc:299-307. IsEditable is the DOM-owned
    // translated editing predicate; controls consume normalized InputType.
    pub fn IsEditable(&self) -> bool {
        self.document
            .ReadNode(&self.target, |document, index| {
                document.IsEditableForEditing(index)
            })
            .unwrap_or(false)
    }
    // ToTextControlOrNull(node)->IsDisabledOrReadOnly().
    pub fn TextControlIsDisabledOrReadOnly(&self) -> Option<bool> {
        self.document
            .ReadNode(&self.target, |document, index| {
                let node = document.Node(index);
                (node.IsHTMLElement("textarea")
                    || document
                        .InputType(index)
                        .is_some_and(|kind| kind.IsTextFieldInputType()))
                .then(|| {
                    document.IsDisabledFormControl(index)
                        || node.FindAttribute("readonly").is_some()
                })
            })
            .flatten()
    }
    // Element::FastGetAttribute(html_names::kRoleAttr).
    pub fn RoleAttribute(&self) -> Option<String> {
        self.document
            .ReadNode(&self.target, |document, index| {
                document
                    .Node(index)
                    .FindAttribute("role")
                    .map(|attribute| attribute.value.clone())
            })
            .flatten()
    }
    pub fn ScrollNode(&self) -> ScrollNodeRef {
        self.scroll.ScrollNode(&self.target)
    }
}
/// The Element TreeScope::GetElementByAccessKey returns.
pub struct KeyboardAccessKeyElement<'scope> {
    element: EventTargetRef,
    services: Rc<dyn KeyboardDocumentServices + 'scope>,
}
impl KeyboardAccessKeyElement<'_> {
    pub fn FocusAccessKey(&self) {
        self.services.FocusAccessKey(&self.element)
    }
    pub fn AccessKeyAction(&self, scope: SimulatedClickCreationScope) {
        self.services.AccessKeyAction(&self.element, scope)
    }
}

// Source: keyboard_event_manager.cc:215-216,246,272,299-307,381,419-423,628
// The frame's Document as the manager reads it: each operation reads the
// live Document. A replacement Document gets a new value; LocalFrame's
// current-document getter chooses it at each source call site. The targets
// are the exact registry the production dispatcher uses.
pub struct KeyboardDocument<'scope> {
    state: Rc<RefCell<UserInteractionState>>,
    document: Rc<DomEventTargets>,
    services: Rc<dyn KeyboardDocumentServices + 'scope>,
    scroll: Rc<dyn KeyboardScrollNodes>,
}
impl<'scope> KeyboardDocument<'scope> {
    pub fn new(
        state: Rc<RefCell<UserInteractionState>>,
        document: Rc<DomEventTargets>,
        services: Rc<dyn KeyboardDocumentServices + 'scope>,
        scroll: Rc<dyn KeyboardScrollNodes>,
    ) -> Rc<Self> {
        Rc::new(Self {
            state,
            document,
            services,
            scroll,
        })
    }

    /// The Node `target` names in this Document; None for the Window, a
    /// node of another Document or a removed node (never resolves an old
    /// target by numeric ID in a different Document).
    pub fn Node(&self, target: EventTargetRef) -> Option<Rc<KeyboardNode<'scope>>> {
        // EventTarget::ToNode: the Window and other targets are not Nodes.
        target.ToNode()?;
        self.document.ReadNode(&target, |_, _| ())?;
        Some(Rc::new(KeyboardNode {
            document: self.document.clone(),
            target,
            services: self.services.clone(),
            scroll: self.scroll.clone(),
        }))
    }

    // Source: keyboard_event_manager.cc:246,381; document.cc:8913-8926.
    pub fn EventTargetNodeForDocument(&self) -> Option<Rc<KeyboardNode<'scope>>> {
        self.Node(
            self.document
                .EventTargetNodeForDocument(self.state.borrow().focused_element)?,
        )
    }

    // Source: keyboard_event_manager.cc:214-222; tree_scope.cc:880-896,
    // including shadow-root traversal and last-match order.
    pub fn GetElementByAccessKey(
        &self,
        lowered_key: &[u16],
    ) -> Option<Rc<KeyboardAccessKeyElement<'scope>>> {
        let element = self.document.ReadDocument(|document| {
            let element = document.GetElementByAccessKey(document.Root(), lowered_key)?;
            Some(self.document.Target(document.NodeHandle(element)))
        })?;
        self.Node(element.clone())?;
        Some(Rc::new(KeyboardAccessKeyElement {
            element,
            services: self.services.clone(),
        }))
    }
    pub fn DomWindow(&self) -> &dyn KeyboardEventWindow {
        self
    }
    pub fn IsInWebAppScope(&self) -> bool {
        // Rechrom currently has no installed-web-app manifest/scope owner.
        false
    }
    pub fn InDesignMode(&self) -> bool {
        self.document.ReadDocument(|document| document.InDesignMode())
    }
    // Source: keyboard_event_manager.cc:419-424. The guard is HTMLInputElement,
    // including non-text inputs, rather than ToTextControlOrNull.
    pub fn FocusedInputCapsLockStateMayHaveChanged(&self) {
        let focused = self.state.borrow().focused_element;
        let Some(target) = focused.and_then(|focused| self.document.LiveTarget(focused.AsNode())) else {
            return;
        };
        if self
            .document
            .ReadNode(&target, |document, index| document.InputType(index).is_some())
            != Some(true)
        {
            return;
        }
        self.services.InputCapsLockStateMayHaveChanged(&target);
    }
    pub fn LoseInterestInAllElements(&self) {
        // Element interest invokers are not admitted by PersistentDocument,
        // so Document::ElementsWithInterest is structurally empty.
    }
}

// Source: keyboard_event_manager.cc:321-323,335-336,405-406,603-606;
// keyboard_event.cc:72-79,107-114. WindowView and capabilities retain the
// dispatch registry's original LocalDOMWindow identity, including reuse.
impl KeyboardEventWindow for KeyboardDocument<'_> {
    fn View(&self) -> AbstractViewRef {
        self.document.WindowView()
    }
    fn FrameHasComposition(&self) -> Option<bool> {
        self.services.FrameHasComposition()
    }
    fn FiresTouchEvents(&self, fires_touch_events: bool) -> InputDeviceCapabilitiesRef {
        self.document.InputDeviceCapabilities(fires_touch_events)
    }
}


// Source: keyboard_event_manager.cc:273-280. This is only the widget's typed
// display-mode fact; the manager does not retain or drive a widget.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyboardDisplayMode {
    Browser,
    MinimalUi,
    Standalone,
    Fullscreen,
    Unframed,
    WindowControlsOverlay,
    Other,
}

// Source: keyboard_event_manager.cc:437,443,467,535,544,607,625,630,640,651
// These ports call the real command/controller owners. No editor command is
// projected into a string or interpreted by the keyboard manager.
// Kept: upward facet (KeyboardEventManager -> Editor in the facade's editing unit). The one facet of its implementing type; the keyboard facets are the Blink objects LocalFrame, Page, Editor and Document KeyboardEventManager reaches.
pub trait KeyboardEditor {
    fn HandleKeyboardEvent(&self, event: &KeyboardEventRef);
}
// Kept: upward facet (KeyboardEventManager -> Page). The one facet of its implementing type; the keyboard facets are the Blink objects LocalFrame, Page, Editor and Document KeyboardEventManager reaches.
pub trait KeyboardPage<'scope> {
    fn IsFocusedOrMainFrame(&self, frame: &dyn KeyboardFrame<'scope>) -> bool;
    fn TabKeyCyclesThroughElements(&self) -> bool;
    fn AdvanceFocus(&self, focus_type: FocusType, capabilities: InputDeviceCapabilitiesRef)
        -> bool;
}
// Source: keyboard_event_manager.cc:258-259,269,367-369,437,443,540,630
// Frame has no rendering access here. Its getters return only the original
// owners used by this source file, so fresh GetDocument/GetPage calls after
// script observe navigation/detachment rather than a pre-dispatch snapshot.
// Kept: upward facet (KeyboardEventManager -> LocalFrame). The one facet of its implementing type; the keyboard facets are the Blink objects LocalFrame, Page, Editor and Document KeyboardEventManager reaches.
pub trait KeyboardFrame<'scope> {
    fn GetDocument(&self) -> Rc<KeyboardDocument<'scope>>;
    fn GetPage(&self) -> Option<&dyn KeyboardPage<'scope>>;
    fn GetEditor(&self) -> &dyn KeyboardEditor;
    fn NotifyInteractionUserActivation(&self);
    fn DontSendKeyEventsToJavascript(&self) -> bool;
    fn DisplayMode(&self) -> KeyboardDisplayMode;
    fn IsSpatialNavigationEnabled(&self) -> bool;
    fn HandleFocusgroupKeyboardEvent(&self, event: &KeyboardEventRef) -> bool;
    fn CloseWatcherEscapeKeyHandler(&self, event: &KeyboardEventRef);
    fn MacDisableCtrlHomeEndEnabled(&self) -> bool;
    fn MiddleClickAutoscrollEnabled(&self) -> bool;
}

// Source: keyboard_event_manager.cc:204,228 (base::AutoReset).
pub struct HandlingKeyEventScope<'a> {
    flag: &'a Cell<bool>,
    previous: bool,
}
impl<'a> HandlingKeyEventScope<'a> {
    fn new(flag: &'a Cell<bool>) -> Self {
        Self {
            flag,
            previous: flag.replace(true),
        }
    }
}
impl Drop for HandlingKeyEventScope<'_> {
    fn drop(&mut self) {
        self.flag.set(self.previous);
    }
}

// Source: keyboard_event_manager.h:28-86
pub struct KeyboardEventManager<'scope> {
    frame_: Rc<dyn KeyboardFrame<'scope> + 'scope>,
    scroll_manager_: Rc<ScrollManager>,
    keycodes_: Rc<KeycodeConverter>,
    state: Rc<KeyboardEventManagerState>,
}

// Source: keyboard_event_manager.h:75-86. The facade's synchronous input
// scope and full translated manager retain the same state owner.
pub struct KeyboardEventManagerState {
    scrollend_event_target_: RefCell<Option<Weak<dyn ScrollableArea>>>,
    is_handling_key_event_: Cell<bool>,
    last_scrolling_keycode_: Cell<i32>,
    has_pending_scrollend_on_key_up_: Cell<bool>,
}
impl Default for KeyboardEventManagerState {
    fn default() -> Self {
        Self {
            scrollend_event_target_: RefCell::new(None),
            is_handling_key_event_: Cell::new(false),
            last_scrolling_keycode_: Cell::new(VKEY_UNKNOWN),
            has_pending_scrollend_on_key_up_: Cell::new(false),
        }
    }
}
impl KeyboardEventManagerState {
    // Source: keyboard_event_manager.cc:204,228. RAII preserves nested input.
    pub fn EnterKeyEvent(&self) -> HandlingKeyEventScope<'_> {
        HandlingKeyEventScope::new(&self.is_handling_key_event_)
    }
    pub fn is_handling_key_event(&self) -> bool {
        self.is_handling_key_event_.get()
    }
}
impl std::ops::Deref for KeyboardEventManager<'_> {
    type Target = KeyboardEventManagerState;
    fn deref(&self) -> &Self::Target {
        &self.state
    }
}

impl<'scope> KeyboardEventManager<'scope> {
    // Source: keyboard_event_manager.h:39-42,75-86; .cc:193-201
    // Rc replaces Blink's fixed frame/scroll/service Members; Weak retains the
    // source scroll-area lifetime. Rust destruction replaces Trace, not a
    // second reference graph. Copy/Clone remain unavailable.
    pub fn new(
        frame: Rc<dyn KeyboardFrame<'scope> + 'scope>,
        scroll_manager: Rc<ScrollManager>,
        keycodes: Rc<KeycodeConverter>,
    ) -> Self {
        Self::WithState(
            frame,
            scroll_manager,
            keycodes,
            Rc::new(KeyboardEventManagerState::default()),
        )
    }
    pub fn WithState(
        frame: Rc<dyn KeyboardFrame<'scope> + 'scope>,
        scroll_manager: Rc<ScrollManager>,
        keycodes: Rc<KeycodeConverter>,
        state: Rc<KeyboardEventManagerState>,
    ) -> Self {
        Self {
            frame_: frame,
            scroll_manager_: scroll_manager,
            keycodes_: keycodes,
            state,
        }
    }

    // Source: keyboard_event_manager.cc:203-224
    pub fn HandleAccessKey(&self, evt: &WebKeyboardEvent) -> bool {
        let _handling = self.state.EnterKeyEvent();
        // Source: keyboard_event_manager.h:31-37.
        let access_key_modifiers = if evt.preferences.control_alt_access_keys {
            WebInputEvent::kControlKey | WebInputEvent::kAltKey
        } else {
            WebInputEvent::kAltKey
        };
        if evt.GetModifiers() & (WebInputEvent::kKeyModifiers & !WebInputEvent::kShiftKey)
            != access_key_modifiers
        {
            return false;
        }
        let length = evt
            .unmodified_text
            .iter()
            .position(|unit| *unit == 0)
            .unwrap_or(evt.unmodified_text.len());
        // String::DeprecatedLower; foundation's ICU translation keeps
        // expanding/contextual mappings and unpaired UTF-16 surrogates.
        let key = foundation::String::from_utf16(&evt.unmodified_text[..length])
            .DeprecatedLower()
            .Span16()
            .unwrap_or_default()
            .to_vec();
        let Some(elem) = self.frame_.GetDocument().GetElementByAccessKey(&key) else {
            return false;
        };
        elem.FocusAccessKey();
        elem.AccessKeyAction(SimulatedClickCreationScope::kFromUserAgent);
        true
    }

    // Source: keyboard_event_manager.cc:226-417
    pub fn KeyEvent(&self, initial_key_event: &WebKeyboardEvent) -> WebInputEventResult {
        let _handling = self.state.EnterKeyEvent();
        if initial_key_event.windows_key_code == VKEY_CAPITAL {
            self.CapsLockStateMayHaveChanged();
        }
        // Source: keyboard_event_manager.cc:232-242
        if self.scroll_manager_.MiddleClickAutoscrollInProgress() {
            debug_assert!(self.frame_.MiddleClickAutoscrollEnabled());
            if matches!(
                initial_key_event.GetType(),
                Type::kKeyDown | Type::kRawKeyDown
            ) {
                self.scroll_manager_.StopMiddleClickAutoscroll();
            }
            return WebInputEventResult::kHandledSuppressed;
        }
        // Source: keyboard_event_manager.cc:244-260
        let Some(mut node) = self.frame_.GetDocument().EventTargetNodeForDocument() else {
            return WebInputEventResult::kNotHandled;
        };
        if !self
            .keycodes_
            .IsDomKeyForModifier(initial_key_event.dom_key)
            && !self.keycodes_.IsEscapeDomKey(initial_key_event.dom_key)
            && matches!(
                initial_key_event.GetType(),
                Type::kKeyDown | Type::kRawKeyDown
            )
        {
            self.frame_.NotifyInteractionUserActivation();
        }
        // Source: keyboard_event_manager.cc:262-314
        let mut should_send_key_events_to_js = !self.frame_.DontSendKeyEventsToJavascript();
        if !should_send_key_events_to_js && self.frame_.GetDocument().IsInWebAppScope() {
            should_send_key_events_to_js = matches!(
                self.frame_.DisplayMode(),
                KeyboardDisplayMode::MinimalUi
                    | KeyboardDisplayMode::Standalone
                    | KeyboardDisplayMode::Fullscreen
                    | KeyboardDisplayMode::Unframed
                    | KeyboardDisplayMode::WindowControlsOverlay
            );
        }
        let mut send_key_event = true;
        let mut event_cancellable = true;
        if !should_send_key_events_to_js {
            for dom_key in [0x00200309, 0x00200310] {
                if initial_key_event.dom_key == dom_key {
                    send_key_event = false;
                }
            }
            for dom_key in [0x00400031, 0x00400032, 0x00400033] {
                let is_editable = node.IsEditable()
                    || node
                        .TextControlIsDisabledOrReadOnly()
                        .is_some_and(|value| !value)
                    || node
                        .RoleAttribute()
                        .is_some_and(|role| role.eq_ignore_ascii_case("textbox"));
                if initial_key_event.dom_key == dom_key && !is_editable {
                    event_cancellable = false;
                }
            }
        } else {
            send_key_event = initial_key_event.dom_key != 0x00200309;
        }

        // Source: keyboard_event_manager.cc:316-415. Event creation borrows the
        // current document only at each source construction point. Dispatch is
        // synchronous; subsequent focus/frame queries happen after it returns.
        let dispatch_result = match initial_key_event.GetType() {
            Type::kKeyUp => {
                let event = self.CreateKeyboardEvent(initial_key_event, event_cancellable);
                let target = node.EventTarget();
                {
                    let mut event = event.borrow_mut();
                    event.SetTarget(Some(target));
                    event.SetStopPropagation(!send_key_event);
                }
                node.DispatchEvent(&event)
            }
            Type::kRawKeyDown | Type::kKeyDown => {
                let mut web_event = initial_key_event.clone();
                web_event.SetType(Type::kRawKeyDown);
                let event = self.CreateKeyboardEvent(&web_event, event_cancellable);
                let target = node.EventTarget();
                {
                    let mut event = event.borrow_mut();
                    event.SetTarget(Some(target));
                    event.SetStopPropagation(!send_key_event);
                }
                // Source: keyboard_event_manager.cc:340-352
                if initial_key_event.GetType() == Type::kKeyDown
                    && self.HandleAccessKey(initial_key_event)
                {
                    event.borrow_mut().preventDefault();
                }
                // Source: keyboard_event_manager.cc:354-363
                let had_keyboard_event = {
                    let event = event.borrow();
                    !event.ctrlKey() && !event.altKey() && !event.metaKey()
                };
                if had_keyboard_event {
                    node.UpdateHadKeyboardEvent(&event);
                }
                let result = node.DispatchEvent(&event);
                if result != DispatchEventResult::kNotCanceled {
                    return ToWebInputEventResult(result);
                }
                // Source: keyboard_event_manager.cc:365-384
                if self
                    .frame_
                    .GetPage()
                    .is_some_and(|page| !page.IsFocusedOrMainFrame(self.frame_.as_ref()))
                {
                    return WebInputEventResult::kHandledSystem;
                }
                if initial_key_event.GetType() != Type::kKeyDown {
                    return WebInputEventResult::kNotHandled;
                }
                node = match self.frame_.GetDocument().EventTargetNodeForDocument() {
                    Some(node) => node,
                    None => return WebInputEventResult::kNotHandled,
                };
                // Source: keyboard_event_manager.cc:386-399
                if initial_key_event.preferences.filter_private_function_keys
                    && (0xf700..=0xf7ff).contains(&initial_key_event.text[0])
                {
                    return WebInputEventResult::kNotHandled;
                }
                if initial_key_event.text[0] == 0 {
                    return WebInputEventResult::kNotHandled;
                }
                self.DispatchCharEvent(initial_key_event, &node, event_cancellable, send_key_event)
            }
            Type::kChar => {
                self.DispatchCharEvent(initial_key_event, &node, event_cancellable, send_key_event)
            }
            _ => unreachable!("KeyEvent requires a keyboard input event"),
        };
        ToWebInputEventResult(dispatch_result)
    }

    // Source: keyboard_event_manager.cc:321-323,335-336,405-406.
    // Only the identical source constructor expression is factored out.
    fn CreateKeyboardEvent(&self, key: &WebKeyboardEvent, cancellable: bool) -> KeyboardEventRef {
        let document = self.frame_.GetDocument();
        Rc::new(RefCell::new(KeyboardEvent::CreateFromWebEvent(
            key,
            Some(document.DomWindow()),
            cancellable,
            &self.keycodes_,
        )))
    }

    // Source: keyboard_event_manager.cc:401-411 (shared C++ fallthrough block).
    fn DispatchCharEvent(
        &self,
        initial: &WebKeyboardEvent,
        node: &Rc<KeyboardNode<'scope>>,
        cancellable: bool,
        send_key_event: bool,
    ) -> DispatchEventResult {
        let mut char_event = initial.clone();
        char_event.SetType(Type::kChar);
        let event = self.CreateKeyboardEvent(&char_event, cancellable);
        let target = node.EventTarget();
        {
            let mut event = event.borrow_mut();
            event.SetTarget(Some(target));
            event.SetStopPropagation(!send_key_event);
        }
        node.DispatchEvent(&event)
    }

    // Source: keyboard_event_manager.cc:419-424. The Document port applies the
    // source FocusedElement + DynamicTo<HTMLInputElement> guard on its owner.
    pub fn CapsLockStateMayHaveChanged(&self) {
        self.frame_
            .GetDocument()
            .FocusedInputCapsLockStateMayHaveChanged();
    }

    // The policy borrows the same event, press node and scroll state. No
    // event or manager borrow crosses the end of this input turn.
    pub fn DefaultKeyboardEventHandler(
        &self,
        event: &KeyboardEventRef,
        engine: &dyn interaction_default::IKeyboardDefaultEngine,
        possible_focused_node: Option<&KeyboardNode<'_>>,
    ) {
        engine.HandleKey(&interaction_default::KeyboardDefaultInput {
            event,
            frame: &KeyboardDefaultFrame { manager: self, event, possible_focused_node },
        });
    }

    // Source: keyboard_event_manager.cc:574-616
    pub fn DefaultTabEventHandler(&self, event: &KeyboardEventRef) -> bool {
        debug_assert_eq!(event.borrow().r#type(), "keydown");
        if event.borrow().ctrlKey() || event.borrow().metaKey() {
            return false;
        }
        if event.borrow().altKey()
            && !event.borrow().KeyEvent().is_some_and(|key| key.preferences.allow_alt_tab)
        {
            return false;
        }
        let Some(page) = self.frame_.GetPage() else {
            return false;
        };
        if !page.TabKeyCyclesThroughElements() {
            return false;
        }
        let focus_type = if event.borrow().shiftKey() {
            FocusType::kBackward
        } else {
            FocusType::kForward
        };
        if self.frame_.GetDocument().InDesignMode() {
            return false;
        }
        let capabilities = self
            .frame_
            .GetDocument()
            .DomWindow()
            .FiresTouchEvents(false);
        if page.AdvanceFocus(focus_type, capabilities) {
            event.borrow_mut().SetDefaultHandled();
            return true;
        }
        false
    }

    // Source: keyboard_event_manager.cc:657-660; .h:65-67 (Internals hook).
    pub fn SetCurrentCapsLockState(state: OverrideCapsLockState) {
        g_override_caps_lock_state.store(state as u8, Ordering::Relaxed);
    }

    // Source: keyboard_event_manager.cc:662-678. `current_key_modifiers` is
    // the platform's GetCurrentKeyModifiers (macOS), read through the Page's
    // ChromeClient.
    pub fn CurrentCapsLockState(
        current_key_modifiers: impl FnOnce() -> Result<NativeKeyboardModifiers, &'static str>,
    ) -> Result<bool, &'static str> {
        match g_override_caps_lock_state.load(Ordering::Relaxed) {
            value if value == OverrideCapsLockState::kDefault as u8 => {
                Ok(current_key_modifiers()?.alpha_lock)
            }
            value if value == OverrideCapsLockState::kOn as u8 => Ok(true),
            _ => Ok(false),
        }
    }

    // Source: keyboard_event_manager.cc:680-697
    pub fn GetCurrentModifierState(
        current_key_modifiers: impl FnOnce() -> Result<NativeKeyboardModifiers, &'static str>,
    ) -> Result<i32, &'static str> {
        let current = current_key_modifiers()?;
        let mut modifiers = 0;
        if current.shift { modifiers |= WebInputEvent::kShiftKey; }
        if current.control { modifiers |= WebInputEvent::kControlKey; }
        if current.option { modifiers |= WebInputEvent::kAltKey; }
        if current.command { modifiers |= WebInputEvent::kMetaKey; }
        Ok(modifiers)
    }

    // Source: keyboard_event_manager.h:51-58
    pub fn SetScrollendEventTarget(&self, scrollable_area: &ScrollableAreaRef) {
        *self.scrollend_event_target_.borrow_mut() = Some(Rc::downgrade(scrollable_area));
    }
    pub fn HasPendingScrollendOnKeyUp(&self) -> bool {
        self.has_pending_scrollend_on_key_up_.get()
    }
    pub fn is_handling_key_event(&self) -> bool {
        self.is_handling_key_event_.get()
    }
}

// Source: keyboard_event_manager.cc:426-653. Keep frame effects and
// keyup completion on the resident manager, including a weak scroll target.
struct KeyboardDefaultFrame<'turn, 'scope, 'node> {
    manager: &'turn KeyboardEventManager<'scope>,
    event: &'turn KeyboardEventRef,
    possible_focused_node: Option<&'turn KeyboardNode<'node>>,
}

impl interaction_default::IKeyboardDefaultFrame for KeyboardDefaultFrame<'_, '_, '_> {
    fn HasPage(&self) -> bool {
        self.manager.frame_.GetPage().is_some()
    }
    fn HandleEditor(&self) {
        self.manager.frame_.GetEditor().HandleKeyboardEvent(self.event);
    }
    fn HandleFocusgroup(&self) -> bool {
        self.manager.frame_.HandleFocusgroupKeyboardEvent(self.event)
    }
    fn HandleTab(&self) {
        self.manager.DefaultTabEventHandler(self.event);
    }
    fn CloseOnEscape(&self) {
        let frame = &self.manager.frame_;
        let document = frame.GetDocument();
        document.LoseInterestInAllElements();
        frame.CloseWatcherEscapeKeyHandler(self.event);
    }
    fn SpatialNavigationEnabled(&self) -> bool {
        let frame = &self.manager.frame_;
        frame.IsSpatialNavigationEnabled() && !frame.GetDocument().InDesignMode()
    }
    fn MacDisableCtrlHomeEndEnabled(&self) -> bool {
        self.manager.frame_.MacDisableCtrlHomeEndEnabled()
    }
    fn Scroll(&self, request: interaction_default::KeyboardScroll) -> bool {
        use interaction_default::KeyboardScroll;
        let manager = self.manager;
        manager.scrollend_event_target_.borrow_mut().take();
        let node = self.possible_focused_node.map(KeyboardNode::ScrollNode);
        let scrolled = match request {
            KeyboardScroll::Logical(direction) => manager.scroll_manager_.LogicalScroll(
                direction, ScrollGranularity::kScrollByPage, None, node, true,
            ) == LogicalScrollResult::kScrolled,
            KeyboardScroll::Bubbling(direction, granularity) => manager.scroll_manager_.BubblingScroll(
                direction, granularity, None, node, true,
            ),
        };
        if scrolled {
            manager.last_scrolling_keycode_.set(self.event.borrow().keyCode());
            manager.has_pending_scrollend_on_key_up_.set(true);
        }
        scrolled
    }
    fn FinishScroll(&self, key_code: i32) {
        let manager = self.manager;
        if key_code != manager.last_scrolling_keycode_.get() {
            return;
        }
        let area = manager.scrollend_event_target_.borrow().as_ref().and_then(Weak::upgrade);
        if let Some(area) = area {
            if manager.has_pending_scrollend_on_key_up_.get() {
                area.OnScrollFinished(true);
            }
        }
        manager.scrollend_event_target_.borrow_mut().take();
        manager.last_scrolling_keycode_.set(VKEY_UNKNOWN);
        manager.has_pending_scrollend_on_key_up_.set(false);
    }
}

// Source: keyboard_event_manager.cc:655. This remains one process-wide test
// override, with the source zero-initialized default.
static g_override_caps_lock_state: AtomicU8 = AtomicU8::new(OverrideCapsLockState::kDefault as u8);

// Source: keyboard_event_manager.cc:665-666,681-692. The source non-Mac
// zero/false branches are retained above.
pub use interaction_input::ui::events::keyboard_modifiers::NativeKeyboardModifiers;

// Source: keyboard_event_manager.h:51-56; scroll_manager.cc:294-311.
// The ScrollManager callback reaches the same manager/weak area owner. No
// manager state is borrowed across the animation-completion callback.
impl ScrollKeyboardEventManager for KeyboardEventManager<'_> {
    fn HasPendingScrollendOnKeyUp(&self) -> bool {
        KeyboardEventManager::HasPendingScrollendOnKeyUp(self)
    }
    fn SetScrollendEventTarget(&self, area: &ScrollableAreaRef) {
        KeyboardEventManager::SetScrollendEventTarget(self, area);
    }
}

// Source: keyboard_event_manager.h:51-58; scroll_manager.cc:294-311.
// The Page adapter constructs the call-scoped KeyboardEventManager around this
// retained state owner. ScrollManager must observe that same owner even between
// key transactions; retaining a second manager merely to expose these two
// fields would split scrollend identity and lifetime.
impl ScrollKeyboardEventManager for KeyboardEventManagerState {
    fn HasPendingScrollendOnKeyUp(&self) -> bool {
        self.has_pending_scrollend_on_key_up_.get()
    }

    fn SetScrollendEventTarget(&self, area: &ScrollableAreaRef) {
        *self.scrollend_event_target_.borrow_mut() = Some(Rc::downgrade(area));
    }
}
