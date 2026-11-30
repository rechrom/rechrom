//! The CSSOM wrappers of the generated CSS interfaces (webapi_css): the
//! wrapper id of each native CSSOM object the realm has exposed and the
//! routing of their host calls to `webapi_css::bindings::Dispatch`.
//!
//! Blink's generated v8_css_*.cc callbacks unwrap a receiver to its
//! ScriptWrappable (InlineCSSStyleDeclaration, CSSComputedStyleDeclaration,
//! CSSStyleSheet, CSSRuleList, CSSRule, FontFaceSet) and ToV8 keeps one
//! wrapper per object in the main world (DOMDataStore). Here a wrapper id
//! names the object by the key the area resolves it with (`CSSReceiver`),
//! and the table hands out the same id for the same object, so
//! `sheet.cssRules === sheet.cssRules` ([SameObject]).
use super::*;
use webapi_css::bindings::{CSSBindingServices, CSSDoors, CSSOperation, CSSReceiver, CSSWrappers};
use webapi_css::style_sheet::StyleSheetRef;

/// The native object a CSS wrapper id names. Elements are named by their
/// wrapper id and resolved to an arena index on each call.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum CSSWrapperKey {
    InlineStyle(HostObjectId),
    ComputedStyle(HostObjectId),
    StyleSheet(StyleSheetRef),
    RuleList(StyleSheetRef),
    Rule(StyleSheetRef, usize),
    /// `document.fonts` of the Document wrapper id.
    FontFaceSet(HostObjectId),
}

#[derive(Default)]
pub(super) struct CSSWrapperTable {
    keys: HashMap<HostObjectId, CSSWrapperKey>,
    ids: HashMap<CSSWrapperKey, HostObjectId>,
}

impl CSSWrapperTable {
    pub(super) fn Key(&self, id: HostObjectId) -> Option<CSSWrapperKey> {
        self.keys.get(&id).copied()
    }

    fn Bind(&mut self, key: CSSWrapperKey, id: HostObjectId) {
        self.keys.insert(id, key);
        self.ids.insert(key, id);
    }

    /// The interface whose prototype the wrapper takes (FontFaceSet takes
    /// it when bound, its native object being a generic EventTarget).
    pub(super) fn InterfaceName(&self, id: HostObjectId) -> Option<&'static str> {
        Some(match self.Key(id)? {
            CSSWrapperKey::InlineStyle(_) | CSSWrapperKey::ComputedStyle(_) => {
                "CSSStyleDeclaration"
            }
            CSSWrapperKey::StyleSheet(_) => "CSSStyleSheet",
            CSSWrapperKey::RuleList(_) => "CSSRuleList",
            // The projected CSSOM exposes style rules only.
            CSSWrapperKey::Rule(..) => "CSSStyleRule",
            CSSWrapperKey::FontFaceSet(_) => return None,
        })
    }

    /// Every CSS wrapper but CSSRuleList (whose indexed getter needs the
    /// host property path) resolves its members on its prototype.
    pub(super) fn UsesOrdinaryProperties(&self, id: HostObjectId) -> bool {
        self.Key(id)
            .is_some_and(|key| !matches!(key, CSSWrapperKey::RuleList(_)))
    }
}

/// The wrapper-id side of `CSSWrappers`: the table plus the facade's id
/// allocator (the collection / native-object id space).
pub(super) struct CSSWrapperIds<'a> {
    pub(super) table: &'a RefCell<CSSWrapperTable>,
    pub(super) next: &'a Cell<HostObjectId>,
}

impl CSSWrapperIds<'_> {
    pub(super) fn Id(&self, key: CSSWrapperKey) -> HostObjectId {
        if let Some(id) = self.table.borrow().ids.get(&key) {
            return *id;
        }
        let id = self.next.get();
        self.next.set(id + 1);
        self.table.borrow_mut().Bind(key, id);
        id
    }
}

impl CSSWrappers for CSSWrapperIds<'_> {
    fn StyleSheet(&self, sheet: StyleSheetRef) -> HostObjectRef {
        HostObjectRef {
            id: self.Id(CSSWrapperKey::StyleSheet(sheet)),
        }
    }
    fn RuleList(&self, sheet: StyleSheetRef) -> HostObjectRef {
        HostObjectRef {
            id: self.Id(CSSWrapperKey::RuleList(sheet)),
        }
    }
    fn Rule(&self, sheet: StyleSheetRef, index: usize) -> HostObjectRef {
        HostObjectRef {
            id: self.Id(CSSWrapperKey::Rule(sheet, index)),
        }
    }
}

