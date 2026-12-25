//! Page-owned editing state shared by translated Editor, TypingCommand and
//! InputMethodController adapters. Canonical offsets use UTF-16; a text
//! control's cached selection is the element's own (TextControlElement's
//! cached_selection_start_/end_/direction_, `dom::TextControlSelection`),
//! and Layout's SelectionState names the control holding the active selection.

use dom::{persistent_document::{DOMNamespace, DOMNode}, Document, DOM};
use std::cell::RefCell;
use dom::dom_mutation::{DOMMutation, DOMMutationType};
use foundation::unicode::WordBoundaryRange;
use crate::core::editing::commands::typing_command::NormalizeTextForInsertionBorrowed;
use std::borrow::Cow;
use std::rc::Rc;
pub use layout::values::TextCaret;
pub use layout::values::{Selection, SelectionState};

/// The frame's live DOM owner, shared with the Page and the other units.
pub type InteractionDocument = Rc<RefCell<DOM>>;
/// The frame's synchronous DOMMutation emitter.
pub type InteractionDOMMutationEmitter = Rc<dyn Fn(&DOMMutation)>;

/// Borrow the live node only for this read; the returned value cannot borrow it.
pub fn ReadNode<R>(
    document: &InteractionDocument,
    id: u64,
    read: impl FnOnce(&Document, &DOMNode, usize) -> R,
) -> Option<R> {
    let owner = document.borrow();
    let document = owner.GetDocument();
    let index = document.FindNodeById(id)?;
    Some(read(document, document.Node(index), index))
}
/// TextControlElement::ScheduleSelectEvent (text_control_element.cc:901-905):
/// a bubbling `select` Event targeted at the control, queued with
/// Document::EnqueueAnimationFrameEvent for the next animation frame.
fn ScheduleSelectEvent(document: &InteractionDocument, id: u64) {
    let owner = document.borrow();
    owner
        .GetDocument()
        .EnqueueAnimationFrameEventRecord(dom::persistent_document::AnimationFrameEvent {
            node_id: id,
            event_type: "select",
            detail: dom::persistent_document::AnimationFrameEventDetail::BubblingEvent,
        });
}
fn IsElement(node: &DOMNode, name: &str) -> bool {
    node.IsElement(name, DOMNamespace::kHTML)
}
fn HasAttribute(document: &InteractionDocument, id: u64, name: &str) -> bool {
    ReadNode(document, id, |_, node, _| node.FindAttribute(name).is_some()).unwrap_or(false)
}

