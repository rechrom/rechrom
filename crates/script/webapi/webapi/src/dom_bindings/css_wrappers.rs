//! Handoffs to the CSS area's wrapper routing (`webapi_css::css_wrappers`):
//! this realm lends its CSSOM wrapper table, FontFaceSet states and the CSS
//! doors; the Window store is the area's `CSSWindowStore`.
use super::*;
use webapi_css::bindings::{CSSDoors, CSSOperation, CSSReceiver};
use webapi_css::css_wrappers::{CSSArea, Finish};
pub(super) use webapi_css::wrapper_table::{CSSWrapperKey, CSSWrapperTable};

impl webapi_css::css_wrappers::CSSWindowStore for window_store::WindowWrapperStore {
    fn CreateEventTargetWrapper(&self) -> Option<u64> {
        self.CreateGenericEventTarget()
    }
    fn WrapperValue(&self, id: u64) -> HostValue {
        self.NativeValue(id)
    }
    fn PostWindowTask(&self, task: Box<dyn FnOnce(&mut dyn JavaScriptHostRuntime)>) -> bool {
        window_store::WindowWrapperStore::PostWindowTask(self, task)
    }
    fn WindowTaskPoster(&self) -> webapi_css::font_face::WindowTaskPoster {
        window_store::WindowWrapperStore::WindowTaskPoster(self)
    }
}

/// This realm's CSS area state (field borrows, so the doors stay free).
macro_rules! css_area {
    ($bindings:expr) => {
        CSSArea {
            document: &$bindings.document,
            wrappers: &$bindings.css_wrappers,
            next_id: &$bindings.next_collection_id,
            font_face_sets: &$bindings.font_face_sets,
            cssom_world: &$bindings.cssom_world,
            store: &*$bindings.native_store,
        }
    };
}

/// The CSS doors of the Page's `DOMBindingsHost`.
fn Doors(host: &mut DOMBindingsHost) -> (Option<&webapi_css::css_style_declaration::CSSOMDocument>, CSSDoors<'_>) {
    let doors = CSSDoors {
        invalidate_style: host.invalidate_style.as_mut(),
        emit_style_sheet: host.emit_style_sheet.as_mut(),
        update_style: host.update_style.as_mut(),
        read_metric: host.read_metric.as_mut(),
        read_custom_property: host.read_custom_property.as_mut(),
        read_font_loading: host.read_font_loading.as_mut(),
        font_faces: host.font_faces.clone(),
    };
    (host.cssom_document.as_ref(), doors)
}

impl DOMJavaScriptBindings {
    fn FinishCSS(&self, operation: Option<CSSOperation>) -> HostResult {
        Finish(operation, &|mutation| self.EmitOwnedMutation(mutation))
    }

    pub(super) fn PrepareStyleDeclaration(&self, key: CSSWrapperKey) -> HostContinuation {
        css_area!(self).PrepareStyleDeclaration(key, self.prototypes.get("CSSStyleDeclaration").cloned())
    }

    /// The `style` host member of a CSSRule wrapper (CSSStyleRule::style,
    /// CSSFontFaceRule::style, ...): the rule's one
    /// StyleRuleCSSStyleDeclaration, whose named properties are
    /// intercepted as an element's inline declaration's are. `None` when
    /// `rule` is no rule wrapper with a style.
    pub(super) fn PrepareRuleStyle(&self, rule: HostObjectId) -> Option<HostContinuation> {
        let key = css_area!(self).RuleStyleKey(rule)?;
        Some(self.PrepareStyleDeclaration(key))
    }

    pub(super) fn OwnedStyleSheet(&self, element: HostObjectId) -> HostResult {
        css_area!(self).OwnedStyleSheet(element)
    }

    pub(super) fn DocumentFonts(&self, document: HostObjectId) -> HostResult {
        css_area!(self).DocumentFonts(document)
    }

    pub(super) fn PrepareFontFaceSetReady(&mut self, receiver: HostObjectId) -> Option<HostContinuation> {
        css_area!(self).PrepareFontFaceSetReady(self.services.host.read_font_loading.as_mut(), receiver)
    }

    pub fn FontFaceSetDidLayout(&mut self) {
        css_area!(self).FontFaceSetDidLayout(self.services.host.read_font_loading.as_mut())
    }

    pub(super) fn StyleSheetListOf(&self, scope: HostObjectId) -> HostResult {
        css_area!(self).StyleSheetListOf(scope)
    }

