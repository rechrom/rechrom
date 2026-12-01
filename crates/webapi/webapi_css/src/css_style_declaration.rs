//! CSSStyleDeclaration on an element's inline style (Blink
//! core/css/css_style_declaration.cc, abstract_property_set_css_style_declaration.cc,
//! inline_css_style_declaration.cc), moved from
//! `DOMJavaScriptBindings::{CallCSSStyleDeclaration, SetInlineStyleDeclaration}`,
//! the `getStyle` / `hasStyle` arm of `DOMJavaScriptBindings::call` and the
//! free CSSOM name helpers in crates/webapi/webapi/src/dom_bindings.rs.
//!
//! The facade keeps the V8 wrapper creation (`PrepareStyleDeclaration`),
//! the CSSOM world value it lends here and the DOM mutation emitter: a
//! write returns the one `DOMMutation` InlineStyleChanged reports, and the
//! facade emits it.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use dom::dom_mutation::{DOMMutation, DOMMutationType};
use dom::persistent_document::{DOMNamespace, DOMNodeType};
use dom::Document;
use javascript::javascript_runtime::{HostObjectId, HostObjectRef, HostResult, HostValue};
use webapi_bindings::host_result::{type_error, unhandled, value};
use webapi_bindings::named_properties::{NAMED_QUERY, NAMED_SETTER};
use webapi_bindings::idl::{DOMString, IDLResult};

use crate::bindings::CSSBindingServices;
use crate::idl::CSSStyleDeclarationImpl;

/// The Document's CSSOM source and the fetcher's read-only referrer-policy
/// slot (`DOMBindingsHost::cssom_document`).
pub type CSSOMDocument = (
    Rc<style::DocumentCSSOMSource>,
    foundation::referrer_policy::ReferrerPolicyReadHandle,
);

/// The current main-world CSSOM world value the facade's ScriptInvocation
/// installs.
pub type CSSOMWorldSlot = RefCell<Option<Rc<style::ProductionCSSDOMWrapperWorld>>>;

/// An ECMAScript array index (CanonicalNumericIndexString below 2^32 - 1):
/// the V8 indexed interceptor's keys.
pub fn CSSStyleArrayIndex(name: &str) -> Option<usize> {
    let bytes = name.as_bytes();
    if bytes.is_empty()
        || !bytes.iter().all(u8::is_ascii_digit)
        || (bytes.len() > 1 && bytes[0] == b'0')
    {
        return None;
    }
    name.parse::<u32>()
        .ok()
        .filter(|&index| index != u32::MAX)
        .map(|index| index as usize)
}

/// css_style_declaration.cc ParseCSSPropertyID: the script-visible camelCase
/// (or dashed) name to the CSS property name. "webkitFoo"/"WebkitFoo" gain
/// the vendor dash; a leading upper-case letter otherwise, or a mix of dashes
/// and upper-case letters ("border-rightColor"), names no property.
pub fn ParseCSSPropertyName(name: &str) -> Option<String> {
    let bytes = name.as_bytes();
    if bytes.is_empty() || !name.is_ascii() {
        return None;
    }
    let mut builder = String::with_capacity(bytes.len() + 4);
    // HasCSSPropertyNamePrefix(name, "webkit"): first letter case-insensitive.
    if bytes[0].to_ascii_lowercase() == b'w' && bytes.get(1..6) == Some(b"ebkit".as_slice()) {
        builder.push('-');
    } else if bytes[0].is_ascii_uppercase() {
        return None;
    }
    let mut has_seen_dash = false;
    let mut has_seen_upper = bytes[0].is_ascii_uppercase();
    builder.push(char::from(bytes[0].to_ascii_lowercase()));
    for &c in &bytes[1..] {
        if c.is_ascii_uppercase() {
            has_seen_upper = true;
            builder.push('-');
            builder.push(char::from(c.to_ascii_lowercase()));
        } else {
            has_seen_dash |= c == b'-';
            builder.push(char::from(c));
        }
    }
    if has_seen_dash && has_seen_upper {
        return None;
    }
    Some(builder)
}

