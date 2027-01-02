//! The routing of the generated CSS interfaces' host calls over this
//! realm's CSSOM wrappers (`wrapper_table`): the declaration interceptors
//! (V8CSSStyleDeclaration named properties), LinkStyle::sheet,
//! DocumentOrShadowRoot.styleSheets / adoptedStyleSheets, FontFaceSource
//! .fonts and FontFaceSetDocument's ready / DidLayout, and the selection of
//! the most derived generated CSS interface for a member (`bindings::
//! Dispatch`).
//!
//! [`CSSArea`] is the facade's per-realm state of this area, lent for one
//! host call; [`CSSWindowStore`] is the Window store as this area reaches
//! it (one generic EventTarget per FontFaceSet, wrapper values, the
//! Window's task queue).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dom::dom_mutation::DOMMutation;
use dom::persistent_document::DOMNodeType;
use dom::DOM;
use javascript::javascript_runtime::{
    HostContinuation, HostObjectRef, HostResult, HostValue, JavaScriptHostRuntime, JavaScriptValue,
};
use webapi_bindings::host_result::{type_error, unhandled, value};
use webapi_bindings::idl::{IDLOperation, IDLRegistry};

use dom::font_loading::FontFace as DOMFontFace;

use crate::bindings::{CSSBindingServices, CSSDoors, CSSOperation, CSSReceiver, CSSWrappers};
use crate::css_style_declaration::{CSSOMDocument, CSSOMWorldSlot};
use crate::doors::FontFaceHost;
use crate::font_face_set::FontFaceSetDocument;
use crate::wrapper_table::{CSSWrapperIds, CSSWrapperKey, CSSWrapperTable};

/// The Window's native wrapper store as this area reaches it.
pub trait CSSWindowStore {
    /// A new generic EventTarget of the store (a FontFaceSet's native
    /// object); `None` once the context is destroyed.
    fn CreateEventTargetWrapper(&self) -> Option<u64>;
    /// The script value of wrapper `id` in the Window's namespace.
    fn WrapperValue(&self, id: u64) -> HostValue;
    /// One task with the realm runtime on the Window's host task queue.
    fn PostWindowTask(&self, task: Box<dyn FnOnce(&mut dyn JavaScriptHostRuntime)>) -> bool;
    /// An owned PostWindowTask for later settlements (a font promise
    /// settled when its faces finish loading); it posts nothing once the
    /// Window is gone.
    fn WindowTaskPoster(&self) -> crate::font_face::WindowTaskPoster;
}

/// A FontFace / FontFaceSet promise member prepared by the area: the
/// continuation that creates the promise with the realm runtime, or the
/// DOMException its promise rejects with at once (the facade creates the
/// exception record).
pub enum FontPromisePreparation {
    Continuation(HostContinuation),
    Reject { name: &'static str, message: String },
}

/// Whether `interface` is one of this area's generated interfaces.
pub fn IsCSSInterface(interface: &str) -> bool {
    crate::bindings::INTERFACES.iter().any(|entry| entry.name == interface)
        || (dom::font_loading::FONT_LOADING_API
            && crate::idl::FONT_LOADING_INTERFACES.iter().any(|entry| entry.name == interface))
}

/// Return a dispatched member's result, emitting the mutation it asks for
/// (Element::InlineStyleChanged) through `emit` first.
pub fn Finish(operation: Option<CSSOperation>, emit: &dyn Fn(DOMMutation)) -> HostResult {
    match operation {
        None => unhandled(),
        Some(CSSOperation::Done(result)) => result,
        Some(CSSOperation::Mutate { mutation, result }) => {
            let mut trace = browser_tracing::span("dom", "DOMMutationHost");
            trace.set("mutation_type", mutation.mutation_type as u8 as f64);
            emit(mutation);
            result
        }
    }
}

/// The facade's per-realm state of this area, lent for one host call.
pub struct CSSArea<'a> {
    pub document: &'a Rc<RefCell<DOM>>,
    /// The CSSOM wrappers of the generated CSS interfaces.
    pub wrappers: &'a RefCell<CSSWrapperTable>,
    /// The facade's wrapper id allocator.
    pub next_id: &'a Cell<u64>,
    pub cssom_world: &'a CSSOMWorldSlot,
    pub store: &'a dyn CSSWindowStore,
}

