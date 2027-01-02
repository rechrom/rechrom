// C++: layoutng_inline/layout_text.cc (Chromium core/layout/layout_text.cc).
// Out-of-line LayoutText members. Base code since R5: the LayoutText
// interface (`layout_text_interface.rs`) calls them directly.
#![allow(non_snake_case)]

use crate::style_font::LayoutStyleFont as _;
use text_break::character_break_iterator::LengthOfGraphemeCluster;
use foundation::{graphics_types::graphics::paint::display_item_client::DisplayItemClient, DynamicTo, String, StringView, TextOffsetMap, To, Visitor};
use style_values::{ETextTransform};
use style_values::{ETextSecurity};
use crate::fragment_items::FragmentItems;
use crate::inline_cursor::InlineCursor;
use crate::inline_items_data::InlineItemsData;
use crate::internal::inline_item_span::InlineItemSpan;
use crate::internal::layout_invalidation_reason;
use crate::internal::layout_object::{LayoutObject, StyleChangeContext};
use crate::internal::layout_text::LayoutText;
use crate::internal::layout_text_combine::LayoutTextCombine;
use crate::internal::layout_view::LayoutView;
use crate::internal::variable_length_transform_result::VariableLengthTransformResult;
use layout_geometry::geometry::logical_offset::LogicalOffset;
use layout_style::style::computed_style::ComputedStyle;
use layout_style::style::style_difference::StyleDifference;
use std::collections::HashMap;
use std::ffi::c_char;
use std::sync::{Mutex, OnceLock};

use crate::layout_text_fragment::LayoutTextFragment;

type SelectionDisplayItemClientMap = HashMap<usize, Box<DisplayItemClient>>;

// cpp: third_party/blink/renderer/core/layout/layout_text.cc:151-164
fn selection_display_item_clients() -> &'static Mutex<SelectionDisplayItemClientMap> {
    static CLIENTS: OnceLock<Mutex<SelectionDisplayItemClientMap>> = OnceLock::new();
    CLIENTS.get_or_init(|| Mutex::new(HashMap::new()))
}

// cpp: third_party/blink/renderer/core/editing/layout_selection.cc:572-589
pub fn layout_text_is_selected(this: &LayoutText) -> bool {
    if this.IsTextFragment() {
        let fragment = unsafe { &*(this as *const LayoutText).cast::<LayoutTextFragment>() };
        let Some(text) = fragment.AssociatedTextNode() else {
            return false;
        };
        let object = crate::internal::layout_object::LayoutObjectFromNode(text);
        return !object.is_null()
            && unsafe { &*object }.GetSelectionState()
                != crate::internal::selection_state::SelectionState::kNone;
    }
    this.GetSelectionState() != crate::internal::selection_state::SelectionState::kNone
}

// cpp: layoutng_inline/layout_text.cc:31-41
pub fn LayoutTextNew(node: Option<dom_node::Node>, text: String) -> LayoutText {
    LayoutText::new_base_for_inline(node, text)
}

// cpp: layoutng_inline/layout_text.cc:43-46
pub fn LayoutTextTrace(this: &LayoutText, visitor: &mut Visitor<'_>) {
    this.inline_items_.Trace(visitor);
    LayoutObject::Trace(this, visitor);
}

// cpp: layoutng_inline/layout_text.cc:57-81
pub fn LayoutTextStyleDidChange(
    this: &mut LayoutText,
    diff: StyleDifference,
    old_style: *const ComputedStyle,
    new_style: &ComputedStyle,
    _context: &StyleChangeContext,
) {
    this.CheckIsNotDestroyed();
    if diff.NeedsFullLayout() {
        this.SetNeedsLayoutAndIntrinsicWidthsRecalc(unsafe {
            std::ptr::addr_of!(layout_invalidation_reason::kStyleChange)
        });
    }
    let old_transform = if old_style.is_null() {
        ETextTransform::kNone
    } else {
        unsafe { &*old_style }.TextTransform()
    };
    let old_security = if old_style.is_null() {
        ETextSecurity::kNone
    } else {
        unsafe { &*old_style }.TextSecurity()
    };
    if old_transform != new_style.TextTransform()
        || old_security != new_style.TextSecurity()
        || (!old_style.is_null()
            && old_transform != ETextTransform::kNone
            && unsafe { &*old_style }.Locale() != new_style.Locale())
    {
        this.TransformAndSecureOriginalText();
    }
    // Blink LayoutText::StyleDidChange starts only faces needed by this
    // transformed text. The Font source emits pure resource requests.
    if let Some(text) = this.TransformedText().Span16() {
        if text.iter().any(|&c| !matches!(c, 0x09..=0x0d | 0x20)) {
            if let Some(font) = unsafe { new_style.ResolvedFont().as_ref() } {
                font.WillUseFontData(text);
            }
        }
    }
    if diff.needs_reshape() {
        this.valid_ng_items_ = false;
        this.SetNeedsCollectInlines();
    }
    this.SetIsHorizontalWritingMode(new_style.IsHorizontalWritingMode());
}

