/*
 * Copyright (C) 2006, 2007 Apple Inc. All rights reserved.
 * Copyright (C) 2008 Nuanti Ltd.
 *
 * Redistribution and use in source and binary forms, with or without
 * modification, are permitted provided that the following conditions
 * are met:
 * 1. Redistributions of source code must retain the above copyright
 *    notice, this list of conditions and the following disclaimer.
 * 2. Redistributions in binary form must reproduce the above copyright
 *    notice, this list of conditions and the following disclaimer in the
 *    documentation and/or other materials provided with the distribution.
 *
 * THIS SOFTWARE IS PROVIDED BY APPLE COMPUTER, INC. ``AS IS'' AND ANY
 * EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
 * IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
 * PURPOSE ARE DISCLAIMED.  IN NO EVENT SHALL APPLE COMPUTER, INC. OR
 * CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
 * EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
 * PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
 * PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY
 * OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
 * (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
 * OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
 */
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/page/focus_controller.h:39-58,69-88,116-131,135,148-160
// Source: third_party/blink/renderer/core/page/focus_controller.cc:1113-1175,1755-1760,1784-2023,2368-2471,2489-2493
// Scope/tabindex traversal is translated in focus_navigation.rs.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dom::Element;

use crate::core::dom::element::SelectionBehaviorOnFocus;
use crate::core::dom::focus_params::FocusParams;
use crate::public::mojom::input::focus_type::FocusType;

/// Call-scoped Page bridge which creates a fresh canonical Event/projection for
/// every focus/blur dispatch. It must not reuse the triggering key/mouse event's
/// LocalEventDispatch because that owner is bound to a different Event.
// FocusController and FocusgroupController reach the turn's event dispatcher
// in the facade, which owns Event construction for focus and blur and the
// keyboard event's LocalFrame leaves.
// Kept: Blink EventDispatcher / Element::DispatchFocusEvent + LocalDOMWindow, impl in interaction (event_dispatch_unit dispatcher).
pub trait FocusEventDispatch {
    fn DispatchElementFocusEvent(
        &self,
        target: u64,
        event_type: &'static str,
        related_target: Option<u64>,
        focus_type: FocusType,
    );
    fn DispatchWindowFocusEvent(&self, event_type: &'static str);
    /// HTMLFormControlElement::DispatchChangeEvent of `target`, run by
    /// TextControlElement::DispatchFormControlChangeEvent when focus leaves a
    /// text control whose value changed (text_control_element.cc:376-395).
    fn DispatchFormControlChangeEvent(&self, target: u64);
    fn DispatchElementFocusEventInDocument(
        &self,
        _document: u128,
        target: u64,
        event_type: &'static str,
        related_target: Option<u64>,
        focus_type: FocusType,
    ) {
        self.DispatchElementFocusEvent(target, event_type, related_target, focus_type);
    }
    fn DispatchWindowFocusEventInDocument(&self, _document: u128, event_type: &'static str) {
        self.DispatchWindowFocusEvent(event_type);
    }

    /// Notify the old LocalFrame before blurring the focused element
    /// (focus_controller.cc:2397-2398).
    fn WillChangeInputMethodFocus(&self, document: u128);

    fn StopNodeAutoscroll(&self, _node: u64) {}

    // The keyboard event's LocalFrame leaves FocusgroupController reads
    // (focusgroup_controller.cc HandleArrowKeyboardEvent): caret browsing,
    // the active EditContext, and the keyboard focus transaction of the
    // turn's dispatcher.
    fn CaretBrowsingEnabled(&self) -> bool;
    fn HasActiveEditContext(&self) -> bool;
    fn FocusKeyboardTarget(
        &self,
        target: &interaction_event_dispatch::core::dom::events::event::EventTargetRef,
        params: &FocusParams,
    );
}

/// Script-free dispatch context borrowed for a synchronous focus transaction.
/// Native entry points use the retained source dispatcher; JavaScript host
/// continuations supply their current binding-local listener invoker.
#[derive(Clone, Copy, Default)]
pub struct FocusDispatchScope<'a> {
    pub local_events:
        Option<&'a dyn interaction_event_dispatch::core::dom::events::event_path::LocalEventDispatch>,
    pub focus_events: Option<&'a dyn FocusEventDispatch>,
}