#[derive(Default)]
pub struct PageEditingOwners {
    pub keyboard_preferences: std::cell::Cell<interaction_input::host::input_preferences::KeyboardPreferences>,
    pub page_overlap_limit: std::cell::Cell<Option<u32>>,
    // The frame's active-selection discriminator; the cached offsets are read
    // from and written to the text control element.
    selections: Rc<SelectionState>,
    pub ime_typing: ImeTypingState,
}
pub fn IsTextControl(document: &InteractionDocument, id: u64) -> bool {
    ReadNode(document, id, |_, node, _| {
        if IsElement(node, "textarea") {
            return true;
        }
        if !IsElement(node, "input") {
            return false;
        }
        let t = node
            .FindAttribute("type")
            .map_or("text", |a| a.value.as_str())
            .to_ascii_lowercase();
        matches!(
            t.as_str(),
            "" | "text" | "search" | "email" | "password" | "tel" | "url" | "number"
        )
    })
    .unwrap_or(false)
}
/// HTMLTextAreaElement (the text control that is not an input text field).
pub fn IsTextAreaElement(document: &InteractionDocument, id: u64) -> bool {
    ReadNode(document, id, |_, node, _| IsElement(node, "textarea")).unwrap_or(false)
}
impl PageEditingOwners {
    /// Leaf command used by the translated InputMethodController after it has
    /// dispatched beforeinput. This method performs only TypingCommand's
    /// control-value replacement, selection publication and input event; it
    /// never starts a second composition or dispatches beforeinput again.
    // Source: typing_command.cc:531-604; input_method_controller.cc:436-504.
    pub fn InsertImeText(
        &self,
        document: &InteractionDocument,
        id: u64,
        text: &[u16],
        select_inserted: bool,
        composing: bool,
        emit: &InteractionDOMMutationEmitter,
        // Dispatches the input event for the inserted text (the caller's
        // Editor / InputMethodController creates the Blink InputEvent).
        dispatch_input: &dyn Fn(u64, &[u16]),
    ) -> Option<(dom::range::DOMBoundaryPoint, dom::range::DOMBoundaryPoint)> {
        if !IsTextControl(document, id)
            || HasAttribute(document, id, "disabled")
            || HasAttribute(document, id, "readonly")
        {
            return None;
        }
        let mut value = ReadNode(document, id, |d, _, i| {
            d.TextControlInnerEditorValueUTF16(i).to_vec()
        })?;
        let mut selection = self.selections.Get(document.borrow().GetDocument(), id).unwrap_or(Selection {
            anchor: value.len(),
            focus: value.len(),
        });
        selection.anchor = selection.anchor.min(value.len());
        selection.focus = selection.focus.min(value.len());
        let start = selection.Start();
        let end = selection.End();
        let replacement = if composing {
            Cow::Borrowed(text)
        } else {
            NormalizeTextForInsertionBorrowed(text)
        };
        value.splice(start..end, replacement.iter().copied());
        let inserted_end = start + replacement.len();
        self.selections.Set(
            document.borrow().GetDocument(),
            id,
            if select_inserted {
                Selection {
                    anchor: start,
                    focus: inserted_end,
                }
            } else {
                Selection {
                    anchor: inserted_end,
                    focus: inserted_end,
                }
            },
        );
        // TextFieldInputType::SubtreeHasChanged (cc:767-783) and
        // HTMLTextAreaElement::SubtreeHasChanged (cc:444-467): visible editor
        // text precedes canonical value synchronization. Incomplete number
        // text must survive even when the input value sanitizes to empty.
        emit(&DOMMutation {
            mutation_type: DOMMutationType::kSetTextControlInnerEditorValue,
            target_node_id: id,
            utf16_value: Some(Rc::from(value)),
            ..Default::default()
        });
        emit(&DOMMutation {
            mutation_type: DOMMutationType::kSyncTextControlValueFromInnerEditor,
            target_node_id: id,
            ..Default::default()
        });
        emit(&DOMMutation {
            mutation_type: DOMMutationType::kSetControlUserEdited,
            target_node_id: id,
            bool_value: true,
            ..Default::default()
        });
        dispatch_input(id, replacement.as_ref());
        ReadNode(document, id, |document, _, control| {
            Some((
                document.TextControlInnerEditorPosition(control, start)?,
                document.TextControlInnerEditorPosition(control, inserted_end)?,
            ))
        })
        .flatten()
    }

    pub fn DocumentSelectionIsRange(&self, document: &InteractionDocument) -> bool {
        self.selections
            .DOMSelection()
            .is_some_and(|s| s.anchor != s.focus)
            || self
                .selections
                .ActiveControl()
                .and_then(|id| self.selections.Get(document.borrow().GetDocument(), id))
                .is_some_and(|s| !s.Collapsed())
    }
    pub fn DidResetControlValue(&self, document: &InteractionDocument, id: u64) {
        if let Some(end) = ReadNode(document, id, |d, _, i| {
            d.TextControlInnerEditorValueUTF16(i).len()
        }) {
            self.selections.SetCachedControlSelection(
                document.borrow().GetDocument(),
                id,
                Selection {
                    anchor: end,
                    focus: end,
                },
            );
        }
    }

    pub fn WithSelectionState(selections: Rc<SelectionState>) -> Self {
        Self {
            selections,
            ..Default::default()
        }
    }

