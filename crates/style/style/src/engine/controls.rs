// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! CustomStyleForLayoutObject for the UA shadow elements of text controls.
//! One lookup identifies the host for inheritance and the custom style to
//! apply after resolution. The indices live only for this recalc step.
use style_contracts::style_document::{StyleNodeState, StyleRelation};
use style_contracts::{values::DOMNamespace, style_document::IStyleDocument};
use layout_style::{css::white_space::EWhiteSpace, style::computed_style::ComputedStyleBuilder};
use style_values::{EDisplay, EOverflow, EOverflowWrap, EScrollbarWidth, EUserModify, EUserSelect};

pub(super) enum TextControlInnerElement {
    Editor { host: usize, editor: usize },
    EditingViewPort { host: usize },
}

impl TextControlInnerElement {
    pub(super) fn ForElement(document: &dyn IStyleDocument, element: usize) -> Option<Self> {
        if let Some(host) = document
            .Traverse(element, StyleRelation::TextControlInnerEditorHost)
            .First()
        {
            return Some(Self::Editor {
                host,
                editor: element,
            });
        }
        document
            .Traverse(element, StyleRelation::TextControlEditingViewportHost)
            .First()
            .map(|host| Self::EditingViewPort { host })
    }

    // cpp: text_control_inner_elements.cc:50-71,133-140. Both builders
    // inherit from the shadow host, including color and custom properties.
    pub(super) fn ShadowHost(&self) -> usize {
        match *self {
            Self::Editor { host, .. } | Self::EditingViewPort { host } => host,
        }
    }

    pub(super) fn CustomStyleForLayoutObject(
        self,
        document: &dyn IStyleDocument,
        builder: &mut ComputedStyleBuilder,
    ) {
        match self {
            Self::Editor { host, editor } => ApplyEditorStyle(document, host, editor, builder),
            Self::EditingViewPort { .. } => ApplyEditingViewPortStyle(builder),
        }
    }
}

// cpp: text_control_inner_elements.cc:133-219.
fn ApplyEditorStyle(
    document: &dyn IStyleDocument,
    host: usize,
    element: usize,
    builder: &mut ComputedStyleBuilder,
) {
    let host_node = document.Query(host).node;
    let read_only = host_node.FindAttribute("disabled").is_some()
        || host_node.FindAttribute("readonly").is_some();
    builder.SetUserSelect(EUserSelect::kText);
    builder.SetUserModify(if read_only {
        EUserModify::kReadOnly
    } else {
        EUserModify::kReadWritePlaintextOnly
    });
    builder.SetDisplay(EDisplay::kBlock);
    builder.SetShouldIgnoreOverflowPropertyForInlineBlockBaseline();
    if !host_node.IsElement("textarea", DOMNamespace::kHTML) {
        builder.SetHasLineIfEmpty(true);
        builder.SetWhiteSpace(EWhiteSpace::kPre);
        builder.SetOverflowWrap(EOverflowWrap::kNormal);
        builder.SetOverflowX(EOverflow::kScroll);
        builder.SetOverflowY(EOverflow::kScroll);
        builder.SetScrollbarWidth(EScrollbarWidth::kNone);
        builder.SetDisplay(EDisplay::kFlowRoot);
    }
    // cpp: TextControlInnerEditorElement::CustomStyleForLayoutObject. The
    // custom style installs user-modify after normal resolver adjustment, so
    // Chromium explicitly reapplies its editing-only white-space adjustment.
    AdjustStyleForEditingValues(builder);
    builder.SetOpacity(
        if document
            .Query(element)
            .Has(StyleNodeState::InnerEditorVisible)
        {
            1.0
        } else {
            0.0
        },
    );
}

// cpp: text_control_inner_elements.cc:50-71. The viewport fills the free
// inline space in the decoration container and stays read-only.
fn ApplyEditingViewPortStyle(builder: &mut ComputedStyleBuilder) {
    builder.SetFlexGrow(1.0);
    builder.SetMinWidth(&foundation::Length::Fixed(0.0));
    builder.SetMinHeight(&foundation::Length::Fixed(0.0));
    builder.SetDisplay(EDisplay::kBlock);
    builder.SetDirection(foundation::TextDirection::kLtr);
    builder.SetUserModify(EUserModify::kReadOnly);
}

/// cpp: style_adjuster.cc:410-431. TextControlInnerEditorElement's custom
/// style calls the editing-only adjustment after installing its user-modify
/// value, independently of the resolver's full element adjustment.
pub fn AdjustStyleForEditingValues(builder: &mut ComputedStyleBuilder) {
    if builder.UserModify() != EUserModify::kReadWritePlaintextOnly {
        return;
    }
    match builder.WhiteSpace() {
        EWhiteSpace::kNormal | EWhiteSpace::kPreLine => {
            builder.SetWhiteSpace(EWhiteSpace::kPreWrap)
        }
        EWhiteSpace::kNowrap => builder.SetWhiteSpace(EWhiteSpace::kPre),
        _ => {}
    }
}

use style_contracts::values::{
    CompatibilityMode, DOMNodeType, DOMShadowRootMode, DateTimeCustomStyleError,
    DateTimeCustomStyleTextMetrics,
};
use style_contracts::style_document::{ImageFallbackPart, StyleDocument, StyleNodeView};
use foundation::{AtomicString, Persistent};
use layout_style::style::{
    appearance::AppearanceValue,
    computed_style::ComputedStyle,
    html_image_fallback_helper::{self as image, ImageFallbackHostFacts},
};