// Source: focus_controller.h:39-49,153-154. Documents are the concrete DOM
// view (core/dom/document.rs), elements the one `dom::Element`, the Page the
// concrete `FocusPage` and each Frame the Page's concrete `FocusFrame` over
// the embedder's frame tree (core/page/focus_page.rs).
pub use super::focus_page::{FocusFrame, FocusPage};
pub type FocusPageRef = Rc<FocusPage>;
pub type FocusFrameRef = Rc<FocusFrame>;
pub type FocusDocumentRef = crate::core::dom::document::DocumentRef;

// Source: focus_controller.cc:2441-2442. Page routes this synchronous typed
// invalidation fact to its resident rendering owner at the source call point.
#[derive(Clone)]
pub enum FocusEffect {
    InvalidateAllCustomScrollbarsOnActiveChanged { document: FocusDocumentRef },
}
pub type FocusEffectEmitter = Rc<dyn Fn(FocusEffect)>;

fn SameFrame(a: Option<&FocusFrameRef>, b: Option<&FocusFrameRef>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => Rc::ptr_eq(a, b),
        (None, None) => true,
        _ => false,
    }
}
fn SameDocument(a: Option<&FocusDocumentRef>, b: Option<&FocusDocumentRef>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => Rc::ptr_eq(a, b),
        (None, None) => true,
        _ => false,
    }
}
fn SameElement(a: Option<&Element>, b: Option<&Element>) -> bool {
    a == b
}

// Source: focus_controller.cc:1113-1122
fn DispatchBlurEvent(
    document: &FocusDocumentRef,
    focused_element: &Element,
    scope: &FocusDispatchScope<'_>,
) {
    let element = *focused_element;
    document.DispatchElementFocusEvent(element, "blur", FocusType::kPage, scope);
    if SameElement(Some(focused_element), document.FocusedElement().as_ref()) {
        document.DispatchElementFocusEvent(element, "focusout", FocusType::kNone, scope);
        if SameElement(Some(focused_element), document.FocusedElement().as_ref()) {
            document.DispatchElementFocusEvent(element, "DOMFocusOut", FocusType::kNone, scope);
        }
    }
}

// Source: focus_controller.cc:1124-1136
fn DispatchFocusEvent(
    document: &FocusDocumentRef,
    focused_element: &Element,
    scope: &FocusDispatchScope<'_>,
) {
    let element = *focused_element;
    document.DispatchElementFocusEvent(element, "focus", FocusType::kPage, scope);
    if SameElement(Some(focused_element), document.FocusedElement().as_ref()) {
        document.DispatchElementFocusEvent(element, "focusin", FocusType::kPage, scope);
        if SameElement(Some(focused_element), document.FocusedElement().as_ref()) {
            document.DispatchElementFocusEvent(element, "DOMFocusIn", FocusType::kPage, scope);
        }
    }
}

// Source: focus_controller.cc:1138-1175
fn DispatchEventsOnWindowAndFocusedElement(
    document: &FocusDocumentRef,
    focused: bool,
    scope: &FocusDispatchScope<'_>,
) {
    if document.IsPagePaused() {
        return;
    }
    if !focused {
        if let Some(element) = document.FocusedElement() {
            document.SetElementFocused(element, false, FocusType::kPage);
            document.SetHasFocusWithinUpToAncestor(element, false, false);
            DispatchBlurEvent(document, &element, scope);
        }
    }
    document.DispatchWindowEvent(if focused { "focus" } else { "blur" }, scope);
    if focused {
        if let Some(element) = document.FocusedElement() {
            document.SetElementFocused(element, true, FocusType::kPage);
            document.SetHasFocusWithinUpToAncestor(element, true, false);
            DispatchFocusEvent(document, &element, scope);
        }
    }
}

// Source: focus_controller.h:51-58,148-159
// Interior mutability permits source synchronous callbacks to reenter this
// same owner. Every borrow is released before invoking any external operation.
pub struct FocusController {
    // Page::GetFocusController: the Page owns its controller, which reaches
    // the Page back weakly (focus_controller.h page_).
    page_: std::rc::Weak<FocusPage>,
    focused_frame_: RefCell<Option<FocusFrameRef>>,
    is_active_: Cell<bool>,
    is_focused_: Cell<bool>,
    is_changing_focused_frame_: Cell<bool>,
    is_emulating_focus_: Cell<bool>,
    emit_: FocusEffectEmitter,
}