// cpp: layoutng_inline/layout_text.cc:83-88
pub fn LayoutTextWillBeDestroyed(this: &mut LayoutText) {
    this.CheckIsNotDestroyed();
    selection_display_item_clients()
        .lock()
        .expect("selection display-item client map poisoned")
        .remove(&(this as *const LayoutText as usize));
    this.secure_text_timer_.take();
    this.RemoveAndDestroyTextBoxes();
    this.valid_ng_items_ = false;
    this.Remove();
}

// cpp: third_party/blink/renderer/core/layout/layout_text.cc:1400-1422
pub fn LayoutTextGetSelectionDisplayItemClient(
    this: &LayoutText,
) -> *const DisplayItemClient {
    this.CheckIsNotDestroyed();
    if !this.IsInLayoutNGInlineFormattingContext() {
        return std::ptr::null();
    }

    let parent = this.Parent();
    if !parent.is_null() && unsafe { &*parent }.IsLayoutTextCombine() {
        let text_combine = unsafe { &*parent.cast::<LayoutTextCombine>() };
        if text_combine.NeedsAffineTransformInPaint() {
            return parent.cast::<DisplayItemClient>();
        }
    }
    if !layout_text_is_selected(this) {
        return std::ptr::null();
    }

    let key = this as *const LayoutText as usize;
    let mut clients = selection_display_item_clients()
        .lock()
        .expect("selection display-item client map poisoned");
    let client = clients
        .entry(key)
        .or_insert_with(|| Box::new(DisplayItemClient::default()));
    &**client
}

// cpp: layoutng_inline/layout_text.cc:90-97
pub fn LayoutTextRemoveAndDestroyTextBoxes(this: &mut LayoutText) {
    this.CheckIsNotDestroyed();
    if this.FirstInlineFragmentItemIndex() != 0 {
        FragmentItems::LayoutObjectWillBeDestroyed(this);
        this.first_fragment_item_index_ = 0;
    }
    this.DeleteTextBoxes();
}

// cpp: layoutng_inline/layout_text.cc:99-102
pub fn LayoutTextDeleteTextBoxes(this: &mut LayoutText) {
    this.CheckIsNotDestroyed();
    this.has_abstract_inline_text_box_ = false;
}

// cpp: layoutng_inline/layout_text.cc:104-108
pub fn LayoutTextClearFirstInlineFragmentItemIndex(this: &mut LayoutText) {
    this.CheckIsNotDestroyed();
    assert!(this.IsInLayoutNGInlineFormattingContext());
    this.first_fragment_item_index_ = 0;
}

// cpp: layoutng_inline/layout_text.cc:110-115
pub fn LayoutTextSetFirstInlineFragmentItemIndex(
    this: &mut LayoutText,
    index: usize,
) {
    this.CheckIsNotDestroyed();
    assert!(this.IsInLayoutNGInlineFormattingContext());
    debug_assert_ne!(index, 0);
    this.first_fragment_item_index_ = index;
}

// cpp: layoutng_inline/layout_text.cc:117-121
pub fn LayoutTextInLayoutNGInlineFormattingContextWillChange(
    this: &mut LayoutText,
    _: bool,
) {
    this.CheckIsNotDestroyed();
    this.first_fragment_item_index_ = 0;
    this.has_abstract_inline_text_box_ = false;
}

