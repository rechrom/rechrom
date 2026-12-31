// Copyright (C) 2005, 2006, 2007, 2008 Apple Inc. All rights reserved.
// This library is free software under the GNU Library General Public License,
// version 2 or (at your option) any later version; see Chromium COPYING.LIB.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/editing/frame_selection.h:155,166-182,380
// Source: third_party/blink/renderer/core/editing/frame_selection.cc:231-298,313-465,554-556,718-725

use super::{
    set_selection_options::{CursorAlignOnScroll, SetSelectionBy, SetSelectionOptions},
    text_granularity::TextGranularity,
};
use super::{
    local_frame_selection::{FrameSelectionHost, FrameSelectionSettings, FrameSelectionValue, SelectionChange},
    selection_controller::SelectionControllerState,
    selection_editor::SelectionEditor,
    selection_focus::FocusedNodeSelectionSource,
};
use layout::values::DOMSelection;
use std::{
    cell::{Cell, OnceCell},
    rc::{Rc, Weak},
};

pub trait SelectionValue: Clone + PartialEq {
    fn IsNone(&self) -> bool;
}

/// Native owner leaves for frame_selection.cc:976-1039. Handles retain the
/// original Frame/Element identities through synchronous focus listener reentry.
// Kept: upward facet, FrameSelection::SelectFrameElementInParentIfFullySelected reaches the parent LocalFrame, its owner element and FocusController (frame_selection.cc:976-1039); impl in interaction (editing_unit ParentFrameOwnerSelection).
pub trait FrameOwnerSelectionSource {
    type Frame;
    type Owner;
    fn Parent(&self) -> Option<Self::Frame>;
    fn HasPage(&self) -> bool;
    fn SelectionIsRange(&self) -> bool;
    /// The frame Document's lifecycle (Document::UpdateStyleAndLayout*).
    fn DocumentLifecycle(&self) -> Rc<dom::document_lifecycle::DocumentLifecycle>;
    fn VisibleSelectionCoversDocument(&self) -> bool;
    fn LocalParentOwner(&self, parent: &Self::Frame) -> Option<Self::Owner>;
    fn UpdateOwnerDocumentStyleAndLayout(&self, owner: &Self::Owner) -> bool;
    fn OwnerParentIsEditable(&self, owner: &Self::Owner) -> bool;
    fn FocusParent(&self, parent: &Self::Frame) -> bool;
    fn OwnerIsConnectedToParentDocument(&self, owner: &Self::Owner, parent: &Self::Frame) -> bool;
    fn SelectOwnerInParent(&self, owner: &Self::Owner, parent: &Self::Frame);
}
pub fn SelectFrameElementInParentIfFullySelected<S: FrameOwnerSelectionSource>(source: &S) {
    let Some(parent) = source.Parent() else {
        return;
    };
    if !source.HasPage() || !source.SelectionIsRange() {
        return;
    }
    source.DocumentLifecycle().UpdateStyleAndLayout();
    if !source.VisibleSelectionCoversDocument() {
        return;
    }
    let Some(owner) = source.LocalParentOwner(&parent) else {
        return;
    };
    if !source.UpdateOwnerDocumentStyleAndLayout(&owner) || !source.OwnerParentIsEditable(&owner) {
        return;
    }
    if !source.FocusParent(&parent) {
        return;
    }
    if source.OwnerIsConnectedToParentDocument(&owner, &parent) {
        source.SelectOwnerInParent(&owner, &parent);
    }
}
#[derive(Clone, Copy)]
pub enum SelectionAlignment {
    CenterAlways,
    CenterIfNeeded,
    TopAlways,
    EdgeIfNeeded,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RevealExtentOption {
    #[default]
    kDoNotRevealExtent,
    kRevealExtent,
}

#[derive(Clone, Copy, Default)]
pub struct FrameSelectionFeatures {
    pub bidi_visual_order_caret_movement: bool,
    pub notify_unchanged: bool,
    pub per_element_selectionchange: bool,
}

// Kept: upward facet, FrameSelection::FocusedOrActiveStateChanged reaches Document, LayoutView, FrameCaret, FocusController and Page (frame_selection.cc:1206-1248,1444-1470); impl in interaction (editing_unit FrameSelectionFocus).
pub trait SelectionFocusEffects<S: SelectionValue> {
    fn PageIsActive(&self) -> bool;
    /// LocalFrame::IsFocusedOrMainFrame (local_frame.cc): this frame is
    /// FocusController::FocusedOrMainFrame.
    fn IsFocusedOrMainFrame(&self) -> bool;
    /// FrameSelection::SelectFrameElementInParentIfFullySelected
    /// (frame_selection.cc): the parent frame's FocusController and
    /// FrameSelection, reached through the Page's FrameTree.
    fn SelectFrameElementInParentIfFullySelected(&self);
    /// C++ SelectorChecker reads these live frame/page flags. Carry only the
    /// same values across the independent Style package's environment input.
    fn PublishFocusState(&self, frame_focused_and_active: bool, page_is_active: bool);
    fn FocusedElementFocusStateChanged(&self);
    fn HasLayoutView(&self) -> bool;
    fn InvalidateStyleAndPaintForSelection(&self);
    /// The frame Document's lifecycle (Document::UpdateStyleAndLayout*).
    fn DocumentLifecycle(&self) -> Rc<dom::document_lifecycle::DocumentLifecycle>;
    fn DocumentIsEditable(&self) -> bool;
    fn SelectionAtBodyStart(&self) -> Option<S>;
    fn SetCaretEnabled(&self, enabled: bool);
    fn CapsLockStateMayHaveChanged(&self, frame_focused_and_active: bool);
}
// Kept: two impls (frame_selection_positions.rs ContainsPoint and
// editing_position_context.rs), the frame's and a child Frame's endpoints.
/// Source frame_selection.cc931-967. These are transient visible positions,
/// sourced from the same SelectionEditor and native read-only/active hit test.
pub trait SelectionContainmentSource<S: SelectionValue> {
    type Position: Clone + PartialOrd;
    fn HasLayoutView(&self) -> bool;
    fn ComputeVisibleSelectionInDOMTreeIsNonNull(&self, selection: &S) -> bool;
    fn VisibleFlatSelectionEndpoints(
        &self,
        selection: &S,
    ) -> Option<(Self::Position, Self::Position)>;
    fn HitTestPositionReadOnlyActive(
        &self,
        point: &foundation::PhysicalOffset,
    ) -> Option<Self::Position>;
}
/// One per Document. SelectionEditor publishes endpoints, FrameSelection
/// orders focus, editing commands, scrolling and notifications.
pub struct FrameSelection {
    pub(super) selection_editor: SelectionEditor,
    focused_: Cell<bool>,
    focus_effects_: Rc<dyn SelectionFocusEffects<FrameSelectionValue>>,
    // Focus actions are assembled with a reference back to this selection.
    pub(super) focus_actions: OnceCell<Weak<dyn FocusedNodeSelectionSource>>,
    // The EventHandler owns this controller (frame_selection.cc:1180-1182).
    pub(super) selection_controller: Weak<SelectionControllerState>,
    /// TextControlElement::SelectionChanged(user_triggered)'s `select`
    /// target (text_control_element.cc:877-899), found inside
    /// FrameSelection::NotifyTextControlOfSelectionChange
    /// (frame_selection.cc:1264-1271). The Element dispatches it there, in
    /// the same synchronous selection call; FrameSelection holds no event
    /// dispatcher of the input's turn, so the calling editing entry (Editor
    /// command or SelectionController, which lent it one) dispatches it
    /// before it returns (`DispatchPendingSelectEvent`).
    pub(super) pending_select_event: Cell<Option<u64>>,
    pub(super) features: FrameSelectionFeatures,
    pub(super) granularity: Cell<TextGranularity>,
    pub(super) is_handle_visible: Cell<bool>,
    pub(super) is_directional: Cell<bool>,
    pub(super) should_shrink_next_tap: Cell<bool>,
    pub(super) is_being_modified: Cell<bool>,
    pub(super) caret_bidi_level: Cell<Option<u8>>,
    pub(super) entered_bidi_run: Cell<bool>,
    pub(super) x_pos_for_vertical_arrow_navigation: Cell<foundation::LayoutUnit>,
}

impl FrameSelection {
    /// frame_selection.cc:139-153,839-844. Bind the available services
    /// before publishing the selection to focus or input.
    pub fn new(
        host: Rc<FrameSelectionHost>,
        focus_effects: Rc<dyn SelectionFocusEffects<FrameSelectionValue>>,
        controller: &Rc<SelectionControllerState>,
    ) -> Rc<Self> {
        let is_directional = host
            .EditingBehavior()
            .ShouldConsiderSelectionAsDirectional();
        Rc::new(Self {
            selection_editor: SelectionEditor::new(host),
            focused_: Cell::new(false),
            focus_effects_: focus_effects,
            focus_actions: OnceCell::new(),
            selection_controller: Rc::downgrade(controller),
            pending_select_event: Cell::new(None),
            features: FrameSelectionSettings::FromRuntimeFeatures().features,
            granularity: Cell::new(TextGranularity::kCharacter),
            is_handle_visible: Cell::new(false),
            is_directional: Cell::new(is_directional),
            should_shrink_next_tap: Cell::new(false),
            is_being_modified: Cell::new(false),
            caret_bidi_level: Cell::new(None),
            entered_bidi_run: Cell::new(false),
            x_pos_for_vertical_arrow_navigation: Cell::new(
                super::selection_modifier::NoXPosForVerticalArrowNavigation(),
            ),
        })
    }
    // Source: frame_selection.cc:1390-1402. The second visible-selection read
    // is intentional: the preceding node lifecycle update can change it.
    fn ComputeRectToScroll(&self, reveal_extent: RevealExtentOption) -> gfx::Rect {
        let selection = self.ComputeVisibleSelectionInDOMTree(&self.selection_editor.Current());
        if self.SelectionIsCaret(&selection) {
            return self.AbsoluteCaretBounds();
        }
        debug_assert!(!selection.IsNone());
        if reveal_extent == RevealExtentOption::kRevealExtent {
            return self.AbsoluteCaretBoundsOfVisibleFocus(&selection);
        }
        self.SetLayoutSelectionHasPendingSelection();
        self.AbsoluteSelectionBounds()
    }
    // Source: frame_selection.cc:1405-1442; frame_selection.h:317-319.
    pub fn RevealSelection(
        &self,
        alignment: SelectionAlignment,
        reveal_extent: RevealExtentOption,
    ) {
        debug_assert!(self.selection_editor.IsAvailable());
        self.UpdateStyleAndLayoutForSelection();
        let selection = self.ComputeVisibleSelectionInDOMTree(&self.selection_editor.Current());
        if selection.IsNone() {
            return;
        }
        self.MarkInitialScrollWasScrolledByUser();
        let start = self
            .VisibleSelectionStartAnchor(&selection)
            .expect("visible selection has a start anchor");
        if !self.HasLayoutObject(start) {
            return;
        }
        self.UpdateStyleAndLayoutForNode(start);
        let rect = self.ComputeRectToScroll(reveal_extent);
        if rect == gfx::Rect::default() {
            return;
        }
        self.ScrollRectToVisible(start, rect, alignment);
        self.UpdateAppearance();
    }
    pub fn ContainsWithSource<C: SelectionContainmentSource<FrameSelectionValue>>(
        &self,
        source: &C,
        point: &foundation::PhysicalOffset,
    ) -> bool {
        ContainsSelection(source, || self.selection_editor.Current(), point)
    }
}
/// Read-only Contains body over the existing SelectionEditor value. This lets
/// a native child Frame borrow its canonical selection without constructing a
/// second editing controller or borrowing mutation-only Editor services.
pub fn ContainsSelection<S: SelectionValue, C: SelectionContainmentSource<S>>(
    source: &C,
    current: impl FnOnce() -> S,
    point: &foundation::PhysicalOffset,
) -> bool {
    if !source.HasLayoutView() {
        return false;
    }
    let current = current();
    // Source null-DOM cache workaround also invalidates the flat result.
    // No second cache is introduced at the independent package boundary.
    if !source.ComputeVisibleSelectionInDOMTreeIsNonNull(&current) {
        return false;
    }
    let Some((start, end)) = source.VisibleFlatSelectionEndpoints(&current) else {
        return false;
    };
    if start.partial_cmp(&end) != Some(std::cmp::Ordering::Less) {
        return false;
    }
    let Some(position) = source.HitTestPositionReadOnlyActive(point) else {
        return false;
    };
    SelectionRangeContainsPosition(&start, &end, &position)
}
impl FrameSelection {
    /// Source frame_selection.cc:1717-1719, same SelectionEditor cache owner.
    pub fn MarkCacheDirty(&self) {
        self.selection_editor.MarkCacheDirty();
    }
    fn FocusEffects(&self) -> &dyn SelectionFocusEffects<FrameSelectionValue> {
        self.focus_effects_.as_ref()
    }
    // Source: frame_selection.cc:727-815. The adapter supplies the same
    // resident visible selection and canonical flat-tree/focus owners.
    pub fn SelectionHasFocus<D: super::selection_focus::SelectionFocusDOM>(&self, dom: &D) -> bool {
        super::selection_focus::SelectionHasFocus(dom)
    }
    pub fn FrameIsFocusedAndActive(&self) -> bool {
        self.focused_.get() && self.FocusEffects().PageIsActive()
    }
    /// LocalFrame::IsFocusedOrMainFrame of this selection's frame.
    pub fn IsFocusedOrMainFrame(&self) -> bool {
        self.FocusEffects().IsFocusedOrMainFrame()
    }
    /// FrameSelection::SelectFrameElementInParentIfFullySelected through the
    /// frame's focus owner.
    pub fn SelectFrameElementInParentIfFullySelected(&self) {
        self.FocusEffects()
            .SelectFrameElementInParentIfFullySelected()
    }
    pub fn FrameIsFocused(&self) -> bool {
        self.focused_.get()
    }
    pub fn FocusedOrActiveStateChanged(&self) {
        let effects = self.FocusEffects();
        let page_active = effects.PageIsActive();
        let active_and_focused = self.focused_.get() && page_active;
        effects.PublishFocusState(active_and_focused, page_active);
        effects.FocusedElementFocusStateChanged();
        if effects.HasLayoutView() {
            effects.InvalidateStyleAndPaintForSelection();
        }
        effects.DocumentLifecycle().UpdateStyleAndLayoutTree();
        if active_and_focused {
            self.SetSelectionFromNone();
        }
        effects.SetCaretEnabled(active_and_focused);
        effects.CapsLockStateMayHaveChanged(active_and_focused);
    }
    pub fn PageActivationChanged(&self) {
        self.FocusedOrActiveStateChanged();
    }
    pub fn SetFrameIsFocused(&self, focused: bool) {
        if self.focused_.replace(focused) == focused {
            return;
        }
        self.FocusedOrActiveStateChanged();
    }
    /// Blink's FrameSelection belongs to the LocalFrame and keeps `focused_`
    /// across navigations (FrameSelection::DidAttachDocument,
    /// frame_selection.cc, leaves it alone), and the new Document's
    /// SelectorChecker reads FrameIsFocusedAndActive live (IsFrameFocused,
    /// selector_checker.cc). Here each Document binds its own FrameSelection
    /// and StyleEngine, so the Document attached to an already focused frame
    /// takes the frame's focus and hands the same two values to its
    /// StyleEngine. FocusController::SetFocusedFrame returns early for the
    /// same frame (focus_controller.cc:1784-1790), so nothing else would.
    /// Only the transfer is made: no style/layout update runs at attach.
    pub fn DidAttachDocumentInFrame(&self, frame_is_focused: bool) {
        self.focused_.set(frame_is_focused);
        let effects = self.FocusEffects();
        let page_active = effects.PageIsActive();
        effects.PublishFocusState(frame_is_focused && page_active, page_active);
    }
    pub fn SetSelectionFromNone(&self) {
        let effects = self.FocusEffects();
        effects.DocumentLifecycle().UpdateStyleAndLayout();
        if !self.selection_editor.Current().IsNone() || !effects.DocumentIsEditable() {
            return;
        }
        if let Some(selection) = effects.SelectionAtBodyStart() {
            self.SetSelection(selection.0, SetSelectionOptions::default());
        }
    }
    // Source: frame_selection.cc:231-251.
    pub(super) fn MoveCaretSelectionInContents(&self, point: (i32, i32)) {
        if !self.selection_editor.HasEditableRoot() {
            return;
        }
        let selection = self.selection_editor.CaretSelectionForContentsPoint(point);
        self.SetSelection(
            selection.0,
            SetSelectionOptions {
                should_close_typing: true,
                should_clear_typing_style: true,
                set_selection_by: SetSelectionBy::kUser,
                should_show_handle: true,
                is_directional: self.is_directional.get(),
                ..Default::default()
            },
        );
    }
    // Source: frame_selection.cc:253-261. Trace instrumentation is represented
    // by the caller's dispatch span rather than another state transition.
    pub fn SetSelection(&self, selection: Option<DOMSelection>, options: SetSelectionOptions) {
        self.SetSelectionFrom(&self.selection_editor.Current(), selection, options);
    }

