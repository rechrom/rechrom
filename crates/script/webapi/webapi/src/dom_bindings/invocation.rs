//! The bindings' JavaScriptHostBindings invocation (moved from the
//! member-name router, `host_router.rs`, group 13a): the continuation of a
//! host call that needs the realm runtime or must run after every host and
//! document borrow is released (`PrepareHostInvocation`: the Window store
//! members, the fetch / navigation / Trusted Types members, DataTransfer,
//! custom elements, frames, the focus / click / validation / submit doors,
//! the scoped mutation), and the synchronous invocation (`InvokeHost`),
//! which selects property interception (`host_properties`) or a host call
//! (`member_calls`). A generated member's call names its member as a typed
//! registration entry (`HostCall::binding`) with the receiver first.
use super::*;
use webapi_bindings::binding_member::BindingMemberRef;
use webapi_bindings::wrapper_store::GeneratedCall;

// The generated method's realm need not own its receiver. Use the
// receiver's bindings consistently for both registration and dispatch
// (event_target.cc:575-600,841-869, js_based_event_listener.cc:103-147).
struct EventTargetContext {
    realm: WeakJavaScriptRealm,
    namespace: Option<JavaScriptHostObjectNamespace>,
    resolve: EventTargetRealm,
}

impl EventTargetContext {
    fn For(bindings: &DOMJavaScriptBindings) -> Option<Self> {
        Some(Self {
            resolve: bindings.services.host.event_target_realm.clone()?,
            realm: bindings.runtime_realm.clone(),
            namespace: bindings.HostObjectNamespace(),
        })
    }

    fn Invoke(
        self,
        runtime: &mut dyn JavaScriptHostRuntime,
        run: impl FnOnce(&mut dyn JavaScriptHostRuntime) -> HostResult,
    ) -> HostResult {
        let Some(owner) = self.realm.Upgrade() else {
            return DOMJavaScriptBindings::type_error("Illegal invocation");
        };
        let mut identity = None;
        if let Err(error) = runtime.WithRealm(&owner, &mut |target| {
            identity = Some(target.RealmIdentity());
        }) {
            return HostResult { exception: Some(error), ..Default::default() };
        }
        if identity == Some(runtime.RealmIdentity()) {
            return run(runtime);
        }
        // A different realm requires the Window Agent's live access
        // check. Never dispatch on a replacement Document's Window.
        let Some(realm) = (self.resolve)(runtime) else {
            return DOMJavaScriptBindings::type_error("Illegal invocation");
        };
        let mut run = Some(run);
        let mut answer = None;
        if let Err(error) = runtime.WithRealm(&realm, &mut |target| {
            if identity == Some(target.RealmIdentity()) {
                let _entered = self.namespace.as_ref().map(|ns| target.EnterHostObjectNamespace(ns));
                answer = Some(run.take().unwrap()(target));
            }
        }) {
            return HostResult { exception: Some(error), ..Default::default() };
        }
        answer.unwrap_or_else(|| DOMJavaScriptBindings::type_error("Illegal invocation"))
    }
}

