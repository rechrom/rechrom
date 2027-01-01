//! LocalFrame::Selection(): the frame's retained FrameSelection over the
//! existing Layout editing-state owner (EditingUnit, step C5b).
//! Chromium: core/editing/frame_selection.cc:253-465,1390-1442;
//! selection_editor.cc:140-170. No selection endpoints are retained here.

use crate::core::editing::serializers::markup_export::{
    CreateMarkupOptions, IMarkupExportEngine, MarkupRangeContext, MarkupRangeResult,
    MarkupRangeSource, ResolveUrls,
};
use crate::core::editing::editing_owners::InteractionDocument;
use crate::core::editing::frame_selection_view::FrameSelectionView;
use crate::core::editing::{
    frame_selection::{FrameSelectionFeatures, SelectionAlignment},
    set_selection_options::{SetSelectionBy, SetSelectionOptions},
};
// Keep the LocalFrame entry point while exposing the same FrameSelection.
pub use super::frame_selection::FrameSelection as PageFrameSelection;
use interaction_hit_testing::frame::InteractionFrameId;
use interaction_focus::core::page::focus_controller::FocusEventDispatch;
use interaction_output::ControlAccessibilityNotification;
use layout::values::{DOMSelection, EditingPosition, EditingTextAffinity, SelectionState};
use std::rc::{Rc, Weak};

pub use crate::core::editing::editing_position_context::{
    CaretSelectionForContentsHit, CompositionMarkerOwner,
};
pub use crate::core::editing::editing_position_context::{
    CurrentDOMSelectionForFocus, FrameCaretPosition, FrameSelectionValue,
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

/// FrameSelection::SetSelectionDeprecated and DidSetSelectionDeprecated
/// (frame_selection.cc:253-465). Typing can end even for identical endpoints.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionChange {
    WillSet {
        close_typing: bool,
        clear_typing_style: bool,
    },
    DidSet,
}

/// ComputeRectToScroll reads the live caret for a collapsed selection, or
/// the visible focus resolved after the layout update for a range extent.
pub enum CaretBoundsQuery<'a> {
    Current,
    VisibleFocus(&'a FrameSelectionValue),
}

// Kept: FrameSelection reaches the live parent frame, Document event
// targets and password control through Interaction (frame_selection.cc).
pub trait ISelectionFrameClient {
    fn CaretBounds(
        &self,
        source: &PageFrameSelection,
        query: CaretBoundsQuery<'_>,
    ) -> Option<gfx::Rect>;
    fn AbsoluteSelectionBounds(&self, source: &PageFrameSelection) -> Option<gfx::Rect>;
    fn NotifySelectionController(&self, source: &PageFrameSelection, value: &FrameSelectionValue);
    fn NotifyEditor(&self, source: &PageFrameSelection, change: SelectionChange);
    fn PageOverlapLimit(&self) -> Option<u32>;
    fn SmartReplaceUsesMacCharacterSets(&self) -> bool;
    fn SetPointerCursor(&self);
    fn ScheduleSelectionchange(&self, target: u64);
    fn DidChangeInitialScrollState(&self);
    fn PostInternalDefaultTask(self: Rc<Self>, task: Box<dyn FnOnce()>) -> std::io::Result<()>;
    fn NotifyAccessibility(&self, document: u128, notification: ControlAccessibilityNotification);
    fn FrameDocument(&self, frame: InteractionFrameId) -> Option<InteractionDocument>;
    fn SelectFrameOwner(&self, frame: InteractionFrameId, element: dom::Node);
    fn CurrentEvents(self: Rc<Self>) -> Option<Rc<dyn FocusEventDispatch>>;
    fn DocumentEvents(&self, identity: u128) -> Option<Rc<dyn FocusEventDispatch>>;
    fn UpdatePasswordCapsLockIndicator(
        &self,
        focused: Option<u64>,
        active: bool,
        host: &FrameSelectionHost,
    );
}

