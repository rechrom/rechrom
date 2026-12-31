// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/dom/element.h:231-235 (the value is
// FocusUnit's, interaction_focus::core::dom::element)
pub use interaction_focus::core::dom::element::SelectionBehaviorOnFocus;

// Element's native arrow-key and focusability virtuals (element.h:237-241,
// element.cc:8954-9042) are FocusUnit code: interaction_focus
// core/dom/element.rs.
pub use interaction_focus::core::dom::element::{
    FocusableState, IsFocusableState,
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
