//! The facade's routing of the generated CSS interfaces' host calls to
//! `webapi_css::bindings::Dispatch`; the wrapper ids live in the CSS area's
//! `webapi_css::wrapper_table`.
use super::*;
use webapi_css::bindings::{CSSBindingServices, CSSDoors, CSSOperation, CSSReceiver};
pub(super) use webapi_css::wrapper_table::{CSSWrapperIds, CSSWrapperKey, CSSWrapperTable};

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

    /// The wrapper of an element's CSSStyleDeclaration (`key`: its inline
    /// declaration, ElementCSSInlineStyle::style, or its computed one,
    /// Window::getComputedStyle). The declaration's wrapper is a V8
    /// CSSStyleDeclaration instance whose named properties are intercepted
    /// natively (V8CSSStyleDeclaration NamedPropertyHandlerConfiguration ->
    /// CSSStyleDeclaration::AnonymousNamedGetter/Setter,
    /// css_style_declaration.cc:173-243); creating it needs the runtime, so
    /// the first read creates it in a continuation and later reads answer
    /// that same wrapper ([SameObject]: element.cc EnsureElementRareData().
    /// EnsureInlineCSSStyleDeclaration keeps one declaration per element;
    /// the runtime keeps the interceptor object as the id's wrapper).
    /// Rechrom keeps one computed declaration per element as well (Blink's
    /// [NewObject] getComputedStyle creates one per call).
    pub(super) fn PrepareStyleDeclaration(&self, key: CSSWrapperKey) -> HostContinuation {
        let element = match key {
            CSSWrapperKey::InlineStyle(element) | CSSWrapperKey::ComputedStyle(element) => element,
            _ => unreachable!("PrepareStyleDeclaration takes an element declaration key"),
        };
        let is_element = self.node(element).is_some_and(|index| {
            self.document.borrow().GetDocument().Node(index).Type() == DOMNodeType::kElement
        });
        if !is_element {
            return Box::new(|_| Self::type_error("Illegal invocation"));
        }
        let declaration = self.CSSWrapperId(key);
        if !self.css_wrappers.borrow_mut().MarkInterceptorCreated(declaration) {
            return Box::new(move |_| {
                Self::value(HostValue::Object(HostObjectRef { id: declaration }))
            });
        }
        let binding = javascript::javascript_runtime::HostNamedPropertiesBinding {
            wrapper: true,
            holder: HostValue::Object(HostObjectRef { id: declaration }),
            prototype: self
                .prototypes
                .get("CSSStyleDeclaration")
                .cloned()
                .map_or_else(HostValue::default, HostValue::JavaScriptValue),
            getter: "__cssStyleNamedGet".into(),
            setter: "__cssStyleNamedSet".into(),
            query: "__cssStyleNamedQuery".into(),
            setter_conversion:
                javascript::javascript_runtime::HostNamedSetterConversion::LegacyNullToEmptyString,
            // The CSS area answers no deleter and enumerates no property
            // names yet.
            deleter: String::new(),
            enumerator: String::new(),
        };
        Box::new(move |runtime| runtime.CreateNamedPropertiesObject(&binding))
    }

    /// LinkStyle::sheet of `element` (HTMLStyleElement / HTMLLinkElement):
    /// the generated CSSStyleSheet wrapper of the document's sheet whose
    /// owner node is `element` (Document::StyleSheets order), null without
    /// one.
    pub(super) fn OwnedStyleSheet(&self, element: HostObjectId) -> HostResult {
        let position = {
            let owner = self.document.borrow();
            let document = owner.GetDocument();
            let root = document.Root();
            document
                .StyleSheetsForNode(root)
                .iter()
                .position(|sheet| sheet.owner_node_id == element)
                .map(|position| (root, position))
        };
        let Some((scope, position)) = position else {
            return Self::value(HostValue::Null(Default::default()));
        };
        let id = self.CSSWrapperId(CSSWrapperKey::StyleSheet(
            webapi_css::style_sheet::StyleSheetRef::TreeScope { scope, position },
        ));
        Self::value(HostValue::Object(HostObjectRef { id }))
    }

    /// FontFaceSource::fonts (font_face_source.idl, a host member of the
    /// generated Document): FontFaceSetDocument::From(document), the
    /// Document's one FontFaceSet, whose native object is a generic
    /// EventTarget of the Window's store bound to the CSS wrapper key.
    pub(super) fn DocumentFonts(&self, document: HostObjectId) -> HostResult {
        let existing = self
            .css_wrappers
            .borrow()
            .Id(CSSWrapperKey::FontFaceSet(document));
        let id = match existing {
            Some(id) => id,
            None => {
                let Some(id) = self.native_store.CreateGenericEventTarget() else {
                    return Self::type_error("the Window execution context is destroyed");
                };
                self.css_wrappers
                    .borrow_mut()
                    .Bind(CSSWrapperKey::FontFaceSet(document), id);
                id
            }
        };
        self.FontFaceSetDocument(document);
        Self::value(HostValue::Object(HostObjectRef { id }))
    }

    /// The Document's FontFaceSet ready state.
    fn FontFaceSetDocument(
        &self,
        document: HostObjectId,
    ) -> Rc<webapi_css::font_face_set::FontFaceSetDocument> {
        self.font_face_sets
            .borrow_mut()
            .entry(document)
            .or_default()
            .clone()
    }

    /// FontFaceSetDocument::ready (a host member of the generated
    /// FontFaceSet, Promise<FontFaceSet> with [CallWith=ScriptState]),
    /// prepared with the loader's current font-loading state.
    pub(super) fn PrepareFontFaceSetReady(&mut self, receiver: HostObjectId) -> Option<HostContinuation> {
        let Some(Some(CSSReceiver::FontFaceSet { document })) = self.CSSReceiverOf(receiver) else {
            return None;
        };
        let document_id = self.document.borrow().GetDocument().Node(document).Id();
        let state = self.FontFaceSetDocument(document_id);
        let loading = webapi_css::font_face_set::IsLoading(self.services.host.read_font_loading.as_mut());
        let fonts = self.native_store.NativeValue(receiver);
        let ready = state.clone();
        let continuation: HostContinuation =
            Box::new(move |runtime| ready.Ready(loading, &fonts, runtime));
        // A FontFaceSet first read after the load's last layout has no later
        // layout to signal it: run its DidLayout now.
        self.FontFaceSetDidLayout();
        Some(continuation)
    }

    /// LocalFrameView::PerformPostLayoutTasks -> FontFaceSetDocument::
    /// DidLayout (local_frame_view.cc:1894-1920; font_face_set_document.cc:
    /// 78-87, 237-248): after the load event, a Document whose ready
    /// property is pending and whose fonts finished loading posts the
    /// FontLoading task that runs FireDoneEventIfPossible on the Window's
    /// task source.
    pub fn FontFaceSetDidLayout(&mut self) {
        let (document_id, load_finished) = {
            let owner = self.document.borrow();
            let document = owner.GetDocument();
            (
                document.Node(document.Root()).Id(),
                document.ReadyState() == dom::document_parser_lifecycle::DocumentReadyState::Complete,
            )
        };
        if !load_finished {
            return;
        }
        let Some(state) = self.font_face_sets.borrow().get(&document_id).cloned() else {
            return;
        };
        let loading = webapi_css::font_face_set::IsLoading(self.services.host.read_font_loading.as_mut());
        if !state.DidLayout(loading) {
            return;
        }
        let fonts = self
            .css_wrappers
            .borrow()
            .Id(CSSWrapperKey::FontFaceSet(document_id))
            .map(|id| self.native_store.NativeValue(id))
            .unwrap_or_default();
        self.native_store.PostWindowTask(Box::new(move |runtime| {
            // FireDoneEventIfPossible re-checks after the task's delay; the
            // loader state was read when the task was posted.
            state.FireDoneEvent(false, &fonts, runtime);
        }));
    }

    /// DocumentOrShadowRoot::styleSheets ([SameObject] StyleSheetList of
    /// the Document or ShadowRoot `scope`).
    pub(super) fn StyleSheetListOf(&self, scope: HostObjectId) -> HostResult {
        let id = self.CSSWrapperId(CSSWrapperKey::StyleSheetList(scope));
        Self::value(HostValue::Object(HostObjectRef { id }))
    }

    /// DocumentOrShadowRoot::adoptedStyleSheets' getter (the Rechrom
    /// FrozenArray spelling of its ObservableArray<CSSStyleSheet>): a new
    /// Array of the adopted sheets' wrappers (TreeScope::
    /// EnsureAdoptedStyleSheets, tree_scope.cc:447-454).
    pub(super) fn AdoptedStyleSheetsOf(&self, scope: HostObjectId) -> HostResult {
        let Some(index) = self.node(scope) else {
            return Self::type_error("Illegal invocation");
        };
        let sheets = {
            let owner = self.document.borrow();
            webapi_css::style_sheet::AdoptedStyleSheets(owner.GetDocument(), index)
        };
        Self::value(HostValue::Array(
            sheets
                .into_iter()
                .map(|sheet| {
                    HostValue::Object(HostObjectRef {
                        id: self.CSSWrapperId(CSSWrapperKey::StyleSheet(sheet)),
                    })
                })
                .collect(),
        ))
    }

    /// The adoptedStyleSheets setter (TreeScope::OnAdoptedStyleSheetSet,
    /// tree_scope.cc:479-500): every element must be a CSSStyleSheet
    /// (TypeError) and constructed (NotAllowedError); the scope then adopts
    /// them in order.
    pub(super) fn SetAdoptedStyleSheets(&mut self, scope: HostObjectId, sheets: &[HostValue]) -> HostResult {
        let Some(index) = self.node(scope) else {
            return Self::type_error("Illegal invocation");
        };
        let mut identities = Vec::with_capacity(sheets.len());
        for sheet in sheets {
            let key = match sheet {
                HostValue::Object(sheet) => self.css_wrappers.borrow().Key(sheet.id),
                _ => None,
            };
            match key {
                Some(CSSWrapperKey::StyleSheet(webapi_css::style_sheet::StyleSheetRef::Constructed(identity))) => {
                    identities.push(HostValue::Number(identity as f64))
                }
                Some(CSSWrapperKey::StyleSheet(_)) => {
                    return webapi_bindings::dom_exception::DOMExceptionRecord(
                        "NotAllowedError",
                        "Can't adopt non-constructed stylesheets.",
                    )
                }
                _ => {
                    return Self::type_error(
                        "Failed to set the 'adoptedStyleSheets' property: Failed to convert value to 'CSSStyleSheet'.",
                    )
                }
            }
        }
        webapi_css::style_sheet::Call(
            &self.document,
            index,
            "setAdoptedStyleSheets",
            &identities,
            self.services.host.invalidate_style.as_mut(),
            self.services.host.emit_style_sheet.as_mut(),
        )
    }

    /// The area receiver of CSS wrapper `id`: `None` when `id` is no CSS
    /// wrapper, `Some(None)` when its element is gone.
    pub(super) fn CSSReceiverOf(&self, id: HostObjectId) -> Option<Option<CSSReceiver>> {
        self.css_wrappers.borrow().Receiver(id, &|element| self.node(element))
    }

    /// Whether CSS wrapper `id` implements the CSS interface `interface`
    /// (`None` when `id` is no CSS wrapper or `interface` is no CSS
    /// interface: FontFaceSet's EventTarget brand is the target's own).
    pub(super) fn CSSImplements(&self, id: HostObjectId, interface: &str) -> Option<bool> {
        if GeneratedBindings().Area(interface) != Some(IDLArea::Css) {
            return None;
        }
        let receiver = self.CSSReceiverOf(id)?;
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
    /// (`webapi_css::computed_style::ComputedStyleNamedProperty`).
    pub(super) fn CallComputedStyleNamedProperty(
        &mut self,
        element_id: HostObjectId,
        member: &str,
        arguments: &[HostValue],
    ) -> HostResult {
        let element = self.node(element_id);
        let (next_id, classes, records, graph) = (
            &self.next_collection_id,
            &self.native_record_classes,
            &self.records,
            &self.host_graph,
        );
        let exception = |name: &str, message: &str| {
            Self::CreateDOMExceptionRecord(
                next_id,
                classes,
                records,
                graph,
                HostValue::String(name.into()),
                HostValue::String(message.into()),
            )
        };
        let host = &mut self.services.host;
        webapi_css::computed_style::ComputedStyleNamedProperty(
            &self.document,
            element_id,
            element,
            member,
            arguments,
            &exception,
            host.update_style.as_mut(),
            host.read_metric.as_mut(),
        )
    }
}