// cpp: layoutng_inline/layout_text.cc:123-126
pub fn LayoutTextHasInlineFragments(this: &LayoutText) -> bool {
    this.CheckIsNotDestroyed();
    this.IsInLayoutNGInlineFormattingContext() && this.first_fragment_item_index_ != 0
}

// cpp: layoutng_inline/layout_text.cc:128-132
pub fn LayoutTextOriginalText(this: &LayoutText) -> String {
    this.CheckIsNotDestroyed();
    let fragment = DynamicTo::<crate::layout_text_fragment::LayoutTextFragment>(this as *const _);
    if let Some(fragment) = unsafe { fragment.as_ref() } {
        return fragment.OriginalText();
    }
    // `auto* text_node = DynamicTo<Text>(GetNode());
    // return text_node ? text_node->data() : String();` on the real node
    // under the Document lease.
    match this.GetNode().filter(|node| node.IsTextNode()) {
        Some(text_node) => String::from_utf16(text_node.DataUTF16()),
        None => String::default(),
    }
}

// cpp: layoutng_inline/layout_text.cc:134-138
pub fn LayoutTextOriginalTextLength(this: &LayoutText) -> u32 {
    this.CheckIsNotDestroyed();
    debug_assert!(!this.IsBR());
    this.OriginalText().length()
}

pub fn LayoutTextPlainText(this: &LayoutText) -> String {
    this.CheckIsNotDestroyed();
    if let Some(fragment) = unsafe { DynamicTo::<LayoutTextFragment>(this as *const _).as_ref() } {
        return fragment.PlainText();
    }
    LayoutTextPlainTextBase(this)
}

// LayoutText::PlainText (core/layout/layout_text.cc:442-455). A Text node
// can own multiple fragments in the same mapping, including ::first-letter.
pub(crate) fn LayoutTextPlainTextBase(this: &LayoutText) -> String {
    if let Some(node) = this.GetNode() {
        if let Some(mapping) = unsafe { this.GetOffsetMapping().as_ref() } {
            let text = mapping.GetText().Span16().unwrap_or_default();
            let mut result = Vec::new();
            for unit in mapping.GetMappingUnitsForNode(node.Handle()) {
                result.extend_from_slice(
                    &text[unit.TextContentStart() as usize..unit.TextContentEnd() as usize],
                );
            }
            return String::from_utf16(&result);
        }
    }
    if this.IsInLayoutNGInlineFormattingContext() {
        let mut result = String::from("");
        let mut cursor = InlineCursor::default();
        cursor.MoveToLayoutObject(this);
        while cursor.IsNotNull() {
            result.push_string(&cursor.Current().Text(&cursor).ToString());
            cursor.MoveToNextForSameLayoutObject();
        }
        if !result.empty() {
            return result;
        }
    }
    this.text_.clone()
}

// cpp: layoutng_inline/layout_text.cc:154-163
pub fn LayoutTextIsAllCollapsibleWhitespace(this: &LayoutText) -> bool {
    this.CheckIsNotDestroyed();
    if this.text_.empty() {
        return true;
    }
    let style = this.StyleRef();
    this.text_
        .Span16()
        .unwrap_or_default()
        .iter()
        .all(|character| style.IsCollapsibleWhiteSpace(*character))
}

// cpp: layoutng_inline/layout_text.cc:165-173
pub fn LayoutTextFirstCharacterAfterWhitespaceCollapsing(this: &LayoutText) -> i32 {
    this.CheckIsNotDestroyed();
    let mut cursor = InlineCursor::default();
    cursor.MoveToLayoutObject(this);
    if cursor.IsNull() {
        return 0;
    }
    let text = cursor.Current().Text(&cursor);
    if text.IsEmpty() {
        0
    } else {
        text.CodePointAt(0)
    }
}

// cpp: layoutng_inline/layout_text.cc:175-183
pub fn LayoutTextLastCharacterAfterWhitespaceCollapsing(this: &LayoutText) -> i32 {
    this.CheckIsNotDestroyed();
    let mut cursor = InlineCursor::default();
    cursor.MoveToLayoutObject(this);
    if cursor.IsNull() {
        return 0;
    }
    let text = cursor.Current().Text(&cursor);
    if text.IsEmpty() {
        0
    } else {
        text.CodePointAt(text.length() - 1)
    }
}

