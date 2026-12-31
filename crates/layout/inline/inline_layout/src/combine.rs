// C++: layoutng_inline/text_combine_tree.h/.cc.
#![allow(non_snake_case)]

use font_engine::description::IsVerticalBaseline;
use foundation::{DynamicTo, Length, Member, To, WritingMode};
use layout_base::internal::layout_object::LayoutObject;
use layout_base::internal::layout_text::LayoutText;
use layout_base::internal::layout_text_combine::LayoutTextCombine;
use layout_style::style::{
    computed_style::{ComputedStyle, ComputedStyleBuilder},
    computed_style_constants::EVerticalAlign,
    style_intrinsic_length::{StyleIntrinsicLength, StyleIntrinsicLengthOptions},
};
use style_values::{EDisplay, ETextAlign, EWordBreak, TextDecorationLine, TextEmphasisMark};

// cpp: layoutng_inline/text_combine_tree.h:5-8
// cpp: layoutng_inline/text_combine_tree.cc:10-46
pub fn InsertInlineTextChild(
    parent: &mut LayoutObject,
    child: &mut LayoutObject,
    before_child: *mut LayoutObject,
) -> bool {
    let children = parent.VirtualChildren();
    debug_assert!(!children.is_null());
    if parent.IsLayoutTextCombine() {
        debug_assert!(LayoutTextCombine::ShouldBeParentOf(child));
        child.SetStyle(parent.StyleRef() as *const _);
        unsafe { &mut *children }.InsertChildNodeDefault(parent, child, before_child);
        return true;
    }
    if parent.IsHorizontalTypographicMode() || !LayoutTextCombine::ShouldBeParentOf(child) {
        return false;
    }

    if !before_child.is_null() {
        if unsafe { &*before_child }.IsLayoutTextCombine() {
            let first = unsafe { &*before_child }.SlowFirstChild();
            unsafe { &mut *before_child }.AddChild(child, first);
        } else {
            let previous =
                DynamicTo::<LayoutTextCombine>(unsafe { &*before_child }.PreviousSibling());
            if !previous.is_null() {
                unsafe { &mut *previous }.AddChildDefault(child);
            } else {
                let anonymous = LayoutTextCombine::CreateAnonymous(To::<LayoutText>(child));
                unsafe { &mut *children }.InsertChildNodeDefault(
                    parent,
                    anonymous as *mut LayoutObject,
                    before_child,
                );
            }
        }
    } else {
        let last = DynamicTo::<LayoutTextCombine>(parent.SlowLastChild());
        if !last.is_null() {
            unsafe { &mut *last }.AddChildDefault(child);
        } else {
            let anonymous = LayoutTextCombine::CreateAnonymous(To::<LayoutText>(child));
            unsafe { &mut *children }
                .AppendChildNodeDefault(parent, anonymous as *mut LayoutObject);
        }
    }
    true
}

// Chromium core/css/resolver/style_adjuster.cc:454-474.
pub(super) fn AdjustStyleForCombinedText(builder: &mut ComputedStyleBuilder) {
    builder.ResetTextCombine();
    builder.SetLetterSpacing(&Length::Fixed(0.0));
    builder.SetTextAlign(ETextAlign::kCenter);
    builder.SetTextDecorationLine(TextDecorationLine::kNone);
    builder.SetTextEmphasisMark(TextEmphasisMark::kNone);
    builder.SetVerticalAlign(EVerticalAlign::kMiddle);
    builder.SetWordBreak(EWordBreak::kKeepAll);
    builder.SetWordSpacing(&Length::Fixed(0.0));
    builder.SetWritingMode(WritingMode::kHorizontalTb);
    builder.SetBaseTextDecorationData(Member::default());
    builder.ResetTextIndent();
    builder.UpdateFontOrientation();

    // Chromium core/css/resolver/style_adjuster.cc:465-474.
    #[cfg(debug_assertions)]
    {
        let style = builder.CloneStyle();
        debug_assert!(!style.is_null());
        LayoutTextCombine::AssertStyleIsValid(unsafe { &*style });
    }
}

// Chromium core/css/resolver/style_adjuster.cc:433-452. Size the wrapper
// using the vertical font before switching its contents to horizontal.
pub(super) fn AdjustStyleForTextCombine(builder: &mut ComputedStyleBuilder) {
    debug_assert_eq!(builder.Display(), EDisplay::kInlineBlock);
    let font = unsafe { &*builder.GetFont() };
    debug_assert!(IsVerticalBaseline(font.GetFontDescription().Orientation()));
    let one_em = ComputedStyle::ComputedFontSizeAsFixed(font);
    let line_height = builder.FontHeight();
    let width = Length::Fixed(line_height.ToFloat());
    let height = Length::Fixed(one_em.ToFloat());
    let intrinsic_width =
        StyleIntrinsicLength::new(&Some(width.clone()), StyleIntrinsicLengthOptions::default());
    let intrinsic_height = StyleIntrinsicLength::new(
        &Some(height.clone()),
        StyleIntrinsicLengthOptions::default(),
    );
    builder.SetContainIntrinsicWidth(&intrinsic_width);
    builder.SetContainIntrinsicHeight(&intrinsic_height);
    builder.SetHeight(&height);
    builder.SetLineHeight(&height);
    builder.SetMaxHeight(&height);
    builder.SetMaxWidth(&width);
    builder.SetMinHeight(&height);
    builder.SetMinWidth(&width);
    builder.SetWidth(&width);
    AdjustStyleForCombinedText(builder);
}