/// css_style_declaration.cc CssPropertyInfo: a static map from the script
/// name to its known property, filled on first use, so a hot
/// AnonymousNamedGetter/Setter resolves the property with one lookup.
/// Custom properties ("--x") are not named properties. The entry keeps the
/// unresolved CSSPropertyID next to the CSS name, as Blink's
/// CssPropertyInfo returns the CSSPropertyID that AnonymousNamedSetter hands
/// to SetPropertyInternal.
pub fn CssPropertyInfo(name: &str) -> Option<Rc<CSSNamedProperty>> {
    thread_local! {
        static PROPERTIES: RefCell<HashMap<String, Option<Rc<CSSNamedProperty>>>> =
            RefCell::new(HashMap::new());
    }
    if let Some(cached) = PROPERTIES.with(|map| map.borrow().get(name).cloned()) {
        return cached;
    }
    let property = ParseCSSPropertyName(name)
        .filter(|property| {
            !property.starts_with("--")
                && style::css_property_names::FindProperty(property.as_bytes()).is_some()
        })
        .map(|property| {
            Rc::new(CSSNamedProperty {
                id: style::CSSOMPropertyID(&property)
                    .filter(|id| *id != foundation::CSSPropertyID::kVariable),
                name: property,
            })
        });
    PROPERTIES.with(|map| map.borrow_mut().insert(name.to_owned(), property.clone()));
    property
}

/// One CssPropertyInfo entry: the CSS property name and, when the name maps
/// to a known property, its unresolved CSSPropertyID.
pub struct CSSNamedProperty {
    pub name: String,
    pub id: Option<foundation::CSSPropertyID>,
}

/// The property a CSSOM inline-style write names: the CSSOM name of
/// setProperty()/removeProperty(), or the id a named setter already resolved.
pub enum InlineStyleProperty<'a> {
    Name(&'a str),
    Resolved(&'a CSSNamedProperty),
}

/// What a V8CSSStyleDeclaration named/indexed interceptor call resolves to.
/// The facade runs the two outcomes that re-enter its own dispatch.
pub enum NamedPropertyCall<'a> {
    /// Answered here.
    Done(HostResult),
    /// AnonymousNamedSetter: SetPropertyInternal with the resolved id.
    Set(Rc<CSSNamedProperty>, &'a str),
    /// AnonymousNamedGetter: the property's inline value (`getStyle`).
    Get(Rc<CSSNamedProperty>),
}

/// V8CSSStyleDeclaration's named/indexed property callbacks:
/// CSSStyleDeclaration::AnonymousNamedGetter/AnonymousNamedSetter
/// (css_style_declaration.cc:173-243) resolve the script name once through
/// CssPropertyInfo, then run the property's get/set; an unknown name is
/// not intercepted. Array-index names are the indexed getter item()
/// (css_style_declaration.idl).
pub fn ResolveNamedPropertyCall<'a>(
    document: &Document,
    receiver: HostObjectId,
    member: &str,
    arguments: &'a [HostValue],
) -> NamedPropertyCall<'a> {
    let Some(index) = document.FindNodeById(receiver) else {
        return NamedPropertyCall::Done(type_error("host object no longer exists"));
    };
    let node = document.Node(index);
    if node.Type() != DOMNodeType::kElement {
        return NamedPropertyCall::Done(type_error("Illegal invocation"));
    }
    let key = match arguments.first() {
        Some(HostValue::String(key)) => Some(key.as_str()),
        _ => None,
    };
    let item_index = if member == "__cssStyleItem" {
        Some(match arguments.first() {
            Some(HostValue::Number(index)) if *index >= 0.0 => *index as usize,
            _ => usize::MAX,
        })
    } else if member == "__cssStyleLength" {
        None
    } else {
        key.and_then(CSSStyleArrayIndex)
    };
    if member == "__cssStyleLength" || item_index.is_some() {
        // No indexed setter: an index assignment is ignored.
        if member == NAMED_SETTER {
            return NamedPropertyCall::Done(HostResult::default());
        }
        // CSSPropertyValueSet::PropertyCount/PropertyAt over the
        // element's declaration (one entry per longhand).
        let inline_style = node.InlineStyle();
        let declarations = style::ParseCSSDeclarationList(inline_style.SourceText());
        if member == "__cssStyleLength" {
            return NamedPropertyCall::Done(value(HostValue::Number(declarations.len() as f64)));
        }
        let property = declarations
            .into_iter()
            .nth(item_index.unwrap_or(usize::MAX))
            .map(|declaration| declaration.property);
        return NamedPropertyCall::Done(match (member, property) {
            ("__cssStyleItem", property) => value(HostValue::String(property.unwrap_or_default())),
            (NAMED_QUERY, property) => value(HostValue::Boolean(property.is_some())),
            (_, Some(property)) => value(HostValue::String(property)),
            (_, None) => unhandled(),
        });
    }
    let Some(property) = key.and_then(CssPropertyInfo) else {
        return NamedPropertyCall::Done(unhandled());
    };
    match member {
        NAMED_QUERY => NamedPropertyCall::Done(value(HostValue::Boolean(true))),
        // AnonymousNamedSetter -> SetPropertyInternal(property id, value,
        // important = false): the resolved id goes straight to the
        // declaration's parser, without a second name lookup.
        NAMED_SETTER => {
            let Some(HostValue::String(value)) = arguments.get(1) else {
                return NamedPropertyCall::Done(type_error("style value is required"));
            };
            NamedPropertyCall::Set(property, value.as_str())
        }
        _ => NamedPropertyCall::Get(property),
    }
}

