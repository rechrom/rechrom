//! TreeScope's hit-test projections (core/dom/tree_scope.cc at
//! 6c1d401fcca5e1b0030563a90c2f2bba168e0c15): the element a hit node
//! exposes to the calling TreeScope (ElementForHitTest, 284-302) and the
//! element list of a list-based hit (ElementsFromHitTestResult, 382-420).
//! The hit test itself (LayoutView::HitTest) is Interaction's; these read
//! only the DOM tree and its TreeScopes.
use super::*;

impl PersistentDocument {
    /// PseudoElement::UltimateOriginatingElement (pseudo_element.cc): the
    /// first originating element that is not itself a pseudo-element.
    fn HitTestUltimateOriginatingElement(&self, mut element: usize) -> usize {
        while let Some(facts) = self.PseudoElementFacts(element) {
            element = facts.originating_element;
        }
        element
    }

    /// TreeScope::ElementForHitTest(node, kWebExposed), tree_scope.cc:
    /// 284-302, for the TreeScope rooted at `scope_root` (a Document or a
    /// ShadowRoot): a Text or pseudo-element hit exposes its parent (or
    /// shadow host) element, a pseudo-element its ultimate originating
    /// element, and the element is retargeted into the scope
    /// (TreeScope::Retarget, tree_scope.cc:662-696). `None` for a Document
    /// hit or no element.
    pub fn TreeScopeElementForHitTest(&self, scope_root: usize, node: usize) -> Option<usize> {
        let value = self.Node(node);
        let element = match value.Type() {
            DOMNodeType::kDocument => return None,
            // A pseudo-element's parent is its originating element.
            _ if self.PseudoElementFacts(node).is_some() => {
                Some(self.HitTestUltimateOriginatingElement(node))
            }
            DOMNodeType::kText => self
                .ParentOrShadowHostElement(node)
                .map(|element| self.HitTestUltimateOriginatingElement(element)),
            DOMNodeType::kElement => Some(node),
            _ => None,
        }?;
        Some(self.RetargetEventSource(element, scope_root))
    }

    /// ShouldAcceptNonElementNode, tree_scope.cc:382-394: a non-element hit
    /// counts when its parent is a slot (the hit test may not return the
    /// slot itself) or an SVG text content element (which has no
    /// background to hit).
    fn ShouldAcceptNonElementHitNode(&self, node: usize) -> bool {
        let Some(parent) = self.Node(node).Parent() else {
            return false;
        };
        let parent = self.Node(parent);
        parent.IsHTMLElement("slot")
            || ["text", "tspan", "textPath"]
                .iter()
                .any(|name| parent.IsElement(name, DOMNamespace::kSVG))
    }

    /// TreeScope::ElementsFromHitTestResult, tree_scope.cc:396-420: the
    /// list-based hit nodes `nodes` (in the result's order) as the scope's
    /// elements, consecutive duplicates pruned, ending with the Document's
    /// documentElement.
    pub fn TreeScopeElementsFromHitTestResult(&self, scope_root: usize, nodes: &[usize]) -> Vec<usize> {
        let mut elements = Vec::new();
        let mut last = None;
        for &node in nodes {
            if self.Node(node).Type() != DOMNodeType::kElement
                && !self.ShouldAcceptNonElementHitNode(node)
            {
                continue;
            }
            let element = self.TreeScopeElementForHitTest(scope_root, node);
            // Prune duplicate entries: a pseudo ::before content above its
            // parent node yields a single entry.
            if element == last {
                continue;
            }
            if let Some(element) = element {
                elements.push(element);
                last = Some(element);
            }
        }
        let document = self.FindNodeById(self.NodeDocumentHandle(scope_root).Id());
        if let Some(document_element) = document.and_then(|document| self.DocumentElementOf(document)) {
            if elements.last() != Some(&document_element) {
                elements.push(document_element);
            }
        }
        elements
    }
}
