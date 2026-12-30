//! XPathEvaluator, XPathExpression and XPathResult (idl/xpath_evaluator.idl,
//! xpath_expression.idl, xpath_result.idl, xpath_ns_resolver.idl) and
//! Document's XPathEvaluatorBase members (document_xpath_evaluator.idl):
//! Blink core/xml xpath_evaluator.cc, xpath_expression.cc, xpath_result.cc
//! and document_xpath_evaluator.cc at 6c1d401fcca5 over the DOM-side engine
//! `dom::xpath`.
//!
//! Their native owners live in the facade's wrapper store. Parsing calls the
//! author's XPathNSResolver (V8XPathNSResolver::lookupNamespaceURI), so
//! XPathEvaluator's members and Document's createExpression /
//! createNSResolver / evaluate run as a continuation in the current script
//! invocation with no Document borrow held while the resolver runs
//! (`platform_objects::DOMArea::PrepareXPathMember`). Document's members are
//! DocumentXPathEvaluator's: the generated XPathEvaluator dispatch with the
//! Document as receiver. An XPathResult's Attr nodes are the element's one
//! Attr nodes (`named_node_map::AttrNodes`).

pub const AVAILABLE: bool = match option_env!("RECHROM_WEB_XPATH") {
    Some(value) => match value.as_bytes() {
        b"0" => false,
        b"1" => true,
        _ => panic!("RECHROM_WEB_XPATH must be 0 or 1"),
    },
    None => true,
};

use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;

use dom::persistent_document::DOMAttribute;
use dom::xpath::xpath_parser::NamespaceResolver;
use dom::xpath::{
    XPathContextNode, XPathException, XPathExceptionCode, XPathExpression, XPathResult,
    XPathResultNode,
};
use dom::DOM;
use javascript::javascript_runtime::{
    HostObjectRef, HostResult, HostValue, JavaScriptFunction, JavaScriptHostRuntime,
};
use webapi_bindings::idl::{DOMString, IDLException, IDLOperation, IDLResult};

use crate::idl::*;
use crate::named_node_map::{AttrNodes, AttrOwner};
use crate::wrappers::{DOMWrapperStore, NativeOf};

/// The interfaces of this module.
pub const XPATH_INTERFACES: &[&str] = &["XPathEvaluator", "XPathExpression", "XPathResult"];

/// Document's members of document_xpath_evaluator.idl (host members of the
/// generated Document).
pub const DOCUMENT_XPATH_MEMBERS: &[&str] = &["createExpression", "createNSResolver", "evaluate"];

/// XPathEvaluator (xpath_evaluator.h) has no state.
pub struct XPathEvaluatorOwner;

/// XPathExpression (xpath_expression.h): its parsed top expression.
pub struct XPathExpressionOwner(XPathExpression);

/// XPathResult (xpath_result.h), with the Attr wrapper's native of a
/// detached context Attr (`XPathResultNode::ContextAttribute`).
pub struct XPathResultOwner {
    result: RefCell<XPathResult>,
    context_attr: Option<Rc<dyn Any>>,
}

/// An XPathException as the generated member throws it.
fn Exception(exception: XPathException) -> IDLException {
    match exception.code {
        XPathExceptionCode::kTypeError => IDLException::TypeError(exception.message),
        code => IDLException::DOM(code.Name(), exception.message),
    }
}

/// A converted Node argument as an XPath context node: a node of the arena,
/// or an Attr wrapper (attached: its element and attribute index; detached:
/// its name and standalone value, with its native for the result).
enum ContextNode {
    Node(usize),
    Attribute { element: usize, index: usize },
    Standalone(DOMAttribute, Rc<dyn Any>),
}

fn ContextNodeOf(document: &dom::Document, store: &dyn DOMWrapperStore, node: HostObjectRef) -> IDLResult<ContextNode> {
    if let Ok(attr) = NativeOf::<AttrOwner>(store, node.id) {
        let attached = attr.OwnerElement().and_then(|element| {
            let element = document.FindNodeById(element)?;
            let index = document
                .Node(element)
                .Attributes()
                .iter()
                .position(|attribute| attr.Names(attribute))?;
            Some(ContextNode::Attribute { element, index })
        });
        return Ok(attached.unwrap_or_else(|| {
            let attribute = attr.StandaloneAttribute();
            let native: Rc<dyn Any> = attr;
            ContextNode::Standalone(attribute, native)
        }));
    }
    document
        .FindNodeById(node.id)
        .map(ContextNode::Node)
        .ok_or_else(|| IDLException::TypeError("parameter 1 is not of type 'Node'.".into()))
}