    /// DomSelection::UpdateFrameSelection (dom_selection.cc:76-95).
    /// The explicit Range replaces a visible one even for equal endpoints.
    /// Commit it before focus can reenter and replace the selection again.
    pub fn SetSelectionFromRange(&self, selection: DOMSelection) {
        let options = SetSelectionOptions {
            should_close_typing: true,
            should_clear_typing_style: true,
            set_selection_by: SetSelectionBy::kSystem,
            ..Default::default()
        };
        let value = FrameSelectionValue(Some(selection));
        let changed =
            self.SetSelectionDeprecated(&self.selection_editor.Current(), &value, options);
        self.selection_editor.CacheRangeOfDocument(selection);
        if changed {
            self.DidSetSelectionDeprecated(&value, options);
        }
    }

    /// TextControlElement::SetSelectionRange (text_control_element.cc:590-638).
    /// A control edited by the IME may still project its old DOM positions
    /// from the element cache. Read them before CacheSelection overwrites it.
    pub fn SetTextControlSelection(
        &self,
        id: u64,
        offsets: layout::values::Selection,
        endpoints: DOMSelection,
        directional: bool,
    ) {
        let old = self.selection_editor.Current();
        self.Host().Selections().SetCachedControlSelection(
            self.DocumentOwner().borrow().GetDocument(),
            id,
            offsets,
        );
        self.SetSelectionFrom(
            &old,
            Some(endpoints),
            SetSelectionOptions {
                should_close_typing: true,
                should_clear_typing_style: true,
                do_not_set_focus: true,
                is_directional: directional,
                should_notify_selection_controller_of_unchanged_selection: true,
                ..Default::default()
            },
        );
    }