// html_image_fallback_helper.cc:214-283 and image_input_type.cc:247-281.
// Read localized alt text only when a fallback style needs rebuilding.
fn AdjustImageStyle(
    document: &dyn IStyleDocument,
    index: usize,
    view: StyleNodeView<'_>,
    style: Persistent<ComputedStyle>,
    part: ImageFallbackPart,
) -> Persistent<ComputedStyle> {
    let source = unsafe { &*style.Get() };
    if matches!(
        part,
        ImageFallbackPart::Image {
            fallback: false,
            ..
        }
    ) && source.UAShadowHostData().is_null()
    {
        return style;
    }
    let quirks = document.Query(document.Root()).DocumentInfo().mode == CompatibilityMode::kQuirks;
    let mut builder = ComputedStyleBuilder::from_style(source);
    match part {
        ImageFallbackPart::Image { input, fallback } => {
            let attribute = |name| {
                view.node
                    .FindAttribute(name)
                    .map(|a| AtomicString::from_str(&a.value))
                    .unwrap_or_default()
            };
            let shadow = document.Traverse(index, StyleRelation::ShadowRoot).First();
            let ua_shadow = shadow.is_some_and(|root| {
                document.Query(root).ShadowRootMode() == Some(DOMShadowRootMode::kUserAgent)
            });
            let facts = ImageFallbackHostFacts {
                quirks,
                has_author_shadow: shadow.is_some() && !ua_shadow,
                has_ua_shadow: ua_shadow,
                alt_text: &view.ImageAltText(),
                alt_attribute: &attribute("alt"),
                src_attribute: &attribute("src"),
            };
            if input {
                image::AdjustImageInputStyle(fallback, &facts, &mut builder);
            } else {
                image::AdjustHostStyle(&facts, &mut builder);
            }
        }
        ImageFallbackPart::Container => image::AdjustAltTextContainerStyle(quirks, &mut builder),
        ImageFallbackPart::Icon => image::AdjustAltTextImageStyle(quirks, &mut builder),
    }
    Persistent::from_ptr(builder.TakeStyle().cast_mut())
}

fn AppendLiteral(document: &dyn IStyleDocument, parent: usize, text: &mut Vec<u16>) {
    for &id in document.Traverse(parent, StyleRelation::Children).AsSlice() {
        let child = document.Query(id);
        if child.node.Type() == DOMNodeType::kText {
            text.extend_from_slice(child.TextUTF16());
        } else {
            AppendLiteral(document, id, text);
        }
    }
}

pub(super) fn AdjustControlStyle(
    document: &StyleDocument,
    index: usize,
    view: StyleNodeView<'_>,
    style: Persistent<ComputedStyle>,
    metrics: Option<&dyn DateTimeCustomStyleTextMetrics>,
    device_pixel_ratio: f32,
) -> Result<Persistent<ComputedStyle>, DateTimeCustomStyleError> {
    if let Some(part) = view.ImageFallbackPart() {
        return Ok(AdjustImageStyle(document, index, view, style, part));
    }
    // ProgressShadowElement::AdjustStyle (progress_shadow_element.cc:48-57).
    // Use the host's effective appearance after theme adjustment. A styled
    // progress can have appearance:auto and still paint its shadow children.
    if matches!(
        view.ShadowPseudoId(),
        Some("-webkit-progress-inner-element" | "-webkit-progress-bar" | "-webkit-progress-value")
    ) {
        if let Some(host) = document
            .OwnerShadowHost(index)
            .map(|host| document.Query(host))
            .filter(|host| host.node.IsHTMLElement("progress"))
            .and_then(|host| host.style?.ComputedStyle())
        {
            let appearance = host.EffectiveAppearance();
            if appearance != AppearanceValue::kNone
                && !(foundation::RuntimeEnabledFeatures::AppearanceBaseEnabled()
                    && appearance == AppearanceValue::kBase)
            {
                let mut builder = ComputedStyleBuilder::from_style(unsafe { &*style.Get() });
                builder.SetDisplay(EDisplay::kNone);
                return Ok(Persistent::from_ptr(builder.TakeStyle().cast_mut()));
            }
        }
        return Ok(style);
    }
    // DateTimeEditElement::CustomStyleForLayoutObject cc:545-576. Only literals
    // need textContent. The native field candidates are already stored as UTF-16.
    let Some(metrics) = metrics else {
        return Ok(style);
    };
    let Some(data) = view.DateTimeStyleData() else {
        return Ok(style);
    };
    let wrapper = document
        .Traverse(document.Root(), StyleRelation::NodeId(data.wrapper_node))
        .First()
        .ok_or(DateTimeCustomStyleError::InvalidNativeTree)?;
    let original = unsafe { &*style.Get() };
    let mut width = 0f32;
    let mut literal = Vec::new();
    for &child in document
        .Traverse(wrapper, StyleRelation::Children)
        .AsSlice()
    {
        let node = document.Query(child).node;
        if node.Type() != DOMNodeType::kElement {
            continue;
        }
        if let Some(texts) = data.candidates.get(&node.Id()) {
            let mut widest = 0f32;
            for text in texts {
                widest = widest.max(metrics.TextWidth(text, original)?);
            }
            width += widest + 2.0 * device_pixel_ratio;
        } else {
            literal.clear();
            AppendLiteral(document, child, &mut literal);
            width += metrics.TextWidth(&literal, original)?;
        }
    }
    let mut builder = ComputedStyleBuilder::from_style(original);
    if original.IsHorizontalWritingMode() {
        builder.SetWidth(&foundation::Length::Fixed(width.ceil()));
    } else {
        builder.SetHeight(&foundation::Length::Fixed(width.ceil()));
    }
    builder.SetCustomStyleCallbackDependsOnFont();
    Ok(Persistent::from_ptr(builder.TakeStyle().cast_mut()))
}