    pub fn CaretFor(&self, document: &InteractionDocument, id: u64) -> Option<TextCaret> {
        if !IsTextControl(document, id) {
            return None;
        }
        ReadNode(document, id, |d, node, i| {
            if node.FindAttribute("disabled").is_some() || node.FindAttribute("readonly").is_some()
            {
                return None;
            }
            let value = d.TextControlInnerEditorValueUTF16(i);
            self.selections.CaretForUTF16Value(d, id, &value)
        })
        .flatten()
    }
    pub fn FinishComposition(&self, id: u64) {
        self.selections.SetComposition(id, None);
    }
    pub fn HasComposition(&self, id: u64) -> bool {
        self.selections.Composition(id).is_some()
    }
    /// HTMLInputElement::UpdateSelectionOnFocus (html_input_element.cc:358-387)
    /// and HTMLTextAreaElement::UpdateSelectionOnFocus
    /// (html_text_area_element.cc:400-415) for a focused text control:
    /// kReset on a text field runs TextControlElement::select()
    /// (text_control_element.cc:346-354, SetSelectionRange(0, max) then
    /// RestoreCachedSelection); a textarea's kReset and every kRestore run
    /// RestoreCachedSelection. The caller has already returned for kNone.
    pub fn UpdateSelectionOnFocus(&self, document: &InteractionDocument, id: u64, reset: bool) {
        let is_text_field = ReadNode(document, id, |_, node, _| IsElement(node, "input"))
            .unwrap_or(false)
            && IsTextControl(document, id);
        if reset && is_text_field {
            // select() -> setSelectionRangeForBinding(0, max): a changed
            // cache schedules the `select` event (text_control_element.cc:
            // 346-347, 485-496). Its RestoreCachedSelection then restores the
            // range just cached, which changes nothing.
            self.SetSelectionRangeForBinding(document, id, 0, usize::MAX, false, true);
            return;
        }
        self.Focus(document, id);
    }
    /// TextControlElement::setSelectionRangeForBinding
    /// (text_control_element.cc:485-496): SetSelectionRange, then
    /// ScheduleSelectEvent when the cached selection changed. Every script
    /// selection member (select(), setSelectionRange, the selectionStart /
    /// selectionEnd / selectionDirection setters, setRangeText) and the
    /// kReset focus of a text field reach it. Returns false when `id` is not
    /// a text control (SetSelectionRange's `!IsTextControl()` return).
    pub fn SetSelectionRangeForBinding(
        &self,
        document: &InteractionDocument,
        id: u64,
        start: usize,
        end: usize,
        backward: bool,
        focused: bool,
    ) -> bool {
        let Some(did_change) =
            self.SetControlSelectionRange(document, id, start, end, backward, focused)
        else {
            return false;
        };
        if did_change {
            ScheduleSelectEvent(document, id);
        }
        true
    }
    /// TextControlElement::RestoreCachedSelection.
    pub fn Focus(&self, document: &InteractionDocument, id: u64) {
        if !IsTextControl(document, id) {
            return;
        }
        // RestoreCachedSelection restores cached_selection_start_/end_, which
        // TextControlElement initializes to 0 (text_control_element.h). Only a
        // value set with kSetSelectionToEnd (script value, user edits) moves
        // the cache to the end; a parsed, attribute or defaultValue value
        // leaves it at 0, so a first focus puts the caret at the start.
        let selection = self
            .selections
            .Get(document.borrow().GetDocument(), id)
            .unwrap_or_default();
        self.selections.Set(document.borrow().GetDocument(), id, selection);
    }
    /// TextControlElement::selectionStart/End/Direction: the element's
    /// cached selection.
    pub fn SelectionFor(&self, document: &InteractionDocument, id: u64) -> Selection {
        self.selections
            .Get(document.borrow().GetDocument(), id)
            .unwrap_or_default()
    }
    /// TextControlElement::SetSelectionRange's canonical selection-state
    /// update (text_control_element.cc:576-639). Focused controls publish the
    /// range as FrameSelection; an unfocused control only updates its
    /// retained selection cache. None when `id` is not a text control;
    /// otherwise CacheSelection's `did_change` (text_control_element.cc:
    /// 641-651), against the element's initial 0..0 cache when it has none.
    pub fn SetControlSelectionRange(
        &self,
        document: &InteractionDocument,
        id: u64,
        start: usize,
        end: usize,
        backward: bool,
        focused: bool,
    ) -> Option<bool> {
        if !IsTextControl(document, id) {
            return None;
        }
        let length = ReadNode(document, id, |d, _, i| {
            d.TextControlInnerEditorValueUTF16(i).len()
        })?;
        let end = end.min(length);
        let start = start.min(end);
        let selection = if backward {
            Selection {
                anchor: end,
                focus: start,
            }
        } else {
            Selection {
                anchor: start,
                focus: end,
            }
        };
        let owner = document.borrow();
        let did_change =
            self.selections.Get(owner.GetDocument(), id).unwrap_or_default() != selection;
        if focused {
            self.selections.Set(owner.GetDocument(), id, selection);
        } else {
            self.selections
                .SetCachedControlSelection(owner.GetDocument(), id, selection);
        }
        Some(did_change)
    }
    pub fn PlaceCaret(&self, document: &InteractionDocument, id: u64, utf16: u32, extend: bool) {
        if !IsTextControl(document, id) {
            return;
        }
        let value = ReadNode(document, id, |d, _, i| {
            d.TextControlInnerEditorValueUTF16(i)
        })
        .unwrap_or_default();
        let offset = (utf16 as usize).min(value.len());
        let anchor = if extend {
            self.SelectionFor(document, id).anchor
        } else {
            offset
        };
        self.selections.Set(
            document.borrow().GetDocument(),
            id,
            Selection {
                anchor,
                focus: offset,
            },
        );
    }
    pub fn SelectWordAt(&self, document: &InteractionDocument, id: u64, utf16: u32) {
        if !IsTextControl(document, id) {
            return;
        }
        let value = ReadNode(document, id, |d, _, i| {
            d.TextControlInnerEditorValueUTF16(i)
        })
        .unwrap_or_default();
        let text = String::from_utf16_lossy(&value);
        let offset = text
            .char_indices()
            .find_map(|(byte, _)| {
                (text[..byte].encode_utf16().count() >= utf16 as usize).then_some(byte)
            })
            .unwrap_or(text.len());
        let range = WordBoundaryRange(&text, offset);
        let range =
            text[..range.start].encode_utf16().count()..text[..range.end].encode_utf16().count();
        self.selections.Set(
            document.borrow().GetDocument(),
            id,
            Selection {
                anchor: range.start,
                focus: range.end,
            },
        );
    }
}

