//! Native identity and property access for installed ordinary IDL descriptors.
//!
//! Blink: bindings/scripts/bind_gen/interface.py (member location/receiver),
//! platform/bindings/idl_member_installer.cc (SetAccessorProperty/signature),
//! core/dom/{node,element,character_data}.idl and core/html/forms/*.idl.
//! The JavaScript engine owns property resolution; the DOM remains the only
//! owner of node identity, attributes, control state and typed mutations.
use super::*;

impl DOMJavaScriptBindings {
    // IDLMemberInstaller::InstallAttribute installs an actual native accessor
    // on the ordinary prototype. The runtime owns/traces captures; the DOM
    // callback retains declaring-interface validation and property semantics.
    pub(crate) fn PrepareGetter(arguments: &[HostValue]) -> HostContinuation {
        let [HostValue::String(interface), HostValue::String(member), HostValue::Boolean(lenient), ..] =
            arguments
        else {
            return Box::new(|_| Self::type_error("Invalid native getter definition"));
        };
        let binding = HostFunctionBinding {
            name: format!("get {member}"),
            length: 0,
            callback: HostMethodRef {
                receiver: 0,
                name: "__domAttributeGetter".into(),
            },
            data: vec![
                HostValue::String(interface.clone()),
                HostValue::String(member.clone()),
                HostValue::Boolean(*lenient),
            ],
        };
        Box::new(move |runtime| runtime.CreateHostFunction(&binding))
    }

    pub(super) fn AttributeGetter(&mut self, arguments: &[HostValue]) -> HostResult {
        let [receiver, HostValue::String(interface), HostValue::String(member), HostValue::Boolean(lenient), ..] =
            arguments
        else {
            return Self::type_error("Invalid native attribute invocation");
        };
        let receiver = match receiver {
            HostValue::Object(object) if self.ImplementsDOMInterface(object.id, interface) => {
                object.id
            }
            _ if *lenient => return HostResult::default(),
            _ => return Self::type_error("Illegal invocation"),
        };
        // Attributes of the generated CSS interfaces (`css_wrappers`), then
        // of the generated events-area interfaces.
        let result = match self.DispatchCSS(receiver, IDLOperation::Get, member, &[]) {
            Some(result) => result,
            None => match self.DispatchEventsMember(receiver, IDLOperation::Get, member, &[]) {
                Some(result) => result,
                None => self.get(receiver, member),
            },
        };
        if result.handled {
            result
        } else {
            Self::type_error("Native attribute is not implemented")
        }
    }

    pub(super) fn UsesOrdinaryNodeProperties(&self, receiver: HostObjectId) -> bool {
        // Prototype registration marks the installed public binding surface.
        // Preserve the raw host protocol for embedders before bootstrap only.
        self.prototypes.contains_key("Node") && self.node(receiver).is_some()
    }

    pub(super) fn ImplementsDOMInterface(&self, receiver: HostObjectId, interface: &str) -> bool {
        // EventTarget and the Event family (`webapi_events::bindings`).
        if GeneratedBindings().Area(interface) == Some(IDLArea::Events) {
            return webapi_events::bindings::Implements(interface, self, receiver);
        }
        // AbortController / AbortSignal and Trusted Types
        // (`webapi_fetch::bindings`): the native object's interface.
        if GeneratedBindings().Area(interface) == Some(IDLArea::Fetch) {
            return self.FetchImplements(receiver, interface);
        }
        // The Window's History (webapi_window history.idl).
        if interface == "History" {
            return self.HistoryImplements(receiver);
        }
        // The Window's MediaQueryLists (webapi_window media_query_list.idl).
        if interface == "MediaQueryList" {
            return self.MediaQueryListImplements(receiver);
        }
        if let Some(implements) = self.CSSImplements(receiver, interface) {
            return implements;
        }
        if webapi_dom::bindings::IsRangeInterface(interface) {
            return self.IsNativeRange(receiver);
        }
        // WebGL context receivers and WebGL object arguments
        // (`webapi_webgl::bindings`).
        if let Some(implements) =
            webapi_webgl::bindings::Implements(&self.webgl_contexts, receiver, interface)
        {
            return implements;
        }
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        let Some(index) = document.FindNodeById(receiver) else {
            return false;
        };
        if GeneratedInterfaces().Interface(interface).is_some() {
            return NodeImplements(interface, document, index);
        }
        let node = document.Node(index);
        match interface {
            "Node" => true,
            "Element" => node.Type() == DOMNodeType::kElement,
            "HTMLElement" => {
                node.Type() == DOMNodeType::kElement && node.Namespace() == DOMNamespace::kHTML
            }
            "SVGElement" => {
                node.Type() == DOMNodeType::kElement && node.Namespace() == DOMNamespace::kSVG
            }
            "MathMLElement" => {
                node.Type() == DOMNodeType::kElement && node.Namespace() == DOMNamespace::kMathML
            }
            "Document" => node.Type() == DOMNodeType::kDocument,
            "DocumentFragment" => node.Type() == DOMNodeType::kDocumentFragment,
            "ShadowRoot" => document.ShadowHost(index).is_some(),
            "CharacterData" => is_character_data(node.Type()),
            "ProcessingInstruction" => node.Type() == DOMNodeType::kProcessingInstruction,
            "HTMLInputElement" => node.IsHTMLElement("input"),
            "HTMLFormElement" => node.IsHTMLElement("form"),
            "HTMLTextAreaElement" => node.IsHTMLElement("textarea"),
            "HTMLSelectElement" => node.IsHTMLElement("select"),
            "HTMLOptionElement" => node.IsHTMLElement("option"),
            "HTMLImageElement" => node.IsHTMLElement("img"),
            "HTMLTemplateElement" => node.IsHTMLElement("template"),
            "HTMLDivElement" => node.IsHTMLElement("div"),
            "HTMLLIElement" => node.IsHTMLElement("li"),
            "HTMLPreElement" => {
                matches!(node.Name(), "pre" | "listing" | "xmp") && node.IsHTMLElement(node.Name())
            }
            _ => false,
        }
    }

    pub(super) fn AttributeCall(
        &mut self,
        receiver: HostObjectId,
        operation: &str,
        arguments: &[HostValue],
    ) -> HostResult {
        if operation == "__domHasInterface" {
            let implements = match arguments {
                [value, HostValue::String(interface), ..] => self
                    .LocalHostObject(value)
                    .is_some_and(|id| self.ImplementsDOMInterface(id, interface)),
                _ => false,
            };
            return Self::value(HostValue::Boolean(implements));
        }
        let [HostValue::String(interface), HostValue::String(member), rest @ ..] = arguments else {
            return Self::type_error("Invalid native attribute invocation");
        };
        if !self.ImplementsDOMInterface(receiver, interface) {
            return Self::type_error("Illegal invocation");
        }
        // Setters of the generated events-area interfaces
        // (Event.returnValue / cancelBubble).
        if GeneratedBindings().Area(interface) == Some(IDLArea::Events) {
            let member = member.clone();
            return self
                .DispatchEventsMember(receiver, IDLOperation::Set, &member, rest)
                .unwrap_or_else(|| Self::type_error("Native attribute is not implemented"));
        }
        // No second state owner and no fallback after a selected native member:
        // use the existing getter/typed setter and preserve its exception.
        let result = self.set(receiver, member, rest);
        if result.handled {
            result
        } else {
            Self::type_error("Native attribute is not implemented")
        }
    }
}
