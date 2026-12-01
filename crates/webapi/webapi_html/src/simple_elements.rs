//! The HTML element interfaces whose bound members are content-attribute
//! reflections plus a few element-specific members (Blink core/html):
//! HTMLPreElement, HTMLHeadingElement, HTMLDivElement, HTMLLIElement,
//! HTMLMetaElement, HTMLStyleElement, HTMLScriptElement, HTMLLinkElement,
//! HTMLIFrameElement, HTMLTemplateElement and HTMLSlotElement. Plain
//! [Reflect] attributes are the generated defaults; the limited-to-known-
//! values reflections (the IDL files' dropped ReflectOnly lists) and the
//! non-reflected members are here. The iframe's browsing context and
//! sandbox token list are host members of the facade.

use dom::dom_mutation::{DOMMutation, DOMMutationType};
use dom::persistent_document::DOMNodeType;
use javascript::javascript_runtime::{HostObjectRef, HostValue};
use webapi_bindings::idl::{DOMString, IDLException, IDLResult};

use crate::anchor_element::REFERRER_POLICIES;
use crate::bindings::HTMLElementBinding;
use crate::idl::{
    AssignedNodesOptions, HTMLDivElementImpl, HTMLHeadingElementImpl, HTMLIFrameElementImpl,
    HTMLLIElementImpl, HTMLLinkElementImpl, HTMLMetaElementImpl, HTMLPreElementImpl,
    HTMLScriptElementImpl, HTMLSlotElementImpl, HTMLStyleElementImpl,
    HTMLTemplateElementImpl,
};

/// The CORS settings keywords ([ReflectOnly=("anonymous","use-credentials"),
/// ReflectEmpty="anonymous", ReflectInvalid="anonymous"] crossOrigin).
const CORS_SETTINGS: &[&str] = &["anonymous", "use-credentials"];
/// [ReflectOnly=("low", "auto", "high")] fetchPriority.
const FETCH_PRIORITIES: &[&str] = &["low", "auto", "high"];

impl HTMLElementBinding<'_> {
    pub(crate) fn CrossOrigin(&self) -> IDLResult<Option<DOMString>> {
        Ok(self.ReflectEnumerated("crossorigin", CORS_SETTINGS, None, "anonymous", Some("anonymous")))
    }
    pub(crate) fn ReferrerPolicy(&self) -> IDLResult<DOMString> {
        Ok(self
            .ReflectEnumerated("referrerpolicy", REFERRER_POLICIES, Some(""), "", None)
            .unwrap_or_default())
    }
    fn FetchPriority(&self) -> IDLResult<DOMString> {
        Ok(self
            .ReflectEnumerated("fetchpriority", FETCH_PRIORITIES, Some("auto"), "auto", None)
            .unwrap_or_default())
    }
}

impl HTMLPreElementImpl for HTMLElementBinding<'_> {}
impl HTMLHeadingElementImpl for HTMLElementBinding<'_> {}
impl HTMLDivElementImpl for HTMLElementBinding<'_> {}
impl HTMLLIElementImpl for HTMLElementBinding<'_> {}
impl HTMLMetaElementImpl for HTMLElementBinding<'_> {}
impl HTMLStyleElementImpl for HTMLElementBinding<'_> {}

impl HTMLScriptElementImpl for HTMLElementBinding<'_> {
    // cpp: html_script_element.cc:297-299 async: the async attribute (the
    // loader's force-async flag is not tracked by the DOM owner).
    fn r#async(&self) -> IDLResult<bool> {
        self.ReflectBoolean("async")
    }
    // cpp: html_script_element.cc:278-283 setAsync.
    fn setAsync(&mut self, value: bool) -> IDLResult<()> {
        self.SetReflectBoolean("async", value)
    }
    fn crossOrigin(&self) -> IDLResult<Option<DOMString>> {
        self.CrossOrigin()
    }
    fn setCrossOrigin(&mut self, value: Option<DOMString>) -> IDLResult<()> {
        self.SetReflectNullable("crossorigin", value)
    }
    // HTMLScriptElement::text: the child text content; setText runs
    // setTextContent (html_script_element.cc:247-260).
    fn text(&self) -> IDLResult<DOMString> {
        Ok(self.ChildTextContent())
    }
    fn setText(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetTextContent(value)
    }
    fn referrerPolicy(&self) -> IDLResult<Option<DOMString>> {
        self.ReferrerPolicy().map(Some)
    }
    fn setReferrerPolicy(&mut self, value: Option<DOMString>) -> IDLResult<()> {
        self.SetReflectNullable("referrerpolicy", value)
    }
    fn fetchPriority(&self) -> IDLResult<DOMString> {
        self.FetchPriority()
    }
    fn setFetchPriority(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetAttribute("fetchpriority", value)
    }
}

