// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/dom/element.h:231-235 (the value is
// FocusUnit's, interaction_focus::core::dom::element)
pub use interaction_focus::core::dom::element::SelectionBehaviorOnFocus;

/// Element's live FrameSelection and LayoutObject leaves. Selection values
/// retain canonical DOM positions; the Element algorithm owns neither a range
/// cache nor a second selection owner. The subclass override for text controls
/// is separate from this ordinary Element implementation.
pub trait ElementSelectionOnFocus {
    type Selection;
    fn IsRootEditableElement(&self) -> bool;
    fn HasFrame(&self) -> bool;
    fn VisibleSelectionRootEditableElementIsThis(&self) -> bool;
    fn SelectionAtFirstPositionInOrBeforeNode(&self) -> Self::Selection;
    fn RemoveVisibleSelectionInDOMSelectionEnabled(&self) -> bool;
    fn CreateVisibleSelection(&self, selection: Self::Selection) -> Self::Selection;
    fn SetSelection(
        &self,
        selection: Self::Selection,
        options: crate::core::editing::set_selection_options::SetSelectionOptions,
    );
    fn RevealSelection(&self);
    fn HasLayoutObject(&self) -> bool;
    fn IsLayoutEmbeddedContent(&self) -> bool;
    /// ScrollRectToVisible(BoundingBoxForScrollIntoView), with the default
    /// CenterIfNeeded alignment and align_x.rect_partial = kNoScroll.
    fn ScrollBoundingBoxForFocusIntoView(&self);
}

// Source: third_party/blink/renderer/core/dom/element.cc:8696-8760.
pub fn UpdateSelectionOnFocus<E: ElementSelectionOnFocus>(
    element: &E,
    selection_behavior: SelectionBehaviorOnFocus,
    options: &crate::core::html::focus_options::FocusOptions,
) {
    use crate::core::editing::set_selection_options::SetSelectionOptions;
    if selection_behavior == SelectionBehaviorOnFocus::kNone {
        return;
    }
    if element.IsRootEditableElement() {
        if !element.HasFrame() {
            return;
        }
        if element.VisibleSelectionRootEditableElementIsThis() {
            if !options.prevent_scroll {
                element.RevealSelection();
            }
            return;
        }
        let selection = element.SelectionAtFirstPositionInOrBeforeNode();
        let selection = if element.RemoveVisibleSelectionInDOMSelectionEnabled() {
            element.CreateVisibleSelection(selection)
        } else {
            selection
        };
        element.SetSelection(
            selection,
            SetSelectionOptions {
                should_close_typing: true,
                should_clear_typing_style: true,
                do_not_set_focus: true,
                ..SetSelectionOptions::default()
            },
        );
        if !options.prevent_scroll {
            element.RevealSelection();
        }
    } else if element.HasLayoutObject() && !element.IsLayoutEmbeddedContent() {
        if !options.prevent_scroll {
            element.ScrollBoundingBoxForFocusIntoView();
        }
    }
}

// Element's native arrow-key and focusability virtuals (element.h:237-241,
// element.cc:8954-9042) are FocusUnit code: interaction_focus
// core/dom/element.rs.
pub use interaction_focus::core::dom::element::{
    ElementMouseFocusability, ElementNativeArrowKeyState, FocusableState, IsFocusableState,
    IsMouseFocusable, NativeArrowKeyAxes,
};

// Source: third_party/blink/renderer/core/dom/element.h:251-297.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandEventType {
    kNone,
    kCustom,
    kTogglePopover,
    kHidePopover,
    kShowPopover,
    kShowModal,
    kClose,
    kRequestClose,
    kToggle,
    kOpen,
    kShowPicker,
    kStepUp,
    kStepDown,
    kToggleFullscreen,
    kRequestFullscreen,
    kExitFullscreen,
    kPlayPause,
    kPause,
    kPlay,
    kToggleMuted,
    kPageUp,
    kPageDown,
    kPageLeft,
    kPageRight,
    kPageBlockStart,
    kPageBlockEnd,
    kPageInlineStart,
    kPageInlineEnd,
    kToggleOverscroll,
    kShowOverscroll,
    kHideOverscroll,
}

// Source: third_party/blink/renderer/core/dom/element.h:1278-1290.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateBehavior {
    kStyleAndLayout,
    kNoneForAccessibility,
    kNoneForFocusManagement,
    kAssertNoLayoutUpdates,
}