impl ContextNode {
    fn AsXPath(&self) -> XPathContextNode<'_> {
        match self {
            Self::Node(index) => XPathContextNode::Node(*index),
            Self::Attribute { element, index } => XPathContextNode::Attribute {
                element: *element,
                index: *index,
            },
            Self::Standalone(attribute, _) => XPathContextNode::StandaloneAttribute(attribute),
        }
    }

    fn Native(&self) -> Option<Rc<dyn Any>> {
        match self {
            Self::Standalone(_, attr) => Some(attr.clone()),
            _ => None,
        }
    }
}

/// XPathExpression::evaluate over the live Document owner: a new
/// XPathResult wrapper.
fn EvaluateExpression(
    owner: &RefCell<DOM>,
    store: &dyn DOMWrapperStore,
    expression: &XPathExpression,
    context_node: HostObjectRef,
    r#type: u16,
) -> IDLResult<HostObjectRef> {
    let (result, context_attr) = {
        let owner = owner.borrow();
        let document = owner.GetDocument();
        let context = ContextNodeOf(document, store, context_node)?;
        let result = expression
            .evaluate(document, context.AsXPath(), r#type)
            .map_err(Exception)?;
        (result, context.Native())
    };
    Ok(store.Wrap(
        "XPathResult",
        Rc::new(XPathResultOwner {
            result: RefCell::new(result),
            context_attr,
        }),
    ))
}

/// The verbose TryCatch around the resolver call: report the exception.
fn ReportScriptException(runtime: &mut dyn JavaScriptHostRuntime, result: HostResult) {
    if let Some(thrown) = result.thrown {
        let _ = runtime.ReportException(&thrown);
    } else if let Some(exception) = result.exception {
        let error = runtime.NewError(exception.kind, &exception.message);
        let _ = runtime.ReportException(&error);
    }
}

/// V8XPathNSResolver::lookupNamespaceURI in the current script invocation:
/// the URI, or `None` for null or an exception (which Blink's verbose
/// TryCatch reports to the console).
fn LookupNamespaceURI(
    runtime: &mut dyn JavaScriptHostRuntime,
    resolver: &JavaScriptFunction,
    prefix: &str,
) -> Option<String> {
    let result = runtime.CallValue(
        &HostValue::JavaScriptFunction(resolver.clone()),
        &HostValue::Undefined(Default::default()),
        &[HostValue::String(prefix.to_owned())],
    );
    if result.thrown.is_some() || result.exception.is_some() {
        ReportScriptException(runtime, result);
        return None;
    }
    // NativeValueTraits<IDLNullable<IDLString>>: null and undefined are
    // the null string; anything else is ToString'd.
    match result.value {
        HostValue::Null(_) | HostValue::Undefined(_) => None,
        HostValue::String(text) => Some(text),
        HostValue::String16(units) => Some(String::from_utf16_lossy(&units)),
        value => {
            let converted = runtime.ToString(&value);
            if converted.thrown.is_some() || converted.exception.is_some() {
                ReportScriptException(runtime, converted);
                return None;
            }
            match converted.value {
                HostValue::String(text) => Some(text),
                HostValue::String16(units) => Some(String::from_utf16_lossy(&units)),
                _ => None,
            }
        }
    }
}

/// One generated XPathEvaluator member, or one of Document's
/// document_xpath_evaluator.idl members (`document_receiver`: Blink's
/// DocumentXPathEvaluator supplement forwards to its XPathEvaluator).
pub struct XPathEvaluatorBinding<'a> {
    pub owner: &'a RefCell<DOM>,
    pub store: &'a dyn DOMWrapperStore,
    pub receiver: u64,
    pub document_receiver: bool,
    /// The current script invocation (the namespace resolver's), absent for
    /// the constructor.
    pub runtime: Option<&'a mut dyn JavaScriptHostRuntime>,
}