/// The live frame supplies layout and style for the editing algorithm.
/// The call may update layout before lending the document to the writer.
// Kept: the browser owns the frame lifecycle and its mutable StyleEngine.
pub trait EditingMarkupHost {
    fn WithMarkupView(
        &self,
        frame: InteractionFrameId,
        write: &crate::core::editing::serializers::selection_markup::MarkupWriter<'_,
            crate::core::editing::serializers::markup_export::SerializationError>,
    ) -> Result<Vec<u16>, crate::core::editing::serializers::markup_export::SerializationError>;
    /// CreateStagingDocumentForMarkupSanitization's lifecycle factory.
    fn MarkupSanitizationHost(
        &self,
    ) -> Rc<dyn crate::core::editing::serializers::markup_sanitization::MarkupSanitizationHost>;
}

/// What a LocalFrame's FrameSelection reaches beyond its own owners and the
/// frame's FrameView (frame_selection.cc, selection_editor.cc,
/// frame_caret.cc): the Page's ChromeClient (keyboard modifiers, clipboard),
/// PageViewState's editing settings, the frame's FrameCaret (the caret
/// blink timer and enabled state in the frame's editing state, which Paint
/// reads), the FrameScheduler's visual update and the frame's outward
/// effects. One per frame and Document, the main frame's as an iframe's.
pub struct FrameSelectionHost {
    document: InteractionDocument,
    pub(super) view: FrameSelectionView,
    chrome: Rc<dyn interaction_hit_testing::frame::ChromeClient>,
    scheduler: Rc<dyn interaction_hit_testing::frame::FrameScheduler>,
    /// LocalFrame's FrameCaret / DragCaret / SelectionState paint owner.
    editing: Rc<layout::values::LayoutEditingState>,
    markup_host: Rc<dyn EditingMarkupHost>,
    client: Weak<dyn ISelectionFrameClient>,
}

impl FrameSelectionHost {
    /// Use the arena captured at attachment. Navigation may replace
    /// a Document while retaining the same frame and local node numbers.
    pub fn CaretGeometry(
        &self,
        query: interaction_hit_testing::frame::CaretQuery,
    ) -> Option<layout::values::TextCaret> {
        let binding = self.Binding();
        binding
            .UpdateLifecycle(interaction_hit_testing::frame::LifecycleTarget::StyleAndLayout)
            .ok()?;
        let mut result = None;
        self.view.QuerySelection(interaction_query::SelectionQuery::Caret {
            query: &query,
            result: &mut result,
        });
        result
    }

    /// Borrow the text owners of the last committed layout for damage
    /// calculation only. The caller applies damage after the read.
    pub fn WithSelectionText<T>(
        &self,
        read: impl FnOnce(&dyn interaction_hit_testing::frame::ISelectionTextQuery) -> T,
    ) -> Option<T> {
        let mut read = Some(read);
        let mut result = None;
        self.view.QuerySelection(interaction_query::SelectionQuery::Text {
            read: &mut |text| {
                if let Some(read) = read.take() {
                    result = Some(read(text));
                }
            },
        });
        result
    }