impl FocusController {
    // Source: focus_controller.h:56-58; focus_controller.cc:1755-1760
    pub fn new(page: std::rc::Weak<FocusPage>, emit: FocusEffectEmitter) -> Self {
        Self {
            page_: page,
            focused_frame_: RefCell::new(None),
            is_active_: Cell::new(false),
            is_focused_: Cell::new(false),
            is_changing_focused_frame_: Cell::new(false),
            is_emulating_focus_: Cell::new(false),
            emit_: emit,
        }
    }

    /// FocusController's Page (focus_controller.h page_).
    fn Page(&self) -> FocusPageRef {
        self.page_.upgrade().expect("FocusController lives with its Page")
    }

    // Source: focus_controller.h:69; focus_controller.cc:1784-1855
    pub fn SetFocusedFrame(&self, frame: Option<FocusFrameRef>, notify_embedder: bool) {
        self.SetFocusedFrameWithScope(frame, notify_embedder, &FocusDispatchScope::default());
    }

    pub fn SetFocusedFrameWithScope(
        &self,
        frame: Option<FocusFrameRef>,
        notify_embedder: bool,
        scope: &FocusDispatchScope<'_>,
    ) {
        debug_assert!(frame.as_ref().is_none_or(|frame| frame
            .PageIdentity()
            .is_some_and(|page| Rc::ptr_eq(&page, &self.Page().Identity()))));
        if SameFrame(self.FocusedFrameIncludingRemote().as_ref(), frame.as_ref())
            || (self.is_changing_focused_frame_.get() && frame.is_some())
        {
            return;
        }
        self.is_changing_focused_frame_.set(true);
        if let Some(frame) = &frame {
            if let Some(owner) = frame
                .Owner()
                .filter(|&owner| self.IsFencedFrameOwner(owner))
            {
                self.SetFocusedElementWithScope(Some(owner), Some(frame.clone()), scope);
            }
        }
        let old = self.FocusedFrameIncludingRemote();
        let old_local = old.as_ref().filter(|frame| frame.IsLocalFrame()).cloned();
        let new_local = frame.as_ref().filter(|frame| frame.IsLocalFrame()).cloned();
        let old_remote = old.as_ref().filter(|frame| !frame.IsLocalFrame());
        let new_remote = frame
            .as_ref()
            .filter(|frame| !frame.IsLocalFrame())
            .cloned();
        *self.focused_frame_.borrow_mut() = frame;
        let old_owner = old_remote
            .and_then(|frame| frame.Owner())
            .and_then(|owner| self.FrameOwnerDocument(owner).map(|document| (owner, document)));
        let new_owner = new_remote
            .and_then(|frame| frame.Owner())
            .and_then(|owner| self.FrameOwnerDocument(owner).map(|document| (owner, document)));
        if old_owner.as_ref().map(|(owner, _)| owner) != new_owner.as_ref().map(|(owner, _)| owner)
        {
            if let Some((owner, document)) = old_owner {
                document.HandleInterestForHoverOrFocus(owner, false);
            }
            if let Some((owner, document)) = new_owner {
                document.HandleInterestForHoverOrFocus(owner, true);
            }
        }
        if let Some(old) = old_local.filter(|frame| frame.HasView()) {
            old.SetSelectionFrameIsFocused(false);
            old.DispatchWindowEvent("blur", scope);
        }
        if let Some(new) = new_local.filter(|frame| frame.HasView() && self.IsFocused()) {
            new.SetSelectionFrameIsFocused(true);
            new.DispatchWindowEvent("focus", scope);
        }
        self.is_changing_focused_frame_.set(false);
        if notify_embedder {
            if let Some(frame) = self
                .FocusedFrameIncludingRemote()
                .filter(|frame| frame.IsAttached())
            {
                frame.DidFocus();
            }
        }
        // focus_controller.cc NotifyFocusChangedObservers: no FocusChangedObserver
        // is registered in this embedding.
    }

