//! The generated interfaces of this area (`idl`): their registration
//! entries, the receiver brand checks (Blink's WrapperTypeInfo check of the
//! generated callbacks) and the selection of each interface's native
//! implementation. The facade registers `INTERFACES` and, for a member a
//! registered interface declares, calls `Dispatch` with the declaring
//! interface the receiver implements.
//!
//! One binding type, [`HTMLElementBinding`], implements every generated
//! `<Name>Impl` trait of the area's elements (and `R::Reflection`, over
//! which the generated [Reflect] attributes are answered); the
//! per-interface modules (`html_element`, `input_element`,
//! `option_element`, `select_element`, `text_area_element`,
//! `button_element`, `form_element`, `dialog_element`, `details_element`,
//! `image_element`, `anchor_element`, `media_element`, `simple_elements`)
//! hold those impls. The binding reads the live document under the
//! facade's read borrow. Work that must run after that borrow is released
//! is recorded as one pending operation and returned as an
//! [`HTMLOperation`]:
//!
//! - `DOMMutation`s (a setter or method of Blink core/html that mutates the
//!   document), which the facade emits;
//! - a constraint-validation read or `setCustomValidity`
//!   (`form_validation::CallFormValidation`, which borrows the DOM owner
//!   mutably);
//! - `checkValidity()` / `reportValidity()`, which run the facade's
//!   `FormValidationHandler` door continuation;
//! - a TextControlElement selection read or write
//!   (`text_control_selection`), through the facade's Interaction door.
//!
//! A member whose native code is not in this area yet answers
//! `IDLException::NotImplemented`; `Dispatch` then returns `None` so the
//! caller keeps its hand-written path for it.

use std::rc::Rc;

use dom::dom_mutation::{DOMMutation, DOMMutationType};
use dom::persistent_document::{DOMNamespace, DOMNode, DOMNodeType};
use dom::Document;
use javascript::javascript_runtime::{HostObjectRef, HostResult, HostValue};
use webapi_bindings::idl::{DOMString, IDLOperation, IDLResult, Reflection};

use crate::table_element::TableInsertion;
use crate::text_control_selection::SelectionRequest;

pub use crate::idl::{BOOTSTRAP_SOURCE, INTERFACES};

/// What the facade does with a dispatched member once it has released the
/// document borrow.
pub enum HTMLOperation {
    /// No deferred work: return this result.
    Done(HostResult),
    /// Emit `mutation`, then return `result`.
    Mutate {
        mutation: DOMMutation,
        result: HostResult,
        /// The mutation runs a dialog / popover algorithm whose
        /// DOMException the facade maps to script
        /// (`DOMJavaScriptBindings::popup_error`).
        popup_exceptions: bool,
    },
    /// Emit `mutations` in order, then return `result` (the legacy factory
    /// functions: the new element and its attributes).
    MutateAll {
        mutations: Vec<DOMMutation>,
        result: HostResult,
    },
    /// ListedElement validity reads and `setCustomValidity`: the result of
    /// `form_validation::CallFormValidation(document, state, emit,
    /// receiver, member, &arguments)`.
    FormValidation {
        member: &'static str,
        arguments: Vec<HostValue>,
    },
    /// ListedElement::checkValidity (`report == false`) /
    /// reportValidity (`report == true`): the facade's
    /// `FormValidationHandler` door continuation, whose boolean is the
    /// result.
    CheckValidity { report: bool },
    /// A TextControlElement selection member:
    /// `text_control_selection::Run(request, receiver, door)`.
    TextSelection(SelectionRequest),
    /// Allocate table elements in their owner document after releasing
    /// the binding borrow. Inserting the first row can also create a body.
    InsertTableElement(TableInsertion),
    /// The receiver's cached live collection of `kind` in the facade's
    /// live collection table (HTMLSelectElement::options: the
    /// [SameObject] HTMLOptionsCollection, NodeListsNodeData's).
    LiveCollection { kind: &'static str },
}

/// Work a trait method recorded for after the document borrow.
pub(crate) enum Pending {
    Mutation {
        mutation: DOMMutation,
        popup_exceptions: bool,
    },
    Mutations(Vec<DOMMutation>),
    FormValidation {
        member: &'static str,
        arguments: Vec<HostValue>,
    },
    CheckValidity {
        report: bool,
    },
    TextSelection(SelectionRequest),
    InsertTableElement(TableInsertion),
    LiveCollection(&'static str),
}

/// The native side of every generated HTML interface for one receiver.
pub struct HTMLElementBinding<'a> {
    pub(crate) document: &'a Document,
    pub(crate) index: usize,
    pub(crate) receiver: u64,
    /// Set only on a successful path: an implementation that raises
    /// returns its exception before recording anything. A cell because
    /// generated getters take `&self` and the validity getters defer too.
    pub(crate) pending: std::cell::Cell<Option<Pending>>,
}

impl<'a> HTMLElementBinding<'a> {
    /// `index` is the receiver's node (wrapper id `receiver`); `Implements`
    /// has checked its interface.
    pub fn new(document: &'a Document, index: usize, receiver: u64) -> Self {
        Self {
            document,
            index,
            receiver,
            pending: std::cell::Cell::new(None),
        }
    }