impl XPathEvaluatorBinding<'_> {
    fn CheckReceiver(&self) -> IDLResult<()> {
        if self.document_receiver {
            return Ok(());
        }
        NativeOf::<XPathEvaluatorOwner>(self.store, self.receiver).map(|_| ())
    }

    // cpp: xpath_expression.cc XPathExpression::CreateExpression. The
    // resolver runs with no Document borrow held.
    fn CreateExpression(&mut self, expression: &str, resolver: Option<JavaScriptFunction>) -> IDLResult<XPathExpression> {
        let runtime = self.runtime.as_deref_mut();
        let parsed = match (resolver, runtime) {
            (Some(resolver), Some(runtime)) => {
                let mut lookup = |prefix: &str| -> Option<String> {
                    LookupNamespaceURI(&mut *runtime, &resolver, prefix)
                };
                XPathExpression::CreateExpression(expression, Some(&mut lookup as NamespaceResolver<'_>))
            }
            // A resolver with no script invocation to call it in resolves
            // nothing.
            (Some(_), None) => {
                let mut lookup = |_: &str| -> Option<String> { None };
                XPathExpression::CreateExpression(expression, Some(&mut lookup as NamespaceResolver<'_>))
            }
            (None, _) => XPathExpression::CreateExpression(expression, None),
        };
        parsed.map_err(Exception)
    }
}

impl XPathEvaluatorImpl for XPathEvaluatorBinding<'_> {
    // cpp: xpath_evaluator.h XPathEvaluator::Create.
    fn Constructor(&mut self) -> IDLResult<HostObjectRef> {
        Ok(self.store.Wrap("XPathEvaluator", Rc::new(XPathEvaluatorOwner)))
    }

    // cpp: xpath_evaluator.cc XPathEvaluator::createExpression.
    fn createExpression(
        &mut self,
        expression: DOMString,
        resolver: Option<JavaScriptFunction>,
    ) -> IDLResult<HostObjectRef> {
        self.CheckReceiver()?;
        let expression = self.CreateExpression(&expression.ToText(), resolver)?;
        Ok(self.store.Wrap("XPathExpression", Rc::new(XPathExpressionOwner(expression))))
    }

    // cpp: xpath_evaluator.cc XPathEvaluator::createNSResolver
    // (https://dom.spec.whatwg.org/#dom-xpathevaluatorbase-creatensresolver):
    // the method steps are to return nodeResolver.
    fn createNSResolver(&mut self, node_resolver: HostObjectRef) -> IDLResult<HostObjectRef> {
        self.CheckReceiver()?;
        Ok(node_resolver)
    }

    // cpp: xpath_evaluator.cc XPathEvaluator::evaluate: the context node is
    // checked first, then the expression is created and evaluated.
    fn evaluate(
        &mut self,
        expression: DOMString,
        context_node: HostObjectRef,
        resolver: Option<JavaScriptFunction>,
        r#type: u16,
        _in_result: HostValue,
    ) -> IDLResult<HostObjectRef> {
        self.CheckReceiver()?;
        {
            let owner = self.owner.borrow();
            let document = owner.GetDocument();
            let context = ContextNodeOf(document, self.store, context_node)?;
            XPathExpression::CheckContextNode(document, context.AsXPath()).map_err(Exception)?;
        }
        let expression = self.CreateExpression(&expression.ToText(), resolver)?;
        EvaluateExpression(self.owner, self.store, &expression, context_node, r#type)
    }
}

/// One generated XPathExpression member on wrapper `receiver`.
pub struct XPathExpressionBinding<'a> {
    pub owner: &'a RefCell<DOM>,
    pub store: &'a dyn DOMWrapperStore,
    pub receiver: u64,
}

impl XPathExpressionImpl for XPathExpressionBinding<'_> {
    // cpp: xpath_expression.cc XPathExpression::evaluate.
    fn evaluate(&mut self, context_node: HostObjectRef, r#type: u16, _in_result: HostValue) -> IDLResult<HostObjectRef> {
        let expression = NativeOf::<XPathExpressionOwner>(self.store, self.receiver)?;
        EvaluateExpression(self.owner, self.store, &expression.0, context_node, r#type)
    }
}

/// One generated XPathResult member on wrapper `receiver`.
pub struct XPathResultBinding<'a> {
    pub owner: &'a RefCell<DOM>,
    pub store: &'a dyn DOMWrapperStore,
    pub attr_nodes: &'a AttrNodes,
    pub receiver: u64,
}

impl XPathResultBinding<'_> {
    fn Result(&self) -> IDLResult<Rc<XPathResultOwner>> {
        NativeOf::<XPathResultOwner>(self.store, self.receiver)
    }

    /// The wrapper of a result node: the node itself, or the element's one
    /// Attr node (Element::EnsureAttr) for an Attr.
    fn Wrap(&self, result: &XPathResultOwner, node: XPathResultNode) -> IDLResult<HostObjectRef> {
        match node {
            XPathResultNode::Node(id) => Ok(HostObjectRef { id }),
            XPathResultNode::Attribute {
                element,
                prefix,
                local_name,
                namespace_uri,
            } => {
                let attribute = DOMAttribute {
                    prefix,
                    local_name,
                    namespace_uri,
                    value: String::new(),
                };
                let attr = self.attr_nodes.EnsureAttr(element, &attribute);
                Ok(self.store.Wrap("Attr", attr))
            }
            XPathResultNode::ContextAttribute => match &result.context_attr {
                Some(attr) => Ok(self.store.Wrap("Attr", attr.clone())),
                None => Err(IDLException::TypeError("Illegal invocation".into())),
            },
        }
    }

    fn WrapOptional(&self, result: &XPathResultOwner, node: Option<XPathResultNode>) -> IDLResult<Option<HostObjectRef>> {
        node.map(|node| self.Wrap(result, node)).transpose()
    }
}