impl HTMLLinkElementImpl for HTMLElementBinding<'_> {
    fn crossOrigin(&self) -> IDLResult<Option<DOMString>> {
        self.CrossOrigin()
    }
    fn setCrossOrigin(&mut self, value: Option<DOMString>) -> IDLResult<()> {
        self.SetReflectNullable("crossorigin", value)
    }
    // [Reflect, ReflectOnly=("script","style","image","track","font",
    // "fetch")] as.
    fn r#as(&self) -> IDLResult<DOMString> {
        Ok(self
            .ReflectEnumerated(
                "as",
                &["script", "style", "image", "track", "font", "fetch"],
                Some(""),
                "",
                None,
            )
            .unwrap_or_default())
    }
    fn setAs(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetAttribute("as", value)
    }
    fn referrerPolicy(&self) -> IDLResult<DOMString> {
        self.ReferrerPolicy()
    }
    fn setReferrerPolicy(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetAttribute("referrerpolicy", value)
    }
    fn fetchPriority(&self) -> IDLResult<DOMString> {
        self.FetchPriority()
    }
    fn setFetchPriority(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetAttribute("fetchpriority", value)
    }
}

impl HTMLIFrameElementImpl for HTMLElementBinding<'_> {
    fn referrerPolicy(&self) -> IDLResult<DOMString> {
        self.ReferrerPolicy()
    }
    fn setReferrerPolicy(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetAttribute("referrerpolicy", value)
    }
    // [ReflectOnly=("lazy", "eager", "auto"), ReflectMissing="auto",
    // ReflectInvalid="auto"] loading.
    fn loading(&self) -> IDLResult<DOMString> {
        Ok(self
            .ReflectEnumerated("loading", &["lazy", "eager", "auto"], Some("auto"), "auto", None)
            .unwrap_or_default())
    }
    fn setLoading(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetAttribute("loading", value)
    }
}

impl HTMLTemplateElementImpl for HTMLElementBinding<'_> {
    // html_template_element.cc HTMLTemplateElement::content: the template
    // contents DocumentFragment (TemplateContentDocumentFragment), which
    // the DOM creates with the element.
    fn content(&self) -> IDLResult<HostObjectRef> {
        let contents = self
            .document
            .TemplateContents(self.index)
            .expect("template has no contents");
        Ok(self.NodeReference(contents))
    }
    // [Reflect, ReflectOnly=("open","closed")] shadowRootMode (missing and
    // invalid values read as "").
    fn shadowRootMode(&self) -> IDLResult<DOMString> {
        Ok(self
            .ReflectEnumerated("shadowrootmode", &["open", "closed"], Some(""), "", None)
            .unwrap_or_default())
    }
    fn setShadowRootMode(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetAttribute("shadowrootmode", value)
    }
}

impl HTMLSlotElementImpl for HTMLElementBinding<'_> {
    // cpp: html_slot_element.cc AssignedNodesForBinding: the assigned
    // nodes, or the flattened assigned nodes with {flatten: true}.
    fn AssignedNodesForBinding(&mut self, options: AssignedNodesOptions) -> IDLResult<Vec<HostObjectRef>> {
        Ok(self.AssignedNodes(options.flatten, false))
    }
    // AssignedElementsForBinding: their elements.
    fn AssignedElementsForBinding(&mut self, options: AssignedNodesOptions) -> IDLResult<Vec<HostObjectRef>> {
        Ok(self.AssignedNodes(options.flatten, true))
    }
    // cpp: html_slot_element.cc assign((Element or Text)... nodes): the
    // manually assigned nodes, one mutation on the DOM's slot owner.
    fn assign(&mut self, nodes: Vec<HostValue>) -> IDLResult<()> {
        let mut node_ids = Vec::with_capacity(nodes.len());
        for node in &nodes {
            let HostValue::Object(object) = node else {
                return Err(IDLException::TypeError(
                    "Failed to execute 'assign' on 'HTMLSlotElement': parameter is not of type '(Element or Text)'.".into(),
                ));
            };
            node_ids.push(object.id);
        }
        self.Mutate(DOMMutation {
            mutation_type: DOMMutationType::kAssignSlotNodes,
            target_node_id: self.receiver,
            node_ids,
            ..Default::default()
        })
    }
}

impl HTMLElementBinding<'_> {
    fn AssignedNodes(&self, flatten: bool, elements: bool) -> Vec<HostObjectRef> {
        let nodes = if flatten {
            self.document.FlattenedAssignedNodes(self.index)
        } else {
            self.document.AssignedNodes(self.index)
        };
        nodes
            .into_iter()
            .filter(|&node| !elements || self.document.Node(node).Type() == DOMNodeType::kElement)
            .map(|node| self.NodeReference(node))
            .collect()
    }
}
