//! Root-canvas background transfer policy.

use layout_style::style::computed_style::ComputedStyle;

use super::super::layout_box_model_object::LayoutBoxModelObject;
use super::super::layout_object::LayoutObjectFromNode;

// Source: third_party/blink/renderer/core/layout/layout_box_model_object.cc:1123-1151.
#[inline(never)]
pub(super) fn LayoutBoxModelObjectBackgroundTransfersToView(
    this: &LayoutBoxModelObject,
    document_style: *const ComputedStyle,
) -> bool {
    if this.IsDocumentElement() {
        return true;
    }
    if !this.IsBody() {
        return false;
    }

    // `DynamicTo<HTMLHtmlElement>(GetDocument().documentElement())`, read on
    // the real Document under the lease.
    let Some(body) = this.GetDOMNode() else {
        return false;
    };
    let document = body.GetDocument();
    let Some(document_element) = document
        .DocumentElement()
        .map(|index| document.LiveNodeAt(index))
        .filter(|element| element.IsHTMLHtmlElement())
    else {
        return false;
    };

    // `document_element->GetLayoutObject()` and, when no style was passed,
    // its `Style()`.
    let document_object = LayoutObjectFromNode(document_element);
    if document_object.is_null() {
        return false;
    }
    let document_style = if document_style.is_null() {
        unsafe { &*document_object }.StylePtr()
    } else {
        document_style
    };
    if document_style.is_null() || unsafe { &*document_style }.HasBackground() {
        return false;
    }
    let document_object = unsafe { &*document_object };
    let document_style = unsafe { &*document_style };
    let document_has_containment = document_object
        .ShouldApplyPaintContainmentWithStyle(document_style)
        || document_object.ShouldApplyLayoutContainmentWithStyle(document_style)
        || document_style.ContainsStyle()
        || ((document_style.ContainsBlockSize() || document_style.ContainsInlineSize())
            && document_object.IsEligibleForSizeContainment());
    if document_has_containment {
        return false;
    }
    !this.ShouldApplyAnyContainment()
}