impl XPathResultImpl for XPathResultBinding<'_> {
    fn resultType(&self) -> IDLResult<u16> {
        Ok(self.Result()?.result.borrow().resultType())
    }

    fn numberValue(&self) -> IDLResult<f64> {
        self.Result()?.result.borrow().numberValue().map_err(Exception)
    }

    fn stringValue(&self) -> IDLResult<DOMString> {
        let text = self.Result()?.result.borrow().stringValue().map_err(Exception)?;
        Ok(DOMString::Text(text))
    }

    fn booleanValue(&self) -> IDLResult<bool> {
        self.Result()?.result.borrow().booleanValue().map_err(Exception)
    }

    fn singleNodeValue(&self) -> IDLResult<Option<HostObjectRef>> {
        let result = self.Result()?;
        let node = result.result.borrow().singleNodeValue().map_err(Exception)?;
        self.WrapOptional(&result, node)
    }

    fn invalidIteratorState(&self) -> IDLResult<bool> {
        let result = self.Result()?;
        let owner = self.owner.borrow();
        let invalid = result.result.borrow().invalidIteratorState(owner.GetDocument());
        Ok(invalid)
    }

    fn snapshotLength(&self) -> IDLResult<u32> {
        self.Result()?.result.borrow().snapshotLength().map_err(Exception)
    }

    fn iterateNext(&mut self) -> IDLResult<Option<HostObjectRef>> {
        let result = self.Result()?;
        let node = {
            let owner = self.owner.borrow();
            let node = result.result.borrow_mut().iterateNext(owner.GetDocument());
            node
        };
        let node = node.map_err(Exception)?;
        self.WrapOptional(&result, node)
    }

    fn snapshotItem(&mut self, index: u32) -> IDLResult<Option<HostObjectRef>> {
        let result = self.Result()?;
        let node = result.result.borrow().snapshotItem(index).map_err(Exception)?;
        self.WrapOptional(&result, node)
    }
}

/// Dispatch one generated XPathExpression / XPathResult member (or an
/// XPathEvaluator member with no script invocation: the constructor) on
/// wrapper `receiver`. `None` when the interface binds no such member.
#[allow(clippy::too_many_arguments)]
pub fn DispatchXPath(
    owner: &RefCell<DOM>,
    store: &dyn DOMWrapperStore,
    attr_nodes: &AttrNodes,
    interface: &str,
    receiver: u64,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    match interface {
        "XPathEvaluator" => {
            let mut binding = XPathEvaluatorBinding {
                owner,
                store,
                receiver,
                document_receiver: false,
                runtime: None,
            };
            DispatchXPathEvaluator(&mut binding, operation, member, arguments)
        }
        "XPathExpression" => {
            let mut binding = XPathExpressionBinding { owner, store, receiver };
            DispatchXPathExpression(&mut binding, operation, member, arguments)
        }
        "XPathResult" => {
            let mut binding = XPathResultBinding {
                owner,
                store,
                attr_nodes,
                receiver,
            };
            DispatchXPathResult(&mut binding, operation, member, arguments)
        }
        _ => None,
    }
}

/// Run one XPathEvaluator operation, or one of Document's
/// document_xpath_evaluator.idl operations (`document_receiver`), in the
/// current script invocation `runtime` (the namespace resolver's).
pub fn RunXPathEvaluatorOperation(
    owner: &RefCell<DOM>,
    store: &dyn DOMWrapperStore,
    runtime: &mut dyn JavaScriptHostRuntime,
    receiver: u64,
    document_receiver: bool,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    let mut binding = XPathEvaluatorBinding {
        owner,
        store,
        receiver,
        document_receiver,
        runtime: Some(runtime),
    };
    DispatchXPathEvaluator(&mut binding, IDLOperation::Call, member, arguments)
}
