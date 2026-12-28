//! LocalFrame::Selection(): the frame's retained FrameSelection over the
//! existing Layout editing-state owner (EditingUnit, step C5b).
//! Chromium: core/editing/frame_selection.cc:253-465,1390-1442;
//! selection_editor.cc:140-170. No selection endpoints are retained here.

use crate::core::editing::editing_owners::InteractionDocument;
use crate::core::editing::frame_selection_view::FrameSelectionView;
use crate::core::editing::{
    frame_selection::{
        FrameSelection, FrameSelectionFeatures, RevealExtentOption, SelectionAlignment,
        SelectionFocusEffects,
    },
    set_selection_options::{SetSelectionBy, SetSelectionOptions},
};
use interaction_hit_testing::frame::InteractionFrameId;
use layout::values::{DOMSelection, EditingPosition, EditingTextAffinity, SelectionState};
use std::rc::{Rc, Weak};

pub use crate::core::editing::editing_position_context::{
    CaretSelectionForContentsHit, CompositionMarkerOwner, CompositionMarkerUpdate,
    CompositionTextQuery, CompositionTextResult, QueryCompositionText, TypingDeletionGeometryQuery,
    TypingDeletionGeometryResult,
};
pub use crate::core::editing::editing_position_context::{
    CurrentDOMSelectionForFocus, DragCaretForSelection, FrameCaretForSelection,
    FrameCaretPosition, FrameSelectionValue,
};

#[derive(Clone, Copy, Default)]
pub struct FrameSelectionSettings {
    pub features: FrameSelectionFeatures,
    pub remove_visible_selection_in_dom_selection: bool,
    pub text_overflow_clip_with_selection: bool,
}

impl FrameSelectionSettings {
    /// The Settings and RuntimeEnabledFeatures FrameSelection reads
    /// (frame_selection.cc). EditingBehavior is read from the live Page.
    pub fn FromRuntimeFeatures() -> Self {
        Self {
            features: FrameSelectionFeatures {
                bidi_visual_order_caret_movement:
                    foundation::RuntimeEnabledFeatures::BidiVisualOrderCaretMovementEnabled(),
                notify_unchanged: true,
                per_element_selectionchange:
                    foundation::RuntimeEnabledFeatures::DispatchSelectionchangeEventPerElementEnabled(),
            },
            remove_visible_selection_in_dom_selection:
                foundation::RuntimeEnabledFeatures::RemoveVisibleSelectionInDOMSelectionEnabled(),
            text_overflow_clip_with_selection:
                foundation::RuntimeEnabledFeatures::TextOverflowClipWithSelectionEnabled(),
        }
    }
}

/// Opaque native LayoutObject identity used only during the synchronous
/// SelectionEditor transaction. Anonymous containing blocks have no DOM id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelectionTextOverflowOwner(pub usize);

/// FrameSelection's effects on owners Interaction does not hold: the
/// frame's FrameCaret (the caret blink timer and enabled state, which Paint
/// reads from the frame's editing state), DocumentLoader's initial scroll
/// state, the Window's selectionchange task queue, ChromeClient's cursor
/// and the frame's visual update. The Layout,
/// Style and DOM parts of each source step run in Interaction first (over
/// the frame's FrameHost and Document); only the outward remainder is
/// routed here.
pub enum FrameSelectionEffect {
    /// ChromeClient::SetCursor(PointerCursor()).
    SetPointerCursor,
    CloseTyping,
    ClearTypingStyle,
    ClearDocumentCachedRange,
    /// SelectionEditor updated LayoutObject::SetContainsSelectionFocus on the
    /// frame's LayoutSelection (selection_editor.cc); the changed containing
    /// block's text-overflow layout is invalidated at the frame's next
    /// layout. None: no resident LayoutObject changed.
    TextOverflowSelectionFocusChanged(Option<u64>),
    /// FrameSelection::NotifyDisplayLockForSelectionChange ran on the
    /// Document (frame_selection.cc:1184-1203); the frame repaints.
    NotifyDisplayLock,
    ScheduleVisualUpdateForVisualOverflow,
    StopCaretBlinkTimer,
    /// FrameCaret::SetCaretEnabled (frame_selection.cc:1229).
    SetCaretEnabled(bool),
    /// LocalFrame::ScheduleVisualUpdate after an in-place style or paint
    /// invalidation of the frame's own owners.
    ScheduleVisualUpdate,
    UpdateAppearance,
    NotifyTextControlOfSelectionChange(SetSelectionBy),
    NotifyAccessibilityForSelectionChange,
    NotifyCompositorForSelectionChange,
    NotifyEventHandlerForSelectionChange,
    /// FrameSelection / TextControlElement::ScheduleSelectionchangeEvent
    /// (frame_selection.cc, text_control_element.cc): a selectionchange task
    /// at `target` (the Document node or the enclosing text control) on the
    /// frame's Window.
    ScheduleSelectionchange {
        target: u64,
    },
    RespondToChangedSelection,
    DidChangeSelectionAfterCommand {
        is_caret: bool,
    },
    HandleAXEditableTextContentChanged {
        anchor: Option<DOMSelection>,
    },
    SpellCheckerRespondToChangedContents,
    SpellCheckerRespondToChangedSelection,
    FrameClientDidChangeContents,
    MarkInitialScrollWasScrolledByUser,
}

/// StyledMarkupSerializer over a frame's Document, its updated LayoutView and
/// StyleEngine, and the staging-Document factory of markup sanitization.
// Kept: embedder service, StyledMarkupSerializer over the frame's StyleEngine and LayoutView (styled_markup_serializer.cc, serialization.cc:783-824); impl in browser (PageMarkupSerializer).
pub trait EditingMarkupSerializer {
    /// CreateMarkup with `options` over `frame`'s Document after
    /// Document::UpdateStyleAndLayout.
    fn SerializeEditingRange(
        &self,
        frame: InteractionFrameId,
        selection: DOMSelection,
        options: crate::core::editing::serializers::styled_markup_accumulator::CreateMarkupOptions,
        constraining_ancestor: Option<u64>,
    ) -> Result<Vec<u16>, crate::core::editing::serializers::styled_markup_serializer::SerializationError>;
    /// CreateStagingDocumentForMarkupSanitization's lifecycle factory.
    fn MarkupSanitizationHost(
        &self,
    ) -> Rc<dyn crate::core::editing::serializers::markup_sanitization::MarkupSanitizationHost>;
}

/// The frame-level outputs of FrameSelection whose owners sit above
/// core/editing: ChromeClient::SetCursor(PointerCursor()), the Window's
/// selectionchange task (Document::ScheduleSelectionchangeEvent) and
/// LocalFrameClient::DidChangeInitialScrollState. The frame's Interaction
/// routes them when it binds the FrameSelection.
pub type FrameSelectionEffectEmitter = Rc<dyn Fn(FrameSelectionEffect)>;

/// What a LocalFrame's FrameSelection reaches beyond its own owners and the
/// frame's FrameView (frame_selection.cc, selection_editor.cc,
/// frame_caret.cc): the Page's ChromeClient (keyboard modifiers, clipboard),
/// PageViewState's editing settings, the frame's FrameCaret (the caret
/// blink timer and enabled state in the frame's editing state, which Paint
/// reads), the FrameScheduler's visual update and the frame's outward
/// effects. One per frame and Document, the main frame's as an iframe's.
pub struct FrameSelectionHost {
    frame: InteractionFrameId,
    host: Rc<dyn interaction_hit_testing::frame::FrameHost>,
    chrome: Rc<dyn interaction_hit_testing::frame::ChromeClient>,
    scheduler: Rc<dyn interaction_hit_testing::frame::FrameScheduler>,
    /// LocalFrame's FrameCaret / DragCaret / SelectionState paint owner.
    editing: Rc<layout::values::LayoutEditingState>,
    serializer: Rc<dyn EditingMarkupSerializer>,
    effects: FrameSelectionEffectEmitter,
}