    // Source: focus_controller.h:70; focus_controller.cc:1857-1884
    pub fn FocusDocumentView(&self, frame: Option<FocusFrameRef>, notify_embedder: bool) {
        self.FocusDocumentViewWithScope(frame, notify_embedder, &FocusDispatchScope::default());
    }
    pub fn FocusDocumentViewWithScope(
        &self,
        frame: Option<FocusFrameRef>,
        notify_embedder: bool,
        scope: &FocusDispatchScope<'_>,
    ) {
        debug_assert!(frame.as_ref().is_none_or(|frame| frame
            .PageIdentity()
            .is_some_and(|page| Rc::ptr_eq(&page, &self.Page().Identity()))));
        if SameFrame(self.FocusedFrameIncludingRemote().as_ref(), frame.as_ref()) {
            return;
        }
        if let Some(old) = self.FocusedFrame().filter(|frame| frame.HasView()) {
            if let Some(document) = old.Document() {
                if document.FocusedElement().is_some() {
                    document.ClearFocusedElement(scope);
                }
            }
        }
        let new_local = frame.as_ref().filter(|frame| frame.IsLocalFrame());
        if let Some(new) = new_local.filter(|frame| frame.HasView()) {
            if let Some(document) = new.Document() {
                if let Some(element) = document.FocusedElement() {
                    DispatchFocusEvent(&document, &element, scope);
                }
            }
        }
        if new_local.is_some_and(|frame| !frame.HasView()) {
            return;
        }
        self.SetFocusedFrameWithScope(frame, notify_embedder, scope);
    }

    // Source: focus_controller.h:71; focus_controller.cc:1886-1891
    pub fn FocusedFrame(&self) -> Option<FocusFrameRef> {
        self.FocusedFrameIncludingRemote()
            .filter(|frame| frame.IsLocalFrame())
    }
    // Source: focus_controller.h:72-74
    pub fn FocusedFrameIncludingRemote(&self) -> Option<FocusFrameRef> {
        self.focused_frame_.borrow().clone()
    }
    // Source: focus_controller.h:75; focus_controller.cc:1893-1909
    pub fn FocusedOrMainFrame(&self) -> Option<FocusFrameRef> {
        if let Some(frame) = self.FocusedFrame() {
            return Some(frame);
        }
        let main = self.Page().MainFrame()?;
        let mut frame = Some(main.Top());
        while let Some(current) = frame {
            if current.IsLocalFrame() {
                return Some(current);
            }
            frame = current.TraverseNext();
        }
        Some(main)
    }
    // Source: focus_controller.h:77-78; focus_controller.cc:1911-1914
    pub fn FrameDetached(&self, frame: &FocusFrameRef) {
        if SameFrame(Some(frame), self.FocusedFrameIncludingRemote().as_ref()) {
            self.SetFocusedFrame(None, true);
        }
    }
    // Source: focus_controller.h:80-84; focus_controller.cc:1916-1926
    pub fn FocusedFrameOwnerElement(
        &self,
        current_frame: &FocusFrameRef,
    ) -> Option<Element> {
        let mut frame = self.FocusedFrameIncludingRemote();
        while let Some(current) = frame {
            let parent = current.Parent();
            if SameFrame(parent.as_ref(), Some(current_frame)) {
                return current.Owner();
            }
            frame = parent;
        }
        None
    }
    /// Node::GetDocument() (node.h): the Document of the local frame whose
    /// arena owns `element`, found by the FrameTree's pre-order traversal
    /// (frame_tree.cc TraverseNext) from the main frame.
    pub fn DocumentOf(&self, element: Element) -> Option<FocusDocumentRef> {
        let mut frame = self.Page().MainFrame().map(|main| main.Top());
        while let Some(current) = frame {
            if let Some(document) = current
                .Document()
                .filter(|document| document.Owns(element.AsNode()))
            {
                return Some(document);
            }
            frame = current.TraverseNext();
        }
        None
    }
    /// The Document of `owner` when it is an HTMLFrameOwnerElement
    /// (html_frame_owner_element.h IsFrameOwnerElement).
    fn FrameOwnerDocument(&self, owner: Element) -> Option<FocusDocumentRef> {
        self.DocumentOf(owner)
            .filter(|document| document.IsFrameOwnerElement(owner))
    }
    fn IsFencedFrameOwner(&self, owner: Element) -> bool {
        self.FrameOwnerDocument(owner)
            .is_some_and(|document| document.IsFencedFrameElement(owner))
    }
    // Source: focus_controller.h:86-88; focus_controller.cc:1928-1951
    pub fn IsDocumentFocused(&self, document: &FocusDocumentRef) -> bool {
        self.IsDocumentFocusedWithPageState(document, self.IsActive(), self.IsFocused())
    }
    /// Embeddings with an external native view supply its current activation
    /// and focus values at this same source query; frame identity remains here.
    pub fn IsDocumentFocusedWithPageState(
        &self,
        document: &FocusDocumentRef,
        page_active: bool,
        page_focused: bool,
    ) -> bool {
        if !page_active {
            return false;
        }
        let Some(frame) = self.FocusedFrameIncludingRemote() else {
            return false;
        };
        if let Some(owner) = frame
            .Owner()
            .filter(|&owner| self.IsFencedFrameOwner(owner))
        {
            if SameElement(Some(&owner), document.ActiveElement().as_ref()) {
                return self
                    .DocumentOf(owner)
                    .and_then(|owner_document| owner_document.Frame())
                    .is_some_and(|frame| frame.IsDescendantOf(document.Frame().as_ref()));
            }
        }
        if !page_focused {
            return false;
        }
        frame.IsDescendantOf(document.Frame().as_ref())
    }