/// `property in style`: the exposed CSS property table, not the current
/// declaration value.
// Source: CSSStyleDeclaration's named-property getter in
// core/css/css_style_declaration.idl:38-44 and generated
// css_property_names.cc:1886-1895.
pub fn HasNamedProperty(property: &str) -> bool {
    style::css_property_names::FindProperty(property.to_ascii_lowercase().as_bytes()).is_some()
}

/// The element's inline declaration and the parser inputs every
/// AbstractPropertySetCSSStyleDeclaration member uses: the retained
/// CSSInlineStyle, the inline parser mode and, while the Document has a
/// CSSOM source, its context (InlineCSSStyleDeclaration::ContextStyleSheet).
struct InlineDeclaration {
    style: cssom::CSSInlineStyle,
    standard_mode: bool,
    context: Option<style::DocumentCSSOMContext>,
}

fn InlineDeclarationOf(
    document: &Document,
    index: usize,
    cssom_document: Option<&CSSOMDocument>,
    cssom_world: &CSSOMWorldSlot,
) -> InlineDeclaration {
    let node = document.Node(index);
    let style = node.InlineStyle();
    let standard_mode = node.Namespace() == DOMNamespace::kHTML
        && document.GetCompatibilityMode() != dom::persistent_document::CompatibilityMode::kQuirks;
    let context = cssom_document.map(|(source, policy)| {
        source.CSSOMContextForElement(document, index, policy.Get(), cssom_world.borrow().clone())
    });
    InlineDeclaration {
        style,
        standard_mode,
        context,
    }
}

/// CSSStyleDeclaration::getPropertyValue on the element's inline style.
// cpp: webapi/dom_bindings.cc:899-921
pub fn GetPropertyValue(
    document: &Document,
    index: usize,
    property: &str,
    cssom_document: Option<&CSSOMDocument>,
    cssom_world: &CSSOMWorldSlot,
) -> String {
    let declaration = InlineDeclarationOf(document, index, cssom_document, cssom_world);
    if let Some(context) = &declaration.context {
        return style::GetInlineCSSDeclarationWithContext(&declaration.style, property, context);
    }
    style::GetInlineCSSDeclaration(&declaration.style, property, declaration.standard_mode)
}

/// AbstractPropertySetCSSStyleDeclaration::getPropertyPriority on the
/// element's inline style: "important" or "".
pub fn GetPropertyPriority(
    document: &Document,
    index: usize,
    property: &str,
    cssom_document: Option<&CSSOMDocument>,
    cssom_world: &CSSOMWorldSlot,
) -> &'static str {
    let declaration = InlineDeclarationOf(document, index, cssom_document, cssom_world);
    style::GetInlineCSSPropertyPriority(
        &declaration.style,
        property,
        declaration.standard_mode,
        declaration.context.as_ref(),
    )
}

/// AbstractPropertySetCSSStyleDeclaration::cssText on the element's inline
/// style: StylePropertySerializer::AsText of the retained declaration
/// (abstract_property_set_css_style_declaration.cc), so every declaration
/// ends with ';' whatever the authored attribute text was.
pub fn CSSText(
    document: &Document,
    index: usize,
    cssom_document: Option<&CSSOMDocument>,
    cssom_world: &CSSOMWorldSlot,
) -> String {
    let declaration = InlineDeclarationOf(document, index, cssom_document, cssom_world);
    style::GetInlineCSSText(
        &declaration.style,
        declaration.standard_mode,
        declaration.context.as_ref(),
    )
}

/// AbstractPropertySetCSSStyleDeclaration::setCSSText on the element's
/// InlineCSSStyleDeclaration (also `element.style = text`, which
/// element_css_inline_style.idl forwards to cssText with
/// [PutForwards=cssText]): ParseDeclarationList replaces the retained
/// declaration and DidMutate(kPropertyChanged) reports InlineStyleChanged.
/// The style attribute is only marked dirty; its text is
/// StylePropertySerializer::AsText ("height: 5px;") when it is read
/// (Element::SynchronizeStyleAttributeInternal), never the raw `text`.
pub fn SetCSSText(
    document: &Document,
    receiver: HostObjectId,
    index: usize,
    text: &str,
    cssom_document: Option<&CSSOMDocument>,
    cssom_world: &CSSOMWorldSlot,
) -> Option<DOMMutation> {
    let declaration = InlineDeclarationOf(document, index, cssom_document, cssom_world);
    let result = style::SetInlineCSSText(
        text,
        declaration.standard_mode,
        declaration.context.as_ref(),
    );
    InlineStyleChanged(document, receiver, index, result)
}

