#![allow(non_snake_case)]

use font_engine::shaping::ComputeTextWidth;
use foundation::{kIndefiniteSize, DynamicTo, LayoutUnit, String as BlinkString, StringView};
use layout_style::style::menu_list_inner_style::{MenuListNativeThemeMetrics, MenuListPopupTheme};
use style_values::{EOverflow};
use layout_base::internal::layout_box::LayoutBox;
use layout_base::internal::layout_input::{DOMAutofillState, DOMInputType, LiveNode};
use layout_base::internal::layout_object::LayoutObjectFromNode;
use layout_style::style::appearance::AppearanceValue;
use layout_style::style::computed_style::ComputedStyle;

use crate::control_theme_size::ThemePartIntrinsicSize;
use crate::file_upload_intrinsic_size::FileUploadControlIntrinsicInlineSize;
use crate::layout_text_control::{GetAvgCharWidth, HasValidAvgCharWidth, ScrollbarThickness};

// Element::GetLayoutBox (element.cc): the element's LayoutObject when it is
// a LayoutBox, else null.
pub(crate) fn ElementLayoutBox(element: Option<LiveNode<'_>>) -> *mut LayoutBox {
    element.map_or(std::ptr::null_mut(), |element| {
        DynamicTo::<LayoutBox>(LayoutObjectFromNode(element))
    })
}

// layout_box.cc ApplyControlFixedSize over the real node: fixed
// field-sizing, or an autofilled control (the node itself, or its UA shadow
// host for a control's inner element).
fn ApplyControlFixedSize(style: &ComputedStyle, node: Option<LiveNode<'_>>) -> bool {
    layout_style::style::menu_list_inner_style::ApplyControlFixedSize(style, || {
        let Some(node) = node else {
            return false;
        };
        let control = if node.IsFormControlElement() {
            Some(node)
        } else {
            node.OwnerShadowHost()
                .filter(|host| host.IsFormControlElement())
        };
        control.is_some_and(|control| control.GetAutofillState() != DOMAutofillState::kNotFilled)
    })
}

// cpp: layoutng_forms/control_intrinsic_size.h:34-34
// cpp: layoutng_forms/control_intrinsic_size.cc:38-64
pub fn ControlIntrinsicInlineSize(box_: &LayoutBox) -> LayoutUnit {
    let _trace = browser_tracing::span("layout", "layout_algo_forms.IntrinsicInlineSize");
    let appearance = box_.StyleRef().EffectiveAppearance();
    if appearance == AppearanceValue::kCheckbox || appearance == AppearanceValue::kRadio {
        return ThemePartIntrinsicSize(box_.StyleRef(), box_.ControlThemeForLayout(), appearance)
            .inline_size;
    }
    // DynamicTo<Element>(box.GetNode()).
    let Some(element) = box_.GetNode().filter(|node| node.IsElementNode()) else {
        return kIndefiniteSize;
    };
    let apply_fixed_size = ApplyControlFixedSize(box_.StyleRef(), Some(element));
    // DynamicTo<HTMLSelectElement>(element) (layout_box.cc:1268-1274).
    if element.UsesMenuList()
        && !element.SupportsBaseAppearance(box_.StyleRef().EffectiveAppearance())
    {
        return if apply_fixed_size {
            MenuListIntrinsicInlineSize(element, box_)
        } else {
            kIndefiniteSize
        };
    }
    // DynamicTo<HTMLInputElement>(element).
    if element.IsHTMLElement("input") {
        let type_ = element.InputType();
        if box_.IsTextField() && apply_fixed_size {
            return TextFieldIntrinsicInlineSize(element, box_);
        }
        if type_ == Some(DOMInputType::kFile) && apply_fixed_size {
            return FileUploadControlIntrinsicInlineSize(element, box_);
        }
        if type_ == Some(DOMInputType::kRange) {
            return SliderIntrinsicInlineSize(box_);
        }
    }
    // DynamicTo<HTMLTextAreaElement>(element).
    if element.IsHTMLElement("textarea") && apply_fixed_size {
        return TextAreaIntrinsicInlineSize(element, box_);
    }
    kIndefiniteSize
}

