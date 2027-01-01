#![allow(non_snake_case)]

use foundation::blink_geometry::transforms::affine_transform::AffineTransform;
use foundation::graphics_types;
use foundation::{DynamicTo, IsHorizontalTypographicMode, String as BlinkString, StringBuilder, UnsupportedLayout, ValuesEquivalent};
use style_values::{ETextTransform};
use style_values::{EDisplay};
use graphics_types::graphics::dom_node_id::{kInvalidDOMNodeId, DOMNodeId};
use layout_geometry::geometry::axis::PhysicalAxis;
use layout_style::style::computed_style::ComputedStyle;
use layout_style::style::style_difference::StyleDifference;

use super::layout_box::LayoutBox;
use super::layout_box_model_object::LayoutBoxModelObject;
use super::layout_object::{
    ApplyStyleChanges, LayoutObject, RecalcScrollableOverflowResult, StyleChangeContext,
};
use super::layout_text::LayoutText;
use super::svg_layout_info::{SVGLayoutInfo, SVGLayoutResult};

mod layout_invalidation_layout_object_style_update;

mod layout_invalidation_layout_object_tree_lifecycle;

mod layout_invalidation_layout_object_child_mutation;

mod layout_fragment_layout_object_overflow_recalc;

mod layout_fragment_layout_object_geometry_queries;

mod layout_reuse_layout_object_font_validity;

mod layout_algo_svg_layout_object_svg_dispatch;

// The concrete hierarchy must supply each virtual dispatch entry.
// cpp: layoutng/internal/layout_object_core_services.cc:107-162
use crate::block_virtual_dispatch::{
    DispatchLayoutObjectAddChild,
    DispatchLayoutObjectInsertedIntoTree,
    DispatchLayoutObjectRemoveChild,
    DispatchLayoutObjectWillBeRemovedFromTree,
};

// cpp: layoutng/internal/layout_object_core_services.cc:164-203
use crate::block_virtual_dispatch::{
    DispatchLayoutObjectStyleDidChange,
    DispatchLayoutObjectStyleWillChange,
};

// cpp: layoutng/internal/layout_object_core_services.cc:280-300
use crate::block_virtual_dispatch::{
    DispatchLayoutObjectRecalcScrollableOverflow,
    DispatchLayoutObjectRecalcVisualOverflow,
};

// cpp: layoutng/internal/layout_object.h:321-321
use crate::block_virtual_dispatch::DispatchLayoutObjectGetName;

impl LayoutObject {
    // cpp: layoutng/internal/layout_object_core_services.cc:315-318
    pub fn IsInlineRuby(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.IsLayoutInline() && self.StyleRef().Display() == EDisplay::kRuby
    }

    // cpp: layoutng/internal/layout_object_core_services.cc:320-323
    pub fn IsInlineRubyText(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.IsLayoutInline() && self.StyleRef().Display() == EDisplay::kRubyText
    }

    // cpp: layoutng/internal/layout_object_core_services.cc:325-343
    pub fn IsButtonOrInputButton(&self) -> bool {
        self.CheckIsNotDestroyed();
        // The control's FormControlType on the real element under the
        // Document lease: every HTMLButtonElement type (button, submit, reset,
        // popover), or an input of type button, image, reset or submit.
        let Some(control) = self.GetNode().filter(|node| node.IsElementNode()) else {
            return false;
        };
        control.IsHTMLElement("button")
            || matches!(
                control.InputType(),
                Some(
                    dom_node::DOMInputType::kButton
                        | dom_node::DOMInputType::kImage
                        | dom_node::DOMInputType::kReset
                        | dom_node::DOMInputType::kSubmit
                )
            )
    }

    // cpp: layoutng/internal/layout_object_core_services.cc:362-372;
    // LayoutObject::IsScrollMarkerGroup (layout_object.h): the box of a
    // ScrollMarkerGroupPseudoElement.
    pub fn IsScrollMarkerGroup(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.GetNode()
            .is_some_and(|node| node.IsScrollMarkerGroupPseudoElement())
    }