    // Source: focus_controller.h:151; focus_controller.cc:1953-1976
    fn FocusHasChanged(&self, scope: &FocusDispatchScope<'_>) {
        let focused = self.IsFocused();
        if !focused {
            if let Some(frame) = self
                .FocusedOrMainFrame()
                .filter(|frame| frame.IsLocalFrame())
            {
                frame.StopAutoscrollWithScope(scope);
            }
        }
        if self.FocusedFrameIncludingRemote().is_none() && focused {
            self.SetFocusedFrame(self.Page().MainFrame(), true);
        }
        if let Some(frame) = self.FocusedFrame().filter(|frame| frame.HasView()) {
            frame.SetSelectionFrameIsFocused(focused);
            let document = frame
                .Document()
                .expect("local frame with view has document");
            DispatchEventsOnWindowAndFocusedElement(&document, focused, scope);
        }
        // focus_controller.cc NotifyFocusChangedObservers: no FocusChangedObserver
        // is registered in this embedding.
    }
    // Source: focus_controller.h:124; focus_controller.cc:1978-1992
    pub fn SetFocused(&self, focused: bool) {
        self.SetFocusedWithScope(focused, &FocusDispatchScope::default());
    }
    pub fn SetFocusedWithScope(&self, focused: bool, scope: &FocusDispatchScope<'_>) {
        debug_assert!(!focused || self.is_active_.get());
        if self.is_focused_.get() == focused {
            return;
        }
        self.is_focused_.set(focused);
        if !self.is_emulating_focus_.get() {
            self.FocusHasChanged(scope);
        }
        if !self.is_focused_.get() && self.Page().IsMainFrameFencedFrameRoot() {
            self.SetFocusedFrame(None, true);
        }
    }
    // Source: focus_controller.h:125
    pub fn IsFocused(&self) -> bool {
        self.is_focused_.get() || self.is_emulating_focus_.get()
    }
    // Source: focus_controller.h:127; focus_controller.cc:1994-2012
    pub fn SetFocusEmulationEnabled(&self, emulate_focus: bool) {
        if emulate_focus == self.is_emulating_focus_.get() {
            return;
        }
        let active = self.IsActive();
        let focused = self.IsFocused();
        self.is_emulating_focus_.set(emulate_focus);
        if self
            .Page()
            .MainFrame()
            .is_none_or(|frame| !frame.IsLocalFrame())
        {
            return;
        }
        if active != self.IsActive() {
            self.ActiveHasChanged();
        }
        if focused != self.IsFocused() {
            self.FocusHasChanged(&FocusDispatchScope::default());
        }
    }
    // Source: focus_controller.h:129; focus_controller.cc:2014-2023
    pub fn UpdateFocusOnNavigationCommit(&self, frame: FocusFrameRef, was_focused: bool) {
        if was_focused {
            self.SetFocusedFrame(Some(frame), true);
            return;
        }
        if self.is_emulating_focus_.get() && frame.IsOutermostMainFrame() {
            self.SetFocusedFrame(Some(frame), true);
        }
    }
}