// cpp: layoutng_forms/control_intrinsic_size.h:35-35
// cpp: layoutng_forms/control_intrinsic_size.cc:66-83
pub fn ControlIntrinsicBlockSize(box_: &LayoutBox, children_have_geometry: bool) -> LayoutUnit {
    let _trace = browser_tracing::span("layout", "layout_algo_forms.IntrinsicBlockSize");
    let appearance = box_.StyleRef().EffectiveAppearance();
    if appearance == AppearanceValue::kCheckbox || appearance == AppearanceValue::kRadio {
        return ThemePartIntrinsicSize(box_.StyleRef(), box_.ControlThemeForLayout(), appearance)
            .block_size;
    }
    let node = box_.GetNode();
    if !ApplyControlFixedSize(box_.StyleRef(), node) {
        return kIndefiniteSize;
    }
    let Some(node) = node else {
        return kIndefiniteSize;
    };
    // DynamicTo<HTMLSelectElement>(GetNode()) (layout_box.cc:1324-1336).
    if node.IsHTMLElement("select") && !node.SupportsBaseAppearance(appearance) {
        if !node.UsesMenuList() {
            if !children_have_geometry {
                return kIndefiniteSize;
            }
            return ListBoxItemBlockSize(node, box_) * (node.SelectListBoxSize() as i32)
                - box_.ComputeLogicalScrollbars().BlockSum();
        }
        return MenuListIntrinsicBlockSize(node, box_);
    }
    if box_.IsTextField() {
        // To<HTMLInputElement>(box.GetNode()).
        return TextFieldIntrinsicBlockSize(node, box_);
    }
    if box_.IsTextArea() {
        // To<HTMLTextAreaElement>(box.GetNode()).
        return TextAreaIntrinsicBlockSize(node, box_);
    }
    kIndefiniteSize
}

// cpp: layoutng_forms/control_intrinsic_size.h:36-36
// cpp: layoutng_forms/control_intrinsic_size.cc:85-98
pub fn TextAreaIntrinsicInlineSize(textarea: LiveNode<'_>, box_: &LayoutBox) -> LayoutUnit {
    let style = box_.StyleRef();
    let mut scrollbar_thickness = 0;
    if style.OverflowBlockDirection() == EOverflow::kScroll
        || style.OverflowBlockDirection() == EOverflow::kAuto
    {
        scrollbar_thickness = ScrollbarThickness(box_);
    }
    let cols = textarea.cols().unwrap_or(20);
    LayoutUnit::from_f32((GetAvgCharWidth(style) * cols as f32).ceil()) + scrollbar_thickness
}

// cpp: layoutng_forms/control_intrinsic_size.h:37-37
// cpp: layoutng_forms/control_intrinsic_size.cc:100-127
pub fn TextAreaIntrinsicBlockSize(textarea: LiveNode<'_>, box_: &LayoutBox) -> LayoutUnit {
    let mut scrollbar_thickness = 0;
    if box_.StyleRef().OverflowInlineDirection() == EOverflow::kScroll {
        scrollbar_thickness = ScrollbarThickness(box_);
    }

    let editor_box = ElementLayoutBox(textarea.TextControlInnerEditorElement());
    let inner_box = if !editor_box.is_null() {
        DynamicTo::<LayoutBox>(unsafe { &*editor_box }.SlowFirstChild())
    } else {
        std::ptr::null_mut()
    };

    let target_box = if !inner_box.is_null() {
        unsafe { &*inner_box }
    } else if !editor_box.is_null() {
        unsafe { &*editor_box }
    } else {
        box_
    };
    let rows = textarea.rows().unwrap_or(2);
    target_box.FirstLineStyleRef().ComputedLineHeightAsFixed() * rows + scrollbar_thickness
}