// cpp: core/layout/layout_text.cc:849-877. Out-of-flow objects do not
// establish a word boundary for text-transform: capitalize.
pub fn LayoutTextPreviousCharacter(this: &LayoutText) -> u16 {
    this.CheckIsNotDestroyed();
    let mut previous = this.PreviousInPreOrderDefault();
    while !previous.is_null()
        && (unsafe { &*previous }.IsOutOfFlowPositioned()
            || unsafe { &*previous }.IsLayoutInline()
            || (unsafe { &*previous }.IsText()
                && unsafe { &*To::<LayoutText>(previous) }.HasEmptyText()))
    {
        previous = unsafe { &*previous }.PreviousInPreOrderDefault();
    }
    if !previous.is_null() && unsafe { &*previous }.IsText() {
        let value = unsafe { &*To::<LayoutText>(previous) }.TransformedText();
        if let Some(&last) = value.Span16().unwrap_or_default().last() {
            return last;
        }
    }
    0x0020
}

// cpp: layoutng_inline/layout_text.cc:200-206
pub fn LayoutTextSetTextInternal(this: &mut LayoutText, text: String) {
    this.CheckIsNotDestroyed();
    debug_assert!(!text.IsNull());
    this.text_ = text;
    debug_assert!(!this.IsBR() || this.text_.Span16() == Some(&[0x000a][..]));
}

// cpp: layoutng_inline/layout_text.cc:208-212
pub fn LayoutTextSetTextIfNeeded(this: &mut LayoutText, text: String) {
    this.CheckIsNotDestroyed();
    if this.text_ != text {
        this.ForceSetText(text);
    }
}

// cpp: layoutng_inline/layout_text.cc:214-218
pub fn LayoutTextForceSetText(this: &mut LayoutText, text: String) {
    this.CheckIsNotDestroyed();
    this.SetTextInternal(text);
    this.TextDidChange();
}

// cpp: layoutng_inline/layout_text.cc:220-224
pub fn LayoutTextTransformAndSecureOriginalText(this: &mut LayoutText) {
    this.CheckIsNotDestroyed();
    let original = this.OriginalText();
    if !original.IsNull() {
        this.ForceSetText(original);
    }
}

// cpp: layoutng_inline/layout_text.cc:226-252
pub fn LayoutTextTransformAndSecureText(
    this: &LayoutText,
    original: &String,
    offset_map: &mut TextOffsetMap,
) -> String {
    this.CheckIsNotDestroyed();
    let transformed =
        this.StyleRef()
            .ApplyTextTransform(original, this.PreviousCharacter(), Some(offset_map));
    let mask = match this.StyleRef().TextSecurity() {
        ETextSecurity::kNone => return transformed,
        ETextSecurity::kCircle => 0x25e6,
        ETextSecurity::kDisc => 0x2022,
        ETextSecurity::kSquare => 0x25a0,
    };
    let (secured, secure_map) = this.SecureText(&transformed, mask);
    if !secure_map.IsEmpty() {
        *offset_map = TextOffsetMap::new(
            original.length(),
            offset_map,
            transformed.length(),
            &secure_map,
            secured.length(),
        );
    }
    secured
}

// cpp: layoutng_inline/layout_text.cc:254-270
pub fn LayoutTextSecureText(
    this: &LayoutText,
    plain: &String,
    mask: u16,
) -> (String, TextOffsetMap) {
    this.CheckIsNotDestroyed();
    if plain.empty() {
        return (plain.clone(), TextOffsetMap::default());
    }
    let last_typed_character_offset = this
        .secure_text_timer_
        .as_ref()
        .filter(|timer| timer.token.is_some())
        .and_then(|timer| timer.last_typed_character_offset);
    let view = StringView::from(plain);
    let mut secured = Vec::with_capacity(plain.length() as usize);
    let mut offset_map = TextOffsetMap::default();
    let mut offset = 0;
    while offset < plain.length() {
        let cluster_size = LengthOfGraphemeCluster(&view, offset);
        let next_offset = offset + cluster_size;
        if last_typed_character_offset.is_some_and(|last| offset <= last && last < next_offset) {
            secured.extend_from_slice(
                &plain.Span16().expect("UTF-16 plain text")[offset as usize..next_offset as usize],
            );
            offset = next_offset;
            continue;
        }
        secured.push(mask);
        offset = next_offset;
        if cluster_size != 1 {
            offset_map.Append(offset, secured.len() as u32);
        }
    }
    (String::from_utf16(&secured), offset_map)
}