impl CSSArea<'_> {
    fn node(&self, id: u64) -> Option<usize> {
        self.document.borrow().GetDocument().FindNodeById(id)
    }

    fn Ids(&self) -> CSSWrapperIds<'_> {
        CSSWrapperIds {
            table: self.wrappers,
            next: self.next_id,
        }
    }

    /// The wrapper id of `key`, allocated on first use.
    pub fn WrapperId(&self, key: CSSWrapperKey) -> u64 {
        self.Ids().Id(key)
    }

    /// The wrapper of an element's CSSStyleDeclaration (`key`: its inline
    /// declaration, ElementCSSInlineStyle::style, or its computed one,
    /// Window::getComputedStyle). The declaration's wrapper is a V8
    /// CSSStyleDeclaration instance (`prototype`) whose named properties are
    /// intercepted natively (V8CSSStyleDeclaration
    /// NamedPropertyHandlerConfiguration -> CSSStyleDeclaration::
    /// AnonymousNamedGetter/Setter, css_style_declaration.cc:173-243);
    /// creating it needs the runtime, so the first read creates it in a
    /// continuation and later reads answer that same wrapper ([SameObject]:
    /// element.cc EnsureElementRareData().EnsureInlineCSSStyleDeclaration
    /// keeps one declaration per element; the runtime keeps the interceptor
    /// object as the id's wrapper). Rechrom keeps one computed declaration
    /// per element as well (Blink's [NewObject] getComputedStyle creates
    /// one per call).
    pub fn PrepareStyleDeclaration(&self, key: CSSWrapperKey, prototype: Option<JavaScriptValue>) -> HostContinuation {
        match key {
            CSSWrapperKey::InlineStyle(element) | CSSWrapperKey::ComputedStyle(element, _) => {
                let is_element = self.node(element).is_some_and(|index| {
                    self.document.borrow().GetDocument().Node(index).Type() == DOMNodeType::kElement
                });
                if !is_element {
                    return Box::new(|_| type_error("Illegal invocation"));
                }
            }
            // A rule's StyleRuleCSSStyleDeclaration (CSSStyleRule::style,
            // CSSFontFaceRule::style, ...): one per rule wrapper.
            CSSWrapperKey::RuleStyle(..) => {}
            _ => unreachable!("PrepareStyleDeclaration takes a declaration key"),
        }
        let declaration = self.WrapperId(key);
        if !self.wrappers.borrow_mut().MarkInterceptorCreated(declaration) {
            return Box::new(move |_| value(HostValue::Object(HostObjectRef { id: declaration })));
        }
        // css_style_declaration.idl's named getter / setter (the generated
        // registry entry; its deleter stays commented out) with the
        // setter's [LegacyNullToEmptyString] conversion. The CSS area
        // enumerates no property names yet.
        let binding = webapi_bindings::named_properties::NamedPropertiesBinding(
            &crate::idl::CSSStyleDeclaration_INTERFACE,
            HostValue::Object(HostObjectRef { id: declaration }),
            prototype.map_or_else(HostValue::default, HostValue::JavaScriptValue),
            javascript::javascript_runtime::HostNamedSetterConversion::LegacyNullToEmptyString,
            false,
        );
        Box::new(move |runtime| runtime.CreateNamedPropertiesObject(&binding))
    }

    /// LinkStyle::sheet of `element` (HTMLStyleElement / HTMLLinkElement):
    /// the generated CSSStyleSheet wrapper of the document's sheet whose
    /// owner node is `element` (Document::StyleSheets order), null without
    /// one.
    pub fn OwnedStyleSheet(&self, element: u64) -> HostResult {
        let key = {
            let mut owner = self.document.borrow_mut();
            let document = owner.GetDocumentMut();
            let position = document.StyleSheets(None).iter().position(|sheet| {
                sheet.owner_node_id == element && document.StyleSheetTreeScope(sheet).is_some()
            });
            let Some(position) = position else {
                return value(HostValue::Null(Default::default()));
            };
            document.WrapStyleSheet(position)
        };
        let id = self.WrapperId(CSSWrapperKey::StyleSheet(
            crate::style_sheet::StyleSheetRef::TreeScope(key),
        ));
        value(HostValue::Object(HostObjectRef { id }))
    }

    /// FontFaceSource::fonts (font_face_source.idl, a host member of the
    /// generated Document): FontFaceSetDocument::From(document), the
    /// Document's one FontFaceSet, whose native object is a generic
    /// EventTarget of the Window's store bound to the CSS wrapper key.
    pub fn DocumentFonts(&self, document: u64) -> HostResult {
        let existing = self.wrappers.borrow().Id(CSSWrapperKey::FontFaceSet(document));
        let id = match existing {
            Some(id) => id,
            None => {
                let Some(id) = self.store.CreateEventTargetWrapper() else {
                    return type_error("the Window execution context is destroyed");
                };
                self.wrappers.borrow_mut().Bind(CSSWrapperKey::FontFaceSet(document), id);
                id
            }
        };
        self.FontFaceSetDocument(document);
        value(HostValue::Object(HostObjectRef { id }))
    }

    /// The Document's FontFaceSet ready state.
    fn FontFaceSetDocument(&self, document: u64) -> Rc<FontFaceSetDocument> {
        self.wrappers.borrow_mut().FontFaceSetDocument(document)
    }

    /// FontFaceSetDocument::ready (a host member of the generated
    /// FontFaceSet, Promise<FontFaceSet> with [CallWith=ScriptState]),
    /// prepared with the loader's current font-loading state.
    pub fn PrepareFontFaceSetReady(
        &self,
        mut read_font_loading: Option<&mut crate::doors::ReadFontLoading>,
        receiver: u64,
    ) -> Option<HostContinuation> {
        let Some(Some(CSSReceiver::FontFaceSet { document })) = self.ReceiverOf(receiver) else {
            return None;
        };
        let document_id = self.document.borrow().GetDocument().Node(document).Id();
        let state = self.FontFaceSetDocument(document_id);
        let loading = crate::font_face_set::IsLoading(read_font_loading.as_mut().map(|read| &mut **read));
        let fonts = self.store.WrapperValue(receiver);
        let ready = state.clone();
        let continuation: HostContinuation = Box::new(move |runtime| ready.Ready(loading, &fonts, runtime));
        // A FontFaceSet first read after the load's last layout has no later
        // layout to signal it: run its DidLayout now.
        self.FontFaceSetDidLayout(read_font_loading);
        Some(continuation)
    }

    /// LocalFrameView::PerformPostLayoutTasks -> FontFaceSetDocument::
    /// DidLayout (local_frame_view.cc:1894-1920; font_face_set_document.cc:
    /// 78-87, 237-248): after the load event, a Document whose ready
    /// property is pending and whose fonts finished loading posts the
    /// FontLoading task that runs FireDoneEventIfPossible on the Window's
    /// task source.
    pub fn FontFaceSetDidLayout(&self, read_font_loading: Option<&mut crate::doors::ReadFontLoading>) {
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
        let Some(state) = self.wrappers.borrow().ExistingFontFaceSet(document_id) else {
            return;
        };
        let loading = crate::font_face_set::IsLoading(read_font_loading);
        if !state.DidLayout(loading) {
            return;
        }
        let fonts = self
            .wrappers
            .borrow()
            .Id(CSSWrapperKey::FontFaceSet(document_id))
            .map(|id| self.store.WrapperValue(id))
            .unwrap_or_default();
        self.store.PostWindowTask(Box::new(move |runtime| {
            // FireDoneEventIfPossible re-checks after the task's delay; the
            // loader state was read when the task was posted.
            state.FireDoneEvent(false, &fonts, runtime);
        }));
    }

    /// DocumentOrShadowRoot::styleSheets ([SameObject] StyleSheetList of
    /// the Document or ShadowRoot `scope`).
    pub fn StyleSheetListOf(&self, scope: u64) -> HostResult {
        let id = self.WrapperId(CSSWrapperKey::StyleSheetList(scope));
        value(HostValue::Object(HostObjectRef { id }))
    }

    /// The native backing list of the TreeScope's observable array. The
    /// bindings keep the exotic object's identity (tree_scope.cc:447-454).
    pub fn AdoptedStyleSheetsOf(&self, scope: u64) -> HostResult {
        let Some(index) = self.node(scope) else {
            return type_error("Illegal invocation");
        };
        let sheets = {
            let owner = self.document.borrow();
            crate::style_sheet::AdoptedStyleSheets(owner.GetDocument(), index)
        };
        value(HostValue::Array(
            sheets
                .into_iter()
                .map(|sheet| {
                    HostValue::Object(HostObjectRef {
                        id: self.WrapperId(CSSWrapperKey::StyleSheet(sheet)),
                    })
                })
                .collect(),
        ))
    }

    /// TreeScope::OnAdoptedStyleSheetSet (tree_scope.cc:479-501).
    fn ConstructedSheetIdentity(&self, value: &HostValue) -> Result<u64, HostResult> {
        let key = match value {
            HostValue::Object(sheet) => self.wrappers.borrow().Key(sheet.id),
            _ => None,
        };
        match key {
            Some(CSSWrapperKey::StyleSheet(crate::style_sheet::StyleSheetRef::Constructed(id))) => Ok(id),
            Some(CSSWrapperKey::StyleSheet(_)) => Err(webapi_bindings::dom_exception::DOMExceptionRecord(
                "NotAllowedError",
                "Can't adopt non-constructed stylesheets.",
            )),
            _ => Err(type_error("Failed to convert value to 'CSSStyleSheet'.")),
        }
    }

    /// Only the TreeScope stores the adopted sequence. Apply a converted
    /// assignment in order and invalidate once, including a successful
    /// prefix if an adoption callback rejects a later sheet
    /// (observable_array_exotic_object_handler.h:405-433, 493-528).
    pub fn SetAdoptedStyleSheets(
        &self,
        doors: CSSDoors<'_>,
        scope: u64,
        change: webapi_bindings::arguments::ObservableArrayMutation<'_>,
    ) -> HostResult {
        use webapi_bindings::arguments::ObservableArrayMutation as Mutation;
        let Some(index) = self.node(scope) else {
            return type_error("Illegal invocation");
        };
        let mut result = HostResult::default();
        let mut identities = match change {
            Mutation::Replace(sheets) => Vec::with_capacity(sheets.len()),
            _ => self.document.borrow().GetDocument().AdoptedStyleSheetsForTreeScope(index)
                .into_iter().map(|sheet| sheet.Identity()).collect(),
        };
        match change {
            Mutation::Replace(sheets) => {
                for sheet in sheets {
                    match self.ConstructedSheetIdentity(sheet) {
                        Ok(id) => identities.push(id),
                        Err(error) => {
                            result = error;
                            break;
                        }
                    }
                }
            }
            Mutation::Set(i, sheet) => {
                let id = match self.ConstructedSheetIdentity(sheet) {
                    Ok(id) => id,
                    Err(error) => return error,
                };
                if i == identities.len() {
                    identities.push(id);
                } else if let Some(slot) = identities.get_mut(i) {
                    *slot = id;
                } else {
                    return type_error("Invalid observable array index");
                }
            }
            Mutation::Truncate(length) => identities.truncate(length),
        }
        let changed = self.document.borrow_mut().GetDocumentMut().SetAdoptedStyleSheets(index, identities);
        match changed {
            Ok(true) => {
                if let Some(invalidate) = doors.invalidate_style {
                    invalidate();
                }
            }
            Ok(false) => {}
            Err(_) => return type_error("Cannot adopt stylesheet in this tree scope"),
        }
        result
    }

    /// The `style` host member of a CSSRule wrapper `id` (CSSStyleRule,
    /// CSSFontFaceRule, CSSKeyframeRule, CSSPageRule, CSSMarginRule,
    /// CSSNestedDeclarations, CSSPropertyRule): the declaration wrapper key
    /// of its rule. `None` when `id` is no such rule wrapper.
    pub fn RuleStyleKey(&self, id: u64) -> Option<CSSWrapperKey> {
        match self.wrappers.borrow().Key(id)? {
            CSSWrapperKey::Rule(sheet, path, kind) if kind.HasStyle() => {
                Some(CSSWrapperKey::RuleStyle(sheet, path))
            }
            _ => None,
        }
    }

    /// V8CSSStyleDeclaration's named / indexed property callbacks on a
    /// rule's declaration (`style_sheet::RuleStyleNamedProperty`).
    pub fn RuleStyleNamedProperty(
        &self,
        cssom_document: Option<&CSSOMDocument>,
        doors: CSSDoors<'_>,
        declaration: u64,
        member: &str,
        arguments: &[HostValue],
        exception: &dyn Fn(&str, &str) -> HostValue,
    ) -> HostResult {
        let Some(CSSWrapperKey::RuleStyle(sheet, rule)) = self.wrappers.borrow().Key(declaration) else {
            return type_error("Illegal invocation");
        };
        let wrappers = self.Ids();
        let services = CSSBindingServices {
            document_owner: self.document,
            cssom_document,
            cssom_world: self.cssom_world,
            wrappers: &wrappers,
            doors: RefCell::new(doors),
        };
        crate::style_sheet::RuleStyleNamedProperty(&services, sheet, rule, member, arguments, exception)
    }

    /// The area receiver of CSS wrapper `id`: `None` when `id` is no CSS
    /// wrapper, `Some(None)` when its element is gone.
    pub fn ReceiverOf(&self, id: u64) -> Option<Option<CSSReceiver>> {
        self.wrappers.borrow().Receiver(id, &|element| self.node(element))
    }

    /// Whether CSS wrapper `id` implements the CSS interface `interface`
    /// (`None` when `id` is no CSS wrapper or `interface` is no CSS
    /// interface: FontFaceSet's EventTarget brand is the target's own).
    pub fn Implements(&self, id: u64, interface: &str) -> Option<bool> {
        if !IsCSSInterface(interface) {
            return None;
        }
        let receiver = self.ReceiverOf(id)?;
        Some(receiver.is_some_and(|receiver| crate::bindings::Implements(interface, &receiver)))
    }

    /// Dispatch `member` on CSS wrapper `id` through the most derived
    /// generated CSS interface of `registry` that declares it and that the
    /// receiver implements. `None` when `id` is no CSS wrapper or no such
    /// interface declares `member`; [`Finish`] completes the operation.
    pub fn Dispatch(
        &self,
        cssom_document: Option<&CSSOMDocument>,
        doors: CSSDoors<'_>,
        registry: &IDLRegistry,
        id: u64,
        operation: IDLOperation,
        member: &str,
        arguments: &[HostValue],
    ) -> Option<Option<CSSOperation>> {
        let receiver = match self.ReceiverOf(id)? {
            Some(receiver) => receiver,
            None => return Some(Some(CSSOperation::Done(type_error("host object no longer exists")))),
        };
        // An iterable's step (`__idlIterate`) is no declared member: it runs
        // on the receiver's own interface (FontFaceSet).
        let interface = if member == "__idlIterate" {
            self.wrappers.borrow().InterfaceName(id)?
        } else {
            registry
                .MostDerivedDeclaring(member, |entry| {
                    IsCSSInterface(entry.name) && crate::bindings::Implements(entry.name, &receiver)
                })?
                .name
        };
        Some(self.DispatchReceiver(cssom_document, doors, interface, receiver, operation, member, arguments))
    }

    /// Run one generated CSS member on `receiver`; [`Finish`] emits the
    /// mutation it asks for, then returns its result.
    pub fn DispatchReceiver(
        &self,
        cssom_document: Option<&CSSOMDocument>,
        doors: CSSDoors<'_>,
        interface: &str,
        receiver: CSSReceiver,
        operation: IDLOperation,
        member: &str,
        arguments: &[HostValue],
    ) -> Option<CSSOperation> {
        let wrappers = self.Ids();
        let services = CSSBindingServices {
            document_owner: self.document,
            cssom_document,
            cssom_world: self.cssom_world,
            wrappers: &wrappers,
            doors: RefCell::new(doors),
        };
        crate::bindings::Dispatch(interface, receiver, &services, operation, member, arguments)
    }

    /// A host property read on a CSS wrapper that resolves members on the
    /// host path (CSSRuleList): the indexed getter, then its attributes.
    pub fn PropertyGet(
        &self,
        cssom_document: Option<&CSSOMDocument>,
        doors: CSSDoors<'_>,
        registry: &IDLRegistry,
        id: u64,
        member: &str,
    ) -> Option<CSSOperation> {
        let Some(index) = crate::css_style_declaration::CSSStyleArrayIndex(member) else {
            return self
                .Dispatch(cssom_document, doors, registry, id, IDLOperation::Get, member, &[])
                .flatten();
        };
        let operation = self
            .Dispatch(cssom_document, doors, registry, id, IDLOperation::Call, "item", &[HostValue::Number(index as f64)])
            .flatten();
        // An index past the end is no supported property index.
        Some(match operation {
            Some(CSSOperation::Done(result)) if matches!(result.value, HostValue::Null(_)) => {
                CSSOperation::Done(unhandled())
            }
            Some(CSSOperation::Mutate { mutation, result }) if matches!(result.value, HostValue::Null(_)) => {
                CSSOperation::Mutate {
                    mutation,
                    result: unhandled(),
                }
            }
            Some(operation) => operation,
            None => CSSOperation::Done(unhandled()),
        })
    }

    /// `new FontFace(family, source, descriptors)`
    /// ([CallWith=ExecutionContext]: the Window's Document owns the face).
    pub fn ConstructFontFace(
        &self,
        cssom_document: Option<&CSSOMDocument>,
        doors: CSSDoors<'_>,
        arguments: &[HostValue],
    ) -> Option<CSSOperation> {
        self.DispatchReceiver(
            cssom_document,
            doors,
            "FontFace",
            CSSReceiver::FontFaceConstructor,
            IDLOperation::Construct,
            "constructor",
            arguments,
        )
    }

    /// The face of FontFace wrapper `receiver` and the wrapper's value.
    fn FontFaceReceiver(&self, receiver: u64) -> Option<(Rc<DOMFontFace>, HostValue)> {
        let Some(Some(CSSReceiver::FontFace { owner })) = self.ReceiverOf(receiver) else {
            return None;
        };
        let face = self.wrappers.borrow().FontFace(owner)?;
        Some((face, self.store.WrapperValue(receiver)))
    }

    /// FontFace.loaded (a host member of the generated FontFace,
    /// [CallWith=ScriptState] Promise<FontFace>): FontFace::
    /// FontStatusPromise (font_face.cc:628-639), one promise per face.
    pub fn PrepareFontFaceLoaded(&self, receiver: u64) -> Option<HostContinuation> {
        let (face, face_value) = self.FontFaceReceiver(receiver)?;
        let promises = self.wrappers.borrow().LoadedPromises();
        let post = self.store.WindowTaskPoster();
        Some(Box::new(move |runtime| {
            crate::font_face::FontStatusPromise(runtime, &face, face_value, &promises, post)
        }))
    }

    /// FontFace.load() (a host member, font_face.cc:641-647): the face's
    /// sources start loading through the Document's resources (`host`),
    /// and its loaded promise is returned.
    pub fn PrepareFontFaceLoad(
        &self,
        host: Option<Rc<dyn FontFaceHost>>,
        receiver: u64,
    ) -> Option<HostContinuation> {
        let (face, face_value) = self.FontFaceReceiver(receiver)?;
        let promises = self.wrappers.borrow().LoadedPromises();
        let post = self.store.WindowTaskPoster();
        Some(Box::new(move |runtime| match host {
            Some(host) => {
                crate::font_face::Load(runtime, &*host, &face, face_value, &promises, post)
            }
            None => crate::font_face::FontStatusPromise(runtime, &face, face_value, &promises, post),
        }))
    }

    /// FontFaceSet.load(font, text) (a host member, font_face_set.cc:
    /// 193-230): a font that does not resolve rejects with SyntaxError;
    /// otherwise the faces matching the font and text
    /// (`font_face_set::MatchFontFaces`) load through a
    /// LoadFontPromiseResolver, whose promise resolves with them once all
    /// loaded (at once when none matched) or rejects with the first error.
    /// `arguments` are the converted font and the optional text (" ").
    pub fn PrepareFontFaceSetLoad(
        &self,
        host: Option<Rc<dyn FontFaceHost>>,
        receiver: u64,
        arguments: &[HostValue],
    ) -> Option<FontPromisePreparation> {
        let Some(Some(CSSReceiver::FontFaceSet { .. })) = self.ReceiverOf(receiver) else {
            return None;
        };
        let text_of = |value: &HostValue| match value {
            HostValue::String(text) => Some(text.clone()),
            HostValue::String16(units) => Some(String::from_utf16_lossy(units)),
            _ => None,
        };
        let font = arguments.first().and_then(text_of).unwrap_or_default();
        let text = arguments.get(1).and_then(text_of).unwrap_or_else(|| " ".into());
        let Some(resolved) = crate::font_face_set::ResolveFontStyle(&font) else {
            return Some(FontPromisePreparation::Reject {
                name: "SyntaxError",
                message: format!("Could not resolve '{font}' as a font."),
            });
        };
        let set = crate::font_face_set::DocumentFontFaceSet(self.document);
        // !InActiveContext: an empty ScriptPromise (undefined).
        if !set.InActiveContext() {
            return Some(FontPromisePreparation::Continuation(Box::new(|_| {
                value(HostValue::default())
            })));
        }
        let units: Vec<u16> = text.encode_utf16().collect();
        let faces = crate::font_face_set::MatchFontFaces(&set, &resolved, &units);
        let ids = self.Ids();
        let values: Vec<HostValue> = faces
            .iter()
            .map(|face| self.store.WrapperValue(CSSWrappers::FontFace(&ids, face).id))
            .collect();
        let Some(host) = host else {
            return Some(FontPromisePreparation::Reject {
                name: "InvalidStateError",
                message: "The document has no font resources.".into(),
            });
        };
        let post = self.store.WindowTaskPoster();
        Some(FontPromisePreparation::Continuation(Box::new(move |runtime| {
            crate::font_face::LoadFonts(runtime, &*host, faces, HostValue::Array(values), post)
        })))
    }

    /// `new CSSStyleSheet(options)` ([CallWith=Document]: the window's
    /// document constructs it).
    pub fn ConstructStyleSheet(&self, cssom_document: Option<&CSSOMDocument>, doors: CSSDoors<'_>, arguments: &[HostValue]) -> Option<CSSOperation> {
        let document = self.document.borrow().GetDocument().Root();
        self.DispatchReceiver(
            cssom_document,
            doors,
            "CSSStyleSheet",
            CSSReceiver::StyleSheetConstructor { document },
            IDLOperation::Construct,
            "constructor",
            arguments,
        )
    }
}
