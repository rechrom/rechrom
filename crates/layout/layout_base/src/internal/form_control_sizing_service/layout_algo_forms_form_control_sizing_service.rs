use layout_style::style::computed_style::ComputedStyle;

// ComputedStyle::ApplyControlFixedSize is a ComputedStyle member in C++ whose
// body lives in form_control_sizing_service.cc. ComputedStyle belongs to
// layout_style, so the member is a free function taking the style first.
// It reads the real DOM node (the LayoutObject's `GetNode()` under the
// Document lease): the node itself, or its UA shadow host, as the autofilled
// HTMLFormControlElement.
// cpp: layoutng/internal/form_control_sizing_service.cc:27-39
#[allow(non_snake_case)]
pub fn ApplyControlFixedSize(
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
