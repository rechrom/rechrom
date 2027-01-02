// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Element predicates used by more than one computed-style phase.
use style_contracts::style_document::StyleRelation;
use style_contracts::values::{DOMInputType, DOMNamespace};
use layout_style::style::appearance::AppearanceValue;

// cpp: element.cc:14142-14163 and the HTML element/type overrides of
// SupportsBaseAppearanceInternal at the pinned Chromium revision.
pub fn SupportsBaseAppearance(
    document: &style_contracts::style_document::StyleDocument,
    element: usize,
    appearance: AppearanceValue,
) -> bool {
    if !matches!(
        appearance,
        AppearanceValue::kBase | AppearanceValue::kBaseSelect
    ) {
        return false;
    }
    let view = document.Query(element);
    let node = view.node;
    if node.Namespace() != DOMNamespace::kHTML {
        return false;
    }

    let features = document.Query(document.Root()).DocumentInfo().settings.select_source_features;
    let select = if view.SelectPartKind() == Some(style_contracts::values::DOMSelectUAPartKind::Picker) {
        document.Traverse(element, StyleRelation::SelectPartOwner).First().map(|id| document.Query(id))
    } else if node.IsHTMLElement("select") {
        Some(view)
    } else {
        None
    };
    if let Some(select) = select {
        return features.SupportsSelectAppearance(appearance,
            select.Has(style_contracts::style_document::StyleNodeState::MenuList) && select.SelectIsMultiple());
    }
    if node.IsHTMLElement("datalist") {
        return view.IsDataList() && features.customizable_combobox && appearance == AppearanceValue::kBase;
    }

    if appearance != AppearanceValue::kBase || !features.appearance_base {
        return false;
    }
    if node.IsHTMLElement("button")
        || node.IsHTMLElement("textarea")
        || node.IsHTMLElement("progress")
    {
        return true;
    }
    node.InputType().is_some_and(|input_type| {
        input_type.IsTextFieldInputType()
            || matches!(
                input_type,
                DOMInputType::kButton
                    | DOMInputType::kReset
                    | DOMInputType::kSubmit
                    | DOMInputType::kCheckbox
                    | DOMInputType::kRadio
                    | DOMInputType::kColor
            )
    })
}

// cpp: SVGElement::IsOutermostSVGSVGElement. This uses the DOM parent, not
// flat-tree attachment: an SVG below foreignObject is a new outermost root,
// while the synthetic SVG of a <use> instance remains an inner viewport.
pub fn IsOutermostSVG(document: &style_contracts::style_document::StyleDocument, index: usize) -> bool {
    let Some(parent) = document.Traverse(index, StyleRelation::Parent).First() else {
        return true;
    };
    if document
        .Query(parent).node
        .IsElement("foreignObject", DOMNamespace::kSVG)
    {
        return true;
    }
    let in_use_shadow_tree = document
        .Traverse(document.TreeScopeRoot(index), StyleRelation::ShadowHost).First()
        .is_some_and(|host| document.Query(host).node.IsElement("use", DOMNamespace::kSVG));
    if in_use_shadow_tree
        && document
            .ParentOrShadowHostElement(index)
            .is_some_and(|host| document.Query(host).node.Namespace() == DOMNamespace::kSVG)
    {
        return false;
    }
    document.Query(parent).node.Namespace() != DOMNamespace::kSVG
}
