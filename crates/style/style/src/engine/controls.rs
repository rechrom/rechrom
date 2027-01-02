// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! CustomStyleForLayoutObject for the UA shadow elements of text controls.
//! One lookup identifies the host for inheritance and the custom style to
//! apply after resolution. The indices live only for this recalc step.
use dom::style_document::{StyleNodeState, StyleRelation};
use dom::{persistent_document::DOMNamespace, style_document::IStyleDocument};
use layout_style::{css::white_space::EWhiteSpace, style::computed_style::ComputedStyleBuilder};
use style_values::{EDisplay, EOverflow, EOverflowWrap, EScrollbarWidth, EUserModify, EUserSelect};

pub(super) enum TextControlInnerElement {
    Editor { host: usize, editor: usize },
    EditingViewPort { host: usize },
}

impl TextControlInnerElement {
    pub(super) fn ForElement(document: &dyn IStyleDocument, element: usize) -> Option<Self> {
        if let Some(host) = document.Traverse(element, StyleRelation::TextControlInnerEditorHost).First() {
            return Some(Self::Editor {
                host,
                editor: element,
            });
        }
        document
            .Traverse(element, StyleRelation::TextControlEditingViewportHost).First()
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
    builder.SetOpacity(if document.Query(element).Has(StyleNodeState::InnerEditorVisible) {
        1.0
    } else {
        0.0
    });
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