/// AbstractPropertySetCSSStyleDeclaration::SetPropertyInternal on the
/// element's InlineCSSStyleDeclaration (css_style_declaration.cc,
/// abstract_property_set_css_style_declaration.cc): edit the retained
/// declaration, then return InlineStyleChanged as the one DOM mutation the
/// facade emits (`None`: nothing to report).
pub fn SetPropertyInternal(
    document: &Document,
    receiver: HostObjectId,
    index: usize,
    property: InlineStyleProperty<'_>,
    value: &str,
    priority: &str,
    cssom_document: Option<&CSSOMDocument>,
    cssom_world: &CSSOMWorldSlot,
) -> Option<DOMMutation> {
    let InlineDeclaration {
        style: inline_style,
        standard_mode,
        context: cssom_context,
    } = InlineDeclarationOf(document, index, cssom_document, cssom_world);
    let result = match property {
        InlineStyleProperty::Resolved(CSSNamedProperty { id: Some(id), .. })
            if priority.is_empty() =>
        {
            let value = foundation::String::FromUtf8(value.as_bytes());
            Some(match &cssom_context {
                Some(context) => style::SetInlineCSSPropertyWithContext(
                    &inline_style,
                    *id,
                    &value,
                    false,
                    context,
                ),
                None => {
                    style::SetInlineCSSProperty(&inline_style, *id, &value, false, standard_mode)
                }
            })
        }
        property => {
            let name = match property {
                InlineStyleProperty::Name(name) => name,
                InlineStyleProperty::Resolved(property) => property.name.as_str(),
            };
            match &cssom_context {
                Some(context) => style::SetInlineCSSDeclarationWithContext(
                    &inline_style,
                    name,
                    value,
                    priority,
                    context,
                ),
                None => style::SetInlineCSSDeclaration(
                    &inline_style,
                    name,
                    value,
                    priority,
                    standard_mode,
                ),
            }
        }
    };
    InlineStyleChanged(document, receiver, index, result?)
}

/// InlineCSSStyleDeclaration::DidMutate -> Element::InlineStyleChanged
/// (inline_css_style_declaration.cc): the one DOM mutation a CSSOM write
/// reports, or `None` when there is nothing to report.
fn InlineStyleChanged(
    document: &Document,
    receiver: HostObjectId,
    index: usize,
    result: style::CSSInlineDeclarationMutation,
) -> Option<DOMMutation> {
    let (mutation_type, inline_style_independent, inline_style) = match result {
        // DOM retains the declaration itself and serializes the style
        // attribute lazily (Element::SynchronizeStyleAttribute on read);
        // the CSSOM write path builds no attribute text.
        style::CSSInlineDeclarationMutation::Changed(style) => {
            (DOMMutationType::kSetAttribute, false, Some(style))
        }
        style::CSSInlineDeclarationMutation::ChangedIndependent(style) => {
            (DOMMutationType::kSetAttribute, true, Some(style))
        }
        style::CSSInlineDeclarationMutation::Unchanged => {
            if document.CustomElementDefinitionForElement(index).is_none() {
                return None;
            }
            (DOMMutationType::kNotifyInlineStyleUnchanged, false, None)
        }
    };
    Some(DOMMutation {
        mutation_type,
        target_node_id: receiver,
        name: "style".into(),
        value: String::new(),
        inline_style_independent,
        inline_style,
        ..Default::default()
    })
}

/// The element's InlineCSSStyleDeclaration
/// (core/css/inline_css_style_declaration.cc over
/// abstract_property_set_css_style_declaration.cc) behind the generated
/// `CSSStyleDeclarationImpl` (idl/css_style_declaration.idl).
///
/// Each member borrows the live document itself. A writer records the one
/// `DOMMutation` InlineStyleChanged reports; `bindings::Dispatch` returns it
/// for the facade to emit after the call, as `SetInlineStyleDeclaration`
/// does for the interceptor path.
pub struct InlineStyleDeclarationBinding<'s, 'a> {
    services: &'s CSSBindingServices<'a>,
    element: usize,
    receiver: HostObjectId,
    /// The mutation a setter or method asked for.
    pub(crate) mutation: Option<DOMMutation>,
}

