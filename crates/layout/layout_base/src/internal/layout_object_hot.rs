#![allow(non_snake_case)]

use layout_style::style::computed_style::ComputedStyle;
use layout_style::style::computed_style_constants::PseudoId;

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
        // `if (auto* element = DynamicTo<Element>(GetNode())) return
        // StyleRef().CanMatchSizeContainerQueries(*element);` on the real
        // element, with ComputedStyle::CanMatchSizeContainerQueries
        // (computed_style.cc:2870-2874) inlined:
        // `IsContainerForSizeContainerQueries() && (!element.IsSVGElement()
        // || To<SVGElement>(element).IsOutermostSVGSVGElement())`.
        let Some(element) = self.GetNode().filter(|node| node.IsElementNode()) else {
            return false;
        };
        self.StyleRef().IsContainerForSizeContainerQueries()
            && (!element.IsSVGElement() || IsOutermostSVGSVGElement(element))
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
            && self.GetNode().is_some_and(|node| node.IsHTMLElement("legend"))
    }

    // cpp: layoutng/internal/layout_object_hot.cc:199-202
    pub fn IsCanvasLayoutSubtreeContainer(&self) -> bool {
        // The real element's used canvas transform (Element::
        // GetUsedCanvasTransform, element_rare_data_vector.h) under the
        // Document lease.
        self.GetNode().is_some_and(|element| {
            element.IsElementNode()
                && element
                    .GetDocument()
                    .UsedCanvasTransformForLayout(element.Index())
                    .is_some()
        })
    }
}

// SVGElement::IsOutermostSVGSVGElement (core/svg/svg_element.cc:116-140)
// on the real element.
fn IsOutermostSVGSVGElement(element: dom_node::LiveNode<'_>) -> bool {
    if !element.HasTagName(dom_node::DOMNamespace::kSVG, "svg") {
        return false;
    }
    let Some(parent) = element.parentNode() else {
        return true;
    };
    if parent.HasTagName(dom_node::DOMNamespace::kSVG, "foreignObject") {
        return true;
    }
    // A use-shadow-tree <svg> (the replacement for a <symbol> or a cloned
    // <svg>) is always an inner <svg>.
    if element.IsInShadowTree()
        && element
            .ParentOrShadowHostElement()
            .is_some_and(|host| host.IsSVGElement())
    {
        return false;
    }
    !parent.IsSVGElement()
}
