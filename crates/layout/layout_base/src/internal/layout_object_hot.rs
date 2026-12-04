#![allow(non_snake_case)]

use foundation::DynamicTo;
use layout_style::style::computed_style::ComputedStyle;
use layout_style::style::computed_style_constants::PseudoId;

use super::layout_node_metadata::Element;
use super::layout_object::LayoutObject;

mod layout_invalidation_layout_object_hot_invalidation;

impl LayoutObject {
    // cpp: layoutng/internal/layout_object_hot.cc:130-143
    pub fn FirstLineStyleRef(&self) -> &ComputedStyle {
        self.CheckIsNotDestroyed();
        if self.HasFirstLineStylesForLayout() {
            let style = self.AttachedFirstLineStyle();
            if !style.is_null() {
                return unsafe { &*style };
            }
            let parent = self.Parent();
            if self.IsAnonymous() {
                // An anonymous wrapper reads the first-line style of the
                // element it was created for.
                let mut owner = parent;
                while let Some(current) = unsafe { owner.as_ref() } {
                    if !current.IsAnonymous() {
                        let style = current.AttachedFirstLineStyle();
                        if !style.is_null() {
                            return unsafe { &*style };
                        }
                        break;
                    }
                    owner = current.Parent();
                }
            } else if self.IsText() && !parent.is_null() {
                return unsafe { &*parent }.FirstLineStyleRef();
            }
        }
        self.StyleRef()
    }

    // cpp: layoutng/internal/layout_object_hot.cc:167-172
    pub fn CanMatchSizeContainerQueries(&self) -> bool {
        self.CheckIsNotDestroyed();
        let element = DynamicTo::<Element>(self.GetNode());
        if !element.is_null() {
            // The style crate's Element forward type is the same source node
            // boundary, pending cross-crate type reconciliation.
            return self.StyleRef().CanMatchSizeContainerQueries(unsafe {
                &*(element as *const layout_style::style::forward::Element)
            });
        }
        false
    }

    // cpp: layoutng/internal/layout_object_hot.cc:174-177
    pub fn IsPseudoElement(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.StyleRef().StyleType() != PseudoId::kPseudoIdNone
    }

    // cpp: layoutng/internal/layout_object_hot.cc:179-182
    pub fn IsOverscrollAreaParent(&self) -> bool {
        self.CheckIsNotDestroyed();
        self.StyleRef().StyleType() == PseudoId::kPseudoIdOverscrollAreaParent
    }

    // cpp: layoutng/internal/layout_object_hot.cc:184-189
    pub fn IsRenderedLegendCandidate(&self) -> bool {
        self.CheckIsNotDestroyed();
        // `IsA<HTMLLegendElement>(GetNode())` on the real node.
        !self.IsOutOfFlowPositioned()
            && !self.StyleRef().IsFloating()
            && self.GetDOMNode().is_some_and(|node| node.IsHTMLElement("legend"))
    }

    // cpp: layoutng/internal/layout_object_hot.cc:199-202
    pub fn IsCanvasLayoutSubtreeContainer(&self) -> bool {
        // The real element's used canvas transform (Element::
        // GetUsedCanvasTransform, element_rare_data_vector.h) under the
        // Document lease.
        self.GetDOMNode().is_some_and(|element| {
            element.IsElementNode()
                && element
                    .GetDocument()
                    .UsedCanvasTransformForLayout(element.Index())
                    .is_some()
        })
    }
}