    pub(super) fn AdoptedStyleSheetsOf(&self, scope: HostObjectId) -> HostResult {
        css_area!(self).AdoptedStyleSheetsOf(scope)
    }

    pub(super) fn SetAdoptedStyleSheets(&mut self, scope: HostObjectId, sheets: &[HostValue]) -> HostResult {
        css_area!(self).SetAdoptedStyleSheets(Doors(&mut self.services.host).1, scope, sheets)
    }

    /// Whether `id` is a CSSStyleDeclaration wrapper of this realm: an
    /// element's inline or computed declaration, or a rule's
    /// StyleRuleCSSStyleDeclaration (`CSSWrapperTable::InterfaceName`'s
    /// CSSStyleDeclaration keys). Their ids come from the bindings' wrapper
    /// counter (`CSSWrapperIds::Id`).
    pub(super) fn IsStyleDeclarationWrapper(&self, id: HostObjectId) -> bool {
        matches!(
            self.css_wrappers.borrow().Key(id),
            Some(
                CSSWrapperKey::InlineStyle(_)
                    | CSSWrapperKey::ComputedStyle(..)
                    | CSSWrapperKey::RuleStyle(..)
            )
        )
    }

    pub(super) fn CSSReceiverOf(&self, id: HostObjectId) -> Option<Option<CSSReceiver>> {
        css_area!(self).ReceiverOf(id)
    }

    pub(super) fn CSSImplements(&self, id: HostObjectId, interface: &str) -> Option<bool> {
        css_area!(self).Implements(id, interface)
    }

    pub(super) fn DispatchCSS(&mut self, id: HostObjectId, operation: IDLOperation, member: &str, arguments: &[HostValue]) -> Option<HostResult> {
        let (cssom, doors) = Doors(&mut self.services.host);
        let dispatched = css_area!(self).Dispatch(cssom, doors, GeneratedInterfaces(), id, operation, member, arguments)?;
        Some(self.FinishCSS(dispatched))
    }

    pub(super) fn CSSPropertyGet(&mut self, id: HostObjectId, member: &str) -> HostResult {
        let (cssom, doors) = Doors(&mut self.services.host);
        let operation = css_area!(self).PropertyGet(cssom, doors, GeneratedInterfaces(), id, member);
        self.FinishCSS(operation)
    }

    pub(super) fn ConstructCSSStyleSheet(&mut self, arguments: &[HostValue]) -> HostResult {
        let (cssom, doors) = Doors(&mut self.services.host);
        let operation = css_area!(self).ConstructStyleSheet(cssom, doors, arguments);
        self.FinishCSS(operation)
    }

    /// `new FontFace(...)` (`webapi_css::font_face`).
    pub(super) fn ConstructFontFace(&mut self, arguments: &[HostValue]) -> HostResult {
        let (cssom, doors) = Doors(&mut self.services.host);
        let operation = css_area!(self).ConstructFontFace(cssom, doors, arguments);
        self.FinishCSS(operation)
    }

    /// FontFace.loaded / FontFace.load() / FontFaceSet.load (host members
    /// of the generated interfaces, `webapi_css::font_face`): the promise
    /// the area settles when the faces finish loading. `None` when
    /// `receiver` is no such wrapper.
    pub(super) fn PrepareFontPromise(
        &self,
        receiver: HostObjectId,
        member: &str,
        getter: bool,
        arguments: &[HostValue],
    ) -> Option<HostContinuation> {
        use webapi_css::css_wrappers::FontPromisePreparation;
        let host = self.services.host.font_faces.clone();
        let area = css_area!(self);
        let preparation = match (getter, member) {
            (true, "loaded") => FontPromisePreparation::Continuation(area.PrepareFontFaceLoaded(receiver)?),
            (false, "load") => match area.PrepareFontFaceLoad(host.clone(), receiver) {
                Some(continuation) => FontPromisePreparation::Continuation(continuation),
                None => area.PrepareFontFaceSetLoad(host, receiver, arguments)?,
            },
            _ => return None,
        };
        Some(match preparation {
            FontPromisePreparation::Continuation(continuation) => continuation,
            // ScriptPromise::RejectWithDOMException.
            FontPromisePreparation::Reject { name, message } => {
                let thrown = self.CreateNativeDOMExceptionValues(
                    HostValue::String(name.into()),
                    HostValue::String(message),
                );
                Box::new(move |runtime| {
                    webapi_bindings::host_result::ToResolvedPromise(
                        HostResult {
                            thrown: Some(thrown),
                            ..Default::default()
                        },
                        runtime,
                    )
                })
            }
        })
    }

