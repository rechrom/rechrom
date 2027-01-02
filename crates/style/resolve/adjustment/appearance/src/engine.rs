// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
use style_contracts::style_document::{StyleNodeState, StyleRelation};
use style_contracts::values::{DOMInputType, DOMNamespace};
use style_contracts::style_document::StyleDocument;
use layout_style::style::appearance::AppearanceValue;
use layout_style::style::computed_style::ComputedStyleBuilder;
use layout_style::style::computed_style_initial_values::ComputedStyleInitialValues;
use style_computed::element::SupportsBaseAppearance;
use style_values::{EDisplay, EInlineBlockBaselineEdge};

/// One real element with a non-none specified appearance. The adjuster
/// retains the no-theme cases. The implementation sets effective appearance
/// and any control-specific sizing on this builder.
pub struct ControlAppearanceContext<'a> {
    pub document: &'a StyleDocument,
    element: usize,
    pub builder: &'a mut ComputedStyleBuilder,
    pub inner_spin_button_width_dip: i32,
}

impl<'a> ControlAppearanceContext<'a> {
    /// The adjuster has already established a concrete element with appearance.
    pub fn new(
        document: &'a StyleDocument,
        element: usize,
        builder: &'a mut ComputedStyleBuilder,
        inner_spin_button_width_dip: i32,
    ) -> Self {
        Self {
            document,
            element,
            builder,
            inner_spin_button_width_dip,
        }
    }

    pub fn GetElement(&self) -> style_contracts::Element {
        self.document
            .ElementHandle(self.element)
            .expect("control appearance element")
    }
}