    pub(crate) fn Node(&self) -> &'a DOMNode {
        self.document.Node(self.index)
    }

    pub(crate) fn NodeReference(&self, node: usize) -> HostObjectRef {
        HostObjectRef {
            id: self.document.Node(node).Id(),
        }
    }

    pub(crate) fn Record(&self, pending: Pending) {
        let previous = self.pending.replace(Some(pending));
        debug_assert!(previous.is_none(), "one member recorded two operations");
    }

    /// Record `mutation` for the facade to emit.
    pub(crate) fn Mutate(&self, mutation: DOMMutation) -> IDLResult<()> {
        self.Record(Pending::Mutation {
            mutation,
            popup_exceptions: false,
        });
        Ok(())
    }

    /// Record a dialog / popover `mutation`, whose DOMException the facade
    /// maps to script.
    pub(crate) fn MutatePopup(&self, mutation: DOMMutation) -> IDLResult<()> {
        self.Record(Pending::Mutation {
            mutation,
            popup_exceptions: true,
        });
        Ok(())
    }

    /// The validity work is not answered here: `Dispatch` returns it as
    /// `HTMLOperation::FormValidation` / `CheckValidity`.
    pub(crate) fn Defer<T>(&self, pending: Pending) -> IDLResult<T> {
        self.Record(pending);
        Err(webapi_bindings::idl::IDLException::NotImplemented)
    }

    /// ListedElement validity read `property` (willValidate,
    /// validationMessage), answered by `CallFormValidation`.
    pub(crate) fn DeferValidityRead<T>(&self, property: &str) -> IDLResult<T> {
        self.Defer(Pending::FormValidation {
            member: "__controlValidity",
            arguments: vec![HostValue::String(property.into())],
        })
    }

    /// ListedElement::setCustomValidity (listed_element.cc).
    pub(crate) fn DeferSetCustomValidity(&self, error: DOMString) -> IDLResult<()> {
        let message = match error {
            DOMString::Units(units) => HostValue::String16(units),
            DOMString::Text(text) => HostValue::String(text),
        };
        self.Defer(Pending::FormValidation {
            member: "setCustomValidity",
            arguments: vec![message],
        })
    }

    /// A TextControlElement selection member, answered through the
    /// facade's selection door after the document borrow.
    pub(crate) fn DeferSelection<T>(&self, request: SelectionRequest) -> IDLResult<T> {
        self.Defer(Pending::TextSelection(request))
    }

    // Reflected content attributes (Blink bind_gen's [Reflect] getters and
    // setters: Element::FastHasAttribute / FastGetAttribute /
    // SetBooleanAttribute / setAttribute). `name` is the lowercase content
    // attribute name in no namespace.

    pub(crate) fn ReflectBoolean(&self, name: &str) -> IDLResult<bool> {
        Ok(self.Node().AttributeValueUTF16(name).is_some())
    }

    // cpp: third_party/blink/renderer/core/dom/element.cc
    // Element::SetBooleanAttribute: setAttribute(name, g_empty_atom) when
    // true, removeAttribute(name) when false (a no-op for a missing
    // attribute).
    pub(crate) fn SetReflectBoolean(&self, name: &str, value: bool) -> IDLResult<()> {
        if value {
            return self.SetAttribute(name, DOMString::default());
        }
        if self.Node().AttributeValueUTF16(name).is_none() {
            return Ok(());
        }
        self.RemoveAttribute(name)
    }

    pub(crate) fn ReflectString(&self, name: &str) -> IDLResult<DOMString> {
        Ok(self
            .Node()
            .AttributeValueUTF16Slice(name)
            .map_or_else(DOMString::default, |units| DOMString::Units(Rc::from(units))))
    }

    pub(crate) fn SetReflectString(&self, name: &str, value: DOMString) -> IDLResult<()> {
        self.SetAttribute(name, value)
    }

    /// Element::setAttribute(name, value) for a no-namespace attribute, in
    /// the shape of `webapi_dom`'s setAttribute mutation.
    pub(crate) fn SetAttribute(&self, name: &str, value: DOMString) -> IDLResult<()> {
        self.Mutate(SetAttributeMutation(self.receiver, name, &value))
    }

    /// Element::removeAttribute(name) for a no-namespace attribute.
    pub(crate) fn RemoveAttribute(&self, name: &str) -> IDLResult<()> {
        self.Mutate(DOMMutation {
            mutation_type: DOMMutationType::kRemoveAttribute,
            target_node_id: self.receiver,
            name: name.into(),
            ..Default::default()
        })
    }