// Source: focus_controller.cc:2368-2371
fn RelinquishesEditingFocus(document: &FocusDocumentRef, element: Element) -> bool {
    debug_assert!(document.IsEditable(element));
    document.Frame().is_some() && document.HasRootEditableElement(element)
}

impl FocusController {
    // Source: focus_controller.h:117-119; focus_controller.cc:2373-2379
    pub fn SetFocusedElement(
        &self,
        element: Option<Element>,
        frame: Option<FocusFrameRef>,
    ) -> bool {
        let params = FocusParams {
            selection_behavior: SelectionBehaviorOnFocus::kNone,
            ..FocusParams::default()
        };
        self.SetFocusedElementWithParams(element, frame, &params)
    }

    pub fn SetFocusedElementWithScope(
        &self,
        element: Option<Element>,
        frame: Option<FocusFrameRef>,
        scope: &FocusDispatchScope<'_>,
    ) -> bool {
        let params = FocusParams {
            selection_behavior: SelectionBehaviorOnFocus::kNone,
            ..FocusParams::default()
        };
        self.SetFocusedElementWithParamsAndScope(element, frame, &params, scope)
    }
    // Source: focus_controller.h:116; focus_controller.cc:2381-2429
    pub fn SetFocusedElementWithParams(
        &self,
        element: Option<Element>,
        frame: Option<FocusFrameRef>,
        params: &FocusParams,
    ) -> bool {
        self.SetFocusedElementWithParamsAndScope(
            element,
            frame,
            params,
            &FocusDispatchScope::default(),
        )
    }

    pub fn SetFocusedElementWithParamsAndScope(
        &self,
        element: Option<Element>,
        frame: Option<FocusFrameRef>,
        params: &FocusParams,
        scope: &FocusDispatchScope<'_>,
    ) -> bool {
        let old_frame = self.FocusedFrame();
        let old_document = old_frame.as_ref().and_then(|frame| frame.Document());
        let old_element = old_document
            .as_ref()
            .and_then(|document| document.FocusedElement());
        if element.is_some() && SameElement(old_element.as_ref(), element.as_ref()) {
            return true;
        }
        if let (Some(old), Some(document)) = (old_element, &old_document) {
            if document.IsRootEditableElement(old) && !RelinquishesEditingFocus(document, old) {
                return false;
            }
        }
        if let Some(old) = old_frame {
            old.WillChangeInputMethodFocus(scope);
        }
        let new_document = if let Some(element) = element {
            // element->GetDocument().
            self.DocumentOf(element).or_else(|| {
                frame
                    .as_ref()
                    .filter(|frame| frame.IsLocalFrame())
                    .and_then(|frame| frame.Document())
                    .filter(|document| document.Owns(element.AsNode()))
            })
        } else {
            frame
                .as_ref()
                .filter(|frame| frame.IsLocalFrame())
                .and_then(|frame| frame.Document())
        };
        if let Some(new_document) = &new_document {
            if SameDocument(old_document.as_ref(), Some(new_document))
                && SameElement(new_document.FocusedElement().as_ref(), element.as_ref())
            {
                return true;
            }
        }
        if let Some(old) = &old_document {
            if !SameDocument(Some(old), new_document.as_ref()) {
                old.ClearFocusedElement(scope);
            }
        }
        if frame
            .as_ref()
            .is_some_and(|frame| frame.PageIdentity().is_none())
        {
            self.SetFocusedFrameWithScope(None, true, scope);
            return false;
        }
        self.SetFocusedFrameWithScope(frame, true, scope);
        if let Some(document) = new_document {
            if !document.SetFocusedElement(element, params, scope) {
                return false;
            }
        }
        true
    }