// Chromium core/layout/layout_object.h:1729. StyleDidChange can run before
// the text has a parent. Its document already owns the LayoutView at that
// point, including the map used for length-changing text transforms.
fn transform_view(text: &LayoutText) -> *mut LayoutView {
    let view = text.View();
    if !view.is_null() {
        return view;
    }
    // LayoutTextFragment::CreateAnonymous sets the document before style
    // attachment (core/layout/layout_text_fragment.cc:63-78). For a generated
    // fragment with no node or parent yet, use the attaching Layout door's
    // document lease. A node-backed object must resolve its own document.
    let document = if text.DOMNodeHandle().is_none() {
        crate::layout_engine::document_lease::LeasedDocument()
    } else {
        text.GetNode().map(|node| node.GetDocument())
    }
    .expect("text transform requires a document");
    let root = crate::internal::layout_object::LayoutObjectFromNode(
        document.LiveNodeAt(document.Root()),
    );
    let view = DynamicTo::<LayoutView>(root);
    assert!(!view.is_null(), "text transform requires a LayoutView");
    view
}

// cpp: layoutng_inline/layout_text.cc:272-283
pub fn LayoutTextSetVariableLengthTransformResult(
    this: &mut LayoutText,
    original_length: usize,
    offset_map: &TextOffsetMap,
) {
    this.CheckIsNotDestroyed();
    if offset_map.IsEmpty() {
        this.ClearHasVariableLengthTransform();
        return;
    }
    this.has_variable_length_transform_ = true;
    let result = VariableLengthTransformResult {
        original_length: u32::try_from(original_length).expect("text length exceeds wtf_size_t"),
        offset_map: offset_map.clone(),
    };
    unsafe { &mut *transform_view(this) }.RegisterVariableLengthTransformResult(this, &result);
}

// cpp: layoutng_inline/layout_text.cc:285-289
pub fn LayoutTextGetVariableLengthTransformResult(
    this: &LayoutText,
) -> VariableLengthTransformResult {
    this.CheckIsNotDestroyed();
    unsafe { &*transform_view(this) }.GetVariableLengthTransformResult(this)
}

// cpp: layoutng_inline/layout_text.cc:291-296
pub fn LayoutTextClearHasVariableLengthTransform(this: &mut LayoutText) {
    this.CheckIsNotDestroyed();
    if this.has_variable_length_transform_ {
        unsafe { &mut *transform_view(this) }.UnregisterVariableLengthTransformResult(this);
    }
    this.has_variable_length_transform_ = false;
}

// cpp: layoutng_inline/layout_text.cc:298-308
pub fn LayoutTextSetNeedsLayoutAndIntrinsicWidthsRecalcAndFullPaintInvalidation(
    this: &mut LayoutText,
    reason: *const c_char,
) {
    this.CheckIsNotDestroyed();
    let parent = this.Parent();
    if !parent.is_null() && unsafe { &*parent }.IsLayoutTextCombine() {
        unsafe { &mut *parent.cast::<LayoutTextCombine>() }
            .SetNeedsLayoutAndIntrinsicWidthsRecalcAndFullPaintInvalidation(reason);
        return;
    }
    LayoutObject::SetNeedsLayoutAndIntrinsicWidthsRecalcAndFullPaintInvalidation(this, reason);
}

// cpp: layoutng_inline/layout_text.cc:310-317
pub fn LayoutTextTextDidChange(this: &mut LayoutText) {
    this.CheckIsNotDestroyed();
    if !this.Parent().is_null() {
        this.SetNeedsLayoutAndIntrinsicWidthsRecalcAndFullPaintInvalidation(unsafe {
            std::ptr::addr_of!(layout_invalidation_reason::kTextChanged)
        });
    }
    this.TextDidChangeWithoutInvalidation();
}