    pub fn new(
        document: InteractionDocument,
        view: FrameSelectionView,
        chrome: Rc<dyn interaction_hit_testing::frame::ChromeClient>,
        scheduler: Rc<dyn interaction_hit_testing::frame::FrameScheduler>,
        editing: Rc<layout::values::LayoutEditingState>,
        markup_host: Rc<dyn EditingMarkupHost>,
        client: Weak<dyn ISelectionFrameClient>,
    ) -> Rc<Self> {
        Rc::new(Self {
            document,
            view,
            chrome,
            scheduler,
            editing,
            markup_host,
            client,
        })
    }
    pub fn DocumentOwner(&self) -> &InteractionDocument {
        &self.document
    }
    pub fn CurrentDOMSelection(&self) -> Option<DOMSelection> {
        let owner = self.document.borrow();
        CurrentDOMSelectionForFocus(owner.GetDocument(), self.Selections())
    }
    pub fn Selections(&self) -> &SelectionState {
        &self.editing.selections
    }
    pub fn Binding(&self) -> &interaction_hit_testing::FrameHostBinding {
        &self.view.host
    }
    /// The LocalFrame of this FrameSelection.
    pub fn Frame(&self) -> InteractionFrameId {
        self.view.host.frame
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
        self.chrome.ClipboardAccessPolicy(self.Frame())
    }
    /// Page::GetSettings's editing behavior and the platform UI locale, as
    /// the frame's view carries them (PageViewState::text_settings).
    pub fn InteractionTextSettings(
        &self,
    ) -> Option<crate::core::editing::editing_behavior::InteractionTextSettings> {
        self.Binding()
            .ReadView(|view| view.page.text_settings.clone())
            .ok()
            .flatten()
    }
    /// StyledMarkupSerializer (CreateMarkup with `options`) over the frame's
    /// Document, its updated LayoutView and StyleEngine.
    pub fn SerializeEditingRange(
        &self,
        exporter: &dyn IMarkupExportEngine,
        selection: DOMSelection,
        options: CreateMarkupOptions,
        constraining_ancestor: Option<u64>,
    ) -> MarkupRangeResult {
        interaction_hit_testing::frame::AssertNoFrameViewOpen("SerializeEditingRange");
        self.markup_host.WithMarkupView(self.Frame(), &|document, layout, styles| {
            exporter.SerializeRange(&MarkupRangeContext {
                document,
                layout,
                styles,
                source: MarkupRangeSource::Selection { selection, constraining_ancestor },
                options,
            })
        })
    }
    pub fn MarkupSanitizationHost(
        &self,
    ) -> Rc<dyn crate::core::editing::serializers::markup_sanitization::MarkupSanitizationHost> {
        self.markup_host.MarkupSanitizationHost()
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
    pub fn Client(&self) -> Option<Rc<dyn ISelectionFrameClient>> {
        self.client.upgrade()
    }
    pub fn ScheduleVisualUpdate(&self) {
        self.scheduler.ScheduleVisualUpdate(self.Frame());
    }
    // frame_caret.cc. Release the caret before calling the frame scheduler.
    pub fn SetCaretEnabled(&self, enabled: bool) {
        let mut changed = false;
        self.editing.Emit(layout::values::EditingMutation::EnableCaret(enabled, &mut changed));
        if changed {
            self.ScheduleVisualUpdate();
        }
    }
    fn StopCaretBlinkTimer(&self) {
        let mut changed = false;
        self.editing.Emit(layout::values::EditingMutation::StopBlink(&mut changed));
        if changed {
            self.ScheduleVisualUpdate();
        }
    }
    pub(super) fn EditingBehavior(&self) -> super::editing_behavior::EditingBehaviorType {
        self.InteractionTextSettings()
            .map_or(super::editing_behavior::EditingBehaviorType::Unix, |s| {
                s.editing_behavior
            })
    }
}

// These notifications run on the current FrameSelection. Only the focus
// transaction and EventHandler controller have independent lifetimes.
impl PageFrameSelection {
    /// FrameSelection::NotifyDisplayLockForSelectionChange
    /// (frame_selection.cc:1184-1203). Release the Document before scheduling.
    pub(super) fn NotifyDisplayLock(&self, old: &FrameSelectionValue, new: &FrameSelectionValue) {
        crate::core::editing::editing_position_context::NotifyDisplayLockForSelectionChangeForFocus(
            self.DocumentOwner(),
            old.0,
            new.0,
        );
    }
    pub(super) fn ScheduleVisualUpdateForVisualOverflow(&self) {
        self.Host()
            .Selections()
            .SetSelectionHandlesVisible(self.is_handle_visible.get());
        self.Host().ScheduleVisualUpdate();
    }
    pub(super) fn SetFocusedNodeIfNeeded(&self) {
        if let Some(actions) = self.focus_actions.get().and_then(Weak::upgrade) {
            crate::core::editing::selection_focus::SetFocusedNodeIfNeeded(actions.as_ref());
        }
    }
    pub(super) fn StopCaretBlinkTimer(&self) {
        self.Host().StopCaretBlinkTimer();
    }
    pub(super) fn UpdateAppearance(&self) {
        // frame_selection.cc:1258-1262. LayoutSelection commits during PrePaint.
        self.SetLayoutSelectionHasPendingSelection();
        self.Host().ScheduleVisualUpdate();
    }
    pub fn NotifyTextControlOfSelectionChange(&self, by: SetSelectionBy) {
        self.CacheTextControlSelection();
        self.NoteTextControlSelectionChanged(by);
    }
    pub(super) fn NotifyAccessibilityForSelectionChange(&self) {
        // frame_selection.cc:1161-1172. No AX work without an existing cache.
        if !self.Host().chrome.HasExistingAXObjectCache() {
            return;
        }
        let anchor = {
            let owner = self.DocumentOwner().borrow();
            let document = owner.GetDocument();
            self.Current()
                .and_then(|value| NativeEditingBoundaryPoint(document, value.focus))
                .map(|point| point.node_id)
                .or_else(|| {
                    document
                        .DocumentElement()
                        .map(|index| document.Node(index).Id())
                })
        };
        if let Some(anchor) = anchor {
            self.NotifyAccessibility(ControlAccessibilityNotification::SelectionChanged { anchor });
        }
    }
    pub(super) fn NotifyCompositorForSelectionChange(&self) {
        self.Host().ScheduleVisualUpdate();
    }
    /// frame_selection.cc:1180-1182. EventHandler can be gone during teardown.
    pub(super) fn NotifyEventHandlerForSelectionChange(&self) {
        if let Some(client) = self.Host().Client() {
            client.NotifySelectionController(self, &self.selection_editor.Current());
        }
    }
    /// frame_selection.cc:444-463 and selection_editor.cc:236-245.
    /// Text controls in a shadow tree dispatch at the Document.
    pub(super) fn SelectionchangeTarget(
        document: &dom::Document,
        selection: Option<DOMSelection>,
    ) -> u64 {
        super::editing_position_context::EnclosingTextControlForSelectionForFocus(
            document, selection,
        )
        .filter(|&id| {
            document
                .FindNodeById(id)
                .is_some_and(|node| !document.IsInShadowTree(node))
        })
        .unwrap_or_else(|| document.Node(document.Root()).Id())
    }