    // Source: focus_controller.h:150; focus_controller.cc:2431-2445
    fn ActiveHasChanged(&self) {
        if let Some(frame) = self
            .FocusedOrMainFrame()
            .filter(|frame| frame.IsLocalFrame())
        {
            let document = frame.LocalFrameRootDocument();
            if !document.IsActive() {
                return;
            }
            if document.HasView() {
                (self.emit_)(FocusEffect::InvalidateAllCustomScrollbarsOnActiveChanged {
                    document,
                });
            }
            frame.SelectionPageActivationChanged();
        }
    }
    // Source: focus_controller.h:121; focus_controller.cc:2447-2454
    pub fn SetActive(&self, active: bool) {
        if self.is_active_.get() == active {
            return;
        }
        self.is_active_.set(active);
        if !self.is_emulating_focus_.get() {
            self.ActiveHasChanged();
        }
    }
    // Source: focus_controller.h:122
    pub fn IsActive(&self) -> bool {
        self.is_active_.get() || self.is_emulating_focus_.get()
    }
    // Source: focus_controller.h:131,148; focus_controller.cc:2456-2471
    // FocusChangedObserver registration and notification are omitted: no
    // observer class is registered in this embedding.
    // Source: focus_controller.h:135; focus_controller.cc:2489-2493
    // Rc field ownership and Drop replace tracing; no live tree is copied.
}

// Source: focus_controller.cc:2044-2068,2100-2274. The scope owner performs
// source traversal; Page only supplies the original DOM/Layout/host values.
impl FocusController {
    pub fn AdvanceFocus(
        &self,
        direction: FocusType,
        initial_focus: bool,
        source_capabilities: Option<
            interaction_event_dispatch::core::events::ui_event::InputDeviceCapabilitiesRef,
        >,
    ) -> bool {
        self.AdvanceFocusWithScope(
            direction,
            initial_focus,
            source_capabilities,
            &FocusDispatchScope::default(),
        )
    }

    pub fn AdvanceFocusWithScope(
        &self,
        direction: FocusType,
        initial_focus: bool,
        source_capabilities: Option<
            interaction_event_dispatch::core::events::ui_event::InputDeviceCapabilitiesRef,
        >,
        scope: &FocusDispatchScope<'_>,
    ) -> bool {
        assert!(matches!(
            direction,
            FocusType::kForward | FocusType::kBackward
        ));
        // The whole Tab traversal (search, then Element::focus with its
        // scroll into view), with the navigation's work counters.
        let counts_before = super::focus_navigation::FocusNavigationCounts::Current();
        let mut trace = browser_tracing::span("interaction_focus", "FocusController.AdvanceFocus");
        let advanced =
            self.AdvanceFocusInDocumentOrder(direction, initial_focus, source_capabilities, scope);
        super::focus_navigation::FocusNavigationCounts::Current()
            .Since(counts_before)
            .Record(&mut trace);
        trace.set("advanced", advanced as u8 as f64);
        advanced
    }