// cpp: layoutng_forms/control_intrinsic_size.h:38-38
// cpp: layoutng_forms/control_intrinsic_size.cc:129-170
pub fn TextFieldIntrinsicInlineSize(input: LiveNode<'_>, box_: &LayoutBox) -> LayoutUnit {
    // HTMLInputElement::SizeShouldIncludeDecoration: the InputType default
    // returns size() without decoration. NumberInputType's override is not
    // translated yet.
    let mut factor = input.size().unwrap_or(20) as i32;
    let includes_decoration = false;
    if factor <= 0 {
        factor = 20;
    }

    let char_width = GetAvgCharWidth(box_.StyleRef());
    let mut float_result = char_width * factor as f32;

    let mut max_char_width = 0.0;
    let font = unsafe { &*box_.StyleRef().GetFont() };
    if HasValidAvgCharWidth(font) {
        max_char_width = unsafe { &*font.PrimaryFont() }.MaxCharWidth();
    }
    if max_char_width > char_width {
        float_result += max_char_width - char_width;
    }
    let mut result = LayoutUnit::from_f32(float_result.ceil());
    if includes_decoration {
        let spin_box = ElementLayoutBox(input.SpinButtonElement());
        if !spin_box.is_null() {
            let spin_box = unsafe { &*spin_box };
            let logical_width = spin_box.StyleRef().LogicalWidth();
            result += spin_box.BorderPaddingInlineSize();
            if logical_width.IsPercent() {
                let value = logical_width.PercentValue();
                if value != 100.0 {
                    result += result * value / (100.0 - value);
                }
            } else if logical_width.IsFixed() {
                result += logical_width.Pixels();
            }
        }
    }
    result
}

// cpp: layoutng_forms/control_intrinsic_size.h:39-39
// cpp: layoutng_forms/control_intrinsic_size.cc:172-181
pub fn TextFieldIntrinsicBlockSize(input: LiveNode<'_>, box_: &LayoutBox) -> LayoutUnit {
    let editor_box = ElementLayoutBox(input.TextControlInnerEditorElement());
    let target_box = if !editor_box.is_null() {
        unsafe { &*editor_box }
    } else {
        box_
    };
    target_box.FirstLineStyleRef().ComputedLineHeightAsFixed()
}

// LayoutTheme::GetTheme() popup padding inputs: the web theme's scrollbar
// up-arrow width and ChromeClient::WindowToViewportScalar, the same frame
// facts Style feeds MenuListInnerCustomStyle.
fn MenuListThemeMetrics(box_: &LayoutBox) -> MenuListNativeThemeMetrics {
    MenuListNativeThemeMetrics {
        scrollbar_up_arrow_width_dip: box_
            .ControlThemeForLayout()
            .scrollbar_up_arrow
            .map_or(0, |size| size.width),
        window_to_viewport_scale: box_.DevicePixelRatioForLayout() as f32,
    }
}

// Source: core/layout/layout_box.cc:353-382 MenuListIntrinsicInlineSize.
pub fn MenuListIntrinsicInlineSize(select: LiveNode<'_>, box_: &LayoutBox) -> LayoutUnit {
    let style = box_.StyleRef();
    let mut max_option_width: f32 = 0.0;
    if !box_.ShouldApplySizeContainment() {
        for text in select.SelectOptionTextsIndentedToRespectGroupLabel() {
            let text = style.ApplyTextTransform(&BlinkString::from_utf16(&text), ' ' as u16, None);
            // We apply SELECT's style, not OPTION's style because
            // max_option_width is used to determine intrinsic width of the
            // menulist box.
            let view = StringView::from_blink_string_range(&text, 0, text.length());
            max_option_width = max_option_width.max(ComputeTextWidth(&view, style.GetFont()));
        }
    }

    if select.IsMultipleSelect() {
        // For <select multiple size=1>, we also need to account for the "x
        // selected" text when 0, 2, or more options are selected. Only
        // considering the max number of options is probably good enough.
        // HTMLSelectElement::MultipleOptionsSelectedText is the
        // kSelectMenuListText catalog entry (en-US, as the Page's
        // ChromeClient default).
        let text = BlinkString::FromUtf8(format!("{} selected", select.SelectLength()).as_bytes());
        let view = StringView::from_blink_string_range(&text, 0, text.length());
        max_option_width = max_option_width.max(ComputeTextWidth(&view, style.GetFont()));
    }

    let theme = MenuListPopupTheme::default();
    let paddings = theme.PopupInternalPaddingStart(style)
        + theme.PopupInternalPaddingEnd(style, MenuListThemeMetrics(box_));
    LayoutUnit::from_f32(max_option_width.ceil()) + LayoutUnit::from_signed(paddings)
}