    pub(super) fn ScheduleSelectionchange(&self) {
        let target = {
            let owner = self.DocumentOwner().borrow();
            let document = owner.GetDocument();
            let selection = if self.features.per_element_selectionchange {
                CurrentDOMSelectionForFocus(document, self.Host().Selections())
            } else {
                None
            };
            Self::SelectionchangeTarget(document, selection)
        };
        if let Some(client) = self.Host().Client() {
            client.ScheduleSelectionchange(target);
        }
    }
    pub(super) fn NotifyEditor(&self, change: SelectionChange) {
        if let Some(client) = self.Host().Client() {
            client.NotifyEditor(self, change);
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

impl PageFrameSelection {
    /// DomSelection::PrimaryRangeOrNull's range (dom_selection.cc:587-609):
    /// DocumentCachedRange while its selection is current, otherwise
    /// CreateRangeFromSelectionEditor (dom_selection.cc:93-100, 687-706)
    /// over ComputeVisibleSelectionInDomTree, the canonical VisibleSelection
    /// of the current selection over clean layout, which is then cached. A
    /// user selection (SelectAll's SelectAllChildren, a drag) is read through
    /// its visible positions, so `(root, childCount)` reads as the last caret
    /// position in the root.
    pub fn SelectionForDocumentRange(&self) -> Option<DOMSelection> {
        self.selection_editor.SelectionForDocumentRange()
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
        if by != SetSelectionBy::kUser {
            return;
        }
        let Some(selection) = self.Current() else {
            return;
        };
        // selection.IsRange().
        if selection.anchor == selection.focus {
            return;
        }
        let owner = self.DocumentOwner().borrow();
        let control =
            crate::core::editing::editing_position_context::EnclosingTextControlForSelectionForFocus(
                owner.GetDocument(),
                Some(selection),
            );
        drop(owner);
        self.pending_select_event
            .set(control.filter(|id| self.HasLayoutObject(*id)));
    }
    /// The Document's lifecycle: Document::UpdateStyleAndLayout(kSelection)
    /// and UpdateStyleAndLayoutForNode reach the frame view through it.
    fn DocumentLifecycle(&self) -> Rc<dom::document_lifecycle::DocumentLifecycle> {
        self.DocumentOwner()
            .borrow()
            .GetDocument()
            .Lifecycle()
            .clone()
    }
    pub(crate) fn SelectAll(
        &self,
        context: &crate::core::editing::commands::local_editor_commands::MovementContext<'_>,
        by: SetSelectionBy,
    ) -> Result<(), &'static str> {
        let result = self.SelectAllWithOptions(
            context,
            by,
            self.RemoveVisibleSelectionInDOMSelectionEnabled(),
        );
        self.DispatchPendingSelectEvent(context.Dispatch());
        result
    }
    /// IME replacement can publish its final control offsets directly.
    /// Schedule the event only if that publication moved the endpoints.
    pub fn DidPublishTextControlSelection(&self, old: Option<DOMSelection>) {
        if self.Current() == old {
            return;
        }
        self.ScheduleSelectionchange();
    }
    pub(crate) fn Modify(
        &self,
        context: &crate::core::editing::commands::local_editor_commands::MovementContext<'_>,
        alteration: crate::core::editing::selection_modifier::SelectionModifyAlteration,
        direction: crate::core::editing::commands::editor_command_input_type::SelectionModifyDirection,
        granularity: crate::core::editing::text_granularity::TextGranularity,
    ) -> bool {
        let changed = self.ModifySelection(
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
        let document = self.DocumentOwner();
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
            self.Host().Selections().SetActiveControlSelection(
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
        let Some(focused) = focused.filter(|&id| {
            crate::core::editing::editing_owners::IsTextControl(self.DocumentOwner(), id)
        }) else {
            return;
        };
        let projected = self.Current().and_then(|selection| {
            let owner = self.DocumentOwner().borrow();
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
            self.Host().Selections().SetActiveControlSelection(
                self.DocumentOwner().borrow().GetDocument(),
                focused,
                selection,
            );
        } else {
            // If the click did not move FrameSelection (for example, it
            // returned to the same cached caret), retain Chromium's existing
            // text-control selection instead of leaving a non-control DOM
            // selection as the active editor owner.
            // TextControlElement::RestoreCachedSelection starts at zero
            // for a parsed value until an edit or script moves the caret.
            let owner = self.DocumentOwner().borrow();
            let document = owner.GetDocument();
            let selections = self.Host().Selections();
            let cached = selections.Get(document, focused).unwrap_or_default();
            selections.Set(document, focused, cached);
        }
    }
    pub fn NotifyAccessibilityOfDeletionInTextField(&self, selection: DOMSelection) {
        if !self.Host().chrome.HasExistingAXObjectCache() {
            return;
        }
        // editor.cc:430-444. Validate both positions against the live Document.
        let (anchor, focus) = {
            let owner = self.DocumentOwner().borrow();
            let document = owner.GetDocument();
            let (Some(anchor), Some(focus)) = (
                NativeEditingBoundaryPoint(document, selection.anchor),
                NativeEditingBoundaryPoint(document, selection.focus),
            ) else {
                return;
            };
            if document.ValidateRangeBoundaryPoints(anchor, focus).is_err() {
                return;
            }
            (
                (anchor.node_id, anchor.offset),
                (focus.node_id, focus.offset),
            )
        };
        self.NotifyAccessibility(ControlAccessibilityNotification::TextFieldDeletion {
            anchor,
            focus,
        });
    }
    pub fn InteractionTextSettings(
        &self,
    ) -> Option<crate::core::editing::editing_behavior::InteractionTextSettings> {
        self.Host().InteractionTextSettings()
    }
    /// The scope belongs to the anchor's original scroller for this edit.
    pub fn SuppressScrollAnchoringForNode(&self, node: Option<u64>) -> Option<impl Drop> {
        let view = self.SelectionView();
        view.host.SuppressScrollAnchoring(view.document_root, node)
    }
    pub fn SelectionIsDirectional(&self) -> bool {
        self.is_directional.get()
    }
    pub(crate) fn SelectionRange(&self, selection: DOMSelection) -> Option<dom::DOMStaticRange> {
        self.SelectionView().WithEditingPositions(self.DocumentOwner(), |ctx| {
            ctx.SelectionRangeWithDirection(selection).map(|(range, _)| range)
        })?
    }

    /// Clipboard commands, drag and DOM Selection share the frame's rendered
    /// text. Only the owned UTF-16 result survives the layout read.
    pub fn SelectedTextForClipboard(
        &self, selection: DOMSelection, include_image_alt_text: bool,
    ) -> Option<Vec<u16>> {
        self.SelectionView().WithEditingPositions(self.DocumentOwner(), |ctx| {
            ctx.SelectedTextForClipboard(selection, include_image_alt_text)
        })
    }

    /// FrameSelection::SelectedHTMLForClipboard (frame_selection.cc): the
    /// selection's CreateMarkup with the clipboard options.
    pub fn SelectedHtmlForClipboard(
        &self,
        exporter: &dyn IMarkupExportEngine,
    ) -> MarkupRangeResult {
        match self.Current() {
            Some(selection) => self.Host().SerializeEditingRange(
                exporter,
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
    pub fn SerializeParagraphForMove(
        &self,
        exporter: &dyn IMarkupExportEngine,
        selection: DOMSelection,
        constraining_ancestor: Option<u64>,
    ) -> MarkupRangeResult {
        self.Host().SerializeEditingRange(
            exporter,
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
    ) -> Rc<dyn crate::core::editing::serializers::markup_sanitization::MarkupSanitizationHost>
    {
        self.Host().MarkupSanitizationHost()
    }
    pub fn ElementIsStyledSpanOrHtmlEquivalent(
        &self,
        node: u64,
    ) -> Result<bool, cssom::editing_style::EditingStyleError> {
        self.SelectionView()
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
        self.Host().Binding().ComputeEditingStyle(query)
    }
    pub fn SetPointerCursor(&self) {
        if let Some(client) = self.Host().Client() {
            client.SetPointerCursor();
        }
    }
    fn ApplyLayout(&self, mutation: layout::mutation::LayoutMutation<'_>) {
        self.Host().Binding().ApplyLayout(mutation);
    }
    /// The Document this FrameSelection belongs to (LocalFrame::GetDocument).
    pub fn DocumentOwner(&self) -> &InteractionDocument {
        self.Host().DocumentOwner()
    }
    /// The live frame/layout/Editor leaves this FrameSelection was bound to.
    pub fn Host(&self) -> &Rc<FrameSelectionHost> {
        &self.selection_editor.host
    }
    pub fn SelectionControllerFlags(
        &self,
    ) -> (
        crate::core::editing::text_granularity::TextGranularity,
        bool,
    ) {
        (self.granularity.get(), self.should_shrink_next_tap.get())
    }
    pub fn GestureSelectionFlags(&self) -> (bool, bool) {
        (self.is_handle_visible.get(), self.is_directional.get())
    }
    pub fn IsAvailable(&self) -> bool {
        self.selection_editor.IsAvailable()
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
    /// Check the document after layout, then lend one flat-tree context.
    pub fn WithFlatPositions<T>(
        &self,
        locale: &text_break::word_break_iterator::TextBreakLocale,
        read: impl FnOnce(&dyn interaction_query::IFlatTreeQuery) -> T,
    ) -> Option<T> {
        let mut read = Some(read);
        let mut result = None;
        self.SelectionView().WithEditingPositions(self.DocumentOwner(), |positions| {
            positions.WithFlatTree(locale, &mut |flat| {
                if let Some(read) = read.take() {
                    result = Some(read(flat));
                }
            });
        })?;
        result
    }

    /// Lend the frame's installed modifier and live flat positions together.
    /// End the read before publishing a selection or dispatching an input event.
    pub fn WithSelectionModifier<T>(
        &self,
        settings: &super::editing_behavior::InteractionTextSettings,
        read: impl FnOnce(
            &dyn super::selection_modifier::ISelectionMovementQuery,
            &dyn super::selection_modifier::ISelectionModifierEngine,
        ) -> T,
    ) -> Option<T> {
        self.WithMovementQueries(settings, |flat, _, engine| read(flat, engine))
    }

    /// Deletion and target-range prediction inspect DOM positions before
    /// and after running the installed modifier on the same flat tree.
    pub(crate) fn WithMovementQueries<T>(
        &self,
        settings: &super::editing_behavior::InteractionTextSettings,
        read: impl FnOnce(
            &dyn super::selection_modifier::ISelectionMovementQuery,
            &dyn interaction_query::deletion::IDeletionQuery,
            &dyn super::selection_modifier::ISelectionModifierEngine,
        ) -> T,
    ) -> Option<T> {
        let view = self.SelectionView();
        let mut read = Some(read);
        let mut result = None;
        view.WithEditingPositions(self.DocumentOwner(), |positions| {
            positions.WithMovement(settings, &mut |flat, dom| {
                if let Some(read) = read.take() {
                    result = Some(read(flat, dom, view.modifier.as_ref()));
                }
            });
        })?;
        result
    }

    /// FrameSelection::SelectionHasFocus after the caller prepared the frame.
    pub fn QuerySelectionHasFocus(
        &self, selection: Option<DOMSelection>, focused: Option<u64>,
        locale: &text_break::word_break_iterator::TextBreakLocale,
    ) -> Option<bool> {
        self.WithFlatPositions(locale, |positions| positions.SelectionHasFocus(selection, focused))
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
        self.Host().ReadPrimarySelection()
    }
    pub fn ReadClipboard(
        &self,
    ) -> Result<
        crate::core::editing::commands::clipboard_commands::PrimaryClipboardSnapshot,
        crate::core::editing::commands::clipboard_commands::ClipboardHostError,
    > {
        self.Host().ReadClipboard()
    }
    pub fn ClipboardAccessPolicy(
        &self,
    ) -> crate::core::editing::commands::clipboard_commands::ClipboardAccessPolicy {
        self.Host().ClipboardAccessPolicy()
    }
    pub fn WriteClipboard(
        &self,
        snapshot: &crate::core::editing::commands::clipboard_commands::PrimaryClipboardSnapshot,
    ) -> Result<(), crate::core::editing::commands::clipboard_commands::ClipboardHostError> {
        self.Host().WriteClipboard(snapshot)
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
    /// WebLocalFrameImpl maps widget points through the updated viewport.
    pub fn ViewportToContentsPoint(&self, point: (i32, i32)) -> Option<(i32, i32)> {
        self.PrepareEditing();
        self.SelectionView().ViewportToContentsPoint(point)
    }
    pub fn CaretSelectionForContentsPoint(&self, point: (i32, i32)) -> Option<DOMSelection> {
        self.selection_editor.CaretSelectionForContentsPoint(point).0
    }
    /// LocalFrame::PositionForPoint shares this read between drag caret
    /// placement and selection handles. Neither query publishes endpoints.
    pub fn CaretSelectionForViewportPoint(&self, point: (i32, i32)) -> Option<DOMSelection> {
        let point = self.ViewportToContentsPoint(point)?;
        self.CaretSelectionForContentsPoint(point)
    }
    /// The frame view's resident hit test as SelectionController reads it
    /// (FrameSelection::Contains, selection_controller.cc).
    pub fn SelectionView(&self) -> &FrameSelectionView {
        &self.Host().view
    }
    pub fn Current(&self) -> Option<DOMSelection> {
        self.selection_editor.Current().0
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
        let owner = self.DocumentOwner().borrow();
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
            let document = self.DocumentOwner().borrow();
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
        self.PrepareEditing();
        let Some(selection) = self.Current() else {
            return;
        };
        let Some(Some(link)) = self
            .SelectionView()
            .WithEditingPositions(self.DocumentOwner(), |ctx| {
                ctx.EditableLinkAtCaret(selection)
            })
        else {
            return;
        };
        self.SetSelection(Some(link), Default::default());
    }
    pub fn CanEditRichly(&self) -> bool {
        let selection = self.Current();
        self.SelectionView()
            .WithEditingPositions(self.DocumentOwner(), |ctx| ctx.CanEditRichly(selection))
            .unwrap_or(false)
    }
    pub fn VisibleSelectionRootEditableElement(&self) -> Option<u64> {
        self.SelectionView()
            .ComputeVisibleSelectionRootEditableElementDeprecated(
                self.DocumentOwner(),
                self.Host().Selections(),
                self.Current(),
            )
    }
    pub fn SelectionAtFirstPositionInOrBeforeNode(&self, node_id: u64) -> Option<DOMSelection> {
        let owner = self.DocumentOwner().borrow();
        crate::core::editing::editing_position_context::SelectionAtFirstPositionInOrBeforeNodeForFocus(
            owner.GetDocument(),
            node_id,
        )
    }
    pub fn RemoveVisibleSelectionInDOMSelectionEnabled(&self) -> bool {
        FrameSelectionSettings::FromRuntimeFeatures().remove_visible_selection_in_dom_selection
    }
    pub fn CreateVisibleSelection(&self, selection: Option<DOMSelection>) -> Option<DOMSelection> {
        self.SelectionView().CreateVisibleSelection(selection)
    }
}
/// Editor's native notification leaves, source editor.cc:420-428.
impl PageFrameSelection {
    fn NotifyAccessibility(&self, notification: ControlAccessibilityNotification) {
        if let Some(client) = self.Host().Client() {
            client.NotifyAccessibility(self.selection_editor.DocumentIdentity(), notification);
        }
    }
    pub(crate) fn HandleAXEditableTextContentChanged(&self, selection: Option<&DOMSelection>) {
        if self.Host().chrome.HasExistingAXObjectCache() {
            self.NotifyAccessibility(
                ControlAccessibilityNotification::EditableTextContentChanged {
                    anchor: selection.and_then(|value| value.anchor.node_id),
                },
            );
        }
    }
    pub(crate) fn FrameClientDidChangeContents(&self) {
        self.Host().ScheduleVisualUpdate();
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
    pub(crate) fn VisibleSelectionStartAnchor(
        &self,
        selection: &FrameSelectionValue,
    ) -> Option<u64> {
        let owner = self.DocumentOwner().borrow();
        crate::core::editing::editing_position_context::VisibleDOMSelectionStartAnchorForFocus(
            owner.GetDocument(),
            selection.0,
        )
    }
    pub(crate) fn MarkInitialScrollWasScrolledByUser(&self) {
        if let Some(client) = self.Host().Client() {
            client.DidChangeInitialScrollState();
        }
    }
    pub(crate) fn HasLayoutObject(&self, node: u64) -> bool {
        self.SelectionView().HasLayoutObject(node)
    }
    pub(crate) fn UpdateStyleAndLayoutForNode(&self, node: u64) {
        self.DocumentLifecycle().UpdateStyleAndLayoutForNode(node);
    }
    pub(crate) fn CaretBounds(&self, query: CaretBoundsQuery<'_>) -> gfx::Rect {
        self.Host()
            .Client()
            .and_then(|client| client.CaretBounds(self, query))
            .unwrap_or_default()
    }
    pub(crate) fn SetLayoutSelectionHasPendingSelection(&self) {
        self.Host().Selections().SetHasPendingSelection();
    }
    /// frame_selection.cc:1390-1402. A whole-range reveal uses the same
    /// geometry child as the widget. No bounds means no scroll.
    pub fn AbsoluteSelectionBounds(&self) -> gfx::Rect {
        self.Host()
            .Client()
            .and_then(|client| client.AbsoluteSelectionBounds(self))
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
        let frame = self.SelectionView();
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
        use interaction_hit_testing::frame::{FrameMutation, ScrollIntoView};
        frame.host.Apply(FrameMutation::ScrollIntoView {
            node,
            request: ScrollIntoView::Rect(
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
            ),
        });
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
    pub fn PageOverlapLimit(&self) -> Option<u32> {
        self.Host().Client().and_then(|client| client.PageOverlapLimit())
    }

    pub(crate) fn SmartReplaceUsesMacCharacterSets(&self) -> bool {
        self.Host()
            .Client()
            .is_some_and(|client| client.SmartReplaceUsesMacCharacterSets())
    }
}