impl DOMJavaScriptBindings {
    pub(super) fn PrepareHostInvocation(&mut self, call: &HostCall<'_>) -> Option<HostContinuation> {
        if call.receiver == 0 && call.operation == HostOperation::kCall
            && call.binding.is_none() && call.member == "structuredClone"
            && !call.arguments.is_empty()
        {
            return Some(self.PrepareStructuredClone(call.arguments));
        }
        // LocalWindowProxy::SetupWindowPrototypeChain (local_window_proxy.cc:
        // 409-433). Native operations can also use another accessible
        // Window. Global accessors still require this Window's own proxy.
        if call.receiver == 0 && call.operation == HostOperation::kCall
            && call.member == "__domHasInterface"
        {
            if let [receiver, HostValue::String(interface), HostValue::Boolean(true)] = call.arguments {
                if interface == "Window" {
                    let resolve = self.services.host.window_operation_receiver.clone()?;
                    let receiver = receiver.clone();
                    return Some(Box::new(move |runtime| {
                        Self::value(HostValue::Boolean(resolve(&receiver, runtime).is_some()))
                    }));
                }
            }
            if let [proxy @ HostValue::JavaScriptValue(_), HostValue::String(interface)] = call.arguments {
                if interface == "Window" {
                    let convert = self.services.host.convert_window_view.clone()?;
                    let proxy = proxy.clone();
                    return Some(Box::new(move |runtime| {
                        let global = runtime.GlobalObject();
                        let same = convert(&proxy, runtime)
                            .zip(convert(&global, runtime))
                            .is_some_and(|(left, right)| Rc::ptr_eq(&left, &right));
                        Self::value(HostValue::Boolean(same))
                    }));
                }
            }
        }
        // bind_gen/interface.py:360-371,413-435, dom_timer.cc:150-184 and
        // local_dom_window.cc:2209-2224. The receiver owns the timer or
        // animation callback. Revalidate after argument conversions, which
        // may have run script or navigated the frame. The ordinary local
        // global is already handled by WindowGlobalScope::Invoke.
        if let Some(interface @ ("Window" | "EventTarget")) =
            webapi_window::window_calls::WindowProxyOperationInterface(call)
        {
            let resolve = self.services.host.window_operation_receiver.clone()?;
            let binding = call.binding;
            let mut arguments = call.arguments.to_vec();
            return Some(Box::new(move |runtime| {
                let Some((realm, window)) = resolve(&arguments[0], runtime) else {
                    return Self::type_error("Illegal invocation");
                };
                arguments[0] = HostValue::Object(HostObjectRef { id: 0 });
                let local = HostCall {
                    receiver: 0,
                    operation: HostOperation::kCall,
                    member: "",
                    symbol: HostSymbol::kNone,
                    arguments: &arguments,
                    binding,
                };
                let mut result = None;
                if let Err(error) = runtime.WithRealm(&realm, &mut |target| {
                    if interface == "EventTarget" {
                        // event_target.cc:575-600,760-772,841-869. Use the
                        // receiver's own listener store and normal dispatch.
                        // Release the host borrow before entering listeners.
                        let namespace = window.borrow().ArgumentNamespace(&local);
                        let _entered = namespace.as_ref().map(|ns| target.EnterHostObjectNamespace(ns));
                        let continuation = window.borrow_mut().PrepareInvocation(&local);
                        result = Some(match continuation {
                            Some(run) => run(target),
                            None => window.borrow_mut().InvokeWithRuntime(&local, target),
                        });
                    } else {
                        result = window.borrow_mut().scope.Invoke(&local, Some(target));
                    }
                }) {
                    return HostResult { exception: Some(error), ..Default::default() };
                }
                result.unwrap_or_else(|| Self::type_error("Illegal invocation"))
            }));
        }
        // A Node member given a node of another Document (a same-origin
        // frame's): its cross-document algorithm, never this Document's
        // node with the same id (`cross_document`).
        if let Some(continuation) = self.PrepareCrossDocumentNodeMember(call) {
            return Some(continuation);
        }
        // A FileList / DataTransferItemList wrapper's indexed reads; its
        // other property reads resolve the generated prototype members.
        if call.operation == HostOperation::kGet {
            let member = if call.symbol == HostSymbol::kNone { call.member } else { "" };
            if let Some(get) = webapi_events::data_transfer::PrepareInputIndexedGet(
                &self.native_store,
                call.receiver,
                member,
            ) {
                return Some(get);
            }
        }
        // DOMWindow::parent / top (dom_window.cc:408-427) and
        // LocalDOMWindow::frameElement (local_dom_window.cc:1482-1488,
        // [CheckSecurity=ReturnValue]): the Window's frame and its ancestors
        // live in the host's Frame tree, whose answer may be another realm's
        // global or wrapper (or a cross-origin WindowProxy built in the
        // runtime). Without a Frame host the Window is its own top.
        if call.receiver == 0
            && call.operation == HostOperation::kGet
            && call.symbol == HostSymbol::kNone
        {
            let property = match call.member {
                "parent" => Some(FrameProperty::Parent),
                "top" => Some(FrameProperty::Top),
                "frameElement" => Some(FrameProperty::FrameElement),
                _ => None,
            };
            if let Some(property) = property {
                let getter = self.services.host.read_frame.clone();
                return Some(Box::new(move |runtime| match getter.as_ref() {
                    Some(getter) => getter(0, property, runtime),
                    None if property == FrameProperty::FrameElement => {
                        Self::value(HostValue::Null(JavaScriptNull))
                    }
                    None => Self::value(HostValue::Object(HostObjectRef { id: 0 })),
                }));
            }
        }
        // Reads never dispatch JS or emit a mutation through this seam. Leave
        // their receiver validation to get(), instead of looking up every DOM
        // Proxy receiver once here and again in the actual property read.
        if call.symbol != HostSymbol::kNone || call.operation == HostOperation::kGet {
            return None;
        }
        // A generated attribute getter on a node of this Document: only the
        // node branches of this chain can answer it
        // (`PrepareNodeAttributeGetter`), so it skips the Window-store,
        // fetch, events and CSS probes below.
        if let Some(prepared) = self.PrepareNodeAttributeGetter(call) {
            return prepared;
        }
        // A generated operation, attribute setter or EventHandler accessor
        // on a node of this Document: only the node branches of this chain
        // and its receiver-member tail can answer it
        // (`PrepareNodeBindingMember`), so it skips the Window-store, fetch,
        // events, CSS and WebGL probes below.
        if let Some(prepared) = self.PrepareNodeBindingMember(call) {
            return prepared;
        }
        // CSSStyleDeclaration wrappers have no Node receiver. Enter their
        // [CEReactions] scope before either the fast or general wrapper path.
        if let Some(prepared) = self.PrepareStyleMutation(call) {
            return Some(prepared);
        }
        // A generated member of a DOMTokenList or CSSStyleDeclaration
        // wrapper, or a named property callback on a CSSStyleDeclaration:
        // no branch below but the animation and IndexedDB bindings can
        // answer it (`PrepareTokenListOrStyleMember`), so it skips the
        // Window-store, fetch, CSS, WebGL and receiver-member probes.
        if let Some(prepared) = self.PrepareTokenListOrStyleMember(call) {
            return prepared;
        }
        // The global's indexed property getter (V8Window's indexed
        // interceptor, `GLOBAL_INDEXED_GETTER`): DOMWindow::
        // AnonymousIndexedGetter (dom_window.cc:462-472), the frame's child
        // at the index as this Window sees it. Without a Frame host the
        // Window has no child frames, so no index is intercepted.
        if call.receiver == 0
            && call.operation == HostOperation::kCall
            && call.binding.is_none()
            && call.member == javascript::javascript_runtime::GLOBAL_INDEXED_GETTER
        {
            let index = match call.arguments.first() {
                Some(HostValue::Number(index)) if *index >= 0.0 && *index <= f64::from(u32::MAX) => {
                    *index as u32
                }
                _ => return Some(Box::new(|_| Self::unhandled())),
            };
            let getter = self.services.host.read_frame.clone();
            return Some(Box::new(move |runtime| match getter.as_ref() {
                Some(getter) => getter(0, FrameProperty::Child(index), runtime),
                None => Self::unhandled(),
            }));
        }
        // Document::defaultView must project the Window into the accessing
        // realm, just like HTMLFrameOwnerElement::contentWindow.
        if let Some(GeneratedCall::Getter {
            interface: "Document",
            member: "defaultView",
            receiver: HostValue::Object(object),
        }) = GeneratedCall::Read(call) {
            if let Some(continuation) = self.PrepareDefaultViewGetter(object.id) {
                return Some(continuation);
            }
        }
        // DOMWindow::closed / length / openerForBindings (dom_window.cc:
        // 305-315, 347-362; window.idl host members of the generated Window):
        // facts of the Window's frame in the host's Frame tree, the opener
        // a Window value of another realm. Without a Frame host the Window
        // is not closed, has no child frames and no opener.
        if call.receiver == 0 && call.operation == HostOperation::kCall && call.member == "__domAttributeGetter" {
            if let [HostValue::Object(HostObjectRef { id: 0 }), HostValue::String(interface), HostValue::String(member), ..] =
                call.arguments
            {
                let property = match (interface.as_str(), member.as_str()) {
                    ("Window", "name") => Some(FrameProperty::Name),
                    ("Window", "closed") => Some(FrameProperty::Closed),
                    ("Window", "length") => Some(FrameProperty::Length),
                    ("Window", "opener") => Some(FrameProperty::Opener),
                    _ => None,
                };
                if let Some(property) = property {
                    let getter = self.services.host.read_frame.clone();
                    return Some(Box::new(move |runtime| match getter.as_ref() {
                        Some(getter) => getter(0, property, runtime),
                        None => Self::value(match property {
                            FrameProperty::Closed => HostValue::Boolean(false),
                            FrameProperty::Length => HostValue::Number(0.0),
                            FrameProperty::Name => HostValue::String(String::new()),
                            _ => HostValue::Null(JavaScriptNull),
                        }),
                    }));
                }
            }
        }
        // window.idl:42 and LocalDOMWindow::setName (local_dom_window.cc:
        // 1894-1900). DOMString conversion can execute script and detach
        // the frame. Resolve the current frame only after it returns.
        if let Some(GeneratedCall::Setter {
            interface: "Window",
            member: "name",
            receiver: HostValue::Object(HostObjectRef { id: 0 }),
            value,
        }) = GeneratedCall::Read(call) {
            let write = self.services.host.write_frame_name.clone();
            let value = value.clone();
            return Some(Box::new(move |runtime| {
                let result = runtime.ToString(&value);
                if !result.Succeeded() || result.thrown.is_some() {
                    return result;
                }
                if let (Some(write), Some(units)) = (write, runtime.PrimitiveString(&result.value)) {
                    write(units);
                }
                HostResult::default()
            }));
        }
        if call.member == document_properties::GET_NAMED_PROPERTY
            && call.operation == HostOperation::kCall && call.binding.is_none()
        {
            return Some(self.PrepareDocumentNamedProperty(call.receiver, call.arguments));
        }
        // WindowProperties (`window_properties`): the realm's named
        // properties object and its named getter / query on the global.
        if let Some(continuation) = self.PrepareWindowProperties(call) {
            return Some(continuation);
        }
        // Window.localStorage / sessionStorage (window_local_storage.idl,
        // window_session_storage.idl: host members of the generated Window):
        // the Window store's areas, whose first read creates the
        // named-property wrapper.
        if call.receiver == 0 && call.operation == HostOperation::kCall && call.member == "__domAttributeGetter" {
            if let [HostValue::Object(HostObjectRef { id: 0 }), HostValue::String(interface), HostValue::String(member), ..] =
                call.arguments
            {
                // LocalDOMWindow::history() and the Window's Navigation
                // (window.idl host members): the fetch area's wrappers in
                // the Window store, read with the script invocation.
                if interface == "Window" && member == "history" {
                    return self.native_store.Prepare(0, "__navigationHistoryWindow", &[]);
                }
                if interface == "Window" && member == "navigation" {
                    return self.native_store.Prepare(0, "__navigationWindow", &[]);
                }
                // LocalDOMWindow::customElements: the Window's registry.
                if interface == "Window" && member == "customElements" {
                    return Some(self.PrepareCustomElementsGetter());
                }
                // WindowOrWorkerGlobalScope::trustedTypes
                // (window_or_worker_global_scope_trusted_types.idl): the
                // Window's TrustedTypePolicyFactory (the fetch area's).
                if interface == "Window" && member == "trustedTypes" {
                    let document = {
                        let owner = self.document.borrow();
                        owner.GetDocument().Node(owner.GetDocument().Root()).Id()
                    };
                    return self.native_store.Prepare(document, "__trustedTypesFactory", &[]);
                }
                if interface == "Window" && matches!(member.as_str(), "localStorage" | "sessionStorage") {
                    return Some(self.PrepareStorageGetter(member == "localStorage"));
                }
            }
        }
        // ElementCSSInlineStyle::style (element_css_inline_style.idl, a host
        // member of the generated HTMLElement / SVGElement / MathMLElement):
        // the element's one InlineCSSStyleDeclaration.
        if call.receiver == 0 && call.operation == HostOperation::kCall && call.member == "__domAttributeGetter" {
            if let [HostValue::Object(HostObjectRef { id: element }), HostValue::String(interface), HostValue::String(member), ..] =
                call.arguments
            {
                if let Some(continuation) = self.PrepareElementStyleGetter(*element, interface, member) {
                    return Some(continuation);
                }
            }
        }
        // The generated members on the Window store's wrappers, routed to
        // their areas: Storage, IdleDeadline and the Performance family
        // (webapi_window), optional Window supplements, Path2D and the 2D context's
        // objects (webapi_canvas).
        let local = |value: &HostValue| self.LocalHostObject(value);
        let store = &self.window_store;
        if let Some(continuation) = window_members::PrepareStorageMember(store, call, &local)
            .or_else(|| window_members::PrepareIdleDeadlineMember(store, call, &local))
            .or_else(|| window_members::PreparePerformanceMember(store, call, &local))
            .or_else(|| self.PrepareAnimationMember(call, &local))
            .or_else(|| self.PrepareSupplement(call))
            .or_else(|| {
                if !crate::modules::Canvas2D::AVAILABLE || !self.canvas_modules.drawing {
                    return None;
                }
                webapi_canvas::path_2d::PreparePath2DMember(&*self.native_store, call, &local)
            })
            .or_else(|| {
                if !self.canvas_modules.any() {
                    return None;
                }
                webapi_canvas::canvas_rendering_context_2d::PrepareCanvas2DMember(
                    &self.native_store,
                    &self.document,
                    &self.CanvasServices(),
                    call,
                    &local,
                )
            })
        {
            return Some(continuation);
        }
        // The [HTMLConstructor] of the generated HTML element interfaces
        // (the Web IDL runtime's constructHTMLElement: the realm's
        // `__htmlConstruct` host function).
        if call.receiver == 0
            && call.operation == HostOperation::kCall
            && call.binding.is_none()
            && call.member == "__htmlConstruct"
        {
            return Some(self.PrepareHTMLConstructor(call.arguments));
        }
        // The generated Navigator's sendBeacon host member (the realm
        // global host prepares it here: `webapi_fetch::beacon`).
        if let Some(arguments) = webapi_window::window_calls::NavigatorSendBeacon(call) {
            return Some(self.PrepareSendBeacon(arguments));
        }
        // The generated Clipboard's read / readText / write / writeText host
        // members (`async_clipboard`, ClipboardPromise over the frame's
        // SystemClipboard and the fetch area's ClipboardItems).
        if let Some((member, arguments)) = webapi_window::window_calls::ClipboardCall(call) {
            return Some(self.PrepareClipboard(member, arguments));
        }
        // The generated Window's fetch() host member.
        if let Some(GeneratedCall::Operation {
            receiver: HostValue::Object(HostObjectRef { id: 0 }),
            member,
            arguments,
        }) = GeneratedCall::Read(call)
        {
            // Window.stop (window.idl:78, local_dom_window.cc:1512-1517).
            // Release the binding borrow before readystatechange can run.
            if member == "stop" {
                let store = self.native_store.clone();
                return Some(Box::new(move |runtime| {
                    store.WithFrameInteraction(runtime, None, |engine, document| {
                        engine.StopLoading(document);
                    });
                    HostResult::default()
                }));
            }
            if member == "fetch" {
                return Some(self.PrepareWindowFetch(arguments));
            }
            // ImageBitmapFactories::createImageBitmap
            // (image_bitmap_factories.idl): the canvas area's factory in the
            // Window's store, once the bindings borrow is released.
            if crate::modules::ImageBitmap::AVAILABLE && self.canvas_modules.image_bitmap
                && member == "createImageBitmap"
            {
                return Some(self.PrepareCreateImageBitmap(arguments));
            }
            // DOMWindow::postMessage (`window_post_message`): serialize in
            // this call, schedule the MessageEvent on this Window.
            if member == "postMessage" {
                return Some(self.PreparePostMessage(arguments));
            }
            // Window::getComputedStyle (local_dom_window.cc): the
            // element's CSSComputedStyleDeclaration. The generated
            // binding checked the Element argument.
            if member == "getComputedStyle" {
                // The Element crossed from the realm global host's
                // namespace (a retained reference of this one).
                let Some(element) = arguments.first().and_then(|value| self.LocalHostObject(value))
                else {
                    // An Element of another same-origin realm (an iframe's
                    // Document): V8Element::HasInstance accepted it in the
                    // generated check, and LocalDOMWindow::getComputedStyle
                    // never reads its own Window: it creates
                    // CSSComputedStyleDeclaration(elt), which reads and
                    // updates elt's own Document. That Document's
                    // declaration owner is the element's Window bindings
                    // (its namespace's global, id 0), so the declaration
                    // is created there.
                    let namespace = arguments
                        .first()
                        .and_then(webapi_bindings::native_reference::RetainedNamespace)
                        .and_then(|namespace| namespace.Upgrade());
                    let Some(namespace) = namespace else {
                        return Some(Box::new(|_| Self::type_error("Illegal invocation")));
                    };
                    // One hop only: an element whose namespace shares this
                    // realm's global (a previous Document of this Window)
                    // would reach this branch again.
                    thread_local! {
                        static DELEGATING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
                    }
                    if DELEGATING.with(std::cell::Cell::get) {
                        return Some(Box::new(|_| Self::type_error("Illegal invocation")));
                    }
                    let arguments = arguments.to_vec();
                    return Some(Box::new(move |runtime| {
                        struct Reset;
                        impl Drop for Reset {
                            fn drop(&mut self) {
                                DELEGATING.with(|delegating| delegating.set(false));
                            }
                        }
                        DELEGATING.with(|delegating| delegating.set(true));
                        let _reset = Reset;
                        let window = namespace.Wrap(HostValue::Object(HostObjectRef { id: 0 }));
                        let operation = runtime.GetProperty(&window, "getComputedStyle");
                        if !operation.Succeeded() || operation.thrown.is_some() {
                            return operation;
                        }
                        runtime.CallValue(&operation.value, &window, &arguments)
                    }));
                };
                // CSSComputedStyleDeclaration(elt, false, pseudoElt)
                // (local_dom_window.cc getComputedStyle) parses its
                // pseudo-element specifier once, at construction.
                let pseudo = match arguments.get(1) {
                    Some(HostValue::String(text)) => {
                        webapi_css::computed_style::ParsePseudoElement(text)
                    }
                    Some(HostValue::String16(units)) => webapi_css::computed_style::ParsePseudoElement(
                        &String::from_utf16_lossy(units),
                    ),
                    _ => webapi_css::computed_style::ComputedStylePseudo::None,
                };
                return Some(
                    self.PrepareStyleDeclaration(CSSWrapperKey::ComputedStyle(element, pseudo)),
                );
            }
            if member == "matchMedia" {
                let owner = self.window_store.clone();
                let arguments = arguments.to_vec();
                return Some(Box::new(move |_| owner.MatchMedia(&arguments)));
            }
        }
        if !self.canvas_contexts.is_empty() {
            if let Some(GeneratedCall::Operation { receiver, member, arguments }) = GeneratedCall::Read(call) {
                if let Some(id) = self.LocalHostObject(receiver) {
                    if let Some(c) = self.canvas_contexts.iter().find_map(|c| c.prepare(id, member, arguments)) {
                        return Some(c);
                    }
                }
            }
        }
        // HTMLElement.innerText's setter and HTMLOptionsCollection's
        // mutators (`PrepareTextAndOptions`).
        if let Some(continuation) = self.PrepareTextAndOptions(call) {
            return Some(continuation);
        }
        // FontFaceSet.ready (a host member: the Document's ready property)
        // and the CSS area's promise-returning operations
        // (CSSStyleSheet.replace, FontFaceSet.load), whose value the area
        // answers and whose promise is ToResolvedPromise in the realm.
        // FontFace.loaded / load() and FontFaceSet.load (host members whose
        // promises the CSS area settles when the faces finish loading).
        // The `style` host member of the CSSRule interfaces with a
        // declaration (CSSStyleRule::style, CSSFontFaceRule::style,
        // CSSKeyframeRule::style, CSSPageRule::style, CSSMarginRule::style,
        // CSSNestedDeclarations::style): the rule's
        // StyleRuleCSSStyleDeclaration with its named-property interceptor.
        if let Some(webapi_bindings::wrapper_store::GeneratedCall::Getter {
            receiver,
            interface:
                "CSSStyleRule" | "CSSFontFaceRule" | "CSSKeyframeRule" | "CSSPageRule"
                | "CSSMarginRule" | "CSSNestedDeclarations",
            member: "style",
        }) = webapi_bindings::wrapper_store::GeneratedCall::Read(call)
        {
            if let Some(continuation) =
                self.LocalHostObject(receiver).and_then(|id| self.PrepareRuleStyle(id))
            {
                return Some(continuation);
            }
        }
        match webapi_bindings::wrapper_store::GeneratedCall::Read(call) {
            Some(webapi_bindings::wrapper_store::GeneratedCall::Getter {
                receiver,
                interface: "FontFace",
                member: "loaded",
            }) if dom::font_loading::FONT_LOADING_API => {
                if let Some(continuation) = self
                    .LocalHostObject(receiver)
                    .and_then(|id| self.PrepareFontPromise(id, "loaded", true, &[]))
                {
                    return Some(continuation);
                }
            }
            Some(webapi_bindings::wrapper_store::GeneratedCall::Operation {
                receiver,
                member: "load",
                arguments,
            }) if dom::font_loading::FONT_LOADING_API => {
                if let Some(continuation) = self
                    .LocalHostObject(receiver)
                    .and_then(|id| self.PrepareFontPromise(id, "load", false, arguments))
                {
                    return Some(continuation);
                }
            }
            _ => {}
        }
        match webapi_bindings::wrapper_store::GeneratedCall::Read(call) {
            Some(webapi_bindings::wrapper_store::GeneratedCall::Getter {
                receiver,
                interface: "FontFaceSet",
                member: "ready",
            }) if dom::font_loading::FONT_LOADING_API => {
                if let Some(continuation) =
                    self.LocalHostObject(receiver).and_then(|id| self.PrepareFontFaceSetReady(id))
                {
                    return Some(continuation);
                }
            }
            Some(webapi_bindings::wrapper_store::GeneratedCall::Operation {
                receiver,
                member: member @ ("replace" | "load"),
                arguments,
            }) => {
                if let Some(id) = self.LocalHostObject(receiver).filter(|id| self.CSSReceiverOf(*id).is_some()) {
                    let mut result = self
                        .DispatchCSS(id, IDLOperation::Call, member, arguments)
                        .unwrap_or_else(Self::unhandled);
                    // The DOMException a member raised is thrown, which the
                    // generated promise wrapper turns into a rejection.
                    if let HostValue::Record(fields) = &result.value {
                        if let [(name_key, name), (message_key, message)] = fields.as_slice() {
                            if name_key == "exceptionName" && message_key == "message" {
                                let thrown =
                                    self.CreateNativeDOMExceptionValues(name.clone(), message.clone());
                                result = HostResult {
                                    thrown: Some(thrown),
                                    ..Default::default()
                                };
                            }
                        }
                    }
                    return Some(Box::new(move |runtime| {
                        webapi_bindings::host_result::ToResolvedPromise(result, runtime)
                    }));
                }
            }
            _ => {}
        }
        // The fetch area's generated members (AbortController, AbortSignal,
        // Trusted Types) run with the script invocation.
        if let Some(continuation) = self.PrepareFetchMember(call) {
            return Some(continuation);
        }
        // The generated Event attributes of a NavigateEvent read its native
        // event's base (the fetch area's `__navigationEventBase`).
        if let Some(webapi_bindings::wrapper_store::GeneratedCall::Getter {
            receiver,
            interface: "Event",
            member,
        }) = webapi_bindings::wrapper_store::GeneratedCall::Read(call)
        {
            if matches!(
                member,
                "type" | "bubbles" | "cancelable" | "composed" | "isTrusted" | "defaultPrevented"
                    | "timeStamp"
            ) {
                if let Some(id) = self.LocalHostObject(receiver) {
                    if self.native_record_classes.borrow().get(&id) == Some(&"NavigateEvent") {
                        return self.native_store.Prepare(
                            id,
                            "__navigationEventBase",
                            &[HostValue::String(member.into())],
                        );
                    }
                }
            }
        }
        // The generated DataTransfer family (webapi_events data_transfer),
        // DataTransfer.setDragImage over the Page's doors.
        if let Some(webapi_bindings::wrapper_store::GeneratedCall::Operation {
            receiver,
            member: "setDragImage",
            arguments,
        }) = webapi_bindings::wrapper_store::GeneratedCall::Read(call)
        {
            if let Some(id) = self.LocalHostObject(receiver) {
                if webapi_events::data_transfer::DataTransferInterfaceOf(&*self.native_store, id)
                    == Some("DataTransfer")
                {
                    let result = self.SetInputDataTransferDragImage(id, arguments);
                    return Some(Box::new(move |_| result));
                }
            }
        }
        if let Some(continuation) = webapi_events::data_transfer::PrepareDataTransferMember(
            &self.native_store,
            call,
            &|value| self.LocalHostObject(value),
        ) {
            return Some(continuation);
        }
        // The generated CustomElementRegistry (webapi_html
        // custom_element_registry.idl).
        if let Some(continuation) = self.PrepareCustomElementRegistryMember(call) {
            return Some(continuation);
        }
        // The generated CloseWatcher (webapi_html close_watcher.idl).
        if let Some(continuation) = webapi_html::close_watcher::PrepareCloseWatcherMember(
            &self.native_store,
            call,
            &|value| self.LocalHostObject(value),
        ) {
            return Some(continuation);
        }
        // The Window's generated History and MediaQueryLists (webapi_window
        // history.idl, media_query_list.idl).
        let local = |value: &HostValue| self.LocalHostObject(value);
        if let Some(continuation) =
            window_members::PrepareHistoryMember(&self.window_store, call, &local).or_else(|| {
                window_members::PrepareMediaQueryListMember(&self.window_store, call, &local)
            })
        {
            return Some(continuation);
        }
        // The generated members of the Window's supplements (webapi_window
        // `window_supplements`: VisualViewport, ScreenOrientation,
        // NetworkInformation, UserActivation), with the Page facts each
        // reads taken now.
        let supplement = webapi_window::window_supplements::ReadSupplementCall(
            &*self.window_store,
            call,
            &|value| self.LocalHostObject(value),
        );
        if let Some(supplement) = supplement {
            let facts = self.SupplementFacts(supplement.supplement);
            return Some(webapi_window::window_supplements::PrepareSupplementMember(
                &self.window_store,
                supplement,
                facts,
            ));
        }
        // TreeWalker / NodeIterator traversals run the NodeFilter.
        if let Some(continuation) = self.PrepareTraversalMember(call) {
            return Some(continuation);
        }
        // XPathEvaluator and Document's createExpression / createNSResolver /
        // evaluate run the XPathNSResolver while parsing.
        if let Some(continuation) = self.PrepareXPathMember(call) {
            return Some(continuation);
        }
        self.PrepareReceiverMember(call)
    }

