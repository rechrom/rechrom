//! Test frames built the way the Page builds a LocalFrame's Interaction: the
//! Document bind (`InteractionEngine::DidBindDocument`'s unit steps, here
//! `BindDocumentInputLifecycle` as for an engine-less Interaction), then the
//! LocalFrame's focus owners through the `Bind` door
//! (`InteractionBinding::FocusNavigation`, browser `page/opening.rs` and
//! `page/local_frame_focus.rs`), before any owner (FormController, the frame
//! dispatcher) runs over the Document.
//!
//! The host is a frame without a LocalFrameView: Layout reads answer "no
//! view", lifecycle barriers and embedder notifications do nothing, and the
//! FrameSelection leaves a test does not reach panic with their name.
use std::rc::Rc;

use interaction_editing::core::editing::{
    commands::clipboard_commands::{ClipboardHostError, PrimaryClipboardSnapshot},
    editing_behavior::InteractionTextSettings,
    editor::EditorFrameClient,
    frame_selection::{SelectionAlignment, SelectionFocusEffects},
    local_frame_selection::{
        CompositionTextQuery, CompositionTextResult, FrameSelectionEffect, FrameSelectionSettings,
        FrameSelectionValue, PageFrameSelectionHost, SelectionTextOverflowOwner,
    },
    serializers::{
        markup_sanitization::MarkupSanitizationHost, styled_markup_serializer::SerializationError,
    },
};
use interaction_focus::core::{
    frame::local_frame_focus::LocalFrameFocusHost,
    page::{
        focus_controller::{FocusController, FocusDispatchScope, FocusFrameRef},
        focus_navigation_owner::{
            FocusNavigationFrameEffect, FocusNavigationFrameTree, FocusNavigationPolicy,
        },
    },
};
use interaction_focus::public::mojom::input::focus_type::FocusType;
use layout::editing::DOMSelection;

use crate::{
    focus_unit::{FocusDocumentEventTarget, FrameFocusEmbedder},
    interaction_contract::InteractionDocument,
    mutation::InteractionBinding,
    page_interaction::Interaction,
};

/// Binds `engine` to `document` as the Page binds a LocalFrame's
/// Interaction: the Document first, then its focus owners (and with them the
/// Document's FrameSelection).
pub(crate) fn BindTestFrame(engine: &Interaction<'static>, document: &InteractionDocument) {
    engine.BindDocumentInputLifecycle(document);
    let host = Rc::new(TestFrameHost);
    assert!(engine.Bind(InteractionBinding::FocusNavigation {
        host: host.clone(),
        embedder: host,
        policy: FocusNavigationPolicy {
            tabs_to_links: true,
            spatial_navigation_enabled: false,
        },
        effects: Rc::new(|_| {}),
    }));
}

/// A LocalFrame with a Document and no LocalFrameView.
pub(crate) struct TestFrameHost;