impl<'s, 'a> InlineStyleDeclarationBinding<'s, 'a> {
    /// `element` is the arena index of the element whose wrapper id is
    /// `receiver`.
    pub fn new(services: &'s CSSBindingServices<'a>, element: usize, receiver: HostObjectId) -> Self {
        Self {
            services,
            element,
            receiver,
            mutation: None,
        }
    }

    fn Value(&self, property: &str) -> String {
        let owner = self.services.document_owner.borrow();
        GetPropertyValue(
            owner.GetDocument(),
            self.element,
            property,
            self.services.cssom_document,
            self.services.cssom_world,
        )
    }

    fn Write(&mut self, property: &str, value: &str, priority: &str) {
        let owner = self.services.document_owner.borrow();
        self.mutation = SetPropertyInternal(
            owner.GetDocument(),
            self.receiver,
            self.element,
            InlineStyleProperty::Name(property),
            value,
            priority,
            self.services.cssom_document,
            self.services.cssom_world,
        );
    }

    /// CSSPropertyValueSet::PropertyAt names, one per declared longhand.
    fn PropertyNames(&self) -> Vec<String> {
        let owner = self.services.document_owner.borrow();
        let inline_style = owner.GetDocument().Node(self.element).InlineStyle();
        style::ParseCSSDeclarationList(inline_style.SourceText())
            .into_iter()
            .map(|declaration| declaration.property)
            .collect()
    }
}

impl CSSStyleDeclarationImpl for InlineStyleDeclarationBinding<'_, '_> {
    // AbstractPropertySetCSSStyleDeclaration::cssText: PropertySet().AsText().
    fn cssText(&self) -> IDLResult<DOMString> {
        let owner = self.services.document_owner.borrow();
        Ok(DOMString::Text(CSSText(
            owner.GetDocument(),
            self.element,
            self.services.cssom_document,
            self.services.cssom_world,
        )))
    }
    // AbstractPropertySetCSSStyleDeclaration::setCSSText; the attribute
    // then reads back as the serializer's text ("height: 5px;").
    fn setCssText(&mut self, value: DOMString) -> IDLResult<()> {
        let owner = self.services.document_owner.borrow();
        self.mutation = SetCSSText(
            owner.GetDocument(),
            self.receiver,
            self.element,
            &value.ToText(),
            self.services.cssom_document,
            self.services.cssom_world,
        );
        Ok(())
    }
    // AbstractPropertySetCSSStyleDeclaration::length: PropertyCount().
    fn length(&self) -> IDLResult<u32> {
        Ok(self.PropertyNames().len() as u32)
    }
    // AbstractPropertySetCSSStyleDeclaration::item: "" past the end.
    fn item(&mut self, index: u32) -> IDLResult<DOMString> {
        Ok(DOMString::Text(
            self.PropertyNames()
                .into_iter()
                .nth(index as usize)
                .unwrap_or_default(),
        ))
    }
    fn getPropertyValue(&mut self, property: DOMString) -> IDLResult<DOMString> {
        Ok(DOMString::Text(self.Value(&property.ToText())))
    }
    fn getPropertyPriority(&mut self, property: DOMString) -> IDLResult<DOMString> {
        let owner = self.services.document_owner.borrow();
        Ok(DOMString::Text(
            GetPropertyPriority(
                owner.GetDocument(),
                self.element,
                &property.ToText(),
                self.services.cssom_document,
                self.services.cssom_world,
            )
            .into(),
        ))
    }
    // AbstractPropertySetCSSStyleDeclaration::setProperty: an unknown
    // property or a priority other than "" / "important" is ignored
    // (SetInlineCSSDeclaration answers None for both).
    fn setProperty(
        &mut self,
        property: DOMString,
        value: DOMString,
        priority: DOMString,
    ) -> IDLResult<()> {
        self.Write(&property.ToText(), &value.ToText(), &priority.ToText());
        Ok(())
    }
    // AbstractPropertySetCSSStyleDeclaration::removeProperty: the old value,
    // then the declaration is removed (an empty value removes it).
    fn removeProperty(&mut self, property: DOMString) -> IDLResult<DOMString> {
        let property = property.ToText();
        let old = self.Value(&property);
        self.Write(&property, "", "");
        Ok(DOMString::Text(old))
    }
    // InlineCSSStyleDeclaration::parentRule() is null.
    fn parentRule(&self) -> IDLResult<Option<HostObjectRef>> {
        Ok(None)
    }
    // cssFloat: the 'float' property under a non-keyword name.
    fn cssFloat(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(self.Value("float")))
    }
    fn setCssFloat(&mut self, value: DOMString) -> IDLResult<()> {
        self.Write("float", &value.ToText(), "");
        Ok(())
    }
}