    /// The tail of PrepareHostInvocation, shared with
    /// `PrepareNodeBindingMember`: the members keyed on the receiver's own
    /// host member once every wrapper-table branch above has declined (the
    /// `'operations` group: range selection, element scroll,
    /// scrollIntoView, checkVisibility, the point queries, fullscreen and
    /// the editor commands; the fetch-area raw members; the DOMException
    /// constructor; dispatchEvent; ElementInternals validation; focus /
    /// blur, select, click, checkValidity / reportValidity, submit /
    /// requestSubmit / reset; Document.open / close / write / writeln; the scoped
    /// mutation).
    fn PrepareReceiverMember(&mut self, call: &HostCall<'_>) -> Option<HostContinuation> {
        // Ordinary properties are resolved by the JavaScript engine. Do not
        // prepare a native mutation until an installed IDL setter is selected.
        if call.operation == HostOperation::kSet && self.UsesOrdinaryNodeProperties(call.receiver) {
            return None;
        }
        // A generated member function's call: its receiver (the first
        // argument), its host member (`BindingMemberRef::HostMember`) and
        // the arguments after the receiver; a raw host call's own.
        let binding = BindingMemberRef::Of(call);
        let (id, member, member_arguments) = if let Some(binding) = &binding {
            if let [HostValue::Object(o), rest @ ..] = call.arguments {
                (o.id, binding.HostMember(), rest)
            } else {
                return None;
            }
        } else {
            (call.receiver, call.member, call.arguments)
        };
        // A named CSSStyleDeclaration write (V8CSSStyleDeclaration's
        // NamedPropertySetterCallback -> AnonymousNamedSetter) is none of the
        // special operations below: go straight to its receiver check and
        // mutation scope.
        let named_style_write =
            call.operation == HostOperation::kCall
                && member == NAMED_SETTER
                && self.css_wrappers.borrow().Key(id).is_some();
        // A generated EventHandler attribute's getter of a content attribute
        // handler that has never compiled compiles it in the getter's
        // runtime (JSEventHandlerForContentAttribute::GetListenerObject).
        if call.operation == HostOperation::kCall && member == "__eventTargetHandlerGet" {
            let event_type = match binding.and_then(|binding| binding.EventType()) {
                Some(event_type) => Some(event_type.to_owned()),
                None => match member_arguments {
                    [HostValue::String(event_type), ..] => Some(event_type.clone()),
                    _ => None,
                },
            };
            if let Some(event_type) = event_type {
                if let Some(continuation) =
                    self.event_handler_attributes.PrepareHandlerGet(id, &event_type)
                {
                    return Some(continuation);
                }
            }
        }
        'operations: {
        if named_style_write {
            break 'operations;
        }
        if call.operation == HostOperation::kCall {
            let arguments = member_arguments;
            if let Some(continuation) = self.PrepareRangeSelection(id, member, arguments) {
                return Some(continuation);
            }
            if let Some(continuation) = self.PrepareElementScroll(id, member, arguments) {
                return Some(continuation);
            }
            if let Some(continuation) = self.PrepareScrollIntoView(id, member, arguments) {
                return Some(continuation);
            }
            if let Some(continuation) = self.PrepareCheckVisibility(id, member, arguments) {
                return Some(continuation);
            }
            if let Some(continuation) = self.PrepareElementFromPoint(id, member, arguments) {
                return Some(continuation);
            }
            if let Some(continuation) = self.PrepareCaretRangeFromPoint(id, member, arguments) {
                return Some(continuation);
            }
            if let Some(continuation) = self.PrepareCaretPositionFromPoint(id, member, arguments) {
                return Some(continuation);
            }
            if let Some(continuation) = self.PrepareFullscreen(id, member) {
                return Some(continuation);
            }
            if let Some(continuation) = self.PrepareEditorCommand(id, member, arguments) {
                return Some(continuation);
            }
        }
        // HTMLFrameOwnerElement::contentWindow / contentDocument (host
        // members of the generated HTMLIFrameElement). Release the bindings
        // and DOM borrows before lazily initializing the child's
        // LocalWindowProxy (which can execute binding bootstrap).
        let frame_member = match webapi_bindings::wrapper_store::GeneratedCall::Read(call) {
            Some(webapi_bindings::wrapper_store::GeneratedCall::Getter {
                receiver: HostValue::Object(object),
                interface: "HTMLIFrameElement",
                member: member @ ("contentWindow" | "contentDocument"),
            }) => Some((object.id, member)),
            _ => None,
        };
        if let Some((id, member)) = frame_member {
            return Some(self.PrepareFrameOwnerContentGetter(id, member));
        }
        if call.operation == HostOperation::kCall
            && (member.starts_with("__abort")
                || member.starts_with("__navigation")
                || member.starts_with("__trustedTypes")
                || (member.starts_with("__inputDataTransfer")
                    && member != "__inputDataTransferSetDragImage")
                || member == "__eventTargetCreate"
                || member == "__fetchStart")
        {
            let args = member_arguments;
            return self.native_store.Prepare(id, member, args);
        }
        // The generated DOMException constructor (webapi_dom
        // dom_exception.idl): DOMException::Create's native record, with
        // the current VM stack captured on it.
        if id == 0
            && call.operation == HostOperation::kCall
            && member == "__idlConstruct"
            && binding.is_some_and(|binding| binding.ConstructedInterface() == "DOMException")
        {
            return Some(self.PrepareDOMExceptionConstructor(member_arguments));
        }
        if call.operation == HostOperation::kCall && member == "__domCreateGetter" {
            let arguments = member_arguments;
            return Some(Self::PrepareGetter(&self.services.host.web_api, arguments));
        }
        // This internal getter only reads the tree. Validate its receiver in
        // call(), without a second node lookup or preparing a mutation emitter.
        if call.operation == HostOperation::kCall
            && matches!(
                member,
                "__sibling" | "__domHasInterface" | "__domAttributeGetter"
            )
        {
            return None;
        }
        // cpp: webapi/dom_bindings.cc:634-653
        // Synthetic dispatch can call back into this host. Prepare under the
        // host borrow, then enter Interaction on the active runtime after it
        // has been released (including Window's delegating host borrow).
        if call.operation == HostOperation::kCall && member == "dispatchEvent" {
            let arguments = member_arguments;
            // The generated EventTarget.dispatchEvent passes the checked
            // Event alone (`webapi_events::bindings`).
            if let [event] = arguments {
                let dispatch = webapi_events::realm_events::PrepareGeneratedDispatch(&*self, id, event);
                let Some(context) = EventTargetContext::For(self) else {
                    return Some(dispatch);
                };
                return Some(Box::new(move |runtime| context.Invoke(runtime, dispatch)));
            }
            return Some(webapi_events::realm_events::PrepareSyntheticDispatch(&*self, id, arguments));
        }
        }
        // ElementInternals.checkValidity / reportValidity validate the
        // form-associated target element (element_internals.cc) through
        // the same FormValidationHandler continuation as a listed element.
        let internals_target = if call.operation == HostOperation::kCall
            && matches!(member, "checkValidity" | "reportValidity")
        {
            self.InternalsTarget(id)
        } else {
            None
        };
        if let Some(target) = internals_target {
            if let Err(error) =
                webapi_html::element_internals::RequireFormAssociated(&self.document, target)
            {
                return Some(Box::new(move |_| webapi_dom::dom_exception::ThrowDOMException(&error)));
            }
        }
        let id = internals_target.unwrap_or(id);
        // Preserve call routing: collections/bound events/invalid objects must
        // go through Invoke; source Node(receiver) precedes focus/blur.
        // cpp: webapi/dom_bindings.cc:773-774
        if self.node(id).is_none() {
            return None;
        }
        // Attribute writes only need the two-phase continuation when applying
        // the mutation can reenter JavaScript. Blink similarly skips mutation
        // observer record delivery when no observer has attribute interest.
        // Keep image request attributes on the scoped path because a cached
        // resource may synchronously dispatch its completion event.
        if call.operation == HostOperation::kCall
            && matches!(member, "setAttribute" | "removeAttribute")
            && !self
                .document
                .borrow()
                .GetDocument()
                .HasMutationObserversOfType(dom::mutation_observers::MutationType::Attributes)
            && !self
                .document
                .borrow()
                .GetDocument()
                .HasCustomElementDefinitions()
        {
            let arguments = member_arguments;
            let resource_request = arguments.first().is_some_and(|value| {
                matches!(value, HostValue::String(name) if matches!(name.to_ascii_lowercase().as_str(), "src" | "srcset" | "sizes" | "referrerpolicy"))
            });
            if !resource_request {
                return None;
            }
        }
        // cpp: webapi/dom_bindings.cc:818-821
        // Copy callback out of bindings
        //
        // caller executes only after host/window/DOM borrows are released.
        // HTMLElement::focus / blur (element.cc Element::focus, blur) on the
        // frame's FocusController, in this call's ScriptState.
        if call.operation == HostOperation::kCall && matches!(member, "focus" | "blur") {
            let store = self.native_store.clone();
            let focus = member == "focus";
            return Some(Box::new(move |runtime| {
                store.WithFrameInteraction(runtime, None, |engine, document| {
                    engine.FocusElementFromScript(document, id, focus)
                });
                HostResult::default()
            }));
        }
        // TextControlElement::select (text_control_element.cc:346-354), the
        // select() of HTMLInputElement and HTMLTextAreaElement:
        // setSelectionRangeForBinding(0, max), then Element::Focus with
        // FocusType::kScript on the frame's FocusController in this call's
        // ScriptState (its focus listeners run), whose selection restore
        // keeps the range just set (RestoreCachedSelection).
        if call.operation == HostOperation::kCall
            && member == "select"
            && (self.ImplementsDOMInterface(id, "HTMLInputElement")
                || self.ImplementsDOMInterface(id, "HTMLTextAreaElement"))
        {
            let store = self.native_store.clone();
            let owner = self.document.clone();
            return Some(Box::new(move |runtime| {
                store
                    .WithFrameInteraction(runtime, None, |engine, document| {
                        if !Rc::ptr_eq(document, &owner) {
                            return HostResult::default();
                        }
                        let result = webapi_html::text_control_selection::Run(
                            webapi_html::text_control_selection::SelectionRequest::Select,
                            id,
                            &TextControlSelectionHost {
                                frame: Some(engine),
                                document,
                            },
                        );
                        engine.SelectFocusFromScript(document, id);
                        result
                    })
                    .unwrap_or_default()
            }));
        }
        // HTMLElement::click (html_element.cc:3689-3695, a host member of the
        // generated HTMLElement): DispatchSimulatedClick(nullptr,
        // kFromScript) through the frame's event dispatcher.
        if call.operation == HostOperation::kCall && member == "click" {
            if !self.ImplementsDOMInterface(id, "HTMLElement") {
                return Some(Box::new(|_| Self::type_error("Illegal invocation")));
            }
            let store = self.native_store.clone();
            return Some(Box::new(move |runtime| {
                store.WithFrameInteraction(runtime, None, |engine, document| {
                    engine.DispatchSimulatedClickFromScript(id, document)
                });
                HostResult::default()
            }));
        }
        if call.operation == HostOperation::kCall
            && matches!(member, "checkValidity" | "reportValidity")
        {
            if !webapi_html::form_validation::IsValidationTarget(&self.document, id) {
                return Some(Box::new(|_| Self::type_error("Illegal invocation")));
            }
            // ListedElement / HTMLFormElement checkValidity and
            // reportValidity on the frame's form owners.
            let store = self.native_store.clone();
            let report = member == "reportValidity";
            return Some(Box::new(move |runtime| {
                match store.WithFrameInteraction(runtime, None, |engine, document| {
                    engine.CheckValidity(document, id, report)
                }) {
                    Some(Ok(value)) => Self::value(HostValue::Boolean(value)),
                    Some(Err(error)) => {
                        Self::type_error(&format!("Form validation service required: {error:?}"))
                    }
                    None => Self::type_error("Native validation dispatcher required"),
                }
            }));
        }
        // HTMLFormElement.reset (html_form_element.idl:48,
        // html_form_element.cc:1077-1110) shares the frame's reset policy.
        if call.operation == HostOperation::kCall
            && member == "reset"
            && binding.is_some_and(|binding| binding.interface.name == "HTMLFormElement")
        {
            if !self.ImplementsDOMInterface(id, "HTMLFormElement") {
                return Some(Box::new(|_| Self::type_error("Illegal invocation")));
            }
            let store = self.native_store.clone();
            return Some(Box::new(move |runtime| {
                store.WithFrameInteraction(runtime, None, |engine, document| {
                    engine.ResetForm(document, id)
                });
                HostResult::default()
            }));
        }
        if call.operation == HostOperation::kCall && matches!(member, "submit" | "requestSubmit") {
            // The installed submission engine checks the submitter once. Direct
            // submit() takes no arguments, even if script supplies extra ones.
            let request = member == "requestSubmit";
            let submitter = match member_arguments.first() {
                Some(HostValue::Object(object)) if request => Some(object.id),
                _ => None,
            };
            let store = self.native_store.clone();
            let detached = submitter.map(|node| (self.document.clone(), node));
            return Some(Box::new(move |runtime| {
                use interaction::forms::{CheckSubmitter, RequestSubmitError};
                let result = store.WithFrameInteraction(runtime, None, |engine, document| {
                    engine.SubmitForm(document, id, submitter, request)
                });
                match result {
                    Some(Ok(())) => HostResult::default(),
                    // Windows without a frame or submission policy can still
                    // reject an invalid submitter without starting navigation.
                    None | Some(Err(RequestSubmitError::Unavailable)) => {
                        let Some((document, node)) = detached else { return HostResult::default() };
                        let checked = CheckSubmitter(document.borrow().GetDocument(), id, node);
                        checked.err().map(webapi_html::form_controls::SubmitterError).unwrap_or_default()
                    }
                    Some(Err(error)) => webapi_html::form_controls::SubmitterError(error),
                }
            }));
        }
        // Document.open / close / write / writeln (document.idl): the open
        // steps and the script-created parser run after every host and
        // document borrow is released (`PrepareDocumentParserMember`).
        if call.operation == HostOperation::kCall
            && binding.is_some()
            && matches!(member, "open" | "close" | "write" | "writeln")
            && self.node(id).is_some_and(|index| {
                self.document.borrow().GetDocument().Node(index).Type() == DOMNodeType::kDocument
            })
        {
            return Some(self.PrepareDocumentParserMember(call, id));
        }
        self.PrepareScopedMutation(call, member)
    }

    /// PrepareHostInvocation for a generated attribute getter
    /// (`__domAttributeGetter(receiver, interface, member)`, which reaches
    /// the host as a raw `kCall` on the global with no binding member) whose
    /// receiver is a node wrapper of this Document. `None` for any other
    /// call, which keeps the full chain; otherwise the chain's answer.
    ///
    /// Blink's generated attribute callback (V8Node's nodeType getter,
    /// `make_attribute_get_callback_def`) calls the receiver's own C++
    /// getter directly; it never asks every other wrapper type first.
    /// Here the chain's other branches answer no node receiver:
    ///
    /// - The receiver-keyed branches look the receiver up in a table of
    ///   non-node wrappers (the Window store's Storage, IdleDeadline,
    ///   Performance, Animation, optional supplements, canvas, fetch,
    ///   DataTransfer, History, MediaQueryList and supplement objects, the
    ///   CSS wrapper table, the native record classes). A node's wrapper id
    ///   is its arena id (`FindNodeById` accepts only 1..=arena length);
    ///   those tables allocate from 1 << 62 (or down from `u64::MAX` for the
    ///   Window-owned objects), so no lookup finds a node.
    /// - The Window getters (frame facts, storage, history, navigation,
    ///   customElements, trustedTypes) require receiver id 0,
    ///   which names no node.
    /// - The rest match operations, setters, constructors or raw members,
    ///   never a getter; the `'operations` group runs with the global (id 0)
    ///   and the member `__domAttributeGetter`, which none accepts.
    ///
    /// The node branches are therefore the only ones that answer, and they
    /// run here in the chain's order. PrepareAnimationMember also binds
    /// the Document's animation host. A branch added
    /// to PrepareHostInvocation that answers a getter on a node receiver
    /// must also be added here.
    fn PrepareNodeAttributeGetter(&self, call: &HostCall<'_>) -> Option<Option<HostContinuation>> {
        if call.receiver != 0
            || call.operation != HostOperation::kCall
            || call.symbol != HostSymbol::kNone
            || call.binding.is_some()
            || call.member != "__domAttributeGetter"
        {
            return None;
        }
        let [HostValue::Object(HostObjectRef { id }), HostValue::String(interface), HostValue::String(member), ..] =
            call.arguments
        else {
            return None;
        };
        let id = *id;
        if !self.IsNodeWrapper(id) {
            return None;
        }
        let (interface, member) = (interface.as_str(), member.as_str());
        // Document::defaultView (the chain's GeneratedCall::Getter branch).
        if interface == "Document" && member == "defaultView" {
            if let Some(continuation) = self.PrepareDefaultViewGetter(id) {
                return Some(Some(continuation));
            }
        }
        // ElementCSSInlineStyle::style and HTMLOrSVGOrMathMLElement::dataset.
        if let Some(continuation) = self.PrepareElementStyleGetter(id, interface, member) {
            return Some(Some(continuation));
        }
        // DocumentAnimation::timeline (`webapi_dom::animatable`), and the
        // animation host binding the chain runs for every getter. This call
        // is the getter `PrepareAnimationGetter` takes (checked above: id 0,
        // `kCall`, no symbol, no binding, `__domAttributeGetter` with the
        // string pair), so it answers as `PrepareAnimationMember` would and
        // skips that member's call parsing for every other pair.
        let local = |value: &HostValue| self.LocalHostObject(value);
        if let Some(continuation) = self.PrepareAnimationGetter(call, interface, member, &local) {
            return Some(Some(continuation));
        }
        // HTMLFrameOwnerElement::contentWindow / contentDocument.
        if interface == "HTMLIFrameElement" && matches!(member, "contentWindow" | "contentDocument") {
            return Some(Some(self.PrepareFrameOwnerContentGetter(id, member)));
        }
        // The chain's raw-member tail declines `__domAttributeGetter`: the
        // generated getter is dispatched by the invocation.
        Some(None)
    }

    /// PrepareHostInvocation for a generated member function's typed call
    /// (`HostCall::binding`: an operation, the stringifier, an attribute
    /// setter or an EventHandler accessor, with the receiver first) whose
    /// receiver is a node wrapper of this Document. `None` for any other
    /// call, which keeps the full chain; otherwise the chain's answer.
    ///
    /// Blink's generated operation and attribute-setter callbacks
    /// (bind_gen operation.py `make_operation_callback_def`, attribute.py
    /// `make_attribute_set_callback_def`) call the receiver's own C++
    /// method directly; they never ask every other wrapper type first.
    /// By the time this runs the chain's head has run (the cross-document
    /// Node members, `PrepareCrossDocumentNodeMember`), and of the branches
    /// between here and the receiver-member tail none other than the four
    /// below answers a node receiver:
    ///
    /// - The receiver-keyed branches look the receiver up in a table of
    ///   non-node wrappers: the Window store's Storage, IdleDeadline,
    ///   Performance, optional supplements, Path2D and 2D-context objects, the canvas
    ///   contexts, the CSS wrapper table (FontFace.load, CSSStyleSheet.
    ///   replace, FontFaceSet.load), the fetch area's objects, DataTransfer
    ///   and setDragImage, CustomElementRegistry, CloseWatcher, History,
    ///   MediaQueryList, the supplements and TreeWalker / NodeIterator. A
    ///   node's wrapper id is its arena id (`FindNodeById` accepts only
    ///   1..=arena length); those tables allocate from 1 << 62 (WebGL from
    ///   1 << 60, the Window-owned Navigator and Clipboard down from
    ///   `u64::MAX`), so no lookup finds a node.
    /// - The Window branches (name setter, fetch, createImageBitmap,
    ///   postMessage, getComputedStyle, matchMedia) require receiver id 0,
    ///   which names no node; the rest match raw members (`member` is empty
    ///   for a typed call) or getters (`__domAttributeGetter` only).
    ///
    /// The node branches run here in the chain's order: `PrepareAnimationMember`
    /// (Animatable.animate / getAnimations, and the animation host binding
    /// the chain runs for every call reaching it), `PrepareTextAndOptions`
    /// (HTMLElement.innerText /
    /// outerText setters, HTMLSelectElement.length and add / remove) and
    /// `PrepareXPathMember` (Document.createExpression / createNSResolver /
    /// evaluate), then the chain's receiver-member tail
    /// (`PrepareReceiverMember`: the `'operations` group, focus / blur,
    /// select, click, validation, submit, the Document parser members and
    /// the scoped mutation) unchanged. A branch added to
    /// PrepareHostInvocation that answers a typed call on a node receiver
    /// must also be added here, in the same relative order.
    fn PrepareNodeBindingMember(&mut self, call: &HostCall<'_>) -> Option<Option<HostContinuation>> {
        if call.receiver != 0
            || call.operation != HostOperation::kCall
            || call.symbol != HostSymbol::kNone
            || BindingMemberRef::Of(call).is_none()
        {
            return None;
        }
        // The tail reads the receiver of a typed call only as a plain
        // object reference (a retained one keeps the full chain).
        let [HostValue::Object(HostObjectRef { id }), ..] = call.arguments else {
            return None;
        };
        if !self.IsNodeWrapper(*id) {
            return None;
        }
        {
            let local = |value: &HostValue| self.LocalHostObject(value);
            // Element / Document's animation members (`webapi_dom::
            // animatable`), and the animation host binding.
            if let Some(continuation) = self.PrepareAnimationMember(call, &local) {
                return Some(Some(continuation));
            }
        }
        if let Some(continuation) = self.PrepareTextAndOptions(call) {
            return Some(Some(continuation));
        }
        if let Some(continuation) = self.PrepareXPathMember(call) {
            return Some(Some(continuation));
        }
        Some(self.PrepareReceiverMember(call))
    }

    /// PrepareHostInvocation for a call on a DOMTokenList wrapper
    /// (Element.classList, relList, ...) or a CSSStyleDeclaration wrapper
    /// (ElementCSSInlineStyle.style, getComputedStyle, CSSStyleRule.style):
    /// a generated member's typed call (`HostCall::binding`) declared by
    /// that interface with the wrapper first, the generated attribute getter
    /// `__domAttributeGetter(wrapper, interface, member)` of that interface,
    /// or (CSSStyleDeclaration only) a named property interceptor callback
    /// on the wrapper (`el.style.color = 'red'`: V8CSSStyleDeclaration's
    /// NamedPropertySetterCallback, a raw `kCall` whose receiver is the
    /// holder). `None` for any other call, which keeps the full chain;
    /// otherwise the chain's answer.
    ///
    /// Blink's generated callbacks (bind_gen operation.py
    /// `make_operation_callback_def`, attribute.py
    /// `make_attribute_get_callback_def`, interface.py
    /// `make_named_property_handler`) call DOMTokenList::contains or
    /// CSSStyleDeclaration::AnonymousNamedSetter directly; they never ask
    /// every other wrapper type first. Here the chain's other branches
    /// answer none of these calls:
    ///
    /// - Wrapper identities. A DOMTokenList's id is bound by the Window
    ///   store (`DOMArea::TokenListFor` -> `EnsureObject`, not an
    ///   EventTarget, so `Allocate`); a declaration's id comes from the CSS
    ///   wrapper table (`CSSWrapperIds::Id`). Both allocate from the
    ///   bindings' one counter (`next_collection_id`, from 1 << 62,
    ///   embedder.rs), which the collection table, the DOMException records
    ///   and every Window-store wrapper share; the CSS table's only other
    ///   ids are FontFaceSets' store-allocated EventTargets. The store binds
    ///   one native per id, so a token list's id names a `NativeTokenList`
    ///   and no other native, and a declaration's id names no store native
    ///   at all. This holds only while the Window store is the bindings'
    ///   own (`window_store` and `native_store` the same store, as at
    ///   construction); a Window reused across Documents keeps the previous
    ///   bindings' store, whose ids came from another counter, so that case
    ///   keeps the full chain.
    /// - So the receiver-keyed branches decline: the Window store's
    ///   Storage, IdleDeadline, Performance, GPU, Path2D and 2D-context
    ///   members (native downcasts or `ScriptInterfaceName` lists without
    ///   DOMTokenList), the WebGL contexts (ids from 1 << 60, a separate
    ///   table), FontFaceSet / CSSStyleSheet `replace` / `load` (the CSS
    ///   table: no token list id), the fetch area (`ReceiverInterface`: no
    ///   fetch interface named DOMTokenList, no bound Event), DataTransfer,
    ///   CustomElementRegistry, CloseWatcher, History, MediaQueryList, the
    ///   supplements, TreeWalker / NodeIterator and XPathEvaluator (native
    ///   downcasts), and HTMLSelectElement / HTMLOptionsCollection
    ///   add / remove (`PrepareTextAndOptions`: no options collection, no
    ///   select node).
    /// - The Window branches require receiver id 0 (or the Window-owned
    ///   Navigator / Clipboard ids); the interface-keyed getter and setter
    ///   branches name other interfaces (Document, Window, HTMLElement,
    ///   SVGElement, MathMLElement, the CSSRule family, FontFace,
    ///   FontFaceSet, Event, HTMLIFrameElement, Storage, History, ...);
    ///   `GeneratedCall::Read` and every raw-member branch decline a raw
    ///   call on a non-zero receiver (a named property callback).
    /// - The receiver-member tail (`PrepareReceiverMember`) answers none
    ///   either: the `'operations` group matches members these interfaces
    ///   do not declare (execCommand, requestFullscreen, scrollIntoView,
    ///   checkVisibility, elementFromPoint, caretRangeFromPoint, ...,
    ///   `__rangeCreate`) or needs a node or live Range receiver; the raw
    ///   members it prepares (`__abort*`, `__navigation*`, dispatchEvent,
    ///   checkValidity, ...) are no member of theirs; an EventHandler
    ///   accessor is excluded below (neither interface has one); and its
    ///   node check returns `None`.
    ///
    /// Preserve the full chain's order for the animation host and
    /// registered Window supplements. The invocation then dispatches
    /// the call (`call`'s token-list route, `DispatchCSS`, or
    /// `CallNamedProperty`). A branch added to PrepareHostInvocation that
    /// answers a call on one of these receivers must also be added here,
    /// in the same relative order.
    fn PrepareTokenListOrStyleMember(&self, call: &HostCall<'_>) -> Option<Option<HostContinuation>> {
        use javascript::javascript_runtime::HostBindingKind;
        if call.operation != HostOperation::kCall || call.symbol != HostSymbol::kNone {
            return None;
        }
        if !self.OwnsWindowStore() {
            return None;
        }
        // Whether wrapper `id` is one of `interface`'s wrappers here.
        let receiver_of = |id: HostObjectId, interface: &str| match interface {
            "DOMTokenList" => self.IsTokenList(id),
            "CSSStyleDeclaration" => self.IsStyleDeclarationWrapper(id),
            _ => false,
        };
        let accepted = if call.receiver == 0 {
            match BindingMemberRef::Of(call) {
                // A generated member's typed call, its receiver first as a
                // plain object reference (a retained one keeps the chain).
                Some(binding) => {
                    !matches!(
                        binding.kind,
                        HostBindingKind::EventHandlerGetter | HostBindingKind::EventHandlerSetter
                    ) && matches!(
                        call.arguments,
                        [HostValue::Object(HostObjectRef { id }), ..]
                            if receiver_of(*id, binding.interface.name)
                    )
                }
                // The generated attribute getter.
                None => {
                    call.member == "__domAttributeGetter"
                        && matches!(
                            call.arguments,
                            [HostValue::Object(HostObjectRef { id }), HostValue::String(interface), ..]
                                if receiver_of(*id, interface.as_str())
                        )
                }
            }
        } else {
            // A named property interceptor callback on its holder.
            call.binding.is_none()
                && NamedPropertyCallback::FromMember(call.member).is_some()
                && self.IsStyleDeclarationWrapper(call.receiver)
        };
        if !accepted {
            return None;
        }
        let local = |value: &HostValue| self.LocalHostObject(value);
        // The animation host binding the chain runs for every call reaching
        // it (no Animation, KeyframeEffect or timeline is one of these
        // wrappers, and Animatable's members are Element's / Document's).
        if let Some(continuation) = self.PrepareAnimationMember(call, &local) {
            return Some(Some(continuation));
        }
        Some(self.PrepareSupplement(call))
    }

    /// Whether the Window store is this bindings' own (`window_store` and
    /// `native_store` the same store, as at construction): every wrapper
    /// id the bindings read then comes from its one counter. A Window
    /// reused across Documents keeps the previous bindings' store
    /// (`CopyWindowIDLBindingsForReuse`), whose ids came from another one.
    pub(super) fn OwnsWindowStore(&self) -> bool {
        Rc::ptr_eq(&self.native_store, &self.window_store)
    }

    /// HTMLOptionsCollection::ownerNode() is the select that created
    /// this live collection. Release the table borrow before dispatch.
    pub(super) fn OptionsCollectionOwner(&self, id: HostObjectId) -> Option<HostObjectId> {
        self.collections
            .borrow()
            .get(&id)
            .filter(|collection| collection.kind == "options")
            .map(|collection| collection.root)
    }

    /// HTMLElement.innerText's setter and HTMLOptionsCollection's mutators
    /// (`webapi_html::html_element_text`, `options_collection`): several
    /// DOM mutations, each applied before the next is computed.
    fn PrepareTextAndOptions(&self, call: &HostCall<'_>) -> Option<HostContinuation> {
        let realm = webapi_html::text_and_options_members::TextAndOptionsRealm {
            document: &self.document,
            emit: &self.emit_mutation,
            options_root: &|id| self.OptionsCollectionOwner(id),
            local: &|value| self.LocalHostObject(value),
            is_html_element: &|id| self.ImplementsDOMInterface(id, "HTMLElement"),
            dom_exception: &|name, message| {
                self.CreateNativeDOMExceptionValues(
                    HostValue::String(name.to_owned()),
                    HostValue::String(message.to_owned()),
                )
            },
        };
        webapi_html::text_and_options_members::PrepareTextAndOptionsMember(&realm, call)
    }

    /// Document::defaultView (document.idl): the Window projected into the
    /// accessing realm, as HTMLFrameOwnerElement::contentWindow. `None`
    /// without a Frame host.
    fn PrepareDefaultViewGetter(&self, document: HostObjectId) -> Option<HostContinuation> {
        let getter = self.services.host.read_frame.clone()?;
        Some(Box::new(move |runtime| getter(document, FrameProperty::DefaultView, runtime)))
    }

    /// ElementCSSInlineStyle::style (element_css_inline_style.idl, a host
    /// member of the generated HTMLElement / SVGElement / MathMLElement):
    /// the element's one InlineCSSStyleDeclaration; and
    /// HTMLOrSVGOrMathMLElement::dataset: the element's DOMStringMap
    /// (`dataset`). `None` for any other attribute.
    fn PrepareElementStyleGetter(
        &self,
        element: HostObjectId,
        interface: &str,
        member: &str,
    ) -> Option<HostContinuation> {
        if !matches!(member, "style" | "dataset")
            || !matches!(interface, "HTMLElement" | "SVGElement" | "MathMLElement")
        {
            return None;
        }
        if !self.ImplementsDOMInterface(element, interface) {
            return Some(Box::new(|_| Self::type_error("Illegal invocation")));
        }
        Some(if member == "style" {
            self.PrepareStyleDeclaration(CSSWrapperKey::InlineStyle(element))
        } else {
            self.PrepareDataset(element)
        })
    }

    /// HTMLFrameOwnerElement::contentWindow / contentDocument (host members
    /// of the generated HTMLIFrameElement), read through the host's Frame
    /// tree once the bindings and DOM borrows are released.
    pub(super) fn PrepareFrameOwnerContentGetter(&self, id: HostObjectId, member: &str) -> HostContinuation {
        let valid = self.node(id).is_some_and(|index| {
            self.document
                .borrow()
                .GetDocument()
                .Node(index)
                .IsHTMLElement("iframe")
        });
        if !valid {
            return Box::new(|_| Self::type_error("Illegal invocation"));
        }
        let property = if member == "contentWindow" {
            FrameProperty::ContentWindow
        } else {
            FrameProperty::ContentDocument
        };
        let getter = self.services.host.read_frame.clone();
        Box::new(move |runtime| {
            getter.as_ref().map_or_else(
                || Self::value(HostValue::Null(JavaScriptNull)),
                |getter| getter(id, property, runtime),
            )
        })
    }

    pub(super) fn InvokeHostWithRuntime(
        &mut self,
        call: &HostCall<'_>,
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> HostResult {
        if BindingMemberRef::Of(call).is_some_and(|binding| binding.interface.name == "EventTarget") {
            if let Some(context) = EventTargetContext::For(self) {
                return context.Invoke(runtime, |target| self.InvokeInContext(call, target));
            }
        }
        self.InvokeInContext(call, runtime)
    }

    fn InvokeInContext(
        &mut self,
        call: &HostCall<'_>,
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> HostResult {
        struct WorldScope {
            slot: Rc<RefCell<Option<Rc<style::DOMWrapperWorld>>>>,
            previous: Option<Rc<style::DOMWrapperWorld>>,
        }
        impl Drop for WorldScope {
            fn drop(&mut self) {
                *self.slot.borrow_mut() = self.previous.take();
            }
        }
        struct CallbackScope {
            slot: Rc<RefCell<Option<javascript::javascript_runtime::JavaScriptCallbackContext>>>,
            previous: Option<javascript::javascript_runtime::JavaScriptCallbackContext>,
        }
        impl Drop for CallbackScope {
            fn drop(&mut self) {
                *self.slot.borrow_mut() = self.previous.take();
            }
        }
        self.event_handler_attributes.NoteRuntime(&*runtime);
        let callback_context = runtime.CallbackContext();
        let world_id = callback_context.WorldId();
        let slot = self.callback_context.clone();
        let previous = slot.borrow_mut().replace(callback_context);
        let _callback_scope = CallbackScope { slot, previous };
        let slot = self.cssom_world.clone();
        // This binding is installed only for the actual main-world ScriptState;
        // no isolated-world constructor is admitted by BindRuntime.
        let identity = runtime.RealmIdentity();
        let world = match &self.cssom_world_value {
            Some(world) if world.identity == identity && world.world_id == world_id => {
                world.clone()
            }
            _ => {
                let world = Rc::new(style::DOMWrapperWorld { identity, world_id });
                self.cssom_world_value = Some(world.clone());
                world
            }
        };
        let previous = slot.borrow_mut().replace(world);
        let _scope = WorldScope { slot, previous };
        self.Invoke(call)
    }
    pub(super) fn InvokeHost(&mut self, call: &HostCall<'_>) -> HostResult {
        // Blink installs regular IDL attributes/methods on interface prototypes.
        // The wrapper's existing Reflect path must select the own/inherited
        // descriptor and carry the actual ECMAScript receiver. Only genuine
        // exotic records, collections and globals use projection after bootstrap.
        if matches!(call.operation, HostOperation::kGet | HostOperation::kSet)
            && self.UsesOrdinaryNodeProperties(call.receiver)
        {
            return Self::unhandled();
        }
        if call.symbol != HostSymbol::kNone {
            return Self::unhandled();
        }
        // CSSRuleList's host property path (its indexed getter); a CSS
        // wrapper takes no host-intercepted writes.
        if matches!(call.operation, HostOperation::kGet | HostOperation::kSet)
            && self.css_wrappers.borrow().Key(call.receiver).is_some()
        {
            return if call.operation == HostOperation::kGet {
                self.CSSPropertyGet(call.receiver, call.member)
            } else {
                Self::unhandled()
            };
        }
        match call.operation {
            HostOperation::kGet => {
                // A bound Event's members: the generated events-area
                // attributes first, then the wrapper's dispatch state.
                if self.services.IsEvent(call.receiver) {
                    if let Some(result) = self.DispatchEventsMember(
                        call.receiver,
                        IDLOperation::Get,
                        call.member,
                        &[],
                    ) {
                        return result;
                    }
                }
                self.get(call.receiver, call.member)
            }
            HostOperation::kSet => self.set(call.receiver, call.member, call.arguments),
            // A generated member function's typed call, or a raw host
            // member.
            HostOperation::kCall => match BindingMemberRef::Of(call) {
                Some(binding) => self.CallBindingMember(&binding, call.arguments),
                None => self.call(call.receiver, call.member, call.arguments, None),
            },
            HostOperation::kConstruct => Self::type_error("DOM constructors are not installed yet"),
        }
    }
}

impl DOMJavaScriptBindings {
    pub(crate) fn PrepareSupplement(&self, call: &HostCall<'_>) -> Option<HostContinuation> {
        self.supplements.iter().find_map(|s| s.clone().prepare(call, &|v| self.LocalHostObject(v)))
    }
}