    /// The content attribute's value as text, `None` when absent.
    pub(crate) fn AttributeText(&self, name: &str) -> Option<String> {
        self.Node()
            .AttributeValueUTF16(name)
            .map(|value| String::from_utf16_lossy(&value))
    }

    /// A [Reflect] attribute limited to known values (Blink bind_gen
    /// attribute.py's ReflectOnly / ReflectMissing / ReflectInvalid /
    /// ReflectEmpty): a missing attribute answers `missing`, an empty one
    /// `empty` (when given), a keyword (ASCII case-insensitively) its
    /// canonical spelling, any other value `invalid`.
    pub(crate) fn ReflectEnumerated(
        &self,
        name: &str,
        keywords: &[&'static str],
        missing: Option<&'static str>,
        invalid: &'static str,
        empty: Option<&'static str>,
    ) -> Option<DOMString> {
        let Some(value) = self.AttributeText(name) else {
            return missing.map(|missing| DOMString::Text(missing.into()));
        };
        if value.is_empty() {
            if let Some(empty) = empty {
                return Some(DOMString::Text(empty.into()));
            }
        }
        let keyword = keywords
            .iter()
            .find(|keyword| keyword.eq_ignore_ascii_case(&value))
            .copied()
            .unwrap_or(invalid);
        Some(DOMString::Text(keyword.into()))
    }

    /// The setter of a nullable reflected attribute: null removes it.
    pub(crate) fn SetReflectNullable(&self, name: &str, value: Option<DOMString>) -> IDLResult<()> {
        match value {
            Some(value) => self.SetAttribute(name, value),
            None if self.Node().AttributeValueUTF16(name).is_none() => Ok(()),
            None => self.RemoveAttribute(name),
        }
    }

    /// Document::CompleteURL of `value` stripped of leading and trailing
    /// HTML whitespace (the completed URL, or the value itself when it does
    /// not parse).
    pub(crate) fn CompleteURL(&self, value: &[u16]) -> DOMString {
        let value = webapi_bindings::idl::StripHTMLSpaces(value);
        let text: String = char::decode_utf16(value.iter().copied())
            .map(|unit| unit.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect();
        DOMString::Text(self.document.CompleteURLValue(&text).AsStr().into())
    }

    /// The child text content of the receiver (its Text children's data,
    /// in order; Node::ChildTextContent).
    pub(crate) fn ChildTextContent(&self) -> DOMString {
        let mut text: Vec<u16> = Vec::new();
        for &child in self.Node().Children() {
            if self.document.Node(child).Type() == DOMNodeType::kText {
                text.extend_from_slice(self.document.CharacterDataUTF16Slice(child));
            }
        }
        DOMString::FromUnits(&text)
    }

    /// Node::setTextContent on the receiver (the DOM area's textContent
    /// setter mutation).
    pub(crate) fn SetTextContent(&self, value: DOMString) -> IDLResult<()> {
        self.Mutate(DOMMutation {
            mutation_type: DOMMutationType::kSetTextContent,
            target_node_id: self.receiver,
            value: value.ToText(),
            utf16_value: value.Units(),
            ..Default::default()
        })
    }

    /// The facade's answer for this dispatch.
    fn Finish(self, result: HostResult) -> Option<HTMLOperation> {
        Some(match self.pending.take() {
            Some(Pending::Mutation {
                mutation,
                popup_exceptions,
            }) => HTMLOperation::Mutate {
                mutation,
                result,
                popup_exceptions,
            },
            Some(Pending::Mutations(mutations)) => HTMLOperation::MutateAll { mutations, result },
            Some(Pending::FormValidation { member, arguments }) => {
                HTMLOperation::FormValidation { member, arguments }
            }
            Some(Pending::CheckValidity { report }) => HTMLOperation::CheckValidity { report },
            Some(Pending::TextSelection(request)) => HTMLOperation::TextSelection(request),
            Some(Pending::InsertTableElement(request)) => HTMLOperation::InsertTableElement(request),
            Some(Pending::LiveCollection(kind)) => HTMLOperation::LiveCollection { kind },
            // IDLException::NotImplemented: the hand-written path keeps the
            // member.
            None if !result.handled => return None,
            None => HTMLOperation::Done(result),
        })
    }
}

/// Element::setAttribute(name, value) on `receiver` (no namespace).
pub(crate) fn SetAttributeMutation(receiver: u64, name: &str, value: &DOMString) -> DOMMutation {
    DOMMutation {
        mutation_type: DOMMutationType::kSetAttribute,
        target_node_id: receiver,
        name: name.into(),
        value: value.ToText(),
        utf16_value: value.Units(),
        ..Default::default()
    }
}

impl Reflection for HTMLElementBinding<'_> {
    fn ReflectedAttribute(&self, name: &str) -> Option<Rc<[u16]>> {
        self.Node().AttributeValueUTF16Slice(name).map(Rc::from)
    }
    fn SetReflectedAttribute(&self, name: &str, value: Option<DOMString>) -> IDLResult<()> {
        match value {
            Some(value) => self.SetAttribute(name, value),
            None => self.RemoveAttribute(name),
        }
    }
    // cpp: core/dom/element.cc Element::GetURLAttribute ->
    // Document::CompleteURL (a null value completes to the empty KURL).
    fn ReflectedURL(&self, name: &str) -> IDLResult<DOMString> {
        Ok(self
            .Node()
            .AttributeValueUTF16Slice(name)
            .map_or_else(DOMString::default, |value| self.CompleteURL(value)))
    }
}

/// `[Reflect]` boolean attributes: `getter / setter = "content attribute"`.
macro_rules! reflect_boolean {
    ($($get:ident / $set:ident = $attribute:literal),* $(,)?) => {
        $(fn $get(&self) -> ::webapi_bindings::idl::IDLResult<bool> {
            self.ReflectBoolean($attribute)
        }
        fn $set(&mut self, value: bool) -> ::webapi_bindings::idl::IDLResult<()> {
            self.SetReflectBoolean($attribute, value)
        })*
    };
}
/// `[Reflect]` DOMString attributes: `getter / setter = "content attribute"`.
macro_rules! reflect_string {
    ($($get:ident / $set:ident = $attribute:literal),* $(,)?) => {
        $(fn $get(&self) -> ::webapi_bindings::idl::IDLResult<::webapi_bindings::idl::DOMString> {
            self.ReflectString($attribute)
        }
        fn $set(&mut self, value: ::webapi_bindings::idl::DOMString) -> ::webapi_bindings::idl::IDLResult<()> {
            self.SetReflectString($attribute, value)
        })*
    };
}
pub(crate) use reflect_boolean;
pub(crate) use reflect_string;

/// Whether node `index` implements the generated interface `interface`.
pub fn Implements(interface: &str, document: &Document, index: usize) -> bool {
    let node = document.Node(index);
    match interface {
        "HTMLElement" => {
            node.Type() == DOMNodeType::kElement && node.Namespace() == DOMNamespace::kHTML
        }
        "HTMLInputElement" => node.IsHTMLElement("input"),
        "HTMLOptionElement" => node.IsHTMLElement("option"),
        "HTMLSelectElement" => node.IsHTMLElement("select"),
        "HTMLTextAreaElement" => node.IsHTMLElement("textarea"),
        "HTMLButtonElement" => node.IsHTMLElement("button"),
        "HTMLFormElement" => node.IsHTMLElement("form"),
        "HTMLLabelElement" => node.IsHTMLElement("label"),
        "HTMLDialogElement" => node.IsHTMLElement("dialog"),
        "HTMLDetailsElement" => node.IsHTMLElement("details"),
        "HTMLImageElement" => node.IsHTMLElement("img"),
        // html_tag_names.json5: pre, listing and xmp are HTMLPreElement.
        "HTMLPreElement" => ["pre", "listing", "xmp"]
            .iter()
            .any(|name| node.IsHTMLElement(name)),
        "HTMLScriptElement" => node.IsHTMLElement("script"),
        "HTMLStyleElement" => node.IsHTMLElement("style"),
        "HTMLLinkElement" => node.IsHTMLElement("link"),
        "HTMLMetaElement" => node.IsHTMLElement("meta"),
        "HTMLIFrameElement" => node.IsHTMLElement("iframe"),
        "HTMLTemplateElement" => node.IsHTMLElement("template"),
        "HTMLSlotElement" => node.IsHTMLElement("slot"),
        "HTMLHeadingElement" => ["h1", "h2", "h3", "h4", "h5", "h6"]
            .iter()
            .any(|name| node.IsHTMLElement(name)),
        "HTMLDivElement" => node.IsHTMLElement("div"),
        "HTMLLIElement" => node.IsHTMLElement("li"),
        "HTMLAnchorElement" => node.IsHTMLElement("a"),
        "HTMLMediaElement" => node.IsHTMLElement("video") || node.IsHTMLElement("audio"),
        "HTMLVideoElement" => node.IsHTMLElement("video"),
        "HTMLAudioElement" => node.IsHTMLElement("audio"),
        // Group 7b: html_tag_names.json5 interfaceName of the remaining tags.
        "HTMLAreaElement" => node.IsHTMLElement("area"),
        "HTMLBaseElement" => node.IsHTMLElement("base"),
        "HTMLBodyElement" => node.IsHTMLElement("body"),
        "HTMLBRElement" => node.IsHTMLElement("br"),
        "HTMLDataElement" => node.IsHTMLElement("data"),
        "HTMLDataListElement" => node.IsHTMLElement("datalist"),
        "HTMLDListElement" => node.IsHTMLElement("dl"),
        "HTMLEmbedElement" => node.IsHTMLElement("embed"),
        "HTMLFieldSetElement" => node.IsHTMLElement("fieldset"),
        "HTMLFontElement" => node.IsHTMLElement("font"),
        "HTMLHeadElement" => node.IsHTMLElement("head"),
        "HTMLHRElement" => node.IsHTMLElement("hr"),
        "HTMLHtmlElement" => node.IsHTMLElement("html"),
        "HTMLLegendElement" => node.IsHTMLElement("legend"),
        "HTMLMapElement" => node.IsHTMLElement("map"),
        "HTMLMenuElement" => node.IsHTMLElement("menu"),
        "HTMLMeterElement" => node.IsHTMLElement("meter"),
        "HTMLModElement" => node.IsHTMLElement("ins") || node.IsHTMLElement("del"),
        "HTMLObjectElement" => node.IsHTMLElement("object"),
        "HTMLOListElement" => node.IsHTMLElement("ol"),
        "HTMLOptGroupElement" => node.IsHTMLElement("optgroup"),
        "HTMLOutputElement" => node.IsHTMLElement("output"),
        "HTMLParagraphElement" => node.IsHTMLElement("p"),
        "HTMLParamElement" => node.IsHTMLElement("param"),
        "HTMLPictureElement" => node.IsHTMLElement("picture"),
        "HTMLProgressElement" => node.IsHTMLElement("progress"),
        "HTMLQuoteElement" => node.IsHTMLElement("q") || node.IsHTMLElement("blockquote"),
        "HTMLSourceElement" => node.IsHTMLElement("source"),
        "HTMLSpanElement" => node.IsHTMLElement("span"),
        "HTMLTableElement" => node.IsHTMLElement("table"),
        "HTMLTableCaptionElement" => node.IsHTMLElement("caption"),
        "HTMLTableColElement" => node.IsHTMLElement("col") || node.IsHTMLElement("colgroup"),
        "HTMLTableSectionElement" => ["thead", "tbody", "tfoot"]
            .iter()
            .any(|name| node.IsHTMLElement(name)),
        "HTMLTableRowElement" => node.IsHTMLElement("tr"),
        "HTMLTableCellElement" => node.IsHTMLElement("td") || node.IsHTMLElement("th"),
        "HTMLTimeElement" => node.IsHTMLElement("time"),
        "HTMLTitleElement" => node.IsHTMLElement("title"),
        "HTMLTrackElement" => node.IsHTMLElement("track"),
        "HTMLUListElement" => node.IsHTMLElement("ul"),
        "HTMLDirectoryElement" => node.IsHTMLElement("dir"),
        "HTMLFrameElement" => node.IsHTMLElement("frame"),
        "HTMLFrameSetElement" => node.IsHTMLElement("frameset"),
        "HTMLMarqueeElement" => node.IsHTMLElement("marquee"),
        "HTMLSelectedContentElement" => node.IsHTMLElement("selectedcontent"),
        "HTMLUnknownElement" => {
            node.Type() == DOMNodeType::kElement
                && node.Namespace() == DOMNamespace::kHTML
                && InterfaceName(node.Name()) == "HTMLUnknownElement"
        }
        _ => false,
    }
}

/// Dispatch `member` of the generated interface `interface` on node `index`
/// (wrapper id `receiver`), which implements it. `None` when the interface
/// declares no such member for `operation`, or when its native code is not
/// in this area yet (the caller's hand-written path keeps it).
pub fn Dispatch(
    interface: &str,
    document: &Document,
    index: usize,
    receiver: u64,
    operation: IDLOperation,
    member: webapi_bindings::idl::IDLDispatchKey<'_>,
    arguments: &[HostValue],
) -> Option<HTMLOperation> {
    use crate::idl;
    let mut binding = HTMLElementBinding::new(document, index, receiver);
    let b = &mut binding;
    let result = match interface {
        "HTMLElement" => idl::DispatchHTMLElementAt(b, operation, member, arguments)?,
        "HTMLInputElement" => idl::DispatchHTMLInputElementAt(b, operation, member, arguments)?,
        "HTMLOptionElement" => idl::DispatchHTMLOptionElementAt(b, operation, member, arguments)?,
        "HTMLSelectElement" => idl::DispatchHTMLSelectElementAt(b, operation, member, arguments)?,
        "HTMLTextAreaElement" => {
            idl::DispatchHTMLTextAreaElementAt(b, operation, member, arguments)?
        }
        "HTMLButtonElement" => idl::DispatchHTMLButtonElementAt(b, operation, member, arguments)?,
        "HTMLFormElement" => idl::DispatchHTMLFormElementAt(b, operation, member, arguments)?,
        "HTMLLabelElement" => idl::DispatchHTMLLabelElementAt(b, operation, member, arguments)?,
        "HTMLDialogElement" => idl::DispatchHTMLDialogElementAt(b, operation, member, arguments)?,
        "HTMLDetailsElement" => {
            idl::DispatchHTMLDetailsElementAt(b, operation, member, arguments)?
        }
        "HTMLImageElement" => idl::DispatchHTMLImageElementAt(b, operation, member, arguments)?,
        "HTMLPreElement" => idl::DispatchHTMLPreElementAt(b, operation, member, arguments)?,
        "HTMLScriptElement" => idl::DispatchHTMLScriptElementAt(b, operation, member, arguments)?,
        "HTMLStyleElement" => idl::DispatchHTMLStyleElementAt(b, operation, member, arguments)?,
        "HTMLLinkElement" => idl::DispatchHTMLLinkElementAt(b, operation, member, arguments)?,
        "HTMLMetaElement" => idl::DispatchHTMLMetaElementAt(b, operation, member, arguments)?,
        "HTMLIFrameElement" => idl::DispatchHTMLIFrameElementAt(b, operation, member, arguments)?,
        "HTMLTemplateElement" => {
            idl::DispatchHTMLTemplateElementAt(b, operation, member, arguments)?
        }
        "HTMLSlotElement" => idl::DispatchHTMLSlotElementAt(b, operation, member, arguments)?,
        "HTMLHeadingElement" => {
            idl::DispatchHTMLHeadingElementAt(b, operation, member, arguments)?
        }
        "HTMLDivElement" => idl::DispatchHTMLDivElementAt(b, operation, member, arguments)?,
        "HTMLLIElement" => idl::DispatchHTMLLIElementAt(b, operation, member, arguments)?,
        "HTMLAnchorElement" => idl::DispatchHTMLAnchorElementAt(b, operation, member, arguments)?,
        "HTMLMediaElement" => idl::DispatchHTMLMediaElementAt(b, operation, member, arguments)?,
        "HTMLVideoElement" => idl::DispatchHTMLVideoElementAt(b, operation, member, arguments)?,
        "HTMLAreaElement" => idl::DispatchHTMLAreaElementAt(b, operation, member, arguments)?,
        "HTMLBaseElement" => idl::DispatchHTMLBaseElementAt(b, operation, member, arguments)?,
        "HTMLBodyElement" => idl::DispatchHTMLBodyElementAt(b, operation, member, arguments)?,
        "HTMLBRElement" => idl::DispatchHTMLBRElementAt(b, operation, member, arguments)?,
        "HTMLDataElement" => idl::DispatchHTMLDataElementAt(b, operation, member, arguments)?,
        "HTMLDataListElement" => idl::DispatchHTMLDataListElementAt(b, operation, member, arguments)?,
        "HTMLDListElement" => idl::DispatchHTMLDListElementAt(b, operation, member, arguments)?,
        "HTMLEmbedElement" => idl::DispatchHTMLEmbedElementAt(b, operation, member, arguments)?,
        "HTMLFieldSetElement" => idl::DispatchHTMLFieldSetElementAt(b, operation, member, arguments)?,
        "HTMLFontElement" => idl::DispatchHTMLFontElementAt(b, operation, member, arguments)?,
        "HTMLHeadElement" => idl::DispatchHTMLHeadElementAt(b, operation, member, arguments)?,
        "HTMLHRElement" => idl::DispatchHTMLHRElementAt(b, operation, member, arguments)?,
        "HTMLHtmlElement" => idl::DispatchHTMLHtmlElementAt(b, operation, member, arguments)?,
        "HTMLLegendElement" => idl::DispatchHTMLLegendElementAt(b, operation, member, arguments)?,
        "HTMLMapElement" => idl::DispatchHTMLMapElementAt(b, operation, member, arguments)?,
        "HTMLMenuElement" => idl::DispatchHTMLMenuElementAt(b, operation, member, arguments)?,
        "HTMLMeterElement" => idl::DispatchHTMLMeterElementAt(b, operation, member, arguments)?,
        "HTMLModElement" => idl::DispatchHTMLModElementAt(b, operation, member, arguments)?,
        "HTMLObjectElement" => idl::DispatchHTMLObjectElementAt(b, operation, member, arguments)?,
        "HTMLOListElement" => idl::DispatchHTMLOListElementAt(b, operation, member, arguments)?,
        "HTMLOptGroupElement" => idl::DispatchHTMLOptGroupElementAt(b, operation, member, arguments)?,
        "HTMLOutputElement" => idl::DispatchHTMLOutputElementAt(b, operation, member, arguments)?,
        "HTMLParagraphElement" => idl::DispatchHTMLParagraphElementAt(b, operation, member, arguments)?,
        "HTMLParamElement" => idl::DispatchHTMLParamElementAt(b, operation, member, arguments)?,
        "HTMLPictureElement" => idl::DispatchHTMLPictureElementAt(b, operation, member, arguments)?,
        "HTMLProgressElement" => idl::DispatchHTMLProgressElementAt(b, operation, member, arguments)?,
        "HTMLQuoteElement" => idl::DispatchHTMLQuoteElementAt(b, operation, member, arguments)?,
        "HTMLSourceElement" => idl::DispatchHTMLSourceElementAt(b, operation, member, arguments)?,
        "HTMLSpanElement" => idl::DispatchHTMLSpanElementAt(b, operation, member, arguments)?,
        "HTMLTableElement" => idl::DispatchHTMLTableElementAt(b, operation, member, arguments)?,
        "HTMLTableCaptionElement" => idl::DispatchHTMLTableCaptionElementAt(b, operation, member, arguments)?,
        "HTMLTableColElement" => idl::DispatchHTMLTableColElementAt(b, operation, member, arguments)?,
        "HTMLTableSectionElement" => idl::DispatchHTMLTableSectionElementAt(b, operation, member, arguments)?,
        "HTMLTableRowElement" => idl::DispatchHTMLTableRowElementAt(b, operation, member, arguments)?,
        "HTMLTableCellElement" => idl::DispatchHTMLTableCellElementAt(b, operation, member, arguments)?,
        "HTMLTimeElement" => idl::DispatchHTMLTimeElementAt(b, operation, member, arguments)?,
        "HTMLTitleElement" => idl::DispatchHTMLTitleElementAt(b, operation, member, arguments)?,
        "HTMLTrackElement" => idl::DispatchHTMLTrackElementAt(b, operation, member, arguments)?,
        "HTMLUListElement" => idl::DispatchHTMLUListElementAt(b, operation, member, arguments)?,
        "HTMLDirectoryElement" => idl::DispatchHTMLDirectoryElementAt(b, operation, member, arguments)?,
        "HTMLFrameElement" => idl::DispatchHTMLFrameElementAt(b, operation, member, arguments)?,
        "HTMLFrameSetElement" => idl::DispatchHTMLFrameSetElementAt(b, operation, member, arguments)?,
        "HTMLMarqueeElement" => idl::DispatchHTMLMarqueeElementAt(b, operation, member, arguments)?,
        _ => return None,
    };
    binding.Finish(result)
}

/// The legacy factory functions of this area ([LegacyFactoryFunction]:
/// `new Image(width, height)`, `new Audio(src)`), constructed in the
/// Window's document (node `root`, wrapper id `root_id`). `None` for any
/// other name.
pub fn ConstructFactory(
    function: &str,
    document: &Document,
    root: usize,
    root_id: u64,
    arguments: &[HostValue],
) -> Option<HTMLOperation> {
    use crate::idl;
    let mut binding = HTMLElementBinding::new(document, root, root_id);
    let result = match function {
        "Image" => idl::DispatchHTMLImageElement(
            &mut binding,
            IDLOperation::Construct,
            function,
            arguments,
        )?,
        "Audio" => idl::DispatchHTMLAudioElement(
            &mut binding,
            IDLOperation::Construct,
            function,
            arguments,
        )?,
        "Option" => idl::DispatchHTMLOptionElement(
            &mut binding,
            IDLOperation::Construct,
            function,
            arguments,
        )?,
        _ => return None,
    };
    binding.Finish(result)
}

/// Document::CreateRawElement of an HTML `local_name` in the binding's
/// document (the receiver is the Window's document node), with its
/// content attributes set in order: the mutations of a legacy factory
/// function, and the new element's wrapper.
pub(crate) fn CreateElementWithAttributes(
    binding: &HTMLElementBinding<'_>,
    local_name: &str,
    attributes: &[(&str, DOMString)],
) -> IDLResult<HostObjectRef> {
    let id = binding.document.NextNodeId();
    let mut mutations = vec![DOMMutation {
        mutation_type: DOMMutationType::kCreateElement,
        target_node_id: binding.receiver,
        child_node_id: id,
        name: local_name.into(),
        ..Default::default()
    }];
    mutations.extend(
        attributes
            .iter()
            .map(|(name, value)| SetAttributeMutation(id, name, value)),
    );
    binding.Record(Pending::Mutations(mutations));
    Ok(HostObjectRef { id })
}

/// The wrapper interface of an HTML element with local name `name`: its
/// html_tag_names.json5 `interfaceName` (third_party/blink/renderer/core/
/// html/html_tag_names.json5 at 6c1d401f; the HTMLElementFactory creates
/// that class, whose WrapperTypeInfo selects the prototype), HTMLElement
/// for the tags this realm binds no own interface for.
pub fn InterfaceName(name: &str) -> &'static str {
    match name {
        "input" => "HTMLInputElement",
        "textarea" => "HTMLTextAreaElement",
        "button" => "HTMLButtonElement",
        "form" => "HTMLFormElement",
        "select" => "HTMLSelectElement",
        "option" => "HTMLOptionElement",
        "label" => "HTMLLabelElement",
        "details" => "HTMLDetailsElement",
        "pre" | "listing" | "xmp" => "HTMLPreElement",
        "dialog" => "HTMLDialogElement",
        "script" => "HTMLScriptElement",
        "style" => "HTMLStyleElement",
        "link" => "HTMLLinkElement",
        "meta" => "HTMLMetaElement",
        "iframe" => "HTMLIFrameElement",
        "img" => "HTMLImageElement",
        "canvas" => "HTMLCanvasElement",
        "template" => "HTMLTemplateElement",
        "slot" => "HTMLSlotElement",
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => "HTMLHeadingElement",
        "div" => "HTMLDivElement",
        "li" => "HTMLLIElement",
        "a" => "HTMLAnchorElement",
        "video" => "HTMLVideoElement",
        "audio" => "HTMLAudioElement",
        // Group 7b (html_tag_names.json5 interfaceName).
        "area" => "HTMLAreaElement",
        "base" => "HTMLBaseElement",
        "body" => "HTMLBodyElement",
        "br" => "HTMLBRElement",
        "data" => "HTMLDataElement",
        "datalist" => "HTMLDataListElement",
        "dl" => "HTMLDListElement",
        "embed" => "HTMLEmbedElement",
        "fieldset" => "HTMLFieldSetElement",
        "font" => "HTMLFontElement",
        "head" => "HTMLHeadElement",
        "hr" => "HTMLHRElement",
        "html" => "HTMLHtmlElement",
        "legend" => "HTMLLegendElement",
        "map" => "HTMLMapElement",
        "menu" => "HTMLMenuElement",
        "meter" => "HTMLMeterElement",
        "ins" | "del" => "HTMLModElement",
        "object" => "HTMLObjectElement",
        "ol" => "HTMLOListElement",
        "optgroup" => "HTMLOptGroupElement",
        "output" => "HTMLOutputElement",
        "p" => "HTMLParagraphElement",
        "param" => "HTMLParamElement",
        "picture" => "HTMLPictureElement",
        "progress" => "HTMLProgressElement",
        "q" | "blockquote" => "HTMLQuoteElement",
        "source" => "HTMLSourceElement",
        "span" => "HTMLSpanElement",
        "table" => "HTMLTableElement",
        "caption" => "HTMLTableCaptionElement",
        "col" | "colgroup" => "HTMLTableColElement",
        "thead" | "tbody" | "tfoot" => "HTMLTableSectionElement",
        "tr" => "HTMLTableRowElement",
        "td" | "th" => "HTMLTableCellElement",
        "time" => "HTMLTimeElement",
        "title" => "HTMLTitleElement",
        "track" => "HTMLTrackElement",
        "ul" => "HTMLUListElement",
        "dir" => "HTMLDirectoryElement",
        "frame" => "HTMLFrameElement",
        "frameset" => "HTMLFrameSetElement",
        "marquee" => "HTMLMarqueeElement",
        "selectedcontent" => "HTMLSelectedContentElement",
        // The tags whose interfaceName (or JSInterfaceName) is HTMLElement.
        "abbr" | "acronym" | "address" | "article" | "aside" | "b" | "basefont" | "bdi"
        | "bdo" | "big" | "center" | "cite" | "code" | "dd" | "dfn" | "dt" | "em"
        | "figcaption" | "figure" | "footer" | "header" | "hgroup" | "i" | "kbd" | "layer"
        | "main" | "mark" | "nav" | "nobr" | "noembed" | "noframes" | "nolayer"
        | "noscript" | "plaintext" | "rb" | "rp" | "rt" | "rtc" | "ruby" | "s" | "samp"
        | "search" | "section" | "small" | "strike" | "strong" | "sub" | "summary" | "sup"
        | "tt" | "u" | "var" | "wbr" => "HTMLElement",
        // HTMLElementFactory::Create's fallback (html_tag_names.json5
        // `fallbackInterfaceName`): a valid custom element name creates an
        // HTMLElement (CustomElement::ShouldCreateCustomElement), any other
        // unlisted name an HTMLUnknownElement (applet, bgsound, command,
        // image and keygen are listed as HTMLUnknownElement themselves).
        name if dom::custom_elements::IsValidCustomElementName(name) => "HTMLElement",
        _ => "HTMLUnknownElement",
    }
}