    fn SetSelectionFrom(
        &self,
        old: &FrameSelectionValue,
        selection: Option<DOMSelection>,
        options: SetSelectionOptions,
    ) {
        let selection = &FrameSelectionValue(selection);
        if self.SetSelectionDeprecated(old, selection, options) {
            self.DidSetSelectionDeprecated(selection, options);
        } else {
            self.MaybeNotifyEventHandlerForSelectionChange(options);
        }
    }
    // Source: frame_selection.cc:269-290.
    pub fn MaybeNotifyEventHandlerForSelectionChange(&self, options: SetSelectionOptions) {
        if !self.features.notify_unchanged
            || !options.should_notify_selection_controller_of_unchanged_selection
        {
            return;
        }
        if self.CurrentEventType().is_some_and(|kind| {
            matches!(
                kind.as_str(),
                "mouseup" | "click" | "pointerup" | "touchend"
            )
        }) {
            return;
        }
        self.NotifyEventHandlerForSelectionChange();
    }
    // Source: frame_selection.cc:292-298.
    pub fn SetSelectionAndEndTyping(&self, selection: Option<DOMSelection>) {
        self.SetSelection(
            selection,
            SetSelectionOptions {
                should_close_typing: true,
                should_clear_typing_style: true,
                ..Default::default()
            },
        );
    }
    // Source: frame_selection.cc:313-364.
    fn SetSelectionDeprecated(
        &self,
        old: &FrameSelectionValue,
        selection: &FrameSelectionValue,
        mut options: SetSelectionOptions,
    ) -> bool {
        if self
            .Host()
            .EditingBehavior()
            .ShouldConsiderSelectionAsDirectional()
        {
            options.is_directional = true;
        }
        // frame_selection.cc:323-324 clears granularity_strategy_ unless
        // options.do_not_clear_strategy. GranularityStrategy
        // (granularity_strategy.h, created by MoveRangeSelectionExtent) is not
        // translated, so there is never a strategy to clear.
        self.granularity.set(options.granularity);
        if self.features.bidi_visual_order_caret_movement && !self.is_being_modified.get() {
            self.caret_bidi_level.set(None);
            self.entered_bidi_run.set(false);
        }
        if options.should_close_typing || options.should_clear_typing_style {
            self.NotifyEditor(SelectionChange::WillSet {
                close_typing: options.should_close_typing,
                clear_typing_style: options.should_clear_typing_style,
            });
        }
        let changed = old != selection;
        if !changed
            && self.is_handle_visible.get() == options.should_show_handle
            && self.is_directional.get() == options.is_directional
        {
            return false;
        }
        if changed {
            self.selection_editor
                .SetSelectionAndEndTyping(old, selection);
            self.NotifyDisplayLock(old, selection);
        }
        self.is_directional.set(options.is_directional);
        self.should_shrink_next_tap
            .set(options.should_shrink_next_tap);
        self.is_handle_visible.set(options.should_show_handle);
        self.ScheduleVisualUpdateForVisualOverflow();
        true
    }
    // Source: frame_selection.cc:366-465. Every effect executes synchronously;
    // retained document identity is checked after focus listener reentry.
    fn DidSetSelectionDeprecated(
        &self,
        selection: &FrameSelectionValue,
        options: SetSelectionOptions,
    ) {
        let document = self.selection_editor.DocumentIdentity();
        // TODO: frame_selection.cc:372-388 ScopedBlinkAXEventIntent.
        if !selection.IsNone() && !options.do_not_set_focus {
            self.SetFocusedNodeIfNeeded();
            if !self.selection_editor.IsAvailable()
                || document != self.selection_editor.DocumentIdentity()
            {
                return;
            }
        }
        self.StopCaretBlinkTimer();
        self.UpdateAppearance();
        self.x_pos_for_vertical_arrow_navigation
            .set(super::selection_modifier::NoXPosForVerticalArrowNavigation());
        if !options.do_not_set_focus {
            self.SelectFrameElementInParentIfFullySelected();
            if !self.selection_editor.IsAvailable()
                || document != self.selection_editor.DocumentIdentity()
            {
                return;
            }
        }
        self.NotifyTextControlOfSelectionChange(options.set_selection_by);
        if options.set_selection_by == SetSelectionBy::kUser {
            let always = options.cursor_align_on_scroll == CursorAlignOnScroll::kAlways;
            let alignment = if self
                .Host()
                .EditingBehavior()
                .ShouldCenterAlignWhenSelectionIsRevealed()
            {
                if always {
                    SelectionAlignment::CenterAlways
                } else {
                    SelectionAlignment::CenterIfNeeded
                }
            } else if always {
                SelectionAlignment::TopAlways
            } else {
                SelectionAlignment::EdgeIfNeeded
            };
            self.RevealSelection(alignment, RevealExtentOption::kRevealExtent);
        }
        self.NotifyAccessibilityForSelectionChange();
        self.NotifyCompositorForSelectionChange();
        self.NotifyEventHandlerForSelectionChange();
        self.ScheduleSelectionchange();
        self.NotifyEditor(SelectionChange::DidSet);
    }
    // Source: frame_selection.cc:554-556,718-725.
    pub fn DidChangeFocus(&self) {
        self.UpdateAppearance();
    }
    pub fn ClearSelection(&self) {
        self.granularity.set(TextGranularity::kCharacter);
        // granularity_strategy_->Clear(): no GranularityStrategy is translated.
        self.SetSelectionAndEndTyping(None);
        self.is_handle_visible.set(false);
        self.is_directional.set(
            self.Host()
                .EditingBehavior()
                .ShouldConsiderSelectionAsDirectional(),
        );
    }