    // Source: focus_controller.cc:2100-2274 (AdvanceFocusInDocumentOrder).
    fn AdvanceFocusInDocumentOrder(
        &self,
        direction: FocusType,
        initial_focus: bool,
        source_capabilities: Option<
            interaction_event_dispatch::core::events::ui_event::InputDeviceCapabilitiesRef,
        >,
        scope: &FocusDispatchScope<'_>,
    ) -> bool {
        let Some(frame) = self
            .FocusedOrMainFrame()
            .filter(|frame| frame.IsLocalFrame())
        else {
            return false;
        };
        let Some(document) = frame.Document() else {
            return false;
        };
        let current = if initial_focus {
            None
        } else {
            document.SequentialFocusNavigationStartingPoint(direction)
        };
        {
            let _trace = browser_tracing::span(
                "interaction_focus",
                "FocusController.UpdateStyleAndLayoutForFocus",
            );
            document.UpdateStyleAndLayoutForFocus();
        }
        let tree = document.FocusNavigation();
        if let (Some(current), Some(focused)) = (current, document.FocusedElement()) {
            if tree
                .NodeForElement(focused)
                .and_then(|node| tree.ScrollMarkerOrigin(node))
                == Some(current)
                && tree.IsKeyboardFocusable(current)
            {
                self.SetFocusedFrameWithScope(document.Frame(), true, scope);
                if let Some(element) = tree.Element(current) {
                    document.FocusElement(
                        element,
                        &FocusParams {
                            selection_behavior: SelectionBehaviorOnFocus::kReset,
                            r#type: direction,
                            source_capabilities,
                            focus_trigger:
                                crate::core::dom::focus_params::FocusTrigger::kUserGesture,
                            ..FocusParams::default()
                        },
                        scope,
                    );
                    return true;
                }
            }
        }
        let current_in_tree_scope = current.filter(|&current| {
            let root = tree.TreeScopeRoot(current);
            root == tree.Root() || tree.ShadowHost(root).is_some()
        });
        let navigation = if let Some(current) = current_in_tree_scope {
            super::focus_navigation::ScopedFocusNavigation::ForElement(tree, current)
        } else {
            super::focus_navigation::ScopedFocusNavigation::ForDocument(tree)
        };
        let find_before = super::focus_navigation::FocusNavigationCounts::Current();
        let mut find_trace = browser_tracing::span(
            "interaction_focus",
            "FocusController.FindFocusableElementAcrossFocusScopes",
        );
        let mut element = navigation.FindAcrossScopes(direction);
        if element.is_none() {
            let local_root = frame.LocalFrameRoot();
            if !SameFrame(Some(&local_root), Some(&frame.Top())) {
                document.ClearFocusedElement(scope);
                document.ClearSequentialFocusNavigationStartingPoint();
                self.SetFocusedFrameWithScope(None, true, scope);
                if let Some(remote) = local_root.Parent() {
                    remote.AdvanceFocusFromRemote(direction, &local_root);
                    return true;
                }
                return false;
            }
            if (!initial_focus || self.Page().IsMainFrameFencedFrameRoot())
                && self.Page().CanTakeFocus(direction)
            {
                document.ClearFocusedElement(scope);
                document.ClearSequentialFocusNavigationStartingPoint();
                self.SetFocusedFrameWithScope(None, true, scope);
                self.Page().TakeFocus(direction);
                return true;
            }
            let Some(main) = self.Page().MainFrame().filter(|frame| frame.IsLocalFrame()) else {
                return false;
            };
            let Some(main_document) = main.Document() else {
                return false;
            };
            element = super::focus_navigation::ScopedFocusNavigation::ForDocument(
                main_document.FocusNavigation(),
            )
            .FindAcrossScopes(direction);
        }
        super::focus_navigation::FocusNavigationCounts::Current()
            .Since(find_before)
            .Record(&mut find_trace);
        drop(find_trace);
        let Some(element) = element else {
            return false;
        };
        if SameElement(Some(&element), document.FocusedElement().as_ref()) {
            if !SameFrame(self.FocusedFrame().as_ref(), document.Frame().as_ref()) {
                self.SetFocusedFrameWithScope(document.Frame(), true, scope);
                DispatchFocusEvent(&document, &element, scope);
            }
            return true;
        }
        // element->GetDocument(): the found element may be in a child frame.
        let Some(new_document) = self.DocumentOf(element) else {
            return false;
        };
        let remote_frame = new_document
            .ContentFrame(element)
            .is_some_and(|frame| !frame.IsLocalFrame());
        if new_document.IsFrameOwnerElement(element)
            && (remote_frame
                || !new_document.IsPlugin(element)
                || !new_document.IsKeyboardFocusable(element))
        {
            if new_document.ContentFrame(element).is_none() {
                return false;
            }
            document.ClearFocusedElement(scope);
            if let Some(remote) = new_document
                .ContentFrame(element)
                .filter(|frame| !frame.IsLocalFrame())
            {
                remote.AdvanceFocusFromRemote(direction, &frame);
            } else {
                self.SetFocusedFrameWithScope(new_document.ContentFrame(element), true, scope);
            }
            return true;
        }
        if !SameDocument(Some(&new_document), Some(&document)) {
            document.ClearFocusedElement(scope);
            document.ClearSequentialFocusNavigationStartingPoint();
        }
        self.SetFocusedFrameWithScope(new_document.Frame(), true, scope);
        let params = FocusParams {
            selection_behavior: SelectionBehaviorOnFocus::kReset,
            r#type: direction,
            source_capabilities,
            focus_trigger: crate::core::dom::focus_params::FocusTrigger::kUserGesture,
            ..FocusParams::default()
        };
        let focus_before = super::focus_navigation::FocusNavigationCounts::Current();
        let mut focus_trace =
            browser_tracing::span("interaction_focus", "FocusController.FocusElement");
        new_document.FocusElement(element, &params, scope);
        super::focus_navigation::FocusNavigationCounts::Current()
            .Since(focus_before)
            .Record(&mut focus_trace);
        true
    }
}
