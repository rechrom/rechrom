// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/editing/editing_behavior.h:46-134
// (the platform editing behavior predicates), public/mojom/webpreferences
// EditingBehavior, core/frame/settings.h GetEditingBehaviorType and
// Platform::DefaultLocale.
//
// Page settings values every frame's view lends (PageViewState::
// text_settings), defined in the output leaf so the layer-1 FrameView can
// carry them; `interaction_editing::core::editing::editing_behavior`
// re-exports them.

/// Source mojom::EditingBehavior, used by the retained Page Settings owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditingBehaviorType {
    Mac,
    Windows,
    Unix,
    Android,
    ChromeOS,
}
impl EditingBehaviorType {
    /// Source editing_behavior.h:58-66.
    pub fn ShouldConsiderSelectionAsDirectional(self) -> bool {
        self != Self::Mac
    }
    pub fn ShouldCenterAlignWhenSelectionIsRevealed(self) -> bool {
        self == Self::Mac
    }
    /// Source core/editing/editing_behavior.h:85-88.
    pub fn ShouldSelectOnContextualMenuClick(self) -> bool {
        matches!(self, Self::Mac | Self::ChromeOS)
    }
}

impl EditingBehaviorType {
    /// editing_behavior.h:131-134: platform behavior, not clipboard availability.
    pub fn SupportsGlobalSelection(self) -> bool {
        !matches!(self, Self::Windows | Self::Mac)
    }
}

impl EditingBehaviorType {
    // editing_behavior.h:46-50,79-81,94-105.
    pub fn ShouldAlwaysGrowSelectionWhenExtendingToBoundary(self) -> bool {
        self == Self::Mac
    }
    pub fn ShouldExtendSelectionByWordOrLineAcrossCaret(self) -> bool {
        self != Self::Mac
    }
    pub fn ShouldSkipSpaceWhenMovingRight(self) -> bool {
        self == Self::Windows
    }
    pub fn ShouldMoveCaretToHorizontalBoundaryWhenPastTopOrBottom(self) -> bool {
        !matches!(self, Self::Windows | Self::Android | Self::ChromeOS)
    }
}

impl EditingBehaviorType {
    /// editing_behavior.h:107-120.
    pub fn ShouldUndoOfDeleteSelectText(self) -> bool {
        self == Self::Mac
    }
    pub fn ShouldMergeContentWithTablesOnBackspace(self) -> bool {
        self == Self::Mac
    }
}

impl EditingBehaviorType {
    /// editing_behavior.h:69-74.
    pub fn ShouldToggleStyleBasedOnStartOfSelection(self) -> bool {
        self == Self::Mac
    }
}

/// Settings::GetEditingBehaviorType and Platform::DefaultLocale inputs. The
/// embedding supplies its actual UI locale independently of document lang.
#[derive(Clone, Debug)]
pub struct InteractionTextSettings {
    pub smart_insert_delete_enabled: bool,
    pub editing_behavior: EditingBehaviorType,
    pub ui_locale: icu::intl::TextBreakLocale,
    pub collation: Option<std::sync::Arc<dyn icu::intl::CollationProvider>>,
}