    // Source: LayoutObject::IsInTopOrViewTransitionLayer (layout_object.cc),
    // which asks ComputedStyle::IsRenderedInTopLayer of the element; that
    // style query is untranslated here, so a top-layer element is recognised
    // by its LayoutTreeBuilder placement as a direct child of the LayoutView.
    // The LayoutView's children are the document element's box (unless it is
    // itself rendered in the top layer, see the DOM's AttachLayoutTree), then
    // the top-layer boxes and their ::backdrop boxes
    // (LayoutTreeBuilderForElement::ParentLayoutObject,
    // layout_tree_builder.cc:70-88). A document element in normal flow is the
    // one direct child outside the top layer; one rendered in the top layer
    // (fullscreen <html>) follows its ::backdrop.
    pub fn IsInTopOrViewTransitionLayer(&self) -> bool {
        self.CheckIsNotDestroyed();
        if self.IsViewTransitionRoot() {
            return true;
        }
        let parent = self.Parent();
        if parent.is_null() || !unsafe { &*parent }.IsLayoutView() {
            return false;
        }
        if self.IsDocumentElement() {
            return self
                .GetNode()
                .is_some_and(|node| node.IsRenderedInTopLayer());
        }
        true
    }

    /// IsDocumentElement() decided without a Document lease: this is the
    /// LayoutView's child whose node the view recorded as
    /// Document::documentElement() at the last attach (LayoutView::
    /// DocumentElementNode). The scroll paths that run outside a lease use
    /// it to route the scrolling element to the view's scrollable area.
    pub fn IsDocumentElementBox(&self) -> bool {
        self.CheckIsNotDestroyed();
        if self.IsLayoutView() || self.IsAnonymous() {
            return false;
        }
        let parent = self.Parent();
        if parent.is_null() || !unsafe { &*parent }.IsLayoutView() {
            return false;
        }
        let view = unsafe { &*(parent as *const crate::internal::layout_view::LayoutView) };
        view.DocumentElementNode()
            .is_some_and(|element| self.DOMNodeHandle() == Some(element))
    }

    /// The node id the Page names this box's scroller by: its own node, and
    /// for the LayoutView the document element, the scrolling element whose
    /// scroll APIs reach the view's PaintLayerScrollableArea
    /// (LocalFrameView::LayoutViewport; Element::scrollTop for
    /// `ScrollingElementNoLayout() == this`). The DOM fires that scroller's
    /// scroll events at the Document (Document::EnqueueScrollEventForNode).
    pub fn ScrollerNodeHandle(&self) -> Option<dom_node::Node> {
        self.CheckIsNotDestroyed();
        if self.IsLayoutView() {
            let view = unsafe { &*(self as *const LayoutObject as *const crate::internal::layout_view::LayoutView) };
            if let Some(element) = view.DocumentElementNode() {
                return Some(element);
            }
        }
        self.DOMNodeHandle()
    }

    // Chromium layout_object.cc:1399-1507, ObjectIsRelayoutBoundary.
    // Enable the SVG root branch. Other boxes still use the document pass
    // until their containment and overflow eligibility is translated.
    pub fn IsRelayoutBoundary(&self) -> bool {
        self.CheckIsNotDestroyed();
        if !self.IsSVGRoot() {
            return false;
        }
        let Some(box_) = (unsafe { DynamicTo::<LayoutBox>(self as *const _).as_ref() }) else {
            return false;
        };
        if box_.GetLayoutResults().len() != 1 {
            return false;
        }
        let Some(result) = (unsafe { box_.GetLayoutResult(0).as_ref() }) else {
            return false;
        };
        let fragment = result.GetPhysicalFragment();
        if fragment.IsLayoutObjectDestroyedOrMoved()
            || !fragment.GetBreakToken().is_null()
            || fragment.HasPropagatedLayoutObjects()
            || fragment.HasOutOfFlowPositionedDescendants()
            || fragment.HasChildAnchors()
            || !fragment.IsFormattingContextRoot()
        {
            return false;
        }
        let style = self.StyleRef();
        if self.IsOutOfFlowPositioned()
            && (style.HasAutoLeftAndRightIgnoringPositionArea()
                || style.HasAutoTopAndBottomIgnoringPositionArea())
        {
            return false;
        }
        // An SVG root needs neither a self-painting layer nor fixed dimensions.
        !box_.IsFlexItem()
            && unsafe { box_.ContainingBlock().as_ref() }
                .is_some_and(|block| !block.IsLayoutGridOrGridLanes())
    }

