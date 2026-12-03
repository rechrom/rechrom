use foundation::DynamicTo;
use layout_style::style::computed_style::ComputedStyle;

use super::super::form_control_types::AutofillState;
use super::super::form_node_metadata::HTMLFormControlElement;
use super::super::layout_node_metadata::Node;

// ComputedStyle::ApplyControlFixedSize is a ComputedStyle member in C++ whose
// body lives in form_control_sizing_service.cc. ComputedStyle belongs to
// layout_style, so the member is a free function taking the style first.
// cpp: layoutng/internal/form_control_sizing_service.cc:27-39
#[allow(non_snake_case)]
pub fn ApplyControlFixedSize(style: &ComputedStyle, node: *const Node) -> bool {
    layout_style::style::menu_list_inner_style::ApplyControlFixedSize(style, || {
        if node.is_null() {
            return false;
        }
        let mut control = DynamicTo::<HTMLFormControlElement>(node);
        if control.is_null() {
            control = DynamicTo::<HTMLFormControlElement>(unsafe { &*node }.OwnerShadowHost());
        }
        !control.is_null() && unsafe { &*control }.GetAutofillState() != AutofillState::kNotFilled
    })
}

/// [`ApplyControlFixedSize`] over the real DOM node (the LayoutObject's
/// `GetNode()` under the Document lease): the node itself, or its UA shadow
/// host, as the autofilled HTMLFormControlElement. Replaces the mirror form
/// when its callers move to the real node.
// cpp: layoutng/internal/form_control_sizing_service.cc:27-39
#[allow(non_snake_case)]
pub fn ApplyControlFixedSizeForNode(
    style: &ComputedStyle,
    node: Option<dom_node::LiveNode<'_>>,
) -> bool {
    layout_style::style::menu_list_inner_style::ApplyControlFixedSize(style, || {
        let Some(node) = node else {
            return false;
        };
        let control = Some(node)
            .filter(|node| node.IsFormControlElement())
            .or_else(|| node.OwnerShadowHost().filter(|host| host.IsFormControlElement()));
        control.is_some_and(|control| {
            control.GetDocument().AutofillState(control.Index())
                != dom_node::DOMAutofillState::kNotFilled
        })
    })
}