// Kept: LayoutTheme::AdjustStyle is the embedding's control appearance boundary.
pub trait IControlAppearanceEngine {
    fn AdjustStyle(&self, context: &mut ControlAppearanceContext<'_>) -> Result<(), &'static str>;
    fn DidDetach(&self, _document: style_contracts::Node) {}
}

#[derive(Default)]
pub struct ControlAppearanceEngine;

// cpp: layout_theme.cc:84-125 AutoAppearanceFor and the concrete
// InputTypeView::AutoAppearance overrides.
fn AutoAppearanceFor(document: &StyleDocument, element: usize) -> Result<AppearanceValue, ()> {
    let view = document.Query(element);
    let node = view.node;
    if node.Namespace() != DOMNamespace::kHTML {
        return Ok(AppearanceValue::kNone);
    }
    // layout_theme.cc:100-102: IsA<SpinButtonElement>(element). The text
    // field's UA-shadow spin button carries its constructor identity
    // (TextFieldInputType::CreateShadowSubtree).
    if document.Traverse(element, StyleRelation::TextFieldSpinButtonHost).First().is_some() {
        return Ok(AppearanceValue::kInnerSpinButton);
    }
    // LayoutTheme::AutoAppearanceFor (layout_theme.cc:111-126). These
    // identities belong only to the real UA slider parts.
    match view.ShadowPseudoId() {
        Some("-webkit-slider-container") => return Ok(AppearanceValue::kSliderHorizontal),
        Some("-webkit-slider-thumb") => return Ok(AppearanceValue::kSliderThumbHorizontal),
        _ => {}
    }
    // layout_theme.cc AutoAppearanceFor: a user-agent shadow element whose id
    // is shadow_element_names::kIdSearchClearButton ("search-clear", the
    // search field's SearchFieldCancelButtonElement) is
    // kSearchFieldCancelButton, whose AdjustStyle sizes it from the font.
    if document.Traverse(element, StyleRelation::SearchCancelButtonHost).First().is_some() {
        return Ok(AppearanceValue::kSearchFieldCancelButton);
    }
    Ok(match node.Name() {
        "button" => AppearanceValue::kButton,
        "meter" => AppearanceValue::kMeter,
        "progress" => AppearanceValue::kProgressBar,
        "textarea" => AppearanceValue::kTextArea,
        "select" => {
            if view.Has(StyleNodeState::MenuList) {
                AppearanceValue::kMenulist
            } else {
                AppearanceValue::kListbox
            }
        }
        "input" => match node.InputType().ok_or(())? {
            DOMInputType::kButton | DOMInputType::kReset | DOMInputType::kSubmit => {
                AppearanceValue::kPushButton
            }
            DOMInputType::kCheckbox => AppearanceValue::kCheckbox,
            DOMInputType::kRadio => AppearanceValue::kRadio,
            DOMInputType::kColor => AppearanceValue::kSquareButton,
            DOMInputType::kRange => AppearanceValue::kSliderHorizontal,
            DOMInputType::kSearch => AppearanceValue::kSearchField,
            DOMInputType::kEmail
            | DOMInputType::kPassword
            | DOMInputType::kTelephone
            | DOMInputType::kURL
            | DOMInputType::kText
            | DOMInputType::kNumber => AppearanceValue::kTextField,
            // cpp: multiple_fields_temporal_input_type_view.cc
            // MultipleFieldsTemporalInputTypeView::AutoAppearance returns
            // kTextField. Desktop builds (BUILDFLAG(ENABLE_INPUT_MULTIPLE_FIELDS_UI),
            // every platform but Android) give temporal inputs that view;
            // the chooser-only view is Android's.
            DOMInputType::kDate
            | DOMInputType::kDateTimeLocal
            | DOMInputType::kMonth
            | DOMInputType::kTime
            | DOMInputType::kWeek => AppearanceValue::kTextField,
            DOMInputType::kFile | DOMInputType::kHidden | DOMInputType::kImage => {
                AppearanceValue::kNone
            }
        },
        _ => AppearanceValue::kNone,
    })
}

// cpp: layout_theme.cc:194-365,485-570. Common platform-neutral theme
// adjustment for ordinary retained HTML form-control owners.
//
// `inner_spin_button_width_dip` is WebThemeEngine::GetSize(
// kPartInnerSpinButton).width() of the web NativeTheme, which
// AdjustInnerSpinButtonStyle reads (layout_theme.cc:550-563).
impl IControlAppearanceEngine for ControlAppearanceEngine {
    fn AdjustStyle(&self, context: &mut ControlAppearanceContext<'_>) -> Result<(), &'static str> {
        use AppearanceValue::*;
        let document = context.document;
        let element = context.element;
        let builder = &mut *context.builder;
        let inner_spin_button_width_dip = context.inner_spin_button_width_dip;
        let original = builder.Appearance();
        let auto = AutoAppearanceFor(document, element).map_err(|_| "appearance-platform-owner")?;
        let mut appearance = if original == auto {
            original
        } else {
            match original {
                kNone
                | kMediaSlider
                | kMediaSliderThumb
                | kMediaVolumeSlider
                | kMediaVolumeSliderThumb
                | kMediaControl => original,
                kBaseSelect | kBase => {
                    if SupportsBaseAppearance(document, element, original) {
                        original
                    } else {
                        auto
                    }
                }
                kAuto
                | kCheckbox
                | kRadio
                | kPushButton
                | kSquareButton
                | kInnerSpinButton
                | kListbox
                | kMenulist
                | kMeter
                | kProgressBar
                | kSliderHorizontal
                | kSliderThumbHorizontal
                | kSearchField
                | kSearchFieldCancelButton
                | kTextArea => auto,
                kButton => {
                    if matches!(auto, kPushButton | kSquareButton) {
                        original
                    } else {
                        auto
                    }
                }
                kMenulistButton => {
                    if auto == kMenulist {
                        original
                    } else {
                        auto
                    }
                }
                kSliderVertical => {
                    if auto == kSliderHorizontal {
                        original
                    } else {
                        auto
                    }
                }
                kSliderThumbVertical => {
                    if auto == kSliderThumbHorizontal {
                        original
                    } else {
                        auto
                    }
                }
                kTextField => {
                    if document.Query(element).node.InputType() == Some(DOMInputType::kSearch) {
                        original
                    } else {
                        auto
                    }
                }
            }
        };
        let styled = match appearance {
            kPushButton | kSquareButton | kButton | kProgressBar | kMeter => {
                builder.HasAuthorBackground() || builder.HasAuthorBorder()
            }
            kMenulist | kSearchField | kTextArea | kTextField => {
                builder.HasAuthorBackground()
                    || builder.HasAuthorBorder()
                    || !builder.BoxShadow().is_null()
            }
            _ => false,
        };
        if styled {
            appearance = if appearance == kMenulist {
                kMenulistButton
            } else {
                kNone
            };
        }
        builder.SetEffectiveAppearance(appearance);

        if matches!(
            builder.Display(),
            EDisplay::kInline
                | EDisplay::kInlineTable
                | EDisplay::kTableRowGroup
                | EDisplay::kTableHeaderGroup
                | EDisplay::kTableFooterGroup
                | EDisplay::kTableRow
                | EDisplay::kTableColumnGroup
                | EDisplay::kTableColumn
                | EDisplay::kTableCell
                | EDisplay::kTableCaption
        ) {
            builder.SetDisplay(EDisplay::kInlineBlock);
        } else if matches!(builder.Display(), EDisplay::kListItem | EDisplay::kTable) {
            builder.SetDisplay(EDisplay::kBlock);
        }

        match appearance {
            kCheckbox | kRadio => {
                builder.ResetPaddingTop();
                builder.ResetPaddingRight();
                builder.ResetPaddingBottom();
                builder.ResetPaddingLeft();
                builder.ResetBorderImage();
                builder.ResetBorderTopStyle();
                builder.ResetBorderTopWidth();
                builder.ResetBorderTopColor();
                builder.ResetBorderRightStyle();
                builder.ResetBorderRightWidth();
                builder.ResetBorderRightColor();
                builder.ResetBorderBottomStyle();
                builder.ResetBorderBottomWidth();
                builder.ResetBorderBottomColor();
                builder.ResetBorderLeftStyle();
                builder.ResetBorderLeftWidth();
                builder.ResetBorderLeftColor();
                builder.ResetBorderTopLeftRadius();
                builder.ResetBorderTopRightRadius();
                builder.ResetBorderBottomLeftRadius();
                builder.ResetBorderBottomRightRadius();
                builder.SetShouldIgnoreOverflowPropertyForInlineBlockBaseline();
                builder.SetInlineBlockBaselineEdge(EInlineBlockBaselineEdge::kBorderBox);
            }
            kPushButton => builder.SetLineHeight(&ComputedStyleInitialValues::InitialLineHeight()),
            kMenulist | kMenulistButton => builder.ResetLineHeight(),
            kInnerSpinButton => AdjustInnerSpinButtonStyle(builder, inner_spin_button_width_dip),
            kSliderThumbHorizontal | kSliderThumbVertical => {
                layout_style::style::range_input_style::AdjustSliderThumbSize(builder);
            }
            // LayoutTheme::AdjustStyle (layout_theme.cc:342-344). Only
            // the host paints the native track, never the inner flex box.
            _ if document.Query(element).ShadowPseudoId() == Some("-webkit-slider-container") => {
                builder.SetEffectiveAppearance(kNone);
            }
            kSearchFieldCancelButton => AdjustSearchFieldCancelButtonStyle(builder),
            _ => {}
        }

        if builder.HasBaseAppearance() && SupportsBaseAppearance(document, element, original) {
            builder.SetInBaseAppearance(true);
        }
        if builder.InBaseAppearance()
            && !builder.HasBaseAppearance()
            && (SupportsBaseAppearance(document, element, kBase)
                || SupportsBaseAppearance(document, element, kBaseSelect))
        {
            builder.SetInBaseAppearance(false);
        }
        Ok(())
    }
}

// cpp: layout_theme_default.cc:44-47, LayoutThemeDefault::
// AdjustSearchFieldCancelButtonStyle: the cancel button's size scales with the
// font size from 9px at the 13px default control font, clamped to [5, 21].
fn AdjustSearchFieldCancelButtonStyle(builder: &mut ComputedStyleBuilder) {
    const K_DEFAULT_CONTROL_FONT_PIXEL_SIZE: f32 = 13.0;
    const K_DEFAULT_CANCEL_BUTTON_SIZE: f32 = 9.0;
    const K_MIN_CANCEL_BUTTON_SIZE: f32 = 5.0;
    const K_MAX_CANCEL_BUTTON_SIZE: f32 = 21.0;
    let font_scale = builder.FontSize() as f32 / K_DEFAULT_CONTROL_FONT_PIXEL_SIZE;
    let cancel_button_size = (K_DEFAULT_CANCEL_BUTTON_SIZE * font_scale)
        .max(K_MIN_CANCEL_BUTTON_SIZE)
        .min(K_MAX_CANCEL_BUTTON_SIZE)
        .round();
    let size = foundation::Length::Fixed(cancel_button_size);
    builder.SetWidth(&size);
    builder.SetHeight(&size);
}

// cpp: layout_theme.cc:550-563 LayoutTheme::AdjustInnerSpinButtonStyle: the
// theme part's width, zoomed, as the fixed width and min-width (height in a
// vertical writing mode).
fn AdjustInnerSpinButtonStyle(builder: &mut ComputedStyleBuilder, part_width_dip: i32) {
    let size = foundation::Length::Fixed(part_width_dip as f32 * builder.EffectiveZoom());
    if foundation::IsHorizontalWritingMode(builder.GetWritingMode()) {
        builder.SetWidth(&size);
        builder.SetMinWidth(&size);
    } else {
        builder.SetHeight(&size);
        builder.SetMinHeight(&size);
    }
}