impl FrameSelectionHost {
    pub fn new(
        frame: InteractionFrameId,
        host: Rc<dyn interaction_hit_testing::frame::FrameHost>,
        chrome: Rc<dyn interaction_hit_testing::frame::ChromeClient>,
        scheduler: Rc<dyn interaction_hit_testing::frame::FrameScheduler>,
        editing: Rc<layout::values::LayoutEditingState>,
        serializer: Rc<dyn EditingMarkupSerializer>,
        effects: FrameSelectionEffectEmitter,
    ) -> Rc<Self> {
        Rc::new(Self {
            frame,
            host,
            chrome,
            scheduler,
            editing,
            serializer,
            effects,
        })
    }
    /// The LocalFrame of this FrameSelection.
    pub fn Frame(&self) -> InteractionFrameId {
        self.frame
    }
    /// LocalFrame's editing paint owners (FrameCaret, DragCaret,
    /// SelectionState).
    pub fn EditingState(&self) -> &Rc<layout::values::LayoutEditingState> {
        &self.editing
    }
    /// The platform keyboard modifiers (caps lock), through the Page's
    /// ChromeClient.
    pub fn CurrentKeyboardModifiers(
        &self,
    ) -> Result<interaction_input::ui::events::keyboard_modifiers::NativeKeyboardModifiers, &'static str>
    {
        self.chrome.CurrentKeyboardModifiers()
    }
    /// Settings::GetJavaScriptCanAccessClipboard / GetDOMPasteAllowed for
    /// this frame.
    pub fn ClipboardAccessPolicy(
        &self,
    ) -> crate::core::editing::commands::clipboard_commands::ClipboardAccessPolicy {
        self.chrome.ClipboardAccessPolicy(self.frame)
    }
    /// Page::GetSettings's editing behavior and the platform UI locale, as
    /// the frame's view carries them (PageViewState::text_settings).
    pub fn InteractionTextSettings(
        &self,
    ) -> Option<crate::core::editing::editing_behavior::InteractionTextSettings> {
        (*self.host)
            .ReadFrameView(self.frame, |view| view.page.text_settings.clone())
            .ok()
            .flatten()
    }
    /// StyledMarkupSerializer (CreateMarkup with `options`) over the frame's
    /// Document, its updated LayoutView and StyleEngine.
    pub fn SerializeEditingRange(
        &self,
        selection: DOMSelection,
        options: crate::core::editing::serializers::styled_markup_accumulator::CreateMarkupOptions,
        constraining_ancestor: Option<u64>,
    ) -> Result<Vec<u16>, crate::core::editing::serializers::styled_markup_serializer::SerializationError>
    {
        interaction_hit_testing::frame::AssertNoFrameViewOpen("SerializeEditingRange");
        self.serializer
            .SerializeEditingRange(self.frame, selection, options, constraining_ancestor)
    }
    pub fn MarkupSanitizationHost(
        &self,
    ) -> Rc<dyn crate::core::editing::serializers::markup_sanitization::MarkupSanitizationHost> {
        self.serializer.MarkupSanitizationHost()
    }
    /// SystemClipboard::Read* of the selection buffer.
    pub fn ReadPrimarySelection(
        &self,
    ) -> Result<
        crate::core::editing::commands::clipboard_commands::PrimaryClipboardSnapshot,
        crate::core::editing::commands::clipboard_commands::ClipboardHostError,
    > {
        self.chrome.ReadPrimarySelection()
    }
    /// SystemClipboard::Read* (kStandard).
    pub fn ReadClipboard(
        &self,
    ) -> Result<
        crate::core::editing::commands::clipboard_commands::PrimaryClipboardSnapshot,
        crate::core::editing::commands::clipboard_commands::ClipboardHostError,
    > {
        self.chrome.ReadClipboard()
    }
    /// SystemClipboard::Write* + CommitWrite (kStandard).
    pub fn WriteClipboard(
        &self,
        snapshot: &crate::core::editing::commands::clipboard_commands::PrimaryClipboardSnapshot,
    ) -> Result<(), crate::core::editing::commands::clipboard_commands::ClipboardHostError> {
        self.chrome.WriteClipboard(snapshot)
    }
    /// FrameSelection's effect on its frame: the FrameCaret runs here
    /// (frame_caret.cc StopCaretBlinkTimer, SetCaretEnabled), the
    /// notifications that converge on the frame's selection and caret paint
    /// ask LocalFrameView::ScheduleAnimation (the caret, LayoutSelection and
    /// their paint invalidation are updated by FrameCaret::UpdateAppearance
    /// in the next lifecycle), and the outputs above core/editing leave
    /// through the frame's effect emitter. AX, spell checking and the
    /// EditorClient have no owner in this embedding (their null clients).
    pub fn ApplyEffect(&self, effect: FrameSelectionEffect) {
        use FrameSelectionEffect as E;
        let schedule = match effect {
            E::StopCaretBlinkTimer => self.editing.caret.borrow_mut().StopCaretBlinkTimer(),
            E::SetCaretEnabled(enabled) => self.editing.caret.borrow_mut().SetCaretEnabled(enabled),
            E::SetPointerCursor
            | E::ScheduleSelectionchange { .. }
            | E::MarkInitialScrollWasScrolledByUser => {
                (self.effects)(effect);
                false
            }
            // Interaction closed the typing command and cleared the Editor's
            // style owner before routing these facts.
            E::CloseTyping | E::ClearTypingStyle | E::ClearDocumentCachedRange => false,
            // SelectionEditor marked the containing block's
            // SetContainsSelectionFocus on the frame's LayoutSelection; the
            // frame relayouts it at its next lifecycle.
            E::TextOverflowSelectionFocusChanged(_)
            | E::NotifyDisplayLock
            | E::ScheduleVisualUpdate
            | E::ScheduleVisualUpdateForVisualOverflow
            | E::UpdateAppearance
            | E::NotifyCompositorForSelectionChange
            | E::NotifyEventHandlerForSelectionChange
            | E::RespondToChangedSelection
            | E::DidChangeSelectionAfterCommand { .. }
            | E::HandleAXEditableTextContentChanged { .. }
            | E::NotifyAccessibilityForSelectionChange
            | E::NotifyTextControlOfSelectionChange(_)
            | E::SpellCheckerRespondToChangedContents
            | E::SpellCheckerRespondToChangedSelection
            | E::FrameClientDidChangeContents => true,
        };
        if schedule {
            self.scheduler.ScheduleVisualUpdate(self.frame);
        }
    }
}

/// SelectionEditor: the canonical selection owner (selection_editor.cc).
pub(crate) struct CanonicalSelectionOwner {
    document: InteractionDocument,
    selections: Rc<SelectionState>,
    host: Rc<FrameSelectionHost>,
    /// The frame's FrameHost and resident hit test (None: a frame without
    /// a LocalFrameView).
    frame: Option<FrameSelectionView>,
}

impl CanonicalSelectionOwner {
    pub(crate) fn Current(&self) -> FrameSelectionValue {
        let owner = self.document.borrow();
        FrameSelectionValue(CurrentDOMSelectionForFocus(
            owner.GetDocument(),
            &self.selections,
        ))
    }
    pub(crate) fn SetSelectionAndEndTyping(&self, selection: &FrameSelectionValue) {
        if let Some(selection) = selection.0 {
            let owner = self.document.borrow();
            let document = owner.GetDocument();
            for position in [selection.anchor, selection.focus] {
                let node = position.node_id.and_then(|id| document.FindNodeById(id));
                assert!(
                    node.is_some_and(
                        |node| document.NodeDocumentHandle(node) == document.RootHandle()
                    ),
                    "selection positions belong to the live Document"
                );
            }
        }
        let old = self.Current().0;
        self.host
            .ApplyEffect(FrameSelectionEffect::ClearDocumentCachedRange);
        // This is SelectionEditor's canonical publication, called only from
        // translated FrameSelection after its typing/cache/strategy work.
        // LayoutSelection owns the later derived Paint range; no text-only
        // or document-wide selection projection is manufactured here.
        self.selections.SetDOMSelection(selection.0, None);
        if FrameSelectionSettings::FromRuntimeFeatures().text_overflow_clip_with_selection {
            let old_style_owner = old
                .and_then(|value| value.focus.node_id)
                .and_then(|node| self.ContainingBlockForTextOverflow(node));
            let new_focus = selection.0.and_then(|value| value.focus.node_id);
            let new_focus_is_editable = new_focus.is_some_and(|node| {
                let owner = self.document.borrow();
                dom_values::editable::IsEditable(
                    &dom::persistent_document::DOMEditableFacts(owner.GetDocument()),
                    node,
                    dom_values::editable::EditableFeatures::default(),
                )
            });
            let new_style_owner = new_focus
                .filter(|_| new_focus_is_editable)
                .and_then(|node| self.ContainingBlockForTextOverflow(node));
            if old_style_owner != new_style_owner {
                if let Some(owner) = old_style_owner {
                    self.SetContainsSelectionFocus(owner, false);
                }
                if let Some(owner) = new_style_owner {
                    self.SetContainsSelectionFocus(owner, true);
                }
            }
        }
    }
    /// LayoutObject::SetContainsSelectionFocus on the frame's LayoutSelection
    /// (selection_editor.cc), through the frame's Layout door; the frame
    /// invalidates the changed block's text-overflow layout at its next
    /// layout.
    fn SetContainsSelectionFocus(&self, owner: SelectionTextOverflowOwner, contains_focus: bool) {
        let node = self
            .frame
            .as_ref()
            .and_then(|frame| {
                frame.host.MutateLayout(|layout| {
                    layout
                        .SelectionMut()
                        .SetContainsSelectionFocusByIdentity(owner.0, contains_focus)
                })
            })
            .flatten();
        self.host
            .ApplyEffect(FrameSelectionEffect::TextOverflowSelectionFocusChanged(node));
    }
    pub(crate) fn EmptySelection(&self) -> FrameSelectionValue {
        FrameSelectionValue(None)
    }
    pub(crate) fn HasEditableRoot(&self) -> bool {
        self.frame
            .as_ref()
            .and_then(|frame| frame.VisibleSelectionRootEditableElement(self.Current().0))
            .is_some()
    }
    pub(crate) fn CaretSelectionForContentsPoint(&self, point: (i32, i32)) -> FrameSelectionValue {
        FrameSelectionValue(self.frame.as_ref().and_then(|frame| {
            frame.CaretSelectionForContentsPoint(
                &self.document,
                &self.selections,
                self.host.InteractionTextSettings(),
                point,
            )
        }))
    }
    pub(crate) fn DocumentIdentity(&self) -> u128 {
        self.document.borrow().GetDocument().RootHandle().Identity()
    }
    pub(crate) fn IsAvailable(&self) -> bool {
        // A frame without a LocalFrameView still has its LocalFrame.
        self.frame.as_ref().is_none_or(FrameSelectionView::HasFrame)
            && self.document.borrow().GetDocument().IsActive()
    }
    fn ContainingBlockForTextOverflow(&self, node: u64) -> Option<SelectionTextOverflowOwner> {
        self.frame.as_ref()?.ContainingBlockForTextOverflow(node)
    }
}

