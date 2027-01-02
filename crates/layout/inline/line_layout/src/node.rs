use layout_base::style_font::LayoutStyleFont as _;
use crate::inline_items_data::InlineItemsData;
use font_engine::description::Font;
use foundation::{Member, String};
use layout_base::internal::inline_item::{InlineItem, InlineItemType};
use layout_base::internal::inline_node::InlineNode;
use style_values::EDisplay;

// cpp: layoutng_inline/inline_node.cc:66-77
pub fn InlineNodeIsStickyImagesQuirkForContentSize(this: &InlineNode) -> bool {
    if unsafe { &*this.GetLayoutBox() }.InQuirksModeForLayout() {
        let style = this.Style();
        if style.Display() == EDisplay::kTableCell && style.LogicalWidth().IsAuto() {
            return true;
        }
    }
    false
}

// cpp: layoutng_inline/inline_node.cc:1970-1985
fn create_text_content_for_sticky_images_quirk(
    text: &String,
    items: &[Member<InlineItem>],
) -> String {
    let mut units = text.Span16().unwrap_or_default().to_vec();
    for item in items {
        let item = unsafe { &*item.Get() };
        if item.Type() == InlineItemType::kAtomicInline && item.IsImage() {
            let offset = item.StartOffset() as usize;
            debug_assert_eq!(units[offset], 0xfffc);
            units[offset] = 0x00a0;
        }
    }
    String::from_utf16(&units)
}

// cpp: layoutng_inline/inline_node.cc:1989-2007
pub fn InlineNodeTextContentForStickyImagesQuirk(data: &InlineItemsData) -> String {
    for (index, item) in data.items.iter().enumerate() {
        let item = unsafe { &*item.Get() };
        if item.Type() == InlineItemType::kAtomicInline && item.IsImage() {
            return create_text_content_for_sticky_images_quirk(
                &data.text_content,
                &data.items[index..],
            );
        }
    }
    data.text_content.clone()
}

// cpp: layoutng_inline/inline_node.cc:2435-2443
pub fn InlineNodeFontForTab(this: &InlineNode) -> *const Font {
    // IsA<FirstLetterPseudoElement>(GetNode()): the box is the
    // (non-anonymous) ::first-letter object, whose style is the pseudo's.
    let layout_box = unsafe { &*this.GetLayoutBlockFlow() };
    let is_first_letter = !layout_box.IsAnonymous()
        && layout_box.StyleRef().StyleType()
            == layout_style::style::computed_style_constants::PseudoId::kPseudoIdFirstLetter;
    let font = if is_first_letter {
        this.Style().ContainerFont()
    } else {
        this.Style().GetFont()
    };
    debug_assert!(!font.is_null());
    font
}

// cpp: layoutng_inline/inline_node.cc:2445-2447
pub fn InlineNodeMinimumFontPhysicalSize(this: &InlineNode) -> Option<f32> {
    unsafe { &*this.GetLayoutBox() }.MinimumFontPhysicalSizeForLayout()
}

// Combined text encountered during line breaking belongs to another
// InlineNode. Ask the active formatter to prepare its items.
pub(crate) fn InlineNodePrepareLayoutIfNeeded(node: &InlineNode) {
    layout_base::internal::layout_pass_scope::LayoutPassScope::WithAlgorithms(|set| {
        set.RequireInline().PrepareLayoutIfNeeded(node)
    });
}