// cpp: layoutng_inline/layout_text.cc:319-328
pub fn LayoutTextTextDidChangeWithoutInvalidation(this: &mut LayoutText) {
    this.CheckIsNotDestroyed();
    let mut offset_map = TextOffsetMap::default();
    // LayoutText::TextDidChangeWithoutInvalidation (layout_text.cc:1043-1057).
    // Password echo is disabled here. Transform the string just installed by
    // SetTextInternal: a fragment's old offsets are still live at this point.
    let original = this.text_.clone();
    this.text_ = this.TransformAndSecureText(&original, &mut offset_map);
    this.SetVariableLengthTransformResult(original.length() as usize, &offset_map);
    if let Some(timer) = this
        .secure_text_timer_
        .as_mut()
        .filter(|timer| timer.token.is_some())
    {
        timer.Invalidate();
    }
    this.valid_ng_items_ = false;
    this.ClearHasNoControlItems();
    this.SetNeedsCollectInlines();
}

// cpp: layoutng_inline/layout_text.cc:330-338
pub fn LayoutTextInvalidateSubtreeLayoutForFontUpdates(this: &mut LayoutText) {
    this.CheckIsNotDestroyed();
    if this.IsFontFallbackValid() {
        return;
    }
    this.valid_ng_items_ = false;
    this.SetNeedsCollectInlines();
    this.SetNeedsLayoutAndIntrinsicWidthsRecalcAndFullPaintInvalidation(unsafe {
        std::ptr::addr_of!(layout_invalidation_reason::kFontsChanged)
    });
}

// cpp: layoutng_inline/layout_text.cc:340-350
pub fn LayoutTextSetInlineItems(
    this: &mut LayoutText,
    data: *mut InlineItemsData,
    begin: usize,
    size: usize,
) {
    this.CheckIsNotDestroyed();
    let data = unsafe { &*data };
    #[cfg(debug_assertions)]
    for i in begin..begin + size {
        debug_assert_eq!(
            unsafe { &*data.items[i].Get() }.GetLayoutObject() as *const _,
            this as *const LayoutText as *const _
        );
    }
    this.valid_ng_items_ = true;
    this.inline_items_.SetItems(
        data,
        u32::try_from(begin).expect("inline item index exceeds wtf_size_t"),
        u32::try_from(size).expect("inline item count exceeds wtf_size_t"),
    );
}

// cpp: layoutng_inline/layout_text.cc:352-357
pub fn LayoutTextClearInlineItems(this: &mut LayoutText) {
    this.CheckIsNotDestroyed();
    this.has_bidi_control_items_ = false;
    this.valid_ng_items_ = false;
    this.inline_items_.Clear();
}

// cpp: layoutng_inline/layout_text.cc:359-364
pub fn LayoutTextInlineItems(this: &LayoutText) -> *const InlineItemSpan {
    this.CheckIsNotDestroyed();
    debug_assert!(this.valid_ng_items_);
    debug_assert!(!this.inline_items_.empty());
    &this.inline_items_
}

// cpp: layoutng_inline/layout_text.cc:366-370
pub fn LayoutTextSetPreviousLogicalStartingPoint(
    this: &LayoutText,
    point: &LogicalOffset,
) {
    this.CheckIsNotDestroyed();
    this.previous_logical_starting_point_.set(*point);
}

pub mod editing_queries;

pub mod quad_geometry;