impl DOMJavaScriptBindings {
    fn CSSWrapperIds(&self) -> CSSWrapperIds<'_> {
        CSSWrapperIds {
            table: &self.css_wrappers,
            next: &self.next_collection_id,
        }
    }

    /// The wrapper id of `key`, allocated on first use.
    pub(super) fn CSSWrapperId(&self, key: CSSWrapperKey) -> HostObjectId {
        self.CSSWrapperIds().Id(key)
    }

    /// Bind the generic EventTarget `target` as `document`'s FontFaceSet.
    pub(super) fn BindFontFaceSet(&self, document: HostObjectId, target: HostObjectId) {
        self.css_wrappers
            .borrow_mut()
            .Bind(CSSWrapperKey::FontFaceSet(document), target);
    }

    /// The area receiver of CSS wrapper `id`: `None` when `id` is no CSS
    /// wrapper, `Some(None)` when its element is gone.
    pub(super) fn CSSReceiverOf(&self, id: HostObjectId) -> Option<Option<CSSReceiver>> {
        let key = self.css_wrappers.borrow().Key(id)?;
        let node = |element: HostObjectId| self.node(element);
        Some(match key {
            CSSWrapperKey::InlineStyle(element_id) => {
                node(element_id).map(|element| CSSReceiver::InlineStyle {
                    element,
                    element_id,
                })
            }
            CSSWrapperKey::ComputedStyle(element_id) => {
                node(element_id).map(|element| CSSReceiver::ComputedStyle {
                    element,
                    element_id,
                })
            }
            CSSWrapperKey::StyleSheet(sheet) => Some(CSSReceiver::StyleSheet(sheet)),
            CSSWrapperKey::RuleList(sheet) => Some(CSSReceiver::RuleList(sheet)),
            CSSWrapperKey::Rule(sheet, index) => Some(CSSReceiver::Rule(sheet, index)),
            CSSWrapperKey::FontFaceSet(document) => {
                node(document).map(|document| CSSReceiver::FontFaceSet { document })
            }
        })
    }

    /// Whether CSS wrapper `id` implements the CSS interface `interface`
    /// (`None` when `id` is no CSS wrapper or `interface` is no CSS
    /// interface: FontFaceSet's EventTarget brand is the target's own).
    pub(super) fn CSSImplements(&self, id: HostObjectId, interface: &str) -> Option<bool> {
        if GeneratedBindings().Area(interface) != Some(IDLArea::Css) && interface != "CSSStyleRule" {
            return None;
        }
        let receiver = self.CSSReceiverOf(id)?;
        if interface == "CSSStyleRule" {
            return Some(matches!(receiver, Some(CSSReceiver::Rule(..))));
        }
        Some(receiver.is_some_and(|receiver| webapi_css::bindings::Implements(interface, &receiver)))
    }

    /// Dispatch `member` on CSS wrapper `id` through the most derived
    /// generated CSS interface that declares it and that the receiver
    /// implements. `None` when `id` is no CSS wrapper or no such interface
    /// declares `member`.
    pub(super) fn DispatchCSS(
        &mut self,
        id: HostObjectId,
        operation: IDLOperation,
        member: &str,
        arguments: &[HostValue],
    ) -> Option<HostResult> {
        let receiver = match self.CSSReceiverOf(id)? {
            Some(receiver) => receiver,
            None => return Some(Self::type_error("host object no longer exists")),
        };
        let registry = GeneratedInterfaces();
        let mut selected: Option<&IDLInterfaceEntry> = None;
        for &entry in registry.Declaring(member) {
            if GeneratedBindings().Area(entry.name) != Some(IDLArea::Css)
                || !webapi_css::bindings::Implements(entry.name, &receiver)
            {
                continue;
            }
            if selected.map_or(true, |current| registry.Inherits(entry.name, current.name)) {
                selected = Some(entry);
            }
        }
        let interface = selected?.name;
        Some(self.DispatchCSSReceiver(interface, receiver, operation, member, arguments))
    }

    /// Run one generated CSS member on `receiver`; a mutation it asks for is
    /// emitted after the dispatch returned, then its result is returned.
    pub(super) fn DispatchCSSReceiver(
        &mut self,
        interface: &str,
        receiver: CSSReceiver,
        operation: IDLOperation,
        member: &str,
        arguments: &[HostValue],
    ) -> HostResult {
        let operation = {
            let wrappers = CSSWrapperIds {
                table: &self.css_wrappers,
                next: &self.next_collection_id,
            };
            let host = &mut self.services.host;
            let services = CSSBindingServices {
                document_owner: &self.document,
                cssom_document: host.cssom_document.as_ref(),
                cssom_world: &self.cssom_world,
                wrappers: &wrappers,
                doors: RefCell::new(CSSDoors {
                    invalidate_style: host.invalidate_style.as_mut(),
                    emit_style_sheet: host.emit_style_sheet.as_mut(),
                    update_style: host.update_style.as_mut(),
                    read_metric: host.read_metric.as_mut(),
                    read_font_loading: host.read_font_loading.as_mut(),
                }),
            };
            webapi_css::bindings::Dispatch(
                interface, receiver, &services, operation, member, arguments,
            )
        };
        match operation {
            None => Self::unhandled(),
            Some(CSSOperation::Done(result)) => result,
            Some(CSSOperation::Mutate { mutation, result }) => {
                let mut trace = browser_tracing::span("dom", "DOMMutationHost");
                trace.set("mutation_type", mutation.mutation_type as u8 as f64);
                self.EmitOwnedMutation(mutation);
                result
            }
        }
    }

    /// A host property read on a CSS wrapper that resolves members on the
    /// host path (CSSRuleList): the indexed getter, then its attributes.
    pub(super) fn CSSPropertyGet(&mut self, id: HostObjectId, member: &str) -> HostResult {
        if let Some(index) = webapi_css::css_style_declaration::CSSStyleArrayIndex(member) {
            let result = self
                .DispatchCSS(
                    id,
                    IDLOperation::Call,
                    "item",
                    &[HostValue::Number(index as f64)],
                )
                .unwrap_or_else(Self::unhandled);
            // An index past the end is no supported property index.
            return if matches!(result.value, HostValue::Null(_)) {
                Self::unhandled()
            } else {
                result
            };
        }
        self.DispatchCSS(id, IDLOperation::Get, member, &[])
            .unwrap_or_else(Self::unhandled)
    }

    /// `new CSSStyleSheet(options)` ([CallWith=Document]: the window's
    /// document constructs it).
    pub(super) fn ConstructCSSStyleSheet(&mut self, arguments: &[HostValue]) -> HostResult {
        let document = self.document.borrow().GetDocument().Root();
        self.DispatchCSSReceiver(
            "CSSStyleSheet",
            CSSReceiver::StyleSheetConstructor { document },
            IDLOperation::Construct,
            "constructor",
            arguments,
        )
    }

    /// CSSComputedStyleDeclaration's named property callbacks
    /// (V8CSSStyleDeclaration's interceptor on a computed declaration):
    /// reads are getPropertyValue of the resolved property, writes of a
    /// supported property throw NoModificationAllowedError
    /// (css_computed_style_declaration.cc SetPropertyInternal).
    pub(super) fn CallComputedStyleNamedProperty(
        &mut self,
        element_id: HostObjectId,
        member: &str,
        arguments: &[HostValue],
    ) -> HostResult {
        let key = match arguments.first() {
            Some(HostValue::String(key)) => key.as_str(),
            _ => return Self::unhandled(),
        };
        if webapi_css::css_style_declaration::CSSStyleArrayIndex(key).is_some() {
            return Self::unhandled();
        }
        let Some(property) = webapi_css::css_style_declaration::CssPropertyInfo(key) else {
            return Self::unhandled();
        };
        match member {
            "__cssStyleNamedQuery" => Self::value(HostValue::Boolean(true)),
            "__cssStyleNamedSet" => HostResult {
                thrown: Some(self.CreateNativeDOMException(
                    "NoModificationAllowedError",
                    &format!(
                        "Failed to set the '{key}' property on 'CSSStyleDeclaration': These styles are computed, and therefore the '{}' property is read-only.",
                        property.name
                    ),
                )),
                ..HostResult::default()
            },
            _ => {
                let Some(element) = self.node(element_id) else {
                    return Self::type_error("host object no longer exists");
                };
                webapi_css::computed_style::GetPropertyValue(
                    &self.document,
                    element_id,
                    element,
                    &property.name,
                    self.services.host.update_style.as_mut(),
                    self.services.host.read_metric.as_mut(),
                )
                .unwrap_or_else(Self::unhandled)
            }
        }
    }
}