    // GetName() is pure virtual in the source header.
    // cpp: layoutng/internal/layout_object.h:321-321
    pub fn GetName(&self) -> &'static str {
        self.CheckIsNotDestroyed();
        unsafe { DispatchLayoutObjectGetName(self) }
    }

    // cpp: layoutng/internal/layout_object_core_services.cc:489-499
    pub fn DebugName(&self) -> BlinkString {
        self.CheckIsNotDestroyed();
        let mut result = StringBuilder::default();
        result.Append(self.GetName());
        // `if (const Node* node = GetNode()) { result.Append(' ');
        // result.Append(node->DebugName()); }` on the real node, read under
        // the Document lease. Element::DebugName (element.cc) is the
        // DebugNodeName plus its id and class attributes; other nodes
        // print their nodeName.
        if let Some(node) = self.GetNode() {
            result.Append(" ");
            if node.IsElementNode() {
                if node.IsAnyHTMLElement() {
                    result.Append(&node.LocalName().to_ascii_uppercase());
                } else {
                    result.Append(node.LocalName());
                }
                if let Some(id) = node.FastGetAttribute("id") {
                    result.Append(" id='");
                    result.Append(id);
                    result.Append("'");
                }
                if let Some(class) = node.FastGetAttribute("class") {
                    result.Append(" class='");
                    result.Append(class);
                    result.Append("'");
                }
            } else if node.IsTextNode() {
                result.Append("#text");
            } else if node.IsDocumentNode() {
                result.Append("#document");
            }
        }
        result.ToString()
    }

    // cpp: layoutng/internal/layout_object_core_services.cc:501-505
    // LayoutObject::IsStyleGenerated (core/layout/layout_object.cc:561-568).
    // Both first-letter fragments are associated with the original text,
    // unless that text itself was generated. For other objects Blink answers
    // `!node || node->IsPseudoElement()`; the LayoutTreeBuilder decided that fact when
    // it created this object (LayoutObjectCreation::style_generated:
    // ImageContentData / generated ::marker content), so it is read from
    // the creation record instead of the node.
    pub fn IsStyleGenerated(&self) -> bool {
        self.CheckIsNotDestroyed();
        #[cfg(feature = "translation_in_progress")]
        if let Some(fragment) = unsafe {
            foundation::DynamicTo::<crate::layout_text_fragment::LayoutTextFragment>(self).as_ref()
        } {
            return fragment.AssociatedTextNode().is_none();
        }
        self.IsStyleGeneratedAtCreation()
    }

    // cpp: layoutng/internal/layout_object_core_services.cc:507-511
    pub fn ToString(&self) -> BlinkString {
        self.CheckIsNotDestroyed();
        self.DebugName()
    }

    // cpp: layoutng/internal/layout_object_core_services.cc:513-522
    pub fn OwnerNodeId(&self, _is_internal_content: bool) -> DOMNodeId {
        self.CheckIsNotDestroyed();
        // `GetNode()->GetDomNodeId()`: the real node's id, readable without
        // a Document lease.
        let Some(id) = self.DOMNodeHandle().map(|node| node.Id()) else {
            return kInvalidDOMNodeId;
        };
        if id == 0 || id > DOMNodeId::MAX as u64 {
            return kInvalidDOMNodeId;
        }
        id as DOMNodeId
    }

    // cpp: layoutng/internal/layout_object.h:351-351
    pub fn OwnerNodeIdDefault(&self) -> DOMNodeId {
        self.OwnerNodeId(false)
    }

    // cpp: layoutng/internal/layout_object_core_services.cc:525-529
    #[cfg(debug_assertions)]
    pub fn ShowLayoutTreeForThis(&self) {
        self.CheckIsNotDestroyed();
        eprintln!("{:p}:{}", self, self.DebugName());
    }
}

// cpp: layoutng/internal/layout_object_core_services.cc:531-534
impl std::fmt::Display for LayoutObject {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "{:p}:{}", self, self.DebugName())
    }
}

// Rust's orphan rule prevents implementing Display for a raw pointer.
// cpp: layoutng/internal/layout_object_core_services.cc:536-538
pub struct LayoutObjectPointerDisplay(pub *const LayoutObject);

impl std::fmt::Display for LayoutObjectPointerDisplay {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.0.is_null() {
            out.write_str("<null>")
        } else {
            write!(out, "{}", unsafe { &*self.0 })
        }
    }
}