// Source: core/layout/layout_text.cc:1352-1363, SecureTextTimer::RestartWithNewText
// cc:126-132. Called before the canonical Text::insertData/replaceData mutation.
pub fn LayoutTextMomentarilyRevealLastTypedCharacter(
    this: &mut LayoutText,
    offset: u32,
    settings: Option<crate::password_echo::PasswordEchoLayoutSettings>,
    token: crate::password_echo::PasswordEchoTimerToken,
    scheduler: &dyn crate::password_echo::PasswordEchoTimerScheduler,
) {
    this.CheckIsNotDestroyed();
    let timer = this
        .secure_text_timer_
        .get_or_insert_with(crate::password_echo::SecureTextTimer::new);
    timer.last_typed_character_offset = Some(offset);
    if let Some(settings) = settings {
        timer.Stop();
        timer.token = Some(token);
        timer.handle =
            Some(scheduler.StartUserInteractionOneShot(settings.duration_seconds, token));
    }
}
// Source: SecureTextTimer::Fired, core/layout/layout_text.cc:138-142. Expiry
// first clears the one-shot's active state, then forces the same source text
// transform/invalidation path; no substring is retained by the timer.
pub fn LayoutTextPasswordEchoTimerFired(
    this: &mut LayoutText,
    token: crate::password_echo::PasswordEchoTimerToken,
) -> bool {
    this.CheckIsNotDestroyed();
    if !this.PasswordEchoTimerMatches(token) {
        return false;
    }
    this.secure_text_timer_
        .as_mut()
        .expect("active password timer")
        .Stop();
    this.ForceSetText(this.TransformedText().clone());
    true
}

// Source core/layout/layout_text.cc1110-1157. Status comes from the same
// committed LayoutSelection; cursor/shape/fragment owners remain borrowed.
pub fn LayoutTextLocalSelectionVisualRect(
    this: &LayoutText,
) -> foundation::PhysicalRect {
    use foundation::{ PhysicalRect};
    this.CheckIsNotDestroyed();
    debug_assert!(!this.NeedsLayout());
    if !layout_text_is_selected(this) {
        return PhysicalRect::default();
    }
    if !this.IsInLayoutNGInlineFormattingContext() {
        return PhysicalRect::default();
    }
    let view = unsafe { this.View().as_ref() }.expect("source selected text FrameSelection");
    let editing = view.EditingSelection();
    let selection = editing.selections.layout_selection.borrow();
    let mut rect = PhysicalRect::default();
    let mut cursor = InlineCursor::default();
    cursor.MoveToLayoutObject(this);
    while cursor.IsNotNull() {
        if !cursor.Current().IsHiddenForPaint() {
            let item = unsafe { &*cursor.CurrentItem() };
            let generated = cursor.Current().IsLayoutGeneratedText();
            let mut status = if generated {
                if cursor.Current().IsEllipsis() {
                    crate::layout_selection::InlineSelectionStatus::default()
                } else {
                    let offset = item.StartOffsetInContainer(&cursor);
                    if offset == 0 {
                        crate::layout_selection::InlineSelectionStatus::default()
                    } else {
                        selection.ComputeInlineSelectionStatus(
                            this,
                            offset - 1,
                            offset,
                            cursor.IsBeforeSoftLineBreak(),
                        )
                    }
                }
            } else {
                let offsets = cursor.Current().TextOffset();
                selection.ComputeInlineSelectionStatus(
                    this,
                    offsets.start,
                    offsets.end,
                    cursor.IsBeforeSoftLineBreak(),
                )
            };
            if generated && status.start < status.end {
                status.start = 0;
                status.end = item.TextLength();
            }
            if status.start != status.end {
                let mut item_rect = cursor.CurrentLocalSelectionRectForText(
                    status.start,
                    status.end,
                    status.select_soft_line_break,
                );
                if this.IsSVGInlineText() {
                    let mut float_rect = gfx::RectF::from(item_rect);
                    let offset = unsafe { &*item.GetSvgFragmentData() }
                        .rect
                        .OffsetFromOrigin();
                    float_rect.Offset(offset.x(), offset.y());
                    if item.HasSvgTransformForBoundingBox() {
                        float_rect = item.BuildSvgTransformForBoundingBox().MapRect(float_rect);
                    }
                    let scale = this.SvgScalingFactor();
                    if scale != 1.0 {
                        float_rect.Scale(1.0 / scale, 1.0 / scale);
                    }
                    item_rect = PhysicalRect::EnclosingRect(&float_rect);
                } else {
                    item_rect.offset += cursor.Current().OffsetInContainerFragment();
                }
                rect.Unite(&item_rect);
            }
        }
        cursor.MoveToNextForSameLayoutObject();
    }
    rect
}

use layout_geometry::geometry::physical_rect::PhysicalRectExt;