    /// CSSComputedStyleDeclaration's named property callbacks
    /// (`webapi_css::computed_style::ComputedStyleNamedProperty`), whose
    /// DOMExceptions are this realm's records.
    pub(super) fn CallComputedStyleNamedProperty(&mut self, element_id: HostObjectId, pseudo: webapi_css::computed_style::ComputedStylePseudo, member: &str, arguments: &[HostValue]) -> HostResult {
        let element = self.node(element_id);
        let (next_id, classes, records, graph) = (&self.next_collection_id, &self.native_record_classes, &self.records, &self.host_graph);
        let exception = |name: &str, message: &str| Self::CreateDOMExceptionRecord(next_id, classes, records, graph, HostValue::String(name.into()), HostValue::String(message.into()));
        let host = &mut self.services.host;
        webapi_css::computed_style::ComputedStyleNamedProperty(&self.document, element, pseudo, member, arguments, &exception, host.update_style.as_mut(), host.read_metric.as_mut())
    }
}

impl DOMJavaScriptBindings {
    /// V8CSSStyleDeclaration's named/indexed property callbacks. The CSS area
    /// (`webapi_css::css_style_declaration`) resolves the call; the setter
    /// and getter re-enter this dispatch as Blink's interceptors call
    /// SetPropertyInternal / getPropertyValue.
    pub(super) fn CallCSSStyleDeclaration(
        &mut self,
        declaration: HostObjectId,
        member: &str,
        arguments: &[HostValue],
    ) -> HostResult {
        // The interceptor's holder is the declaration wrapper; its element
        // is the inline declaration's owner (`css_wrappers`).
        let key = self.css_wrappers.borrow().Key(declaration);
        let receiver = match key {
            Some(CSSWrapperKey::InlineStyle(element)) => element,
            Some(CSSWrapperKey::ComputedStyle(element, pseudo)) => {
                return self.CallComputedStyleNamedProperty(element, pseudo, member, arguments);
            }
            // A rule's StyleRuleCSSStyleDeclaration (`rule.style.color`).
            Some(CSSWrapperKey::RuleStyle(..)) => {
                let (cssom, doors) = Doors(&mut self.services.host);
                return css_area!(self).RuleStyleNamedProperty(cssom, doors, declaration, member, arguments);
            }
            _ => return Self::type_error("Illegal invocation"),
        };
        let owner = self.document.borrow();
        let call = webapi_css::css_style_declaration::ResolveNamedPropertyCall(
            owner.GetDocument(),
            receiver,
            member,
            arguments,
        );
        drop(owner);
        match call {
            webapi_css::css_style_declaration::NamedPropertyCall::Done(result) => result,
            webapi_css::css_style_declaration::NamedPropertyCall::Set(property, value) => self
                .SetInlineStyleDeclaration(
                    receiver,
                    InlineStyleProperty::Resolved(&*property),
                    value,
                    "",
                ),
            // AnonymousNamedGetter -> getPropertyValue (the CSS area's).
            webapi_css::css_style_declaration::NamedPropertyCall::Get(property) => {
                let owner = self.document.borrow();
                let document = owner.GetDocument();
                let Some(index) = document.FindNodeById(receiver) else {
                    return Self::type_error("host object no longer exists");
                };
                Self::value(HostValue::String(
                    webapi_css::css_style_declaration::GetPropertyValue(
                        document,
                        index,
                        &property.name,
                        self.services.host.cssom_document.as_ref(),
                        &self.cssom_world,
                    ),
                ))
            }
        }
    }
    /// AbstractPropertySetCSSStyleDeclaration::SetPropertyInternal in the CSS
    /// area; this branch emits the InlineStyleChanged mutation it returns.
    pub(super) fn SetInlineStyleDeclaration(
        &self,
        receiver: HostObjectId,
        property: InlineStyleProperty<'_>,
        value: &str,
        priority: &str,
    ) -> HostResult {
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        let Some(index) = document.FindNodeById(receiver) else {
            return Self::type_error("host object no longer exists");
        };
        let mutation = webapi_css::css_style_declaration::SetPropertyInternal(
            document,
            receiver,
            index,
            property,
            value,
            priority,
            self.services.host.cssom_document.as_ref(),
            &self.cssom_world,
        );
        drop(owner);
        if let Some(mutation) = mutation {
            self.EmitOwnedMutation(mutation);
        }
        HostResult::default()
    }
}