impl LocalFrameFocusHost for TestFrameHost {
    fn WithLayout(&self, _: &mut dyn FnMut(&layout::LayoutEngine)) -> bool {
        false
    }
    fn WithLayoutMut(&self, _: &mut dyn FnMut(&mut layout::LayoutEngine)) -> bool {
        false
    }
    fn UpdateStyleAndLayoutTree(&self) {}
    fn UpdateStyleAndLayout(&self) {}
    fn UpdateStyleAndLayoutForNode(&self, _: u64) {}
    fn HasView(&self) -> bool {
        false
    }
    fn IsPageFocused(&self) -> bool {
        false
    }
    fn FrameTree(&self) -> Option<Rc<dyn FocusNavigationFrameTree>> {
        None
    }
    fn PageFocusTarget(&self, _: u64) -> Option<(Rc<FocusController>, FocusFrameRef, dom::Element)> {
        None
    }
    fn CanTakeFocus(&self, _: FocusType) -> bool {
        false
    }
    fn TakeFocus(&self, _: FocusType) {}
    fn FrameEffect(&self, _: FocusNavigationFrameEffect) {}
    fn StopAutoscroll(&self, _: &FocusDispatchScope<'_>) {}
    fn HandleInterestForHoverOrFocus(&self, _: u64, _: bool) {}
    fn ApplyNativeScrollResult(&self, _: layout::scroll::NativeScrollResult) {}
    fn FocusedElementChanged(&self, _: Option<u64>, _: Option<u64>, _: FocusType) {}
}

impl FrameFocusEmbedder for TestFrameHost {
    fn FrameSelectionHost(&self) -> Rc<dyn PageFrameSelectionHost> {
        Rc::new(TestFrameHost)
    }
    fn DocumentEvents(&self, _: u128) -> Option<Rc<FocusDocumentEventTarget>> {
        None
    }
}

impl SelectionFocusEffects<FrameSelectionValue> for TestFrameHost {
    fn PageIsActive(&self) -> bool {
        false
    }
    fn PublishFocusState(&self, _: bool, _: bool) {}
    fn FocusedElementFocusStateChanged(&self) {}
    fn HasLayoutView(&self) -> bool {
        false
    }
    fn InvalidateStyleAndPaintForSelection(&self) {}
    fn UpdateStyleAndLayoutTree(&self) {}
    fn UpdateStyleAndLayoutForSelection(&self) {}
    fn DocumentIsEditable(&self) -> bool {
        false
    }
    fn SelectionAtBodyStart(&self) -> Option<FrameSelectionValue> {
        None
    }
    fn SetCaretEnabled(&self, _: bool) {}
    fn CapsLockStateMayHaveChanged(&self, _: bool) {}
}

impl PageFrameSelectionHost for TestFrameHost {
    fn CurrentKeyboardModifiers(
        &self,
    ) -> Result<interaction_input::ui::events::keyboard_modifiers::NativeKeyboardModifiers, &'static str> {
        Err("test frame has no keyboard")
    }
    fn FocusEffects(&self) -> Rc<dyn SelectionFocusEffects<FrameSelectionValue>> {
        Rc::new(TestFrameHost)
    }
    fn InteractionTextSettings(&self) -> Option<InteractionTextSettings> {
        None
    }
    fn SuppressScrollAnchoringForNode(&self, _: Option<u64>) -> layout::scroll::SuppressScrollAnchorScope {
        unreachable!("test frame: SuppressScrollAnchoringForNode")
    }
    fn SelectedHtmlForClipboard(&self, _: DOMSelection) -> Result<Vec<u16>, SerializationError> {
        unreachable!("test frame: SelectedHtmlForClipboard")
    }
    fn SerializeParagraphForMove(
        &self,
        _: DOMSelection,
        _: Option<u64>,
    ) -> Result<Vec<u16>, SerializationError> {
        unreachable!("test frame: SerializeParagraphForMove")
    }
    fn MarkupSanitizationHost(&self) -> Rc<dyn MarkupSanitizationHost> {
        unreachable!("test frame: MarkupSanitizationHost")
    }
    fn ElementIsStyledSpanOrHtmlEquivalent(
        &self,
        _: u64,
    ) -> Result<bool, cssom::editing_style::EditingStyleError> {
        unreachable!("test frame: ElementIsStyledSpanOrHtmlEquivalent")
    }
    fn ApplyEditingStyle(
        &self,
        _: cssom::editing_style::ApplyStyleOperation,
    ) -> Result<cssom::editing_style::ApplyStyleResult, cssom::editing_style::EditingStyleError> {
        unreachable!("test frame: ApplyEditingStyle")
    }
    fn EditingStyleApplication(
        &self,
        _: cssom::CSSInlineStyle,
        _: &[(foundation::CSSPropertyID, foundation::CSSValueID, foundation::QualifiedName)],
    ) -> Result<cssom::editing_style::EditingStyleApplication, cssom::editing_style::EditingStyleError> {
        unreachable!("test frame: EditingStyleApplication")
    }
    fn ReplacementEditingStyle(
        &self,
        _: cssom::editing_style::ReplacementStyleOperation,
    ) -> Result<cssom::editing_style::ReplacementStyleResult, cssom::editing_style::EditingStyleError> {
        unreachable!("test frame: ReplacementEditingStyle")
    }
    fn EditingStyle(
        &self,
        _: cssom::editing_style::EditingStyleOperation,
    ) -> Result<cssom::CSSInlineStyle, cssom::editing_style::EditingStyleError> {
        unreachable!("test frame: EditingStyle")
    }
    fn CompositionText(&self, _: CompositionTextQuery) -> Option<CompositionTextResult> {
        None
    }
    fn ReadPrimarySelection(&self) -> Result<PrimaryClipboardSnapshot, ClipboardHostError> {
        unreachable!("test frame: ReadPrimarySelection")
    }
    fn ReadClipboard(&self) -> Result<PrimaryClipboardSnapshot, ClipboardHostError> {
        unreachable!("test frame: ReadClipboard")
    }
    fn WriteClipboard(&self, _: &PrimaryClipboardSnapshot) -> Result<(), ClipboardHostError> {
        unreachable!("test frame: WriteClipboard")
    }
    fn HasFrame(&self) -> bool {
        true
    }
    fn IsFocusedOrMainFrame(&self) -> bool {
        true
    }
    fn ViewportToContentsPoint(&self, _: (i32, i32)) -> Option<(i32, i32)> {
        None
    }
    fn Settings(&self) -> FrameSelectionSettings {
        FrameSelectionSettings::default()
    }
    fn ApplyEffect(&self, _: FrameSelectionEffect) {}
    fn CurrentEventType(&self) -> Option<String> {
        None
    }
    fn EditorFrameClient(&self) -> Option<Rc<dyn EditorFrameClient>> {
        None
    }
    fn EnclosingTextControlIsOutsideShadowTree(&self, _: Option<DOMSelection>) -> bool {
        false
    }
    fn CaretSelectionForContentsPoint(&self, _: (i32, i32)) -> Option<DOMSelection> {
        None
    }
    fn UpdateStyleAndLayoutForSelection(&self) {}
    fn ComputeVisibleSelectionRootEditableElementDeprecated(&self, _: Option<DOMSelection>) -> Option<u64> {
        None
    }
    fn CreateVisibleSelection(&self, selection: Option<DOMSelection>) -> Option<DOMSelection> {
        selection
    }
    fn VisibleSelectionRootEditableElement(&self, _: Option<DOMSelection>) -> Option<u64> {
        None
    }
    fn VisibleSelectionStartAnchor(&self, _: Option<DOMSelection>) -> Option<u64> {
        None
    }
    fn SelectionAtFirstPositionInOrBeforeNode(&self, _: u64) -> Option<DOMSelection> {
        None
    }
    fn HasLayoutObject(&self, _: u64) -> bool {
        false
    }
    fn ContainingBlockForTextOverflow(&self, _: u64) -> Option<SelectionTextOverflowOwner> {
        None
    }
    fn UpdateStyleAndLayoutForNode(&self, _: u64) {}
    fn AbsoluteCaretBounds(&self) -> foundation::gfx::Rect {
        Default::default()
    }
    fn AbsoluteCaretBoundsOfVisibleFocus(&self, _: Option<DOMSelection>) -> foundation::gfx::Rect {
        Default::default()
    }
    fn AbsoluteSelectionBounds(&self) -> foundation::gfx::Rect {
        Default::default()
    }
    fn ScrollSelectionRectToVisible(&self, _: u64, _: foundation::gfx::Rect, _: SelectionAlignment) {}
}