// Source: core/layout/layout_box.cc:317-325 ListBoxDefaultItemHeight.
fn ListBoxDefaultItemHeight(box_: &LayoutBox) -> LayoutUnit {
    const K_DEFAULT_PADDING_BOTTOM: i32 = 1;
    let font_data = unsafe { &*box_.StyleRef().GetFont() }.PrimaryFont();
    if font_data.is_null() {
        return LayoutUnit::default();
    }
    LayoutUnit::from_signed(
        unsafe { &*font_data }.GetFontMetrics().Height() + K_DEFAULT_PADDING_BOTTOM,
    )
}

// Source: core/layout/layout_box.cc:327-351 ListBoxItemBlockSize: the
// tallest list item's laid-out box (the options laid out as the list box's
// own block children this pass).
fn ListBoxItemBlockSize(select: LiveNode<'_>, box_: &LayoutBox) -> LayoutUnit {
    let items = select.SelectListItems();
    if items.is_empty() || box_.ShouldApplySizeContainment() {
        return ListBoxDefaultItemHeight(box_);
    }
    let horizontal = box_.StyleRef().IsHorizontalWritingMode();
    let mut max_block_size = LayoutUnit::default();
    for element in items {
        // `element = &optgroup->OptGroupLabelElement()`: Rechrom's optgroup
        // has no UA-shadow label element yet, so its row takes the default
        // item height below, as an unlaid-out item does.
        let layout_box = if element.IsHTMLElement("optgroup") {
            std::ptr::null_mut()
        } else {
            ElementLayoutBox(Some(element))
        };
        let item_block_size = if !layout_box.is_null() {
            let size = unsafe { &*layout_box }.StitchedSize();
            if horizontal {
                size.height
            } else {
                size.width
            }
        } else {
            ListBoxDefaultItemHeight(box_)
        };
        max_block_size = max_block_size.max(item_block_size);
    }
    max_block_size
}

// Source: core/layout/layout_box.cc:384-402 MenuListIntrinsicBlockSize.
pub fn MenuListIntrinsicBlockSize(select: LiveNode<'_>, box_: &LayoutBox) -> LayoutUnit {
    let style = box_.StyleRef();
    if !style.HasEffectiveAppearance() {
        return kIndefiniteSize;
    }
    let font_data = unsafe { &*style.GetFont() }.PrimaryFont();
    debug_assert!(!font_data.is_null());
    let inner_box = ElementLayoutBox(select.SelectInnerElement());
    let inner_block_size = if !inner_box.is_null() {
        unsafe { &*inner_box }.BorderPaddingBlockSize()
    } else {
        // content-visibility:hidden skips layout for the inner element, but
        // the menulist intrinsic height still includes its themed block
        // padding.
        let theme = MenuListPopupTheme::default();
        LayoutUnit::from_signed(theme.PopupInternalPaddingTop(style))
            + LayoutUnit::from_signed(theme.PopupInternalPaddingBottom(style))
    };
    let font_height = if font_data.is_null() {
        0
    } else {
        unsafe { &*font_data }.GetFontMetrics().Height()
    };
    LayoutUnit::from_signed(font_height) + inner_block_size
}

// cpp: layoutng_forms/control_intrinsic_size.h:40-40
// cpp: layoutng_forms/control_intrinsic_size.cc:183-186
pub fn SliderIntrinsicInlineSize(box_: &LayoutBox) -> LayoutUnit {
    const K_DEFAULT_TRACK_LENGTH: i32 = 129;
    LayoutUnit::from_f32(K_DEFAULT_TRACK_LENGTH as f32 * box_.StyleRef().EffectiveZoom())
}