// Source: third_party/blink/renderer/core/dom/element.h:2148.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BaseAppearanceValue {
    kBaseSelect,
    kBase,
}

// Source: third_party/blink/renderer/core/dom/element.h:825-831.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttributeModificationReason {
    kDirectly,
    kByParser,
    kByCloning,
    kByMoveToNewDocument,
    kBySynchronizationOfLazyAttribute,
}

// Source: element.cc:9184-9203. Node identity and traversal remain with DOM;
// HasActivationBehavior is the retained source subclass's virtual operation.
pub trait ClickableControlNode {
    fn Target(&self) -> interaction_event_dispatch::core::dom::events::event::EventTargetRef;
    fn IsElement(&self) -> bool;
    fn IsFormControlElement(&self) -> bool;
    fn OwnerShadowHost(&self) -> Option<std::rc::Rc<dyn ClickableControlNode>>;
    fn ParentOrShadowHost(&self) -> Option<std::rc::Rc<dyn ClickableControlNode>>;
    fn HasActivationBehavior(&self) -> bool;
}
pub fn IsClickableControl(
    owner: &interaction_event_dispatch::core::dom::events::event::EventTargetRef,
    node: Option<std::rc::Rc<dyn ClickableControlNode>>,
) -> bool {
    IsClickableControlWithOperations(owner, node, &SourceClickableControlOperations)
}

// Source: third_party/blink/renderer/core/dom/element.cc:9184-9205.
// The live DOM supplies identity/ancestry and source subclass facts only.
pub trait ClickableControlOperations<N, L = N> {
    fn IsElement(&self, node: &N) -> bool;
    fn IsFormControlElement(&self, node: &N) -> bool;
    fn OwnerShadowHost(&self, node: &N) -> Option<N>;
    fn ParentOrShadowHostNode(&self, node: &N) -> Option<N>;
    fn HasActivationBehavior(&self, node: &N) -> bool;
    fn SameNode(&self, left: &L, right: &N) -> bool;
}
pub fn IsClickableControlWithOperations<N, L>(
    element: &L,
    node: Option<N>,
    operations: &dyn ClickableControlOperations<N, L>,
) -> bool {
    let Some(mut node) = node.filter(|node| operations.IsElement(node)) else {
        return false;
    };
    if operations.IsFormControlElement(&node) {
        return true;
    }
    if operations
        .OwnerShadowHost(&node)
        .is_some_and(|host| operations.IsFormControlElement(&host))
    {
        return true;
    }
    while !operations.SameNode(element, &node) {
        if operations.HasActivationBehavior(&node) {
            return true;
        }
        let Some(parent) = operations.ParentOrShadowHostNode(&node) else {
            break;
        };
        node = parent;
    }
    false
}

struct SourceClickableControlOperations;
impl
    ClickableControlOperations<
        std::rc::Rc<dyn ClickableControlNode>,
        interaction_event_dispatch::core::dom::events::event::EventTargetRef,
    > for SourceClickableControlOperations
{
    fn IsElement(&self, node: &std::rc::Rc<dyn ClickableControlNode>) -> bool {
        node.IsElement()
    }
    fn IsFormControlElement(&self, node: &std::rc::Rc<dyn ClickableControlNode>) -> bool {
        node.IsFormControlElement()
    }
    fn OwnerShadowHost(
        &self,
        node: &std::rc::Rc<dyn ClickableControlNode>,
    ) -> Option<std::rc::Rc<dyn ClickableControlNode>> {
        node.OwnerShadowHost()
    }
    fn ParentOrShadowHostNode(
        &self,
        node: &std::rc::Rc<dyn ClickableControlNode>,
    ) -> Option<std::rc::Rc<dyn ClickableControlNode>> {
        node.ParentOrShadowHost()
    }
    fn HasActivationBehavior(&self, node: &std::rc::Rc<dyn ClickableControlNode>) -> bool {
        node.HasActivationBehavior()
    }
    fn SameNode(
        &self,
        left: &interaction_event_dispatch::core::dom::events::event::EventTargetRef,
        right: &std::rc::Rc<dyn ClickableControlNode>,
    ) -> bool {
        std::rc::Rc::ptr_eq(left, &right.Target())
    }
}