    /// editing_commands_utilities.cc:796-829. Preserve source notification
    /// behavior when editing changes the visual caret without moving its DOM
    /// endpoints (the selection setter itself then has no change to report).
    pub fn ChangeSelectionAfterCommand(
        &self,
        selection: DOMSelection,
        mut options: SetSelectionOptions,
    ) {
        if selection.anchor.IsNull() {
            return;
        }
        options.should_show_handle =
            self.is_handle_visible.get() && selection.anchor != selection.focus;
        self.SetSelection(Some(selection), options);
        // editing_commands_utilities.cc:820-828: an unchanged selection tells
        // LocalFrameClient::DidChangeSelection; this embedding's
        // WebLocalFrameClient has no DidChangeSelection receiver (its
        // text-input state is read from the FrameSelection on demand).
    }
}

/// Source FrameSelection::IsHidden, cc:818-836. The caller borrows the same
/// visible DOM selection and focus helper; no hidden-selection state is stored.
pub fn SelectionIsHidden<N>(
    has_focus: bool,
    start: Option<N>,
    is_range: bool,
    enclosing_text_control: impl FnOnce(&N) -> bool,
) -> bool {
    if has_focus {
        return false;
    }
    let Some(start) = start else {
        return true;
    };
    if !is_range {
        return true;
    }
    enclosing_text_control(&start)
}

// Source: frame_selection.cc:943-967. Both the retained FrameSelection and
// compatibility document selection project their original live positions here.
pub fn SelectionRangeContainsPosition<P: PartialOrd>(start: &P, end: &P, position: &P) -> bool {
    start.partial_cmp(end) == Some(std::cmp::Ordering::Less)
        && matches!(
            start.partial_cmp(position),
            Some(std::cmp::Ordering::Less | std::cmp::Ordering::Equal)
        )
        && matches!(
            position.partial_cmp(end),
            Some(std::cmp::Ordering::Less | std::cmp::Ordering::Equal)
        )
}