/// FrameSelection's reach into Editor, FrameCaret, LayoutSelection and the
/// frame (frame_selection.cc:313-465).
pub(crate) struct NativeSelectionEffects {
    owner: Weak<PageFrameSelection>,
    host: Rc<FrameSelectionHost>,
}
impl NativeSelectionEffects {
    fn Emit(&self, effect: FrameSelectionEffect) {
        self.host.ApplyEffect(effect);
    }
}
impl NativeSelectionEffects {
    fn EditingBehavior(&self) -> super::editing_behavior::EditingBehaviorType {
        self.host.InteractionTextSettings()
            .map_or(super::editing_behavior::EditingBehaviorType::Unix, |s| s.editing_behavior)
    }
    // Source: frame_selection.cc:136,427.
    pub(crate) fn AlwaysUseDirectionalSelection(&self) -> bool {
        self.EditingBehavior().ShouldConsiderSelectionAsDirectional()
    }
    pub(crate) fn CloseTyping(&self) {
        if let Some(owner) = self.owner.upgrade() {
            owner.editor.ime_typing.typing.CloseTyping();
        }
        self.Emit(FrameSelectionEffect::CloseTyping);
    }
    pub(crate) fn ClearTypingStyle(&self) {
        if let Some(owner) = self.owner.upgrade() {
            owner.editor.ime_typing.editor.ClearTypingStyle();
        }
        self.Emit(FrameSelectionEffect::ClearTypingStyle);
    }
    /// FrameSelection::NotifyDisplayLockForSelectionChange
    /// (frame_selection.cc:1184-1203) on the frame's Document; the frame
    /// repaints.
    pub(crate) fn NotifyDisplayLock(&self, old: &FrameSelectionValue, new: &FrameSelectionValue) {
        if let Some(owner) = self.owner.upgrade() {
            let mut document = owner.document.borrow_mut();
            crate::core::editing::editing_position_context::NotifyDisplayLockForSelectionChangeForFocus(
                document.GetDocumentMut(),
                old.0,
                new.0,
            );
        }
        self.Emit(FrameSelectionEffect::NotifyDisplayLock);
    }
    pub(crate) fn ScheduleVisualUpdateForVisualOverflow(&self) {
        let owner = self.owner.upgrade().expect("live FrameSelection");
        owner
            .selections
            .SetSelectionHandlesVisible(owner.frame.is_handle_visible.get());
        self.Emit(FrameSelectionEffect::ScheduleVisualUpdateForVisualOverflow);
    }
    pub(crate) fn SetFocusedNodeIfNeeded(&self) {
        if let Some(owner) = self.owner.upgrade() {
            if let Some(actions) = owner.focus_actions.get().and_then(Weak::upgrade) {
                crate::core::editing::selection_focus::SetFocusedNodeIfNeeded(actions.as_ref());
            }
        }
    }
    pub(crate) fn StopCaretBlinkTimer(&self) {
        self.Emit(FrameSelectionEffect::StopCaretBlinkTimer);
    }
    pub(crate) fn UpdateAppearance(&self) {
        self.Emit(FrameSelectionEffect::UpdateAppearance);
    }
    pub(crate) fn SelectFrameElementInParentIfFullySelected(&self) {
        if let Some(owner) = self.owner.upgrade() {
            owner.frame.SelectFrameElementInParentIfFullySelectedFromFocus();
        }
    }
    pub(crate) fn NotifyTextControlOfSelectionChange(&self, by: SetSelectionBy) {
        if let Some(owner) = self.owner.upgrade() {
            owner.CacheTextControlSelection();
            owner.NoteTextControlSelectionChanged(by);
        }
        self.Emit(FrameSelectionEffect::NotifyTextControlOfSelectionChange(by));
    }
    pub(crate) fn CenterAlignRevealedSelection(&self) -> bool {
        self.EditingBehavior().ShouldCenterAlignWhenSelectionIsRevealed()
    }
    pub(crate) fn RevealSelection(&self, alignment: SelectionAlignment, extent: RevealExtentOption) {
        self.owner
            .upgrade()
            .expect("live FrameSelection")
            .RevealSelection(alignment, extent);
    }
    pub(crate) fn NotifyAccessibilityForSelectionChange(&self) {
        self.Emit(FrameSelectionEffect::NotifyAccessibilityForSelectionChange);
    }
    pub(crate) fn NotifyCompositorForSelectionChange(&self) {
        self.Emit(FrameSelectionEffect::NotifyCompositorForSelectionChange);
    }
    /// FrameSelection::NotifyEventHandlerForSelectionChange
    /// (frame_selection.cc:1180-1182).
    pub(crate) fn NotifyEventHandlerForSelectionChange(&self) {
        if let Some(owner) = self.owner.upgrade() {
            if let Some(controller) = owner.selection_controller.get().and_then(Weak::upgrade) {
                controller.NotifySelectionChanged(&FrameSelectionValue(owner.Current()));
            }
        }
        self.Emit(FrameSelectionEffect::NotifyEventHandlerForSelectionChange);
    }
    pub(crate) fn EnclosingTextControlIsOutsideShadowTree(&self) -> bool {
        // EnclosingTextControl(selection start) is not in a shadow tree
        // (frame_selection.cc NotifyTextControlOfSelectionChange).
        let owner = self.owner.upgrade().expect("live FrameSelection");
        let selection = owner.Current();
        let document = owner.document.borrow();
        let document = document.GetDocument();
        crate::core::editing::editing_position_context::EnclosingTextControlForSelectionForFocus(
            document, selection,
        )
        .and_then(|id| document.FindNodeById(id))
        .is_some_and(|node| !document.IsInShadowTree(node))
    }
    /// TextControlElement::ScheduleSelectionchangeEvent
    /// (text_control_element.cc): the selectionchange task targets the text
    /// control enclosing the selection.
    pub(crate) fn ScheduleTextControlSelectionchange(&self) {
        self.ScheduleSelectionchange(true);
    }
    /// FrameSelection::ScheduleSelectionchangeEvent (frame_selection.cc):
    /// the selectionchange task targets the Document.
    pub(crate) fn ScheduleDocumentSelectionchange(&self) {
        self.ScheduleSelectionchange(false);
    }
    pub(crate) fn EnqueueLegacyDocumentSelectionchange(&self) {
        self.ScheduleSelectionchange(false);
    }
    fn ScheduleSelectionchange(&self, text_control: bool) {
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let selection = if text_control { owner.Current() } else { None };
        let target = {
            let document = owner.document.borrow();
            let document = document.GetDocument();
            if text_control {
                crate::core::editing::editing_position_context::EnclosingTextControlForSelectionForFocus(
                    document, selection,
                )
            } else {
                Some(document.Node(document.Root()).Id())
            }
        };
        if let Some(target) = target {
            self.Emit(FrameSelectionEffect::ScheduleSelectionchange { target });
        }
    }
    pub(crate) fn RespondToChangedSelection(&self) {
        self.Emit(FrameSelectionEffect::RespondToChangedSelection);
        if let Some(owner) = self.owner.upgrade() {
            owner
                .editor
                .ime_typing
                .editor
                .SetStartNewKillRingSequence(true);
        }
    }
    /// LocalDOMWindow::CurrentEvent()'s type (frame_selection.cc:269-290).
    /// The frame's Window does not expose its current event to
    /// FrameSelection, so no event type suppresses the unchanged-selection
    /// notification.
    pub(crate) fn CurrentEventType(&self) -> Option<String> {
        None
    }
}

