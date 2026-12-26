//! Element reflection uses the original element/tree-scope owners.
//! Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! Source: element.cc:548-563,1367-1418,1434-1525.
use super::{DOMAttribute, DOMNodeClass, DOMNodeType, PersistentDocument};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HTMLElementCommandClass {
    Element,
    HTMLElement,
    Input,
    Select,
    Details,
    Dialog,
    Media,
}
pub struct ContextMenuAutofillDOMFacts {
    pub control_class: Option<super::DOMFormControlClass>,
    pub field_id: u64,
    pub owning_form_id: Option<u64>,
    pub has_been_password: bool,
    pub root_editable_id: Option<u64>,
    pub root_is_contenteditable: bool,
    pub is_form: bool,
    pub is_form_control: bool,
}

impl PersistentDocument {
    pub fn ContextMenuIsHTMLAnchor(&self, node: usize) -> bool {
        matches!(
            self.arena[node].class,
            DOMNodeClass::HTMLAnchorElement { .. }
        )
    }
    pub fn ContextMenuIsSVGAnchor(&self, node: usize) -> bool {
        matches!(self.arena[node].class, DOMNodeClass::SVGAElement { .. })
    }
    pub fn AnchorLinkRelations(&self, node: usize) -> Option<u32> {
        self.arena[node].class.AnchorLinkRelations()
    }
    pub(super) fn AnchorRelAttributeChanged(&mut self, node: usize, name: &str, namespace: &str) {
        if name != "rel"
            || !namespace.is_empty()
            || self.arena[node].class.AnchorLinkRelations().is_none()
        {
            return;
        }
        let value = self.arena[node]
            .attributes
            .iter()
            .find(|a| a.namespace_uri.is_empty() && a.local_name == "rel")
            .map_or("", |a| a.value.as_str());
        let parsed = dom_values::anchor_element_utils::ParseRelAttribute(value);
        *self.arena[node]
            .class
            .AnchorLinkRelationsMut()
            .expect("source native anchor") = parsed;
    }
    pub fn ContextMenuAutofillDOMFacts(&self, node: usize) -> ContextMenuAutofillDOMFacts {
        let class = self
            .FormControlClass(node)
            .filter(|kind| *kind != super::DOMFormControlClass::Object);
        let root = dom_values::editable::RootEditableElement(
            &super::DOMEditableFacts(self),
            self.Node(node).Id(),
            dom_values::editable::EditableFeatures::default(),
        )
        .and_then(|id| self.FindNodeById(id))
        .filter(|&root| self.Node(root).Namespace() == super::DOMNamespace::kHTML);
        let root_is_contenteditable = root.is_some_and(|root| {
            self.arena[root]
                .attributes
                .iter()
                .find(|a| a.namespace_uri.is_empty() && a.local_name == "contenteditable")
                .is_some_and(|a| {
                    a.value.is_empty()
                        || a.value.eq_ignore_ascii_case("true")
                        || a.value.eq_ignore_ascii_case("plaintext-only")
                })
        });
        ContextMenuAutofillDOMFacts {
            control_class: class,
            field_id: self.Node(node).Id(),
            owning_form_id: class
                .and_then(|_| self.FormOwner(node))
                .map(|form| self.Node(form).Id()),
            has_been_password: self.arena[node].class.IsHTMLInputElement()
                && self.InputHasBeenPasswordField(node),
            root_editable_id: root.map(|root| self.Node(root).Id()),
            root_is_contenteditable,
            is_form: matches!(self.arena[node].class, DOMNodeClass::HTMLFormElement),
            is_form_control: class.is_some(),
        }
    }
    pub fn ContextMenuIsSupportedAnchor(&self, node: usize) -> bool {
        matches!(
            self.arena[node].class,
            DOMNodeClass::HTMLAnchorElement { .. }
                | DOMNodeClass::SVGAElement { .. }
                | DOMNodeClass::MathMLAnchorElement { .. }
        )
    }
    pub fn ContextMenuIsCanvasElement(&self, node: usize) -> bool {
        matches!(self.arena[node].class, DOMNodeClass::HTMLCanvasElement)
    }
    pub fn ContextMenuIsPluginElement(&self, node: usize) -> bool {
        matches!(
            self.arena[node].class,
            DOMNodeClass::HTMLObjectElement(_) | DOMNodeClass::HTMLPlugInElement
        )
    }
    // Source: node.cc:3018-3033. This uses FlatTreeTraversal, including slot
    // assignment, and excludes the source HTMLImageElement link virtual.
    pub fn EnclosingLinkEventParentOrSelf(&self, node: usize) -> Option<usize> {
        let mut current = Some(node);
        while let Some(node) = current {
            if self.IsLinkForEditing(node)
                && !matches!(self.arena[node].class, DOMNodeClass::HTMLImageElement)
            {
                return Some(node);
            }
            current = self.FlatTreeParent(node);
        }
        None
    }
    /// Dynamic class projection, selected once at DOM allocation.
    pub fn HTMLElementCommandClass(&self, node: usize) -> HTMLElementCommandClass {
        use HTMLElementCommandClass as C;
        match self.arena[node].class {
            DOMNodeClass::HTMLInputElement | DOMNodeClass::MediaControlInput { .. } => C::Input,
            DOMNodeClass::HTMLSelectElement(_) => C::Select,
            DOMNodeClass::HTMLDetailsElement(_) => C::Details,
            DOMNodeClass::HTMLDialogElement => C::Dialog,
            DOMNodeClass::HTMLMediaElement { .. } => C::Media,
            _ if self.arena[node].Namespace() == super::DOMNamespace::kHTML => C::HTMLElement,
            _ => C::Element,
        }
    }
    pub fn IsInTreeScope(&self, node: usize) -> bool {
        self.RegisteredTreeScope(node).is_some()
    }
    fn ElementIsDescendantOfShadowIncludingAncestor(
        &self,
        element: usize,
        candidate: usize,
    ) -> bool {
        // Source: element.cc:548-563. Node::TreeRoot (the topmost inclusive
        // ancestor), not the TreeScope: a detached element still belongs to
        // its Document's TreeScope but is not in its tree.
        let candidate_root = self.TreeRoot(candidate);
        let mut element_root = self.TreeRoot(element);
        loop {
            if candidate_root == element_root {
                return true;
            }
            let Some(host) = self.ShadowHost(element_root) else {
                return false;
            };
            element_root = self.TreeRoot(host);
        }
    }
    pub fn SetElementAttribute(&mut self, element: usize, name: &str, target: Option<usize>) {
        assert_eq!(self.Node(element).Type(), DOMNodeType::kElement);
        if let Some(target) = target {
            assert_eq!(self.Node(target).Type(), DOMNodeType::kElement);
            self.SetAttribute(
                element,
                DOMAttribute {
                    local_name: name.into(),
                    value: String::new(),
                    ..DOMAttribute::default()
                },
            );
            self.explicitly_set_element_attributes
                .insert((element, name.into()), vec![target]);
        } else {
            self.explicitly_set_element_attributes
                .remove(&(element, name.into()));
            self.RemoveAttribute(element, name, "");
        }
    }
    // Source: element.cc:1351-1365 (GetExplicitlySetElementsForAttr): an
    // empty explicitly set list counts as none.
    fn ExplicitlySetElementsForAttr(&self, element: usize, name: &str) -> Option<&[usize]> {
        self.explicitly_set_element_attributes
            .get(&(element, name.into()))
            .map(Vec::as_slice)
            .filter(|elements| !elements.is_empty())
    }
    fn ContentAttribute(&self, element: usize, name: &str) -> Option<&str> {
        self.Node(element)
            .attributes
            .iter()
            .find(|attribute| attribute.namespace_uri.is_empty() && attribute.local_name == name)
            .map(|attribute| attribute.value.as_str())
    }
    pub fn GetElementAttribute(&self, element: usize, name: &str) -> Option<usize> {
        if let Some(elements) = self.ExplicitlySetElementsForAttr(element, name) {
            let target = elements[0];
            return self
                .ElementIsDescendantOfShadowIncludingAncestor(element, target)
                .then_some(target);
        }
        let id = self.ContentAttribute(element, name)?;
        self.getElementByIdIncludingDisconnected(element, id)
    }
    // Source: element.cc:1593-1607 (GetAttrAssociatedElements): the
    // explicitly set attr-elements still in a shadow-including ancestor
    // scope, else the elements named by the content attribute's ASCII
    // whitespace-separated ids (aria-labelledby falling back to the
    // aria-labeledby spelling); None when that content attribute is absent.
    pub fn GetAttrAssociatedElements(&self, element: usize, name: &str) -> Option<Vec<usize>> {
        if let Some(elements) = self.ExplicitlySetElementsForAttr(element, name) {
            return Some(
                elements
                    .iter()
                    .copied()
                    .filter(|&candidate| {
                        self.ElementIsDescendantOfShadowIncludingAncestor(element, candidate)
                    })
                    .collect(),
            );
        }
        let mut attr = name;
        if attr == "aria-labelledby"
            && self.ContentAttribute(element, "aria-labeledby").is_some()
            && self.ContentAttribute(element, "aria-labelledby").is_none()
        {
            attr = "aria-labeledby";
        }
        let value = self.ContentAttribute(element, attr)?;
        Some(
            value
                .split(|c: char| c.is_ascii_whitespace())
                .filter(|id| !id.is_empty())
                .filter_map(|id| self.getElementByIdIncludingDisconnected(element, id))
                .collect(),
        )
    }
    // Source: element.cc:1651-1706 (SetElementArrayAttribute) for a non-null
    // value: setAttribute(name, g_empty_atom), then the given elements as the
    // explicitly set attr-elements (after the content attribute change, which
    // clears them through SynchronizeContentAttributeAndElementReference).
    // A null value is Element::removeAttribute, which clears them as well.
    pub fn SetElementArrayAttribute(&mut self, element: usize, name: &str, targets: &[usize]) {
        assert_eq!(self.Node(element).Type(), DOMNodeType::kElement);
        self.SetAttribute(
            element,
            DOMAttribute {
                local_name: name.into(),
                value: String::new(),
                ..DOMAttribute::default()
            },
        );
        // GCedHeapLinkedHashSet: insertion order, each element once.
        let mut stored = Vec::with_capacity(targets.len());
        for &target in targets {
            assert_eq!(self.Node(target).Type(), DOMNodeType::kElement);
            if !stored.contains(&target) {
                stored.push(target);
            }
        }
        self.explicitly_set_element_attributes
            .insert((element, name.into()), stored);
    }
    // Source: element.cc:1462-1488 (getElementByIdIncludingDisconnected).
    fn getElementByIdIncludingDisconnected(&self, element: usize, id: &str) -> Option<usize> {
        if id.is_empty() {
            return None;
        }
        if self.IsConnectedToDocument(element) {
            return self.FindElementByIdInTreeScope(element, id);
        }
        // Source permits disconnected roots. The tree-ordered ID map indexes
        // connected elements, so use its required ElementTraversal fallback.
        fn find(document: &PersistentDocument, root: usize, id: &str) -> Option<usize> {
            for &child in document.Node(root).Children() {
                let node = document.Node(child);
                if node.Type() == DOMNodeType::kElement
                    && node
                        .attributes
                        .iter()
                        .find(|a| a.namespace_uri.is_empty() && a.local_name == "id")
                        .is_some_and(|a| a.value == id)
                {
                    return Some(child);
                }
                if let Some(found) = find(document, child, id) {
                    return Some(found);
                }
            }
            None
        }
        // element.cc:1480: ElementTraversal::DescendantsOf(element.TreeRoot()).
        find(self, self.TreeRoot(element), id)
    }
    pub fn GetShadowReferenceTargetOrSelf(&self, element: usize) -> Option<usize> {
        if !self.ShadowRootReferenceTargetEnabled() {
            return Some(element);
        }
        let Some(root) = self.ShadowRoot(element) else {
            return Some(element);
        };
        let Some(id) = self.ShadowReferenceTarget(root) else {
            return Some(element);
        };
        let target = self.FindElementByIdInTreeScope(root, id)?;
        self.GetShadowReferenceTargetOrSelf(target)
    }
    pub fn GetElementAttributeResolvingReferenceTarget(
        &self,
        element: usize,
        name: &str,
    ) -> Option<usize> {
        self.GetShadowReferenceTargetOrSelf(self.GetElementAttribute(element, name)?)
    }
}
