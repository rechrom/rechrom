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
    local_frame_selection::{FrameSelectionEffect, FrameSelectionValue, PageFrameSelectionHost},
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
use layout::values::DOMSelection;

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
    fn ApplyNativeScrollResult(&self, _: layout::values::NativeScrollResult) {}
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
    fn DocumentLifecycle(&self) -> Rc<dom::document_lifecycle::DocumentLifecycle> {
        Rc::new(dom::document_lifecycle::DocumentLifecycle::Inactive())
    }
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
    fn SuppressScrollAnchoringForNode(&self, _: Option<u64>) -> layout::queries::SuppressScrollAnchorScope {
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
    fn ReadPrimarySelection(&self) -> Result<PrimaryClipboardSnapshot, ClipboardHostError> {
        unreachable!("test frame: ReadPrimarySelection")
    }
    fn ReadClipboard(&self) -> Result<PrimaryClipboardSnapshot, ClipboardHostError> {
        unreachable!("test frame: ReadClipboard")
    }
    fn WriteClipboard(&self, _: &PrimaryClipboardSnapshot) -> Result<(), ClipboardHostError> {
        unreachable!("test frame: WriteClipboard")
    }
    fn IsFocusedOrMainFrame(&self) -> bool {
        true
    }
    fn ApplyEffect(&self, _: FrameSelectionEffect) {}
    fn CurrentEventType(&self) -> Option<String> {
        None
    }
    fn EditorFrameClient(&self) -> Option<Rc<dyn EditorFrameClient>> {
        None
    }
    fn AbsoluteSelectionBounds(&self) -> gfx::Rect {
        Default::default()
    }
    fn ScrollSelectionRectToVisible(&self, _: u64, _: gfx::Rect, _: SelectionAlignment) {}
}