// TypingCommand's and Editor's retained state for IME insertion.
// Source: typing_command.cc:402-537; editor.h (typing style, kill ring).
use crate::core::editing::commands::typing_command::{TypingCommand, TypingSelection};
use layout::values::DOMSelection;
pub type NativeEditingStyle =
    crate::core::editing::editing_style::EditingStyle<cssom::CSSInlineStyle>;
pub type NativeEditorState =
    crate::core::editing::editor::EditorState<ImeTypingSelection, NativeEditingStyle>;

#[derive(Clone, PartialEq)]
pub struct ImeTypingSelection(pub DOMSelection);
impl TypingSelection for ImeTypingSelection {
    fn IsCaret(&self) -> bool {
        self.0.anchor == self.0.focus
    }
}
#[derive(Default)]
pub struct ImeTypingState {
    pub text_suggestion: crate::core::editing::text_suggestion_controller::TextSuggestionControllerState,
    pub editor: Rc<NativeEditorState>,
    pub typing: TypingCommand<ImeTypingSelection>,
    markers: RefCell<
        Option<(
            u128,
            crate::core::editing::editing_position_context::CompositionMarkerOwner,
        )>,
    >,
}
impl crate::core::editing::frame_selection::SelectionValue for ImeTypingSelection {
    fn IsNone(&self) -> bool {
        self.0.anchor.node_id.is_none()
    }
}
impl ImeTypingState {
    /// The current Document's composition marker owner, if one was created.
    pub fn CurrentMarkerOwner(
        &self,
    ) -> Option<crate::core::editing::editing_position_context::CompositionMarkerOwner> {
        self.markers.borrow().as_ref().map(|(_, owner)| owner.clone())
    }
    pub fn MarkerOwner(
        &self,
        document: u128,
    ) -> crate::core::editing::editing_position_context::CompositionMarkerOwner {
        let mut retained = self.markers.borrow_mut();
        if retained
            .as_ref()
            .is_none_or(|(identity, _)| *identity != document)
        {
            *retained = Some((
                document,
                crate::core::editing::editing_position_context::CompositionMarkerOwner::new(document),
            ));
        }
        retained.as_ref().unwrap().1.clone()
    }
    pub fn Reset(&self) {
        self.text_suggestion.is_suggestion_menu_open.set(false);
        self.editor.ClearTypingStyle();
        self.typing.CloseTyping();
        self.editor.Clear();
        self.editor.SetMarkSelection(None, false);
        self.markers.borrow_mut().take();
    }
}