/// One instance per Document's interaction assembly. Only source derived
/// FrameSelection flags/caches live here; endpoints remain in SelectionState.
pub struct PageFrameSelection {
    document: InteractionDocument,
    editor: Rc<crate::core::editing::editing_owners::PageEditingOwners>,
    frame: FrameSelection,
    selections: Rc<SelectionState>,
    host: Rc<FrameSelectionHost>,
    /// LocalFrame / LocalFrameView of this FrameSelection: the frame's
    /// FrameHost (lifecycle door, borrowed view, editing style) and its
    /// resident hit test. None for a frame without a LocalFrameView.
    frame_view: Option<FrameSelectionView>,
    /// FrameSelection::SetFocusedNodeIfNeeded (frame_selection.cc:1283-1313):
    /// the frame's focus transaction owner, which FrameSelection keeps weakly
    /// (FocusController sits above editing).
    focus_actions: std::cell::OnceCell<
        Weak<dyn crate::core::editing::selection_focus::FocusedNodeSelectionSource>,
    >,
    /// frame_->GetEventHandler().GetSelectionController() of
    /// FrameSelection::NotifyEventHandlerForSelectionChange
    /// (frame_selection.cc:1180-1182): the frame's EventHandler
    /// SelectionController state, which FrameSelection keeps weakly
    /// (EventHandler sits above editing).
    selection_controller: std::cell::OnceCell<
        Weak<crate::core::editing::selection_controller::SelectionControllerState>,
    >,
    /// TextControlElement::SelectionChanged(user_triggered)'s `select`
    /// target (text_control_element.cc:877-899), found inside
    /// FrameSelection::NotifyTextControlOfSelectionChange
    /// (frame_selection.cc:1264-1271). The Element dispatches it there, in
    /// the same synchronous selection call; FrameSelection holds no event
    /// dispatcher of the input's turn, so the calling editing entry (Editor
    /// command or SelectionController, which lent it one) dispatches it
    /// before it returns (`DispatchPendingSelectEvent`).
    pending_select_event: std::cell::Cell<Option<u64>>,
    /// SelectionEditor::cached_range_ (selection_editor.cc:650-660): the
    /// Range DomSelection cached, with the selection it was cached for
    /// (first). DomSelection::UpdateFrameSelection caches the Selection API's
    /// own range (dom_selection.cc:86) and getRangeAt the range it created
    /// from the visible selection (dom_selection.cc:602-607);
    /// SelectionEditor::SetSelectionAndEndTyping clears it whenever the
    /// selection changes (selection_editor.cc:147), so it holds only while
    /// that selection is still the current one.
    document_cached_range: std::cell::Cell<Option<(DOMSelection, DOMSelection)>>,
}
impl PageFrameSelection {
    /// DomSelection::CacheRangeIfSelectionOfDocument
    /// (dom_selection.cc:712-718) after UpdateFrameSelection: the Selection
    /// API's range, kept for the selection now current.
    pub fn CacheRangeOfDocument(&self) {
        self.document_cached_range
            .set(self.Current().map(|current| (current, current)));
    }
    /// DomSelection::PrimaryRangeOrNull's range (dom_selection.cc:587-609):
    /// DocumentCachedRange while its selection is current, otherwise
    /// CreateRangeFromSelectionEditor (dom_selection.cc:93-100, 687-706)
    /// over ComputeVisibleSelectionInDomTree, the canonical VisibleSelection
    /// of the current selection over clean layout, which is then cached. A
    /// user selection (SelectAll's SelectAllChildren, a drag) is read through
    /// its visible positions, so `(root, childCount)` reads as the last caret
    /// position in the root.
    pub fn SelectionForDocumentRange(&self) -> Option<DOMSelection> {
        let current = self.Current()?;
        if let Some((cached_for, range)) = self.document_cached_range.get() {
            if cached_for == current {
                return Some(range);
            }
        }
        let range = self.CreateVisibleSelection(Some(current))?;
        self.document_cached_range.set(Some((current, range)));
        Some(range)
    }
    /// The `select` event TextControlElement::SelectionChanged dispatched for
    /// a user selection change in a text control
    /// (text_control_element.cc:893-898:
    /// DispatchEvent(*Event::CreateBubble(event_type_names::kSelect))),
    /// through the turn's dispatcher `dispatch`.
    pub fn DispatchPendingSelectEvent(
        &self,
        dispatch: &dyn crate::core::editing::editing_event_dispatch::EditingEventDispatch,
    ) {
        let Some(control) = self.pending_select_event.take() else {
            return;
        };
        let Some(target) = dispatch.KeyboardTargets().ResolveTarget(control) else {
            return;
        };
        let mut event = interaction_event_dispatch::core::dom::events::event::Event::CreateBubble(
            "select",
            dispatch.EventClock(),
        );
        // EventTarget::DispatchEvent (event_target.cc) marks every
        // UA-dispatched event trusted before DispatchEventInternal.
        event.SetTrusted(true);
        let _ = dispatch.DispatchEvent(
            &target,
            interaction_event_dispatch::core::dom::events::event::EventRef::new(event),
        );
    }
    /// TextControlElement::SelectionChanged's dispatch condition
    /// (text_control_element.cc:877-899) for the text control enclosing the
    /// selection anchor: a user-triggered change to a range selection.
    fn NoteTextControlSelectionChanged(&self, by: SetSelectionBy) {
        self.pending_select_event.set(None);
        // if (!GetLayoutObject() || !IsTextControl()) return; the frame view
        // stands for the control's LayoutObject (a user selection change in
        // a control comes from its laid-out inner editor).
        if by != SetSelectionBy::kUser || self.frame_view.is_none() {
            return;
        }
        let Some(selection) = self.Current() else {
            return;
        };
        // selection.IsRange().
        if selection.anchor == selection.focus {
            return;
        }
        let owner = self.document.borrow();
        let control =
            crate::core::editing::editing_position_context::EnclosingTextControlForSelectionForFocus(
                owner.GetDocument(),
                Some(selection),
            );
        self.pending_select_event.set(control);
    }
    /// Binds the frame's EventHandler SelectionController, once per
    /// FrameSelection (frame_selection.cc:1180-1182).
    pub fn BindSelectionController(
        &self,
        controller: &Rc<crate::core::editing::selection_controller::SelectionControllerState>,
    ) {
        assert!(
            self.selection_controller
                .set(Rc::downgrade(controller))
                .is_ok(),
            "one FrameSelection EventHandler SelectionController"
        );
    }
    /// The Document's lifecycle: Document::UpdateStyleAndLayout(kSelection)
    /// and UpdateStyleAndLayoutForNode reach the frame view through it.
    fn DocumentLifecycle(&self) -> Rc<dom::document_lifecycle::DocumentLifecycle> {
        self.document.borrow().GetDocument().Lifecycle().clone()
    }
    pub(crate) fn SelectAll(&self, context: &crate::core::editing::commands::local_editor_commands::MovementContext<'_>, by: SetSelectionBy) -> Result<(), &'static str>{
        let result = self.frame.SelectAll(
            context,
            by,
            self.RemoveVisibleSelectionInDOMSelectionEnabled(),
        );
        self.DispatchPendingSelectEvent(context.Dispatch());
        result
    }
    pub fn ClearSelection(&self) {
        self.frame.Clear();
    }
    /// The selectionchange task of a text-control selection that Rechrom's
    /// control editor published straight into SelectionState (focus restore,
    /// text insertion) instead of through FrameSelection::SetSelection.
    /// Source: TextControlElement::SetSelectionRange applies the focused
    /// control's range through FrameSelection::SetSelection, whose
    /// DidSetSelection schedules selectionchange at the enclosing text control
    /// (text_control_element.cc:573-620; frame_selection.cc:444-463), and
    /// SelectionEditor::DidFinishTextChange schedules it when text insertion
    /// moved the endpoints (selection_editor.cc:229-247). Nothing is scheduled
    /// when the published selection equals `old`.
    pub fn DidPublishTextControlSelection(&self, old: Option<DOMSelection>) {
        if self.Current() == old {
            return;
        }
        let effects = &self.frame.effects;
        if self.frame.features.per_element_selectionchange {
            if effects.EnclosingTextControlIsOutsideShadowTree() {
                effects.ScheduleTextControlSelectionchange();
            } else {
                effects.ScheduleDocumentSelectionchange();
            }
        } else {
            effects.EnqueueLegacyDocumentSelectionchange();
        }
    }
    /// editing_commands_utilities.cc:796-829, shared by UndoStep replay.
    pub fn ChangeSelectionAfterCommand(
        &self,
        selection: DOMSelection,
        options: SetSelectionOptions,
    ) {
        if selection.anchor.IsNull() {
            return;
        }
        self.frame.ChangeSelectionAfterCommand(
            &FrameSelectionValue(Some(selection)),
            |s| s.0.is_none_or(|s| s.anchor == s.focus),
            options,
        );
    }
    pub fn RespondToChangedContents(&self) {
        self.editor
            .ime_typing
            .editor
            .RespondToChangedContents(self, self.Current().as_ref());
    }
    pub(crate) fn Modify(
        &self,
        context: &crate::core::editing::commands::local_editor_commands::MovementContext<'_>,
        alteration: crate::core::editing::selection_modifier::SelectionModifyAlteration,
        direction: crate::core::editing::commands::editor_command_input_type::SelectionModifyDirection,
        granularity: crate::core::editing::text_granularity::TextGranularity,
    ) -> bool {
        let changed = self.frame.Modify(
            context,
            alteration,
            direction,
            granularity,
            SetSelectionBy::kUser,
        );
        self.DispatchPendingSelectEvent(context.Dispatch());
        changed
    }
    fn CacheTextControlSelection(&self) {
        let Some(selection) = self.Current() else {
            return;
        };
        let document = &self.document;
        let owner = document.borrow();
        let document = owner.GetDocument();
        let Some(control) = crate::core::editing::editing_position_context::EnclosingTextControlForSelectionForFocus(
            document,
            Some(selection),
        ) else {
            return;
        };
        let Some(index) = document.FindNodeById(control) else {
            return;
        };
        let offset = |position: EditingPosition| {
            let point = NativeEditingBoundaryPoint(document, position)?;
            document.TextControlInnerEditorOffset(index, point)
        };
        if let Some((anchor, focus)) = offset(selection.anchor).zip(offset(selection.focus)) {
            self.selections.SetActiveControlSelection(
                document,
                control,
                layout::values::Selection { anchor, focus },
            );
        }
    }
    /// Reconcile the package-side text-control discriminator after Chromium's
    /// synchronous mouse-press SelectionController transaction. The resident
    /// FrameSelection remains the source of endpoints; this only projects its
    /// inner-editor positions back onto the same control's cached UTF-16 owner.
    pub fn ActivateFocusedTextControlSelection(&self, focused: Option<u64>) {
        let Some(focused) =
            focused.filter(|&id| crate::core::editing::editing_owners::IsTextControl(&self.document, id))
        else {
            return;
        };
        let projected = self.Current().and_then(|selection| {
            let owner = self.document.borrow();
            let document = owner.GetDocument();
            let control = crate::core::editing::editing_position_context::EnclosingTextControlForSelectionForFocus(
                document,
                Some(selection),
            )?;
            if control != focused {
                return None;
            }
            let index = document.FindNodeById(control)?;
            let offset = |position: EditingPosition| {
                let point = NativeEditingBoundaryPoint(document, position)?;
                document.TextControlInnerEditorOffset(index, point)
            };
            let (anchor, focus) = offset(selection.anchor).zip(offset(selection.focus))?;
            Some(layout::values::Selection { anchor, focus })
        });
        if let Some(selection) = projected {
            self.selections.SetActiveControlSelection(
                self.document.borrow().GetDocument(),
                focused,
                selection,
            );
        } else {
            // If the click did not move FrameSelection (for example, it
            // returned to the same cached caret), retain Chromium's existing
            // text-control selection instead of leaving a non-control DOM
            // selection as the active editor owner.
            self.editor.Focus(&self.document, focused);
        }
    }
    pub fn NotifyAccessibilityOfDeletionInTextField(&self, selection: DOMSelection) {
        self.host
            .ApplyEffect(FrameSelectionEffect::HandleAXEditableTextContentChanged {
                anchor: Some(selection),
            });
    }
    pub fn InteractionTextSettings(
        &self,
    ) -> Option<crate::core::editing::editing_behavior::InteractionTextSettings> {
        self.host.InteractionTextSettings()
    }
    /// SuppressScrollAnchorScope over the scroller of `node`
    /// (scroll_anchor.cc:933-945; delete_selection_command.cc): the frame's
    /// scroll anchor counts the suppression for as long as the scope lives.
    /// A frame without a LayoutView suppresses nothing.
    pub fn SuppressScrollAnchoringForNode(
        &self,
        node: Option<u64>,
    ) -> layout::queries::SuppressScrollAnchorScope {
        self.frame_view
            .as_ref()
            .and_then(|frame| {
                frame
                    .host
                    .MutateLayout(|layout| layout.Scroll().SuppressScrollAnchoringForNode(node))
            })
            .unwrap_or_else(|| layout::queries::SuppressScrollAnchorScope::new(None))
    }
    pub fn SelectionIsDirectional(&self) -> bool {
        self.frame.is_directional.get()
    }
    /// FrameSelection::SelectedHTMLForClipboard (frame_selection.cc): the
    /// selection's CreateMarkup with the clipboard options.
    pub fn SelectedHtmlForClipboard(&self)->Result<Vec<u16>,crate::core::editing::serializers::styled_markup_serializer::SerializationError>{
        use crate::core::editing::serializers::markup_formatter::ResolveUrls;
        use crate::core::editing::serializers::styled_markup_accumulator::CreateMarkupOptions;
        match self.Current() {
            Some(selection) => self.host.SerializeEditingRange(
                selection,
                CreateMarkupOptions {
                    annotate_for_interchange: true,
                    resolve_urls: ResolveUrls::NonLocal,
                    ignore_css_text_transforms: true,
                    skip_unselectable_content: true,
                    ..Default::default()
                },
                None,
            ),
            None => Ok(Vec::new()),
        }
    }
    /// CompositeEditCommand::MoveParagraphs' CreateMarkup with blocks
    /// converted to inlines (composite_edit_command.cc).
    pub fn SerializeParagraphForMove(&self, selection: DOMSelection, constraining_ancestor: Option<u64>) -> Result<Vec<u16>, crate::core::editing::serializers::styled_markup_serializer::SerializationError>{
        use crate::core::editing::serializers::styled_markup_accumulator::CreateMarkupOptions;
        self.host.SerializeEditingRange(
            selection,
            CreateMarkupOptions {
                convert_blocks_to_inlines: true,
                ..Default::default()
            },
            constraining_ancestor,
        )
    }
    pub fn MarkupSanitizationHost(
        &self,
    ) -> Rc<dyn crate::core::editing::serializers::markup_sanitization::MarkupSanitizationHost> {
        self.host.MarkupSanitizationHost()
    }
    pub fn ElementIsStyledSpanOrHtmlEquivalent(
        &self,
        node: u64,
    ) -> Result<bool, cssom::editing_style::EditingStyleError> {
        self.frame_view
            .as_ref()
            .ok_or(cssom::editing_style::EditingStyleError::MissingStyle)?
            .ElementIsStyledSpanOrHtmlEquivalent(node)
    }
    /// The frame's editing-style computation (EditingStyle over its
    /// StyleEngine, after Document::UpdateStyleAndLayout).
    fn ComputeEditingStyle(
        &self,
        query: interaction_hit_testing::frame::EditingStyleQuery<'_>,
    ) -> Result<
        interaction_hit_testing::frame::EditingStyleAnswer,
        cssom::editing_style::EditingStyleError,
    > {
        self.frame_view
            .as_ref()
            .ok_or(cssom::editing_style::EditingStyleError::MissingStyle)?
            .host
            .ComputeEditingStyle(query)
    }
    pub fn SetPointerCursor(&self) {
        self.host
            .ApplyEffect(FrameSelectionEffect::SetPointerCursor);
    }
    /// LocalFrame::IsFocusedOrMainFrame (local_frame.cc), through the
    /// FrameSelection's focus owner (FocusController::FocusedOrMainFrame).
    pub fn IsFocusedOrMainFrame(&self) -> bool {
        self.frame.IsFocusedOrMainFrame()
    }
    /// LocalFrame::View(): the frame's FrameHost; None for a frame without a
    /// LocalFrameView.
    pub fn FrameHost(&self) -> Option<crate::core::editing::frame_selection_view::FrameHostRef> {
        Some(self.frame_view.as_ref()?.host.clone())
    }
    /// Layout's mutation door of the frame (no-op without a LocalFrameView).
    fn ApplyLayout(&self, mutation: layout::mutation::LayoutMutation<'_>) {
        if let Some(frame) = self.frame_view.as_ref() {
            frame.host.ApplyLayout(mutation);
        }
    }
    pub fn FrameIsFocused(&self) -> bool {
        self.frame.FrameIsFocused()
    }
    pub fn FrameIsFocusedAndActive(&self) -> bool {
        self.frame.FrameIsFocusedAndActive()
    }
    /// The Document this FrameSelection belongs to (LocalFrame::GetDocument).
    pub fn DocumentOwner(&self) -> &InteractionDocument {
        &self.document
    }
    /// The live frame/layout/Editor leaves this FrameSelection was bound to.
    pub fn Host(&self) -> &Rc<FrameSelectionHost> {
        &self.host
    }
    pub fn SelectionControllerFlags(
        &self,
    ) -> (
        crate::core::editing::text_granularity::TextGranularity,
        bool,
    ) {
        (
            self.frame.granularity.get(),
            self.frame.should_shrink_next_tap.get(),
        )
    }
    pub fn SetSelectionAndEndTyping(&self, selection: Option<DOMSelection>) {
        self.frame
            .SetSelectionAndEndTyping(&FrameSelectionValue(selection));
    }
    pub fn NotifyTextControlOfSelectionChange(&self) {
        self.frame
            .effects
            .NotifyTextControlOfSelectionChange(SetSelectionBy::kUser);
    }
    pub fn SelectFrameElementInParentIfFullySelected(&self) {
        self.frame
            .effects
            .SelectFrameElementInParentIfFullySelected();
    }
    pub fn ContainsWithSource<
        C: crate::core::editing::frame_selection::SelectionContainmentSource<
            FrameSelectionValue,
        >,
    >(
        &self,
        source: &C,
        point: &foundation::PhysicalOffset,
    ) -> bool {
        self.frame.Contains(source, point)
    }
    pub fn GestureSelectionFlags(&self) -> (bool, bool) {
        (
            self.frame.is_handle_visible.get(),
            self.frame.is_directional.get(),
        )
    }
    pub fn IsAvailable(&self) -> bool {
        self.frame.owner.IsAvailable()
    }
    pub fn PrepareEditing(&self) {
        self.DocumentLifecycle().UpdateStyleAndLayout();
    }
    pub fn ReplacementEditingStyle(
        &self,
        operation: cssom::editing_style::ReplacementStyleOperation,
    ) -> Result<cssom::editing_style::ReplacementStyleResult, cssom::editing_style::EditingStyleError>
    {
        use interaction_hit_testing::frame::{EditingStyleAnswer, EditingStyleQuery};
        match self.ComputeEditingStyle(EditingStyleQuery::Replacement(operation))? {
            EditingStyleAnswer::Replacement(result) => Ok(result),
            _ => Err(cssom::editing_style::EditingStyleError::MissingStyle),
        }
    }
    pub fn EditingStyle(
        &self,
        operation: cssom::editing_style::EditingStyleOperation,
    ) -> Result<cssom::CSSInlineStyle, cssom::editing_style::EditingStyleError> {
        use interaction_hit_testing::frame::{EditingStyleAnswer, EditingStyleQuery};
        match self.ComputeEditingStyle(EditingStyleQuery::Style(operation))? {
            EditingStyleAnswer::Style(result) => Ok(result),
            _ => Err(cssom::editing_style::EditingStyleError::MissingStyle),
        }
    }
    pub fn ApplyEditingStyle(
        &self,
        operation: cssom::editing_style::ApplyStyleOperation,
    ) -> Result<cssom::editing_style::ApplyStyleResult, cssom::editing_style::EditingStyleError>
    {
        use interaction_hit_testing::frame::{EditingStyleAnswer, EditingStyleQuery};
        match self.ComputeEditingStyle(EditingStyleQuery::Apply(operation))? {
            EditingStyleAnswer::Apply(result) => Ok(result),
            _ => Err(cssom::editing_style::EditingStyleError::MissingStyle),
        }
    }
    pub fn EditingStyleApplication(
        &self,
        declaration: cssom::CSSInlineStyle,
        originals: &[(
            style_values::CSSPropertyID,
            style_values::CSSValueID,
            foundation::QualifiedName,
        )],
    ) -> Result<
        cssom::editing_style::EditingStyleApplication,
        cssom::editing_style::EditingStyleError,
    > {
        use interaction_hit_testing::frame::{EditingStyleAnswer, EditingStyleQuery};
        match self.ComputeEditingStyle(EditingStyleQuery::Application {
            declaration,
            originals,
        })? {
            EditingStyleAnswer::Application(result) => Ok(result),
            _ => Err(cssom::editing_style::EditingStyleError::MissingStyle),
        }
    }
    pub fn CompositionText(
        &self,
        query: CompositionTextQuery,
    ) -> Option<CompositionTextResult> {
        self.frame_view.as_ref()?.CompositionText(query)
    }
    /// DocumentMarkerController's composition marker paint invalidation
    /// (LayoutObject::SetShouldDoFullPaintInvalidation on the marked text),
    /// through the frame's Layout door.
    pub fn InvalidateCompositionMarkerPaint(&self, node: u64) {
        use layout::queries::selection::SelectionMutation;
        self.ApplyLayout(layout::mutation::LayoutMutation::Selection(
            SelectionMutation::InvalidateDocumentMarkerPaint { id: node },
        ));
    }
    /// selection_controller.cc:145-160, invalidating the endpoint's original
    /// painting layer rather than rebuilding selection or layout geometry.
    pub fn MarkSelectionEndpointsForRepaint(&self, selection: Option<DOMSelection>) {
        use layout::queries::selection::SelectionMutation;
        if let Some(selection) = selection {
            for endpoint in [selection.anchor, selection.focus] {
                if let Some(node) = endpoint.node_id {
                    self.ApplyLayout(layout::mutation::LayoutMutation::Selection(
                        SelectionMutation::MarkSelectionEndpointPaintingLayerNeedsRepaint {
                            node_id: node,
                        },
                    ));
                }
            }
        }
    }
    pub fn ReadPrimarySelection(
        &self,
    ) -> Result<
        crate::core::editing::commands::clipboard_commands::PrimaryClipboardSnapshot,
        crate::core::editing::commands::clipboard_commands::ClipboardHostError,
    > {
        self.host.ReadPrimarySelection()
    }
    pub fn ReadClipboard(
        &self,
    ) -> Result<
        crate::core::editing::commands::clipboard_commands::PrimaryClipboardSnapshot,
        crate::core::editing::commands::clipboard_commands::ClipboardHostError,
    > {
        self.host.ReadClipboard()
    }
    pub fn ClipboardAccessPolicy(
        &self,
    ) -> crate::core::editing::commands::clipboard_commands::ClipboardAccessPolicy
    {
        self.host.ClipboardAccessPolicy()
    }
    pub fn WriteClipboard(
        &self,
        snapshot: &crate::core::editing::commands::clipboard_commands::PrimaryClipboardSnapshot,
    ) -> Result<
        (),
        crate::core::editing::commands::clipboard_commands::ClipboardHostError,
    > {
        self.host.WriteClipboard(snapshot)
    }
    pub fn new(
        document: InteractionDocument,
        selections: Rc<SelectionState>,
        editor: Rc<crate::core::editing::editing_owners::PageEditingOwners>,
        host: Rc<FrameSelectionHost>,
        frame_view: Option<FrameSelectionView>,
        focus_effects: Rc<dyn SelectionFocusEffects<FrameSelectionValue>>,
    ) -> Rc<Self> {
        let owner = Rc::new_cyclic(|weak| Self {
            document: document.clone(),
            editor,
            frame: FrameSelection::new(
                Rc::new(CanonicalSelectionOwner {
                    document,
                    selections: selections.clone(),
                    host: host.clone(),
                    frame: frame_view.clone(),
                }),
                Rc::new(NativeSelectionEffects {
                    owner: weak.clone(),
                    host: host.clone(),
                }),
                FrameSelectionSettings::FromRuntimeFeatures().features,
            ),
            selections,
            host,
            frame_view,
            focus_actions: std::cell::OnceCell::new(),
            selection_controller: std::cell::OnceCell::new(),
            pending_select_event: std::cell::Cell::new(None),
            document_cached_range: std::cell::Cell::new(None),
        });
        owner.frame.BindFocusEffects(focus_effects);
        owner
    }
    pub fn BindFocusActions<
        A: crate::core::editing::selection_focus::FocusedNodeSelectionSource + 'static,
    >(
        &self,
        actions: &Rc<A>,
    ) {
        let actions: Weak<dyn crate::core::editing::selection_focus::FocusedNodeSelectionSource> =
            Rc::downgrade(actions) as _;
        assert!(
            self.focus_actions.set(actions).is_ok(),
            "one FrameSelection focus transaction owner"
        );
    }
    pub fn SetFrameIsFocused(&self, focused: bool) {
        self.frame.SetFrameIsFocused(focused);
    }
    pub fn PageActivationChanged(&self) {
        self.frame.PageActivationChanged();
    }
    /// FrameSelection::DidAttachDocumentInFrame: the new Document takes the
    /// frame's focus state.
    pub fn DidAttachDocumentInFrame(&self, frame_is_focused: bool) {
        self.frame.DidAttachDocumentInFrame(frame_is_focused);
    }
    /// LocalFrame::PositionForPoint borrows this same resident host query
    /// without changing FrameSelection during drag-target updates.
    pub fn CaretSelectionForViewportPoint(&self, point: (i32, i32)) -> Option<DOMSelection> {
        self.DocumentLifecycle().UpdateStyleAndLayout();
        let frame = self.frame_view.as_ref()?;
        let point = frame.ViewportToContentsPoint(point)?;
        frame.CaretSelectionForContentsPoint(
            &self.document,
            &self.selections,
            self.host.InteractionTextSettings(),
            point,
        )
    }
    // Source: core/editing/frame_selection.cc:1572-1625 and
    // granularity_strategy.cc:72-88. A handle moves at character granularity.
    // Both hits use the live viewport mapping and respect editing boundaries.
    pub fn MoveRangeSelection(&self, base: (i32, i32), extent: (i32, i32)) {
        if !self.frame.is_handle_visible.get() {
            return;
        }
        let Some(base) = self.CaretSelectionForViewportPoint(base) else { return };
        self.ExtendHandleSelection(base, extent);
    }

    pub fn MoveRangeSelectionExtent(&self, point: (i32, i32)) {
        if !self.frame.is_handle_visible.get() {
            return;
        }
        let Some(selection) = self.Current() else { return };
        self.ExtendHandleSelection(selection, point);
    }

    fn ExtendHandleSelection(&self, mut selection: DOMSelection, point: (i32, i32)) {
        let Some(extent) = self.CaretSelectionForViewportPoint(point) else { return };
        if selection.anchor == extent.focus {
            return;
        }
        selection.focus = extent.focus;
        self.SetSelection(Some(selection), SetSelectionOptions {
            should_close_typing: true,
            should_clear_typing_style: true,
            should_show_handle: true,
            set_selection_by: SetSelectionBy::kUser,
            ..Default::default()
        });
    }

    pub fn MoveCaretSelection(&self, point: (i32, i32)) {
        // WebLocalFrameImpl::MoveCaretSelection updates layout before mapping
        // widget viewport coordinates through the live VisualViewport owner.
        self.DocumentLifecycle().UpdateStyleAndLayout();
        if let Some(point) = self
            .frame_view
            .as_ref()
            .and_then(|frame| frame.ViewportToContentsPoint(point))
        {
            self.frame.MoveCaretSelection(point);
        }
    }
    /// The frame view's resident hit test as SelectionController reads it
    /// (FrameSelection::Contains, selection_controller.cc).
    pub fn SelectionView(&self) -> Option<Rc<dyn crate::core::editing::frame_selection_positions::SelectionFrameView>> {
        Some(self.frame_view.as_ref()?.view.clone())
    }
    pub fn Current(&self) -> Option<DOMSelection> {
        self.frame.owner.Current().0
    }
    /// IsInPasswordField(frame_->Selection()...Start())
    /// (editing_utilities.cc:1711-1716, from mouse_event_manager.cc:
    /// 1062-1071): the selection's anchor is inside a password input,
    /// found by walking its ancestors across shadow hosts
    /// (EnclosingTextControl).
    pub fn IsInPasswordField(&self) -> bool {
        let Some(selection) = self.Current() else {
            return false;
        };
        let owner = self.document.borrow();
        let d = owner.GetDocument();
        let mut node = selection.anchor.node_id.and_then(|id| d.FindNodeById(id));
        while let Some(i) = node {
            let n = d.Node(i);
            if n.IsHTMLElement("input")
                && n.FindAttribute("type")
                    .is_some_and(|a| a.value.eq_ignore_ascii_case("password"))
            {
                return true;
            }
            node = n.Parent().or_else(|| d.OwnerShadowHost(i));
        }
        false
    }
    /// Parent LocalFrame selection after the source has focused its Frame and
    /// revalidated the original connected owner element following listeners.
    pub fn SelectFrameOwnerElement(&self, owner: dom::Node) {
        let live = {
            let document = self.document.borrow();
            let document = document.GetDocument();
            document.FindNodeById(owner.Id()).is_some_and(|node| {
                document.NodeHandle(node) == owner
                    && document.IsConnectedToDocument(node)
                    && document.NodeDocumentHandle(node) == document.RootHandle()
            })
        };
        if !live {
            return;
        }
        let position = |anchor| EditingPosition::WithAnchor(owner.Id(), 0, anchor);
        self.SetSelection(
            Some(DOMSelection {
                anchor: position(layout::values::EditingPositionAnchorType::BeforeAnchor),
                focus: position(layout::values::EditingPositionAnchorType::AfterAnchor),
                affinity: EditingTextAffinity::Downstream,
            }),
            SetSelectionOptions::default(),
        );
    }
    pub fn SetSelection(
        &self,
        selection: Option<DOMSelection>,
        options: SetSelectionOptions,
    ) {
        self.frame
            .SetSelection(&FrameSelectionValue(selection), options);
    }
    /// `range->selectNode(node)` then SetSelection(SelectionInDomTree::
    /// Builder().SetBaseAndExtent(range)), as PrepareDataTransferForImageDrag
    /// selects a richly editable image (drag_controller.cc:975-992).
    pub fn SelectNode(&self, node: u64) {
        use layout::values::EditingPositionAnchorType as A;
        self.SetSelection(
            Some(DOMSelection {
                anchor: EditingPosition::WithAnchor(node, 0, A::BeforeAnchor),
                focus: EditingPosition::WithAnchor(node, 0, A::AfterAnchor),
                affinity: EditingTextAffinity::Downstream,
            }),
            Default::default(),
        );
    }
    /// SelectEnclosingAnchorIfContentEditable (drag_controller.cc:1175-1188):
    /// a drag on a link from an editable caret selects all children of the
    /// enclosing anchor element.
    pub fn SelectEnclosingAnchorIfContentEditable(&self) {
        use crate::core::editing::editing_position_context::{
            NonLocatedGeometryQuery as NQ, NonLocatedGeometryResult as NV,
        };
        use layout::values::EditingPositionAnchorType as A;
        self.PrepareEditing();
        let Some(CompositionTextResult::NonLocatedGeometry(NV::Selection {
            flags,
            anchor: Some(anchor),
            ..
        })) = self.CompositionText(CompositionTextQuery::NonLocatedGeometry(NQ::Selection(
            self.Current(),
        )))
        else {
            return;
        };
        if !flags.is_caret || !flags.has_editable_root {
            return;
        }
        let children = {
            let owner = self.document.borrow();
            let d = owner.GetDocument();
            let Some(i) = d.FindNodeById(anchor) else {
                return;
            };
            d.Node(i).Children().len()
        };
        self.SetSelection(
            Some(DOMSelection {
                anchor: EditingPosition::WithAnchor(anchor, 0, A::OffsetInAnchor),
                focus: EditingPosition::WithAnchor(anchor, children, A::OffsetInAnchor),
                affinity: EditingTextAffinity::Downstream,
            }),
            Default::default(),
        );
    }
    pub fn DidChangeFocus(&self) {
        self.frame.DidChangeFocus();
    }
    pub fn MarkCacheDirty(&self) {
        self.frame.MarkCacheDirty();
    }
    pub fn VisibleSelectionRootEditableElement(&self) -> Option<u64> {
        self.frame_view
            .as_ref()?
            .ComputeVisibleSelectionRootEditableElementDeprecated(
                &self.document,
                &self.selections,
                self.Current(),
            )
    }
    pub fn SelectionAtFirstPositionInOrBeforeNode(
        &self,
        node_id: u64,
    ) -> Option<DOMSelection> {
        let owner = self.document.borrow();
        crate::core::editing::editing_position_context::SelectionAtFirstPositionInOrBeforeNodeForFocus(
            owner.GetDocument(),
            node_id,
        )
    }
    pub fn RemoveVisibleSelectionInDOMSelectionEnabled(&self) -> bool {
        FrameSelectionSettings::FromRuntimeFeatures().remove_visible_selection_in_dom_selection
    }
    pub fn CreateVisibleSelection(
        &self,
        selection: Option<DOMSelection>,
    ) -> Option<DOMSelection> {
        match self.frame_view.as_ref() {
            Some(frame) => frame.CreateVisibleSelection(selection),
            // A frame without a LocalFrameView has no layout to
            // canonicalize the selection against.
            None => selection,
        }
    }
    pub fn RevealSelection(
        &self,
        alignment: SelectionAlignment,
        extent: RevealExtentOption,
    ) {
        self.frame.RevealSelection(self, alignment, extent);
    }
}
/// Editor's native notification leaves, source editor.cc:420-428.
impl PageFrameSelection {
    pub(crate) fn HandleAXEditableTextContentChanged(&self, anchor: Option<&DOMSelection>) {
        self.host
            .ApplyEffect(FrameSelectionEffect::HandleAXEditableTextContentChanged {
                anchor: anchor.copied(),
            });
    }
    pub(crate) fn SpellCheckerRespondToChangedContents(&self) {
        self.host
            .ApplyEffect(FrameSelectionEffect::SpellCheckerRespondToChangedContents);
    }
    pub(crate) fn FrameClientDidChangeContents(&self) {
        self.host
            .ApplyEffect(FrameSelectionEffect::FrameClientDidChangeContents);
    }
}
/// FrameSelection::RevealSelection's geometry and lifecycle leaves
/// (frame_selection.cc:1390-1442).
impl PageFrameSelection {
    pub(crate) fn UpdateStyleAndLayoutForSelection(&self) {
        self.DocumentLifecycle().UpdateStyleAndLayout();
    }
    pub(crate) fn ComputeVisibleSelectionInDOMTree(
        &self,
        selection: &FrameSelectionValue,
    ) -> FrameSelectionValue {
        FrameSelectionValue(self.CreateVisibleSelection(selection.0))
    }
    pub(crate) fn SelectionIsCaret(&self, selection: &FrameSelectionValue) -> bool {
        selection.0.is_some_and(|s| s.anchor == s.focus)
    }
    pub(crate) fn VisibleSelectionStartAnchor(&self, selection: &FrameSelectionValue) -> Option<u64> {
        let owner = self.document.borrow();
        crate::core::editing::editing_position_context::VisibleDOMSelectionStartAnchorForFocus(
            owner.GetDocument(),
            selection.0,
        )
    }
    pub(crate) fn MarkInitialScrollWasScrolledByUser(&self) {
        self.host
            .ApplyEffect(FrameSelectionEffect::MarkInitialScrollWasScrolledByUser);
    }
    pub(crate) fn HasLayoutObject(&self, node: u64) -> bool {
        self.frame_view
            .as_ref()
            .is_some_and(|frame| frame.HasLayoutObject(node))
    }
    pub(crate) fn UpdateStyleAndLayoutForNode(&self, node: u64) {
        self.DocumentLifecycle().UpdateStyleAndLayoutForNode(node);
    }
    pub(crate) fn AbsoluteCaretBounds(&self) -> gfx::Rect {
        let Some(frame) = self.frame_view.as_ref() else {
            return Default::default();
        };
        frame.CaretBounds(self.Current(), RevealExtentOption::kDoNotRevealExtent)
    }
    pub(crate) fn AbsoluteCaretBoundsOfVisibleFocus(
        &self,
        selection: &FrameSelectionValue,
    ) -> gfx::Rect {
        let Some(frame) = self.frame_view.as_ref() else {
            return Default::default();
        };
        frame.CaretBounds(selection.0, RevealExtentOption::kRevealExtent)
    }
    pub(crate) fn SetLayoutSelectionHasPendingSelection(&self) {
        self.selections
            .layout_selection
            .borrow_mut()
            .SetHasPendingSelection();
    }
    /// LayoutSelection::AbsoluteSelectionBounds (layout_selection.cc) after
    /// Document::UpdateStyleAndLayout and the selection's commit to the
    /// frame's LayoutSelection (FrameSelection::ComputeRectToScroll,
    /// frame_selection.cc:1390-1402).
    pub fn AbsoluteSelectionBounds(&self) -> gfx::Rect {
        let Some(frame) = self.frame_view.as_ref() else {
            return Default::default();
        };
        let _ = frame
            .host
            .UpdateLifecycle(interaction_hit_testing::frame::LifecycleTarget::StyleAndLayout);
        let selection = self.Current();
        frame
            .host
            .MutateLayout(|layout| {
                {
                    let owner = self.document.borrow();
                    crate::core::editing::editing_position_context::CommitLayoutSelectionForFocus(
                        owner.GetDocument(),
                        layout,
                        selection,
                        false,
                    );
                }
                layout.Query().AbsoluteLayoutSelectionBounds()
            })
            .unwrap_or_default()
    }
    /// LayoutBox::ScrollRectToVisible of the selection rect through the
    /// frame's scrollers with CreateScrollIntoViewParams(alignment,
    /// alignment) (frame_selection.cc:1405-1442); the frame's scroll owner
    /// routes the result.
    pub(crate) fn ScrollRectToVisible(
        &self,
        node: u64,
        rect: gfx::Rect,
        alignment: SelectionAlignment,
    ) {
        use layout::values::{ScrollAlignment, ScrollAlignmentBehavior, ScrollIntoViewParams};
        let Some(frame) = self.frame_view.as_ref() else {
            return;
        };
        let alignment = match alignment {
            SelectionAlignment::CenterAlways => ScrollAlignment::CenterAlways(),
            SelectionAlignment::CenterIfNeeded => ScrollAlignment::CenterIfNeeded(),
            SelectionAlignment::TopAlways => ScrollAlignment {
                rect_visible: ScrollAlignmentBehavior::Top,
                rect_hidden: ScrollAlignmentBehavior::Top,
                rect_partial: ScrollAlignmentBehavior::Top,
            },
            SelectionAlignment::EdgeIfNeeded => ScrollAlignment::ToEdgeIfNeeded(),
        };
        let result = frame
            .host
            .MutateLayout(|layout| {
                layout.ScrollMut().NativeScrollSource(node).map(|mut source| {
                    source.ScrollRectToVisible(
                        layout::result::LayoutRect {
                            x: rect.x() as f64,
                            y: rect.y() as f64,
                            width: rect.width() as f64,
                            height: rect.height() as f64,
                        },
                        ScrollIntoViewParams {
                            align_x: alignment,
                            align_y: alignment,
                            ..Default::default()
                        },
                    )
                })
            })
            .flatten();
        if let Some(result) = result {
            frame.host.DidScroll(result);
        }
    }
}

/// Position::ToOffsetInAnchor for native package-boundary positions. This is a
/// value projection over the same live DOM identities, not a selection owner.
pub fn NativeEditingBoundaryPoint(
    document: &dom::Document,
    position: EditingPosition,
) -> Option<dom::DOMBoundaryPoint> {
    use layout::values::EditingPositionAnchorType as A;
    let node = position.node_id?;
    let index = document.FindNodeById(node)?;
    let (node_id, offset) = match position.anchor {
        A::OffsetInAnchor => (node, position.offset),
        A::AfterChildren => (node, document.Node(index).Children().len()),
        A::BeforeAnchor | A::AfterAnchor => {
            let parent = document.Node(index).Parent()?;
            let index = document
                .Node(parent)
                .Children()
                .iter()
                .position(|child| *child == index)?;
            (
                document.Node(parent).Id(),
                index + usize::from(position.anchor == A::AfterAnchor),
            )
        }
    };
    Some(dom::DOMBoundaryPoint { node_id, offset })
}

impl PageFrameSelection {
    pub(crate) fn PageOverlapLimit(&self) -> Option<u32> {
        self.editor.page_overlap_limit.get()
    }

    pub(crate) fn SmartReplaceUsesMacCharacterSets(&self) -> bool {
        self.editor.keyboard_preferences.get().smart_replace_character_sets
    }
}
